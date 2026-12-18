//! Runs another program and collects what it prints: the `claude` and
//! `codex` notes providers, and the `obsidian` command line.

use std::ffi::OsStr;
use std::fmt;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

/// What a finished program printed.
pub(crate) struct Output {
    pub status: ExitStatus,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Debug)]
pub(crate) enum RunError {
    /// The program is not installed, or not on the PATH.
    NotFound,
    Spawn(io::Error),
    Wait(io::Error),
    /// It ran past its time and was stopped.
    TimedOut(Duration),
    /// `stop` was set and it was stopped.
    Stopped,
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => write!(f, "the command was not found"),
            Self::Spawn(error) => write!(f, "could not start it: {error}"),
            Self::Wait(error) => write!(f, "could not wait for it: {error}"),
            Self::TimedOut(after) => write!(f, "it took longer than {} seconds", after.as_secs()),
            Self::Stopped => write!(f, "it was stopped"),
        }
    }
}

/// Runs `program` with `args`, writing `input` to its stdin, in `folder`
/// (or the current folder). Stops it when `stop` is set or it runs past
/// `timeout`. No shell is involved, so arguments reach it as given.
pub(crate) fn run(
    program: impl AsRef<OsStr>,
    args: &[impl AsRef<OsStr>],
    input: Option<&str>,
    folder: Option<&Path>,
    timeout: Duration,
    stop: &AtomicBool,
) -> Result<Output, RunError> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(folder) = folder {
        command.current_dir(folder);
    }
    #[cfg(windows)]
    {
        // The desktop app has no console, so without this each run would
        // flash a console window.
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn().map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            RunError::NotFound
        } else {
            RunError::Spawn(error)
        }
    })?;
    // Write and read on their own threads, so a full pipe on one side
    // cannot stall the other.
    let writer = child.stdin.take().zip(input).map(|(mut stdin, input)| {
        let input = input.to_owned();
        thread::spawn(move || {
            let _ = stdin.write_all(input.as_bytes());
        })
    });
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            String::from_utf8_lossy(&bytes).into_owned()
        })
    };
    let stdout = read(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let stderr = read(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let deadline = Instant::now() + timeout;
    let mut pause = Duration::from_millis(2);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(error) => return Err(RunError::Wait(error)),
        }
        let stopped = stop.load(Ordering::Relaxed);
        if stopped || Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(if stopped {
                RunError::Stopped
            } else {
                RunError::TimedOut(timeout)
            });
        }
        // Short at first, so a 10 ms command is not held for 100 ms.
        thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(100));
    };
    if let Some(writer) = writer {
        let _ = writer.join();
    }
    Ok(Output {
        status,
        stdout: stdout.join().unwrap_or_default(),
        stderr: stderr.join().unwrap_or_default(),
    })
}
