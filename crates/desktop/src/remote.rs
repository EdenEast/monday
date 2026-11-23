//! Requests from other `monday-desktop` processes, on Linux.
//!
//! Wayland gives global shortcuts only to the compositor, so an app cannot
//! grab one itself. Instead the user binds keys in their compositor to
//! `monday-desktop toggle`, which asks the running copy to start or stop
//! recording, and `monday-desktop pause`, which pauses or resumes it. A
//! plain `monday-desktop` started while a copy runs asks it to open its
//! window, which also reaches the app on a desktop with no tray.
//!
//! The running copy listens on a Unix socket next to its single-instance
//! lock. A request is one line of text, limited to 32 bytes and one second.

use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(1);
const MAX_REQUEST_BYTES: usize = 32;

use futures::channel::mpsc::UnboundedSender;

use crate::Input;
use crate::single_instance;

/// What a launch asks of Monday.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    /// Start Monday, or open the running copy's window.
    Open,
    /// Start or stop recording in the running copy.
    Toggle,
    /// Pause or resume the recording in the running copy.
    Pause,
}

impl Request {
    /// Reads the command line, without the program name.
    pub fn from_args(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let request = match args.next().as_deref() {
            None => Self::Open,
            Some("toggle") => Self::Toggle,
            Some("pause") => Self::Pause,
            Some(other) => return Err(format!("unknown command {other:?}")),
        };
        match args.next() {
            None => Ok(request),
            Some(extra) => Err(format!("unexpected argument {extra:?}")),
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Toggle => "toggle",
            Self::Pause => "pause",
        }
    }

    fn from_word(word: &str) -> Option<Self> {
        [Self::Open, Self::Toggle, Self::Pause]
            .into_iter()
            .find(|request| request.word() == word)
    }
}

pub const USAGE: &str = "usage: monday-desktop [toggle | pause]
  (none)  start Monday, or open the window of the copy that is running
  toggle  start or stop recording in the copy that is running
  pause   pause or resume the recording in the copy that is running";

/// Sends a request to the running copy.
pub fn send(request: Request) -> io::Result<()> {
    send_to(&socket_path()?, request)
}

fn send_to(path: &Path, request: Request) -> io::Result<()> {
    let mut stream = UnixStream::connect(path)?;
    writeln!(stream, "{}", request.word())
}

/// Starts answering requests, forwarding each into the input channel.
///
/// Call only while holding the single-instance lock: a socket file left
/// by a copy that crashed is removed first.
pub fn listen(inputs: UnboundedSender<Input>) -> io::Result<()> {
    listen_on(&socket_path()?, inputs)
}

fn listen_on(path: &Path, inputs: UnboundedSender<Input>) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let listener = UnixListener::bind(path)?;
    thread::Builder::new()
        .name("remote".into())
        .spawn(move || {
            for stream in listener.incoming() {
                match stream.and_then(read) {
                    Ok(Some(request)) => {
                        let _ = inputs.unbounded_send(Input::Remote(request));
                    }
                    Ok(None) => log!("error: unknown remote request"),
                    Err(error) => log!("error: remote request failed: {error}"),
                }
            }
        })?;
    Ok(())
}

fn read(mut stream: UnixStream) -> io::Result<Option<Request>> {
    // Bound the whole request, including clients that trickle bytes without a newline.
    let deadline = Instant::now() + REQUEST_TIMEOUT;
    let mut line = Vec::with_capacity(MAX_REQUEST_BYTES);
    while line.len() < MAX_REQUEST_BYTES {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "remote request timed out",
            ));
        }
        stream.set_read_timeout(Some(remaining))?;
        let mut byte = [0_u8; 1];
        if stream.read(&mut byte)? == 0 {
            return Ok(None);
        }
        if byte[0] == b"\n"[0] {
            return Ok(std::str::from_utf8(&line)
                .ok()
                .and_then(|word| Request::from_word(word.trim())));
        }
        line.push(byte[0]);
    }
    Ok(None)
}

fn socket_path() -> io::Result<PathBuf> {
    Ok(single_instance::state_dir()?.join("desktop.sock"))
}

#[cfg(test)]
mod tests {
    use futures::StreamExt;
    use futures::channel::mpsc::unbounded;
    use futures::executor::block_on;

    use super::*;

    fn parse(args: &[&str]) -> Result<Request, String> {
        Request::from_args(args.iter().map(|&arg| arg.to_owned()))
    }

    #[test]
    fn the_command_line_picks_a_request() {
        assert_eq!(parse(&[]), Ok(Request::Open));
        assert_eq!(parse(&["toggle"]), Ok(Request::Toggle));
        assert_eq!(parse(&["pause"]), Ok(Request::Pause));
        assert!(parse(&["record"]).is_err());
        assert!(parse(&["toggle", "now"]).is_err());
    }

    #[test]
    fn requests_survive_the_wire() {
        for request in [Request::Open, Request::Toggle, Request::Pause] {
            assert_eq!(Request::from_word(request.word()), Some(request));
        }
        assert_eq!(Request::from_word("quit"), None);
    }

    #[test]
    fn the_running_copy_receives_requests() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("desktop.sock");
        // A socket left behind by a crashed copy is replaced.
        fs::write(&path, "stale").unwrap();
        let (tx, mut rx) = unbounded();
        listen_on(&path, tx).unwrap();
        for request in [Request::Toggle, Request::Open] {
            send_to(&path, request).unwrap();
            match block_on(rx.next()) {
                Some(Input::Remote(got)) => assert_eq!(got, request),
                other => panic!("expected {request:?}, got {other:?}"),
            }
        }
    }

    #[test]
    fn sending_with_no_running_copy_fails() {
        let dir = tempfile::tempdir().unwrap();
        assert!(send_to(&dir.path().join("desktop.sock"), Request::Toggle).is_err());
    }
}

#[cfg(test)]
mod stalled_client_tests {
    use super::*;
    use futures::StreamExt;
    use futures::executor::block_on;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn an_idle_client_does_not_block_the_next_request() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("desktop.sock");
        let (tx, mut rx) = futures::channel::mpsc::unbounded();
        listen_on(&path, tx).unwrap();
        let idle = UnixStream::connect(&path).unwrap();
        send_to(&path, Request::Toggle).unwrap();
        let (result_tx, result_rx) = mpsc::channel();
        thread::spawn(move || {
            let _ = result_tx.send(block_on(rx.next()));
        });
        let result = result_rx.recv_timeout(Duration::from_secs(3));
        drop(idle);
        assert!(matches!(result, Ok(Some(Input::Remote(Request::Toggle)))));
    }

    #[test]
    fn oversized_requests_are_rejected_without_waiting_for_a_newline() {
        let (mut client, server) = UnixStream::pair().unwrap();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let _ = tx.send(read(server));
        });
        client.write_all(&[120; 128]).unwrap();
        let result = rx.recv_timeout(Duration::from_secs(3));
        drop(client);
        assert!(matches!(result, Ok(Ok(None))));
    }
}
