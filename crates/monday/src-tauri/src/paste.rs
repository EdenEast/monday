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
//!
//! Command mode (#82) also reads the selection: it presses the app's copy
//! keys, which match its paste keys (Ctrl+Shift+C where Ctrl+Shift+V
//! pastes, so a terminal is not sent Ctrl+C), takes what was copied, and
//! puts the old clipboard text back.
//!
//! A dictation or a rewrite is pasted only into the window it started in.
//! If another window is in front, or the desktop will not say which one is,
//! the text is only copied, and no paste or Enter keys are pressed.

use std::time::Duration;

use crate::dictation::Pasted;
use crate::settings::{self, PasteApp, PasteWith};

/// How long an app gets to copy its selection after the copy keys.
#[cfg_attr(
    not(any(windows, target_os = "linux")),
    expect(dead_code, reason = "desktop only")
)]
const COPY_WITHIN: Duration = Duration::from_millis(500);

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
    /// Per-application paste-key overrides (#83).
    pub overrides: Vec<PasteApp>,
    /// Adds a space after the text.
    pub space: bool,
    /// Presses Enter after pasting.
    pub enter: bool,
    /// Where the text may go.
    pub into: Destination,
}

/// Where pasted text may go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Destination {
    /// Whichever app has focus, for Paste last, which the user presses in
    /// the window they want it in.
    Focused,
    /// Only the window a dictation started in, or a command's selection
    /// came from, so the text never lands in another window. `None` when
    /// the desktop would not say which window that was; then the text is
    /// only copied.
    Window(Option<Target>),
}

/// The window in front, as far as the desktop tells: the window handle on
/// Windows, and on Linux the window id that Hyprland, Sway, niri, kdotool
/// or xdotool gives. An app name is not enough, since two windows of one
/// app would look the same.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target(platform::Window);

#[cfg(test)]
impl Target {
    /// A window for tests, which no desktop is asked for.
    pub fn fake() -> Self {
        Self(platform::Window::default())
    }
}

/// The window in front now, if the desktop says.
pub fn target() -> Option<Target> {
    platform::window().map(Target)
}

/// Pastes on the calling thread, which it blocks for a moment.
pub fn paste(paste: &Paste) -> Pasted {
    let mut text = paste.text.clone();
    if paste.space {
        text.push(' ');
    }
    if let Destination::Window(from) = &paste.into {
        let refused = match (from, target()) {
            (Some(from), Some(now)) if *from == now => None,
            (Some(_), _) => Some(Pasted::WindowChanged),
            (None, _) => Some(Pasted::UnknownWindow),
        };
        if let Some(refused) = refused {
            log::info!("paste: the text stays copied: {refused:?}");
            return match platform::paste(&text, PasteWith::CopyOnly, &[], false) {
                Pasted::Copied => refused,
                other => other,
            };
        }
    }
    platform::paste(&text, paste.with, &paste.overrides, paste.enter)
}

/// What reading the selection found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selected {
    Text(String),
    /// The app copied nothing: no text was selected.
    Nothing,
    /// The copy keys could not be pressed, for the reason given.
    Unreadable(Pasted),
}

/// Copies the selection in the app in front with its copy keys, and puts
/// the clipboard back. Blocks the calling thread for up to a second or
/// two. Also returns the window in front.
pub fn read_selection(with: PasteWith, overrides: &[PasteApp]) -> (Selected, Option<Target>) {
    let (selected, window) = platform::read_selection(with, overrides);
    (selected, window.map(Target))
}

/// Resolves the effective paste mode for the currently focused application.
#[cfg_attr(
    not(any(windows, target_os = "linux")),
    expect(dead_code, reason = "desktop only")
)]
fn resolve_with(default: PasteWith, overrides: &[PasteApp]) -> PasteWith {
    if overrides.is_empty() {
        return default;
    }
    let target = focused_app();
    let resolved = settings::paste_with_for_app(overrides, target.as_deref(), default);
    if resolved != default
        && let Some(target) = target.as_deref()
    {
        log::info!("dictation paste override for {target}: {resolved:?}");
    }
    resolved
}

/// Identifies the application that currently has focus, if the desktop
/// exposes it (executable name on Windows, `app_id` / `WM_CLASS` on Linux).
pub fn focused_app() -> Option<String> {
    platform::focused_app()
}

/// Lists applications with open windows, to suggest in settings. Empty where
/// the desktop does not expose open windows.
pub fn open_apps() -> Vec<String> {
    platform::open_apps()
}

/// Sorts application names without case and removes duplicates and Monday
/// itself.
#[cfg_attr(
    not(any(windows, target_os = "linux", test)),
    expect(dead_code, reason = "desktop only")
)]
fn dedup_sorted(apps: Vec<String>) -> Vec<String> {
    let mut cleaned: Vec<String> = apps
        .into_iter()
        .map(|name| name.trim().to_owned())
        .filter(|name| {
            let key = crate::settings::normalize_app(name);
            !key.is_empty() && key != "monday"
        })
        .collect();
    cleaned.sort_by_key(|name| name.to_ascii_lowercase());
    cleaned.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    cleaned
}

#[cfg(windows)]
#[allow(unsafe_code, reason = "Windows' keyboard and process APIs")]
mod platform {
    use std::ffi::{OsString, c_void};
    use std::os::windows::ffi::OsStringExt;
    use std::path::Path;
    use std::thread;
    use std::time::{Duration, Instant};

    use arboard::{Clipboard, SetExtWindows};
    use windows_sys::Win32::Foundation::{BOOL, CloseHandle, HANDLE, HWND, LPARAM};
    use windows_sys::Win32::Security::{
        GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
    };
    use windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber;
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
        KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_CONTROL, VK_INSERT, VK_LWIN, VK_MENU,
        VK_RETURN, VK_RWIN, VK_SHIFT,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumChildWindows, EnumWindows, GetForegroundWindow, GetWindowThreadProcessId,
        IsWindowVisible,
    };

    use super::{
        COPY_WITHIN, PasteApp, PasteWith, Pasted, SETTLE, Selected, dedup_sorted, resolve_with,
    };

    const VK_C: VIRTUAL_KEY = 0x43;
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

    pub fn paste(text: &str, with: PasteWith, overrides: &[PasteApp], enter: bool) -> Pasted {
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
        if with == PasteWith::CopyOnly && overrides.is_empty() {
            return if copy(&mut clipboard) {
                Pasted::Copied
            } else {
                Pasted::NoClipboard
            };
        }
        // Wait for modifiers to come up before inspecting the foreground
        // window and pasting, so switching apps during the wait resolves
        // against the app that will actually receive the keys.
        let keys_up = wait_for_keys_up();
        let with = resolve_with(with, overrides);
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
        let refused = if !keys_up {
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
        let saved = save(&mut clipboard);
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
        restore(&mut clipboard, saved);
        Pasted::Sent
    }

    fn save(clipboard: &mut Clipboard) -> Saved {
        match clipboard.get_text() {
            Ok(old) => Saved::Text(old),
            Err(arboard::Error::ContentNotAvailable) => Saved::Empty,
            Err(error) => {
                log::warn!("could not read the clipboard: {error}");
                Saved::Unknown
            }
        }
    }

    fn restore(clipboard: &mut Clipboard, saved: Saved) {
        let restored = match saved {
            Saved::Text(old) => clipboard.set().exclude_from_history().text(old),
            Saved::Empty => clipboard.clear(),
            Saved::Unknown => Ok(()),
        };
        if let Err(error) = restored {
            log::warn!("could not put the clipboard back: {error}");
        }
    }

    /// The window in front and its process, so a window handle reused by
    /// another app is not taken for it.
    pub type Window = (usize, u32);

    pub fn window() -> Option<Window> {
        let window = unsafe { GetForegroundWindow() };
        if window.is_null() {
            return None;
        }
        let mut process_id = 0;
        unsafe { GetWindowThreadProcessId(window, &raw mut process_id) };
        Some((window.addr(), process_id))
    }

    pub fn read_selection(with: PasteWith, overrides: &[PasteApp]) -> (Selected, Option<Window>) {
        // The copy keys must not mix with the shortcut's keys still held.
        if !wait_for_keys_up() {
            return (Selected::Unreadable(Pasted::KeysHeld), window());
        }
        let front = window();
        let keys: &[VIRTUAL_KEY] = match resolve_with(with, overrides) {
            PasteWith::CtrlShiftV => &[VK_CONTROL, VK_SHIFT, VK_C],
            PasteWith::ShiftInsert => &[VK_CONTROL, VK_INSERT],
            PasteWith::CtrlV | PasteWith::CopyOnly => &[VK_CONTROL, VK_C],
        };
        if blocked() {
            return (Selected::Unreadable(Pasted::Blocked), front);
        }
        let mut clipboard = match Clipboard::new() {
            Ok(clipboard) => clipboard,
            Err(error) => {
                log::error!("could not open the clipboard: {error}");
                return (Selected::Unreadable(Pasted::NoClipboard), front);
            }
        };
        let saved = save(&mut clipboard);
        // Changes whenever anything is copied, even the same text again.
        let before = unsafe { GetClipboardSequenceNumber() };
        if !press(keys) {
            log::error!("Windows refused the copy keys");
            return (Selected::Unreadable(Pasted::Refused), front);
        }
        let since = Instant::now();
        while unsafe { GetClipboardSequenceNumber() } == before {
            if since.elapsed() > COPY_WITHIN {
                return (Selected::Nothing, front);
            }
            thread::sleep(Duration::from_millis(10));
        }
        // The app may still hold the clipboard open while it writes.
        let mut text = None;
        for _ in 0..10 {
            match clipboard.get_text() {
                Ok(copied) => {
                    text = Some(copied);
                    break;
                }
                Err(arboard::Error::ContentNotAvailable) => break,
                Err(_) => thread::sleep(Duration::from_millis(20)),
            }
        }
        restore(&mut clipboard, saved);
        match text {
            Some(text) if !text.trim().is_empty() => (Selected::Text(text), front),
            _ => (Selected::Nothing, front),
        }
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

    pub fn focused_app() -> Option<String> {
        let window = unsafe { GetForegroundWindow() };
        if window.is_null() {
            return None;
        }
        window_app_name(window)
    }

    pub fn open_apps() -> Vec<String> {
        let mut state = (std::process::id(), Vec::<String>::new());
        unsafe {
            EnumWindows(Some(collect_window), (&raw mut state) as LPARAM);
        }
        dedup_sorted(state.1)
    }

    /// Executable name of the app owning `window`, unwrapping UWP windows
    /// hosted inside `ApplicationFrameHost.exe`.
    fn window_app_name(window: HWND) -> Option<String> {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(window, &raw mut pid) };
        if pid == 0 {
            return None;
        }
        let name = process_exe_name(pid)?;
        if name.eq_ignore_ascii_case("ApplicationFrameHost.exe") {
            let mut state = (pid, 0u32);
            unsafe {
                EnumChildWindows(window, Some(find_child_pid), (&raw mut state) as LPARAM);
            }
            if state.1 != 0
                && let Some(child) = process_exe_name(state.1)
            {
                return Some(child);
            }
        }
        Some(name)
    }

    fn process_exe_name(pid: u32) -> Option<String> {
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if process.is_null() {
                return None;
            }
            let mut buf = [0u16; 1024];
            let mut len = u32::try_from(buf.len()).unwrap_or(0);
            let ok = QueryFullProcessImageNameW(process, 0, buf.as_mut_ptr(), &raw mut len);
            CloseHandle(process);
            if ok == 0 || len == 0 {
                return None;
            }
            let path = OsString::from_wide(&buf[..len as usize]);
            Path::new(&path)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
        }
    }

    unsafe extern "system" fn find_child_pid(child: HWND, lparam: LPARAM) -> BOOL {
        let state = unsafe { &mut *(lparam as *mut (u32, u32)) };
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(child, &raw mut pid) };
        if pid != 0 && pid != state.0 {
            state.1 = pid;
            return 0;
        }
        1
    }

    unsafe extern "system" fn collect_window(window: HWND, lparam: LPARAM) -> BOOL {
        if unsafe { IsWindowVisible(window) } == 0 {
            return 1;
        }
        let state = unsafe { &mut *(lparam as *mut (u32, Vec<String>)) };
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(window, &raw mut pid) };
        if pid != 0
            && pid != state.0
            && let Some(name) = window_app_name(window)
        {
            state.1.push(name);
        }
        1
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use std::env;
    use std::io::{self, Read, Write};
    use std::process::{Command, Stdio};
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, Instant};

    use super::linux_parse;
    use super::{
        COPY_WITHIN, PasteApp, PasteWith, Pasted, SETTLE, Selected, dedup_sorted, resolve_with,
    };

    /// How long to wait for a compositor or X11 query before falling back to
    /// the global paste mode.
    const DETECT_TIMEOUT: Duration = Duration::from_millis(500);
    // Nix builds retain the helper's store path instead of relying on the
    // environment inherited from a desktop launcher or an older dev shell.
    const KDOTOOL: &str = match option_env!("MONDAY_KDOTOOL") {
        Some(path) => path,
        None => "kdotool",
    };

    /// How long to give the user to let go of the shortcut before the copy
    /// keys, since Wayland does not tell Monday whether keys are held.
    const KEYS_SETTLE: Duration = Duration::from_millis(250);

    /// Why a tool did not press the keys.
    enum Failure {
        Missing,
        Refused,
    }

    impl Failure {
        fn pasted(&self) -> Pasted {
            match self {
                Self::Missing => Pasted::NoTool,
                Self::Refused => Pasted::Refused,
            }
        }
    }

    /// The window in front, by the id its compositor or X server gives it.
    pub type Window = String;

    /// The id of the window in front. `None` where the desktop does not say,
    /// such as stock GNOME.
    pub fn window() -> Option<Window> {
        if env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
            return run_output("hyprctl", &["activewindow", "-j"])
                .as_deref()
                .and_then(linux_parse::hyprland_window_id);
        }
        if env::var_os("SWAYSOCK").is_some() {
            return run_output("swaymsg", &["-t", "get_tree"])
                .as_deref()
                .and_then(linux_parse::sway_focused_id);
        }
        if env::var_os("NIRI_SOCKET").is_some() {
            return run_output("niri", &["msg", "-j", "focused-window"])
                .as_deref()
                .and_then(linux_parse::niri_window_id);
        }
        let tool = if env::var_os("WAYLAND_DISPLAY").is_some() {
            KDOTOOL
        } else if env::var_os("DISPLAY").is_some() {
            "xdotool"
        } else {
            return None;
        };
        run_output(tool, &["getactivewindow"])
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
    }

    pub fn read_selection(with: PasteWith, overrides: &[PasteApp]) -> (Selected, Option<Window>) {
        std::thread::sleep(KEYS_SETTLE);
        let front = window();
        // ydotool takes Linux key codes: Ctrl 29, Shift 42, C 46, Insert 110.
        let (wtype, ydotool): (&[&str], &[&str]) = match resolve_with(with, overrides) {
            PasteWith::CtrlShiftV => (
                &[
                    "-M", "ctrl", "-M", "shift", "-k", "c", "-m", "shift", "-m", "ctrl",
                ],
                &["29:1", "42:1", "46:1", "46:0", "42:0", "29:0"],
            ),
            PasteWith::ShiftInsert => (
                &["-M", "ctrl", "-k", "Insert", "-m", "ctrl"],
                &["29:1", "110:1", "110:0", "29:0"],
            ),
            PasteWith::CtrlV | PasteWith::CopyOnly => (
                &["-M", "ctrl", "-k", "c", "-m", "ctrl"],
                &["29:1", "46:1", "46:0", "29:0"],
            ),
        };
        let old = read_clipboard();
        // Emptied first, so text there now is what the app copied.
        if let Err(error) = copy(None) {
            log::error!("could not clear the clipboard with wl-copy: {error}");
            return (Selected::Unreadable(Pasted::NoClipboard), front);
        }
        let pressed = run_either(wtype, ydotool);
        let mut copied = None;
        if pressed.is_ok() {
            let since = Instant::now();
            while since.elapsed() <= COPY_WITHIN {
                copied = read_clipboard().filter(|text| !text.trim().is_empty());
                if copied.is_some() {
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }
        }
        if let Err(error) = copy(old.as_deref()) {
            log::warn!("could not put the clipboard back: {error}");
        }
        let selected = match (pressed, copied) {
            (Err(failure), _) => Selected::Unreadable(failure.pasted()),
            (Ok(()), Some(text)) => Selected::Text(text),
            (Ok(()), None) => Selected::Nothing,
        };
        (selected, front)
    }

    pub fn paste(text: &str, with: PasteWith, overrides: &[PasteApp], enter: bool) -> Pasted {
        let with = resolve_with(with, overrides);
        let old = (with != PasteWith::CopyOnly).then(read_clipboard).flatten();
        if let Err(error) = copy(Some(text)) {
            log::error!("could not copy the dictation with wl-copy: {error}");
            return Pasted::NoClipboard;
        }
        if with == PasteWith::CopyOnly {
            return Pasted::Copied;
        }
        if let Err(failure) = keys(with) {
            return failure.pasted();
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

    fn run_output(tool: &str, args: &[&str]) -> Option<String> {
        let mut child = Command::new(tool)
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut stdout = child.stdout.take()?;
        let (tx, rx) = mpsc::channel();
        let reader = thread::Builder::new()
            .name("detect-app".into())
            .spawn(move || {
                let mut buf = Vec::new();
                let _ = stdout.read_to_end(&mut buf);
                let _ = tx.send(buf);
            })
            .ok()?;
        let deadline = Instant::now() + DETECT_TIMEOUT;
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    let buf = rx
                        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                        .ok()?;
                    let _ = reader.join();
                    return status
                        .success()
                        .then(|| String::from_utf8(buf).ok())
                        .flatten();
                }
                Ok(None) => {
                    if Instant::now() >= deadline {
                        log::warn!("{tool} timed out while detecting the destination app");
                        let _ = child.kill();
                        let _ = child.wait();
                        return None;
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
            }
        }
    }

    /// Identifies the focused app through the running compositor or X11 tool.
    /// Compositors that hide window focus (such as stock GNOME Wayland) return
    /// `None`, falling back to the global paste mode.
    pub fn focused_app() -> Option<String> {
        if env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
            return run_output("hyprctl", &["activewindow", "-j"])
                .as_deref()
                .and_then(linux_parse::hyprland_window);
        }
        if env::var_os("SWAYSOCK").is_some() {
            return run_output("swaymsg", &["-t", "get_tree"])
                .as_deref()
                .and_then(linux_parse::sway_focused);
        }
        if env::var_os("NIRI_SOCKET").is_some() {
            return run_output("niri", &["msg", "-j", "focused-window"])
                .as_deref()
                .and_then(linux_parse::niri_window);
        }
        if env::var_os("WAYLAND_DISPLAY").is_some() {
            return run_output(KDOTOOL, &["getactivewindow", "getwindowclassname"])
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());
        }
        if env::var_os("DISPLAY").is_some() {
            return run_output("xdotool", &["getactivewindow", "getwindowclassname"])
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());
        }
        None
    }

    pub fn open_apps() -> Vec<String> {
        let apps = if env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
            run_output("hyprctl", &["clients", "-j"])
                .as_deref()
                .map(linux_parse::hyprland_clients)
                .unwrap_or_default()
        } else if env::var_os("SWAYSOCK").is_some() {
            run_output("swaymsg", &["-t", "get_tree"])
                .as_deref()
                .map(linux_parse::sway_apps)
                .unwrap_or_default()
        } else if env::var_os("NIRI_SOCKET").is_some() {
            run_output("niri", &["msg", "-j", "windows"])
                .as_deref()
                .map(linux_parse::niri_windows)
                .unwrap_or_default()
        } else if env::var_os("WAYLAND_DISPLAY").is_some() {
            // Without %@, kdotool reads only the first window in the stack.
            run_output(
                KDOTOOL,
                &["search", "--class", ".", "getwindowclassname", "%@"],
            )
            .map(|out| out.lines().map(str::to_owned).collect())
            .unwrap_or_default()
        } else if env::var_os("DISPLAY").is_some() {
            run_output(
                "xdotool",
                &[
                    "search",
                    "--onlyvisible",
                    "--class",
                    ".",
                    "getwindowclassname",
                    "%@",
                ],
            )
            .map(|out| out.lines().map(str::to_owned).collect())
            .unwrap_or_default()
        } else {
            Vec::new()
        };
        dedup_sorted(apps)
    }

    #[cfg(test)]
    mod tests {
        use super::{DETECT_TIMEOUT, run_output};
        use std::time::{Duration, Instant};

        #[test]
        #[ignore = "requires a desktop session and MONDAY_TEST_OPEN_APP naming an open application"]
        fn open_app_discovery_reports_a_known_window() {
            let expected = std::env::var("MONDAY_TEST_OPEN_APP")
                .expect("set MONDAY_TEST_OPEN_APP to an application with an open window");
            let apps = super::open_apps();
            assert!(
                apps.contains(&expected),
                "expected {expected:?}, found {apps:?}"
            );
        }

        #[test]
        fn detection_requires_successful_utf8_output() {
            assert_eq!(
                run_output(
                    "sh",
                    &[
                        "-c",
                        "printf '%s' \"$1\"",
                        "detect-test",
                        "org.example.Terminal"
                    ]
                ),
                Some("org.example.Terminal".into())
            );
            assert_eq!(run_output("sh", &["-c", "printf wrong-app; exit 1"]), None);
            assert_eq!(run_output("sh", &["-c", "printf '\\377'"]), None);
            assert_eq!(run_output("/monday-test-missing-tool", &[]), None);
        }

        #[test]
        fn unresponsive_detection_returns_without_waiting_for_the_tool() {
            let start = Instant::now();
            assert_eq!(run_output("sh", &["-c", "exec sleep 10"]), None);
            assert!(start.elapsed() >= DETECT_TIMEOUT);
            assert!(start.elapsed() < Duration::from_secs(3));
        }
    }
}

/// Parses JSON responses from Wayland compositor CLIs.
#[cfg(any(target_os = "linux", test))]
mod linux_parse {
    use serde_json::Value;

    fn non_empty(value: Option<&Value>) -> Option<String> {
        value
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    }

    pub fn hyprland_window(json: &str) -> Option<String> {
        let value: Value = serde_json::from_str(json).ok()?;
        non_empty(value.get("class")).or_else(|| non_empty(value.get("initialClass")))
    }

    /// The window's address, which no other open window shares.
    pub fn hyprland_window_id(json: &str) -> Option<String> {
        let value: Value = serde_json::from_str(json).ok()?;
        non_empty(value.get("address"))
    }

    pub fn hyprland_clients(json: &str) -> Vec<String> {
        let Ok(Value::Array(clients)) = serde_json::from_str(json) else {
            return Vec::new();
        };
        clients
            .iter()
            .filter_map(|client| {
                non_empty(client.get("class")).or_else(|| non_empty(client.get("initialClass")))
            })
            .collect()
    }

    fn sway_node_app(node: &Value) -> Option<String> {
        non_empty(node.get("app_id"))
            .or_else(|| non_empty(node.get("window_properties").and_then(|p| p.get("class"))))
    }

    /// The focused window: the focused node that belongs to an app.
    fn sway_find_focused(node: &Value) -> Option<&Value> {
        if node.get("focused").and_then(Value::as_bool) == Some(true)
            && sway_node_app(node).is_some()
        {
            return Some(node);
        }
        for key in ["nodes", "floating_nodes"] {
            if let Some(children) = node.get(key).and_then(Value::as_array) {
                for child in children {
                    if let Some(found) = sway_find_focused(child) {
                        return Some(found);
                    }
                }
            }
        }
        None
    }

    fn sway_collect_apps(node: &Value, out: &mut Vec<String>) {
        if let Some(app) = sway_node_app(node) {
            out.push(app);
        }
        for key in ["nodes", "floating_nodes"] {
            if let Some(children) = node.get(key).and_then(Value::as_array) {
                for child in children {
                    sway_collect_apps(child, out);
                }
            }
        }
    }

    pub fn sway_focused(json: &str) -> Option<String> {
        let value: Value = serde_json::from_str(json).ok()?;
        sway_find_focused(&value).and_then(sway_node_app)
    }

    pub fn sway_focused_id(json: &str) -> Option<String> {
        let value: Value = serde_json::from_str(json).ok()?;
        sway_find_focused(&value)
            .and_then(|node| node.get("id"))
            .and_then(Value::as_u64)
            .map(|id| id.to_string())
    }

    pub fn sway_apps(json: &str) -> Vec<String> {
        let Ok(value) = serde_json::from_str::<Value>(json) else {
            return Vec::new();
        };
        let mut apps = Vec::new();
        sway_collect_apps(&value, &mut apps);
        apps
    }

    pub fn niri_window(json: &str) -> Option<String> {
        let value: Value = serde_json::from_str(json).ok()?;
        non_empty(value.get("app_id"))
    }

    pub fn niri_window_id(json: &str) -> Option<String> {
        let value: Value = serde_json::from_str(json).ok()?;
        value
            .get("id")
            .and_then(Value::as_u64)
            .map(|id| id.to_string())
    }

    pub fn niri_windows(json: &str) -> Vec<String> {
        let Ok(Value::Array(windows)) = serde_json::from_str(json) else {
            return Vec::new();
        };
        windows
            .iter()
            .filter_map(|window| non_empty(window.get("app_id")))
            .collect()
    }
}

/// Dictation is desktop only for now.
#[cfg(not(any(windows, target_os = "linux")))]
mod platform {
    use super::{PasteApp, PasteWith, Pasted, Selected};

    pub type Window = ();

    pub fn paste(_: &str, _: PasteWith, _: &[PasteApp], _: bool) -> Pasted {
        Pasted::NoTool
    }

    pub fn window() -> Option<Window> {
        None
    }

    pub fn read_selection(_: PasteWith, _: &[PasteApp]) -> (Selected, Option<Window>) {
        (Selected::Unreadable(Pasted::NoTool), None)
    }

    pub fn focused_app() -> Option<String> {
        None
    }

    pub fn open_apps() -> Vec<String> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::{dedup_sorted, linux_parse};

    #[test]
    fn dedup_sorted_cleans_and_drops_monday() {
        assert_eq!(
            dedup_sorted(vec![
                "wezterm-gui.exe".into(),
                "Monday.exe".into(),
                "Code.exe".into(),
                "code.exe".into(),
                "  ".into(),
                "Alacritty".into(),
            ]),
            vec!["Alacritty", "Code.exe", "wezterm-gui.exe"]
        );
    }

    #[test]
    fn hyprland_json_parses_focused_and_open_apps() {
        assert_eq!(
            linux_parse::hyprland_window(r#"{"class":"Alacritty","initialClass":"Alacritty"}"#),
            Some("Alacritty".into())
        );
        assert_eq!(
            linux_parse::hyprland_window(r#"{"class":"","initialClass":"org.wezfurlong.wezterm"}"#),
            Some("org.wezfurlong.wezterm".into())
        );
        assert_eq!(linux_parse::hyprland_window("{}"), None);
        assert_eq!(
            linux_parse::hyprland_window_id(r#"{"address":"0x5634a1b2c3d0","class":"Alacritty"}"#),
            Some("0x5634a1b2c3d0".into())
        );
        assert_eq!(
            linux_parse::hyprland_window_id(r#"{"class":"Alacritty"}"#),
            None
        );
        assert_eq!(
            linux_parse::hyprland_clients(
                r#"[{"class":"kitty"},{"class":"","initialClass":"firefox"}]"#
            ),
            vec!["kitty", "firefox"]
        );
    }

    #[test]
    fn sway_tree_parses_wayland_and_xwayland_apps() {
        let tree = r#"{
            "nodes": [
                {
                    "id": 4,
                    "focused": false,
                    "app_id": "firefox",
                    "nodes": []
                },
                {
                    "id": 5,
                    "focused": false,
                    "nodes": [
                        {
                            "id": 7,
                            "focused": true,
                            "app_id": null,
                            "window_properties": { "class": "Alacritty" }
                        }
                    ]
                }
            ],
            "floating_nodes": [
                { "focused": false, "app_id": "foot" }
            ]
        }"#;
        assert_eq!(linux_parse::sway_focused(tree), Some("Alacritty".into()));
        assert_eq!(linux_parse::sway_focused_id(tree), Some("7".into()));
        // A focused empty workspace is no window.
        assert_eq!(
            linux_parse::sway_focused_id(r#"{"id":1,"focused":true,"nodes":[]}"#),
            None
        );
        assert_eq!(
            dedup_sorted(linux_parse::sway_apps(tree)),
            vec!["Alacritty", "firefox", "foot"]
        );
    }

    #[test]
    fn niri_json_parses_focused_and_open_apps() {
        assert_eq!(
            linux_parse::niri_window(r#"{"id":4,"app_id":"com.mitchellh.ghostty"}"#),
            Some("com.mitchellh.ghostty".into())
        );
        assert_eq!(linux_parse::niri_window("null"), None);
        assert_eq!(
            linux_parse::niri_window_id(r#"{"id":4,"app_id":"com.mitchellh.ghostty"}"#),
            Some("4".into())
        );
        assert_eq!(linux_parse::niri_window_id("null"), None);
        assert_eq!(
            linux_parse::niri_windows(r#"[{"app_id":"kitty"},{"app_id":null},{"app_id":"code"}]"#),
            vec!["kitty", "code"]
        );
    }
}
