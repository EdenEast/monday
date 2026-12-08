//! Puts dictated text into the app that has focus: it copies the
//! text to the clipboard, presses the paste keys, then puts the old
//! clipboard text back. Handy (MIT) pastes the same way; Murmure is AGPL,
//! so none of its code is used.
//!
//! - Windows: the keys go through `SendInput`, once every key is up, so the
//!   paste is not mixed with the dictate keys still held. Windows keeps
//!   apps from sending keys to an app run as administrator, and says
//!   nothing when it does, so Monday checks for one first and leaves the
//!   text on the clipboard. Dictated text is kept out of clipboard history.
//! - Linux (Wayland): `wl-copy` holds the clipboard, and `wtype` presses the
//!   keys, or `ydotool` where the desktop refuses `wtype`, as GNOME does.
//!   Untested so far.
//!
//! Only the text is restored: an image on the clipboard is lost. Nor is it
//! restored if something else was copied meanwhile: that is the user's now.

use std::time::Duration;

use crate::dictation::Pasted;
use crate::settings::PasteWith;

/// How long the app gets to read the clipboard before the old text returns.
/// Apps read it when they handle the keys, which can take a moment.
#[cfg_attr(
    not(any(windows, target_os = "linux")),
    expect(dead_code, reason = "desktop only")
)]
const SETTLE: Duration = Duration::from_millis(250);

/// Text to paste, and how.
#[derive(Debug, Clone)]
pub struct Paste {
    pub text: String,
    pub with: PasteWith,
    /// Adds a space after the text.
    pub space: bool,
    /// Presses Enter after pasting.
    pub enter: bool,
}

/// Pastes on the calling thread, which it blocks for a moment.
pub fn paste(paste: &Paste) -> Pasted {
    let mut text = paste.text.clone();
    if paste.space {
        text.push(' ');
    }
    platform::paste(&text, paste.with, paste.enter)
}

#[cfg(windows)]
#[allow(unsafe_code, reason = "Windows' keyboard and process APIs")]
mod platform {
    use std::ffi::c_void;
    use std::thread;
    use std::time::{Duration, Instant};

    use arboard::{Clipboard, SetExtWindows};
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{
        GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
        KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_CONTROL, VK_INSERT, VK_LWIN, VK_MENU,
        VK_RETURN, VK_RWIN, VK_SHIFT,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId,
    };

    use super::{PasteWith, Pasted, SETTLE};

    const VK_V: VIRTUAL_KEY = 0x56;
    /// Keys that change what the paste keys mean while held.
    const MODIFIERS: [VIRTUAL_KEY; 5] = [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN];
    /// How long to wait for the user to let go of the keys.
    const KEYS_UP_WITHIN: Duration = Duration::from_secs(2);

    /// What was on the clipboard before the dictation.
    enum Saved {
        Text(String),
        /// Nothing, or nothing that is text.
        Empty,
        /// It could not be read, so it is left as it is.
        Unknown,
    }

    pub fn paste(text: &str, with: PasteWith, enter: bool) -> Pasted {
        let mut clipboard = match Clipboard::new() {
            Ok(clipboard) => clipboard,
            Err(error) => {
                log::error!("could not open the clipboard: {error}");
                return Pasted::NoClipboard;
            }
        };
        let copy =
            |clipboard: &mut Clipboard| match clipboard.set().exclude_from_history().text(text) {
                Ok(()) => true,
                Err(error) => {
                    log::error!("could not copy the dictation: {error}");
                    false
                }
            };
        let keys: &[VIRTUAL_KEY] = match with {
            PasteWith::CopyOnly => {
                return if copy(&mut clipboard) {
                    Pasted::Copied
                } else {
                    Pasted::NoClipboard
                };
            }
            PasteWith::CtrlV => &[VK_CONTROL, VK_V],
            PasteWith::CtrlShiftV => &[VK_CONTROL, VK_SHIFT, VK_V],
            PasteWith::ShiftInsert => &[VK_SHIFT, VK_INSERT],
        };
        // Before the clipboard changes, so it holds the dictation for as
        // short a time as it can. Keys still held would turn the paste into
        // another shortcut, so then the text is only copied.
        let refused = if !wait_for_keys_up() {
            log::warn!("keys still held: the dictation stays copied");
            Some(Pasted::KeysHeld)
        } else if blocked() {
            log::warn!("the app in front runs as administrator: the dictation stays copied");
            Some(Pasted::Blocked)
        } else {
            None
        };
        if let Some(outcome) = refused {
            return if copy(&mut clipboard) {
                outcome
            } else {
                Pasted::NoClipboard
            };
        }
        let saved = match clipboard.get_text() {
            Ok(old) => Saved::Text(old),
            Err(arboard::Error::ContentNotAvailable) => Saved::Empty,
            Err(error) => {
                log::warn!("could not read the clipboard: {error}");
                Saved::Unknown
            }
        };
        if !copy(&mut clipboard) {
            return Pasted::NoClipboard;
        }
        if !press(keys) {
            log::error!("Windows refused the paste keys");
            return Pasted::Refused;
        }
        if enter {
            thread::sleep(Duration::from_millis(50));
            press(&[VK_RETURN]);
        }
        thread::sleep(SETTLE);
        if clipboard.get_text().ok().as_deref() != Some(text) {
            log::info!("the clipboard changed while pasting: it stays as it is");
            return Pasted::Sent;
        }
        let restored = match saved {
            Saved::Text(old) => clipboard.set().exclude_from_history().text(old),
            Saved::Empty => clipboard.clear(),
            Saved::Unknown => Ok(()),
        };
        if let Err(error) = restored {
            log::warn!("could not put the clipboard back: {error}");
        }
        Pasted::Sent
    }

    fn is_down(key: VIRTUAL_KEY) -> bool {
        // The high bit is set while the key is down.
        unsafe { GetAsyncKeyState(i32::from(key)) < 0 }
    }

    /// Waits for every modifier key to come up. False if one is still down
    /// after [`KEYS_UP_WITHIN`].
    fn wait_for_keys_up() -> bool {
        let since = Instant::now();
        while MODIFIERS.into_iter().any(is_down) {
            if since.elapsed() > KEYS_UP_WITHIN {
                return false;
            }
            thread::sleep(Duration::from_millis(10));
        }
        true
    }

    /// Presses the keys in order and lets go in reverse. False if Windows
    /// took none or only some of them.
    fn press(keys: &[VIRTUAL_KEY]) -> bool {
        let event = |key: VIRTUAL_KEY, up: bool| {
            let mut flags = if up { KEYEVENTF_KEYUP } else { 0 };
            if key == VK_INSERT {
                flags |= KEYEVENTF_EXTENDEDKEY;
            }
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: key,
                        wScan: 0,
                        dwFlags: flags,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            }
        };
        let inputs: Vec<INPUT> = keys
            .iter()
            .map(|&key| event(key, false))
            .chain(keys.iter().rev().map(|&key| event(key, true)))
            .collect();
        let count = u32::try_from(inputs.len()).unwrap_or(0);
        let size = i32::try_from(size_of::<INPUT>()).unwrap_or(0);
        let sent = unsafe { SendInput(count, inputs.as_ptr(), size) };
        sent == count
    }

    /// Whether the app in front runs as administrator while Monday does not.
    /// Windows then drops the keys without saying so.
    fn blocked() -> bool {
        let front = unsafe {
            let window = GetForegroundWindow();
            if window.is_null() {
                return false;
            }
            let mut process_id = 0;
            GetWindowThreadProcessId(window, &raw mut process_id);
            if process_id == 0 {
                return false;
            }
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process_id);
            if process.is_null() {
                return false;
            }
            // A token Monday may not read belongs to an elevated app.
            let elevated = elevated(process).unwrap_or(true);
            CloseHandle(process);
            elevated
        };
        front && !elevated(unsafe { GetCurrentProcess() }).unwrap_or(false)
    }

    /// Whether a process runs elevated. `None` if its token is out of reach.
    fn elevated(process: HANDLE) -> Option<bool> {
        unsafe {
            let mut token: HANDLE = std::ptr::null_mut();
            if OpenProcessToken(process, TOKEN_QUERY, &raw mut token) == 0 {
                return None;
            }
            let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
            let mut length = 0;
            let size = u32::try_from(size_of::<TOKEN_ELEVATION>()).unwrap_or(0);
            let read = GetTokenInformation(
                token,
                TokenElevation,
                (&raw mut elevation).cast::<c_void>(),
                size,
                &raw mut length,
            );
            CloseHandle(token);
            (read != 0).then_some(elevation.TokenIsElevated != 0)
        }
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use std::io::{self, Write};
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::Duration;

    use super::{PasteWith, Pasted, SETTLE};

    /// Why a tool did not press the keys.
    enum Failure {
        Missing,
        Refused,
    }

    pub fn paste(text: &str, with: PasteWith, enter: bool) -> Pasted {
        let old = (with != PasteWith::CopyOnly).then(read_clipboard).flatten();
        if let Err(error) = copy(Some(text)) {
            log::error!("could not copy the dictation with wl-copy: {error}");
            return Pasted::NoClipboard;
        }
        if with == PasteWith::CopyOnly {
            return Pasted::Copied;
        }
        if let Err(failure) = keys(with) {
            return match failure {
                Failure::Missing => Pasted::NoTool,
                Failure::Refused => Pasted::Refused,
            };
        }
        if enter {
            thread::sleep(Duration::from_millis(50));
            let _ = run_either(&["-k", "Return"], &["28:1", "28:0"]);
        }
        thread::sleep(SETTLE);
        if read_clipboard().as_deref() != Some(text) {
            log::info!("the clipboard changed while pasting: it stays as it is");
            return Pasted::Sent;
        }
        if let Err(error) = copy(old.as_deref()) {
            log::warn!("could not put the clipboard back: {error}");
        }
        Pasted::Sent
    }

    fn read_clipboard() -> Option<String> {
        let output = Command::new("wl-paste")
            .args(["--no-newline", "--type", "text/plain"])
            .stderr(Stdio::null())
            .output()
            .ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8(output.stdout).ok())
            .flatten()
    }

    /// Puts `text` on the clipboard, or clears it.
    fn copy(text: Option<&str>) -> io::Result<()> {
        let Some(text) = text else {
            let status = Command::new("wl-copy").arg("--clear").status()?;
            return if status.success() {
                Ok(())
            } else {
                Err(io::Error::other(format!("wl-copy --clear: {status}")))
            };
        };
        let mut child = Command::new("wl-copy").stdin(Stdio::piped()).spawn()?;
        child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("no stdin"))?
            .write_all(text.as_bytes())?;
        let status = child.wait()?;
        if status.success() {
            Ok(())
        } else {
            Err(io::Error::other(format!("wl-copy: {status}")))
        }
    }

    /// Presses the paste keys with `wtype`, or else `ydotool`.
    fn keys(with: PasteWith) -> Result<(), Failure> {
        // ydotool takes Linux key codes: Ctrl 29, Shift 42, V 47, Insert 110.
        let (wtype, ydotool): (&[&str], &[&str]) = match with {
            PasteWith::CtrlV | PasteWith::CopyOnly => (
                &["-M", "ctrl", "-k", "v", "-m", "ctrl"],
                &["29:1", "47:1", "47:0", "29:0"],
            ),
            PasteWith::CtrlShiftV => (
                &[
                    "-M", "ctrl", "-M", "shift", "-k", "v", "-m", "shift", "-m", "ctrl",
                ],
                &["29:1", "42:1", "47:1", "47:0", "42:0", "29:0"],
            ),
            PasteWith::ShiftInsert => (
                &["-M", "shift", "-k", "Insert", "-m", "shift"],
                &["42:1", "110:1", "110:0", "42:0"],
            ),
        };
        run_either(wtype, ydotool)
    }

    fn run_either(wtype: &[&str], ydotool_keys: &[&str]) -> Result<(), Failure> {
        let first = run("wtype", wtype);
        if first.is_ok() {
            return first;
        }
        let mut args = vec!["key"];
        args.extend_from_slice(ydotool_keys);
        match run("ydotool", &args) {
            Ok(()) => Ok(()),
            // wtype's own failure says more.
            Err(Failure::Missing) => first,
            Err(Failure::Refused) => Err(Failure::Refused),
        }
    }

    fn run(tool: &str, args: &[&str]) -> Result<(), Failure> {
        match Command::new(tool).args(args).stderr(Stdio::null()).status() {
            Ok(status) if status.success() => Ok(()),
            Ok(status) => {
                log::warn!("{tool} could not press the keys: {status}");
                Err(Failure::Refused)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Err(Failure::Missing),
            Err(error) => {
                log::warn!("could not run {tool}: {error}");
                Err(Failure::Refused)
            }
        }
    }
}

/// Dictation is desktop only for now.
#[cfg(not(any(windows, target_os = "linux")))]
mod platform {
    use super::{PasteWith, Pasted};

    pub fn paste(_: &str, _: PasteWith, _: bool) -> Pasted {
        Pasted::NoTool
    }
}
