//! Pasting and reading the selection on macOS. See the parent module.

use std::sync::Once;
use std::thread;
use std::time::{Duration, Instant};

use arboard::{Clipboard, SetExtApple};
use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSApplicationActivationPolicy, NSPasteboard, NSWorkspace};
use objc2_application_services::{AXIsProcessTrustedWithOptions, kAXTrustedCheckOptionPrompt};
use objc2_core_foundation::{
    CFArray, CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType,
};
use objc2_core_graphics::{
    CGEvent, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation,
    CGWindowListCopyWindowInfo, CGWindowListOption, kCGNullWindowID, kCGWindowLayer,
    kCGWindowNumber, kCGWindowOwnerPID,
};

use super::{
    COPY_WITHIN, PasteApp, PasteWith, Pasted, SETTLE, Selected, dedup_sorted, resolve_with,
};

// Key codes name a place on the keyboard, not a letter. These hold for QWERTY,
// QWERTZ, AZERTY and Colemak, but not for Dvorak, where ⌘V is another key.
const KEY_C: u16 = 8;
const KEY_V: u16 = 9;
const KEY_RETURN: u16 = 36;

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

/// The process of the app in front, and the number of its first window, which
/// no other open window shares.
pub type Window = (i32, i64);

pub fn front() -> (Option<Window>, Option<String>) {
    autoreleasepool(|_| {
        let Some(app) = NSWorkspace::sharedWorkspace().frontmostApplication() else {
            return (None, None);
        };
        let process = app.processIdentifier();
        let window = first_window(process).map(|window| (process, window));
        (window, app.localizedName().map(|name| name.to_string()))
    })
}

/// The frontmost normal window of `process`. Windows are listed from front to
/// back, and floating panels and menus are on layers above 0.
fn first_window(process: i32) -> Option<i64> {
    let windows = CGWindowListCopyWindowInfo(
        CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements,
        kCGNullWindowID,
    )?;
    // SAFETY: macOS documents the list as holding these dictionaries.
    let windows: CFRetained<CFArray<CFDictionary<CFString, CFType>>> =
        unsafe { CFRetained::cast_unchecked(windows) };
    let number = |window: &CFDictionary<CFString, CFType>, key: &CFString| {
        window.get(key)?.downcast_ref::<CFNumber>()?.as_i64()
    };
    // SAFETY: constants of the system.
    let (owner, layer, id) = unsafe { (kCGWindowOwnerPID, kCGWindowLayer, kCGWindowNumber) };
    windows
        .iter()
        .find(|window| {
            number(window, owner) == Some(i64::from(process)) && number(window, layer) == Some(0)
        })
        .and_then(|window| number(&window, id))
}

/// The apps with a place in the Dock.
pub fn open_apps() -> Vec<String> {
    autoreleasepool(|_| {
        let apps = NSWorkspace::sharedWorkspace().runningApplications();
        dedup_sorted(
            apps.iter()
                .filter(|app| app.activationPolicy() == NSApplicationActivationPolicy::Regular)
                .filter_map(|app| app.localizedName().map(|name| name.to_string()))
                .collect(),
        )
    })
}

pub fn paste(text: &str, with: PasteWith, overrides: &[PasteApp], enter: bool) -> Pasted {
    autoreleasepool(|_| {
        let Some(mut clipboard) = open_clipboard() else {
            return Pasted::NoClipboard;
        };
        let only_copy = |clipboard: &mut Clipboard, outcome| {
            if copy(clipboard, text) {
                outcome
            } else {
                Pasted::NoClipboard
            }
        };
        if with == PasteWith::CopyOnly && overrides.is_empty() {
            return only_copy(&mut clipboard, Pasted::Copied);
        }
        // Wait first, so switching apps during the wait resolves against the
        // app that will receive the keys.
        let keys_up = wait_for_keys_up();
        // Every app on a Mac pastes with ⌘V, terminals too.
        if resolve_with(with, overrides) == PasteWith::CopyOnly {
            return only_copy(&mut clipboard, Pasted::Copied);
        }
        // Keys still held would turn the paste into another shortcut.
        if !keys_up {
            log::warn!("keys still held: the dictation stays copied");
            return only_copy(&mut clipboard, Pasted::KeysHeld);
        }
        if !may_press_keys() {
            return only_copy(&mut clipboard, Pasted::NotAllowed);
        }
        let saved = save(&mut clipboard);
        if !copy(&mut clipboard, text) {
            return Pasted::NoClipboard;
        }
        let ours = change_count();
        if !press(KEY_V, CGEventFlags::MaskCommand) {
            return Pasted::Refused;
        }
        if enter {
            thread::sleep(Duration::from_millis(50));
            press(KEY_RETURN, CGEventFlags::empty());
        }
        thread::sleep(SETTLE);
        if change_count() == ours {
            restore(&mut clipboard, saved);
        } else {
            log::info!("the clipboard changed while pasting: it stays as it is");
        }
        Pasted::Sent
    })
}

/// Every app on a Mac copies with ⌘C, so the paste keys do not matter.
pub fn read_selection(_: PasteWith, _: &[PasteApp]) -> (Selected, Option<Window>) {
    autoreleasepool(|_| {
        // ⌘C must not mix with the shortcut's keys still held.
        let keys_up = wait_for_keys_up();
        let front = front().0;
        if !keys_up {
            return (Selected::Unreadable(Pasted::KeysHeld), front);
        }
        if !may_press_keys() {
            return (Selected::Unreadable(Pasted::NotAllowed), front);
        }
        let Some(mut clipboard) = open_clipboard() else {
            return (Selected::Unreadable(Pasted::NoClipboard), front);
        };
        let saved = save(&mut clipboard);
        // Changes whenever anything is copied, even the same text again.
        let before = change_count();
        if !press(KEY_C, CGEventFlags::MaskCommand) {
            return (Selected::Unreadable(Pasted::Refused), front);
        }
        let since = Instant::now();
        while change_count() == before {
            if since.elapsed() > COPY_WITHIN {
                return (Selected::Nothing, front);
            }
            thread::sleep(Duration::from_millis(10));
        }
        // An app empties the clipboard before it writes to it.
        let mut text = clipboard.get_text();
        for _ in 0..10 {
            if text.is_ok() {
                break;
            }
            thread::sleep(Duration::from_millis(20));
            text = clipboard.get_text();
        }
        restore(&mut clipboard, saved);
        match text {
            Ok(text) if !text.trim().is_empty() => (Selected::Text(text), front),
            _ => (Selected::Nothing, front),
        }
    })
}

/// Whether the user lets Stenna press keys in other apps, which macOS calls
/// Accessibility. Without it macOS drops the keys and says nothing. The first
/// time in a run, macOS shows the user where to allow it.
fn may_press_keys() -> bool {
    static ASKED: Once = Once::new();
    let trusted = |ask: bool| {
        // SAFETY: the option is documented to take a boolean.
        unsafe {
            let options =
                CFDictionary::from_slices(&[kAXTrustedCheckOptionPrompt], &[CFBoolean::new(ask)]);
            AXIsProcessTrustedWithOptions(Some(options.as_opaque()))
        }
    };
    let allowed = trusted(false);
    if !allowed {
        log::warn!("macOS does not let Stenna press keys (Accessibility)");
        ASKED.call_once(|| {
            trusted(true);
        });
    }
    allowed
}

fn open_clipboard() -> Option<Clipboard> {
    Clipboard::new()
        .inspect_err(|error| log::error!("could not open the clipboard: {error}"))
        .ok()
}

fn copy(clipboard: &mut Clipboard, text: &str) -> bool {
    clipboard
        .set()
        .exclude_from_history()
        .text(text)
        .inspect_err(|error| log::error!("could not copy the dictation: {error}"))
        .is_ok()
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

/// Goes up with everything that is copied.
fn change_count() -> isize {
    NSPasteboard::generalPasteboard().changeCount()
}

/// Waits for every modifier key to come up. False if one is still down after
/// [`KEYS_UP_WITHIN`].
fn wait_for_keys_up() -> bool {
    let modifiers = CGEventFlags::MaskShift
        | CGEventFlags::MaskControl
        | CGEventFlags::MaskAlternate
        | CGEventFlags::MaskCommand;
    let since = Instant::now();
    while CGEventSource::flags_state(CGEventSourceStateID::HIDSystemState).intersects(modifiers) {
        if since.elapsed() > KEYS_UP_WITHIN {
            return false;
        }
        thread::sleep(Duration::from_millis(10));
    }
    true
}

/// Presses `key` with `modifiers` and lets go. False if macOS would not make
/// the key presses.
fn press(key: u16, modifiers: CGEventFlags) -> bool {
    let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState);
    let event = |down| {
        let event = CGEvent::new_keyboard_event(source.as_deref(), key, down)?;
        CGEvent::set_flags(Some(&event), modifiers);
        Some(event)
    };
    let (Some(down), Some(up)) = (event(true), event(false)) else {
        log::error!("macOS would not make the key presses");
        return false;
    };
    for event in [down, up] {
        CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&event));
    }
    true
}
