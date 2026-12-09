//! The dictation overlay: a small pill near the bottom, or top, of
//! the screen the pointer is on. It says "Listening" and "Transcribing",
//! and where the text went. It never takes focus, so the text still goes to
//! the app the user was typing in.
//!
//! It is a second window with its own page (`overlay.html`), created lazily
//! the first time it is shown so startup does not pay for a second `WebView`
//! process when dictation is unused (#78). The shell tells it what to show
//! with `pill` events, and how loud the microphone is with `level` events.
//! Tauri's `show` would make it the active window on Windows, so there it is
//! shown without that.

use tauri::webview::WebviewWindowBuilder;
use tauri::{AppHandle, LogicalSize, Manager, PhysicalPosition, WebviewUrl, WebviewWindow};

use crate::settings::OverlayAt;

pub const LABEL: &str = "overlay";
/// Room for the widest pill and its shadow, in logical pixels.
const WIDTH: f64 = 560.0;
const HEIGHT: f64 = 120.0;
/// From the screen's edge, or the taskbar, in logical pixels.
const MARGIN: f64 = 16.0;

/// Makes the hidden overlay window on first use.
fn create(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("overlay.html".into()))
        .title("Monday dictation")
        .inner_size(WIDTH, HEIGHT)
        .resizable(false)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focusable(false)
        .focused(false)
        .visible(false)
        .build()
}

/// Shows the overlay at `at` on the screen the pointer is on, or hides it.
/// Call it on the main thread.
pub fn show(app: &AppHandle, at: Option<OverlayAt>) {
    let shown = match at {
        Some(at) => {
            let window = match app.get_webview_window(LABEL) {
                Some(window) => Ok(window),
                None => create(app),
            };
            window.and_then(|window| place(app, &window, at).and_then(|()| platform::show(&window)))
        }
        None => match app.get_webview_window(LABEL) {
            Some(window) => platform::hide(&window),
            None => Ok(()),
        },
    };
    if let Err(error) = shown {
        log::error!("could not show the dictation overlay: {error}");
    }
}

fn place(app: &AppHandle, window: &WebviewWindow, at: OverlayAt) -> tauri::Result<()> {
    let pointer = app
        .cursor_position()
        .ok()
        .and_then(|p| app.monitor_from_point(p.x, p.y).ok().flatten());
    let Some(monitor) = pointer.or(app.primary_monitor()?) else {
        return Ok(());
    };
    let scale = monitor.scale_factor();
    let area = monitor.work_area();
    let pixels = |logical: f64| {
        // Window sizes in pixels are small.
        #[expect(clippy::cast_possible_truncation)]
        let pixels = (logical * scale).round() as i32;
        pixels
    };
    let width = i32::try_from(area.size.width).unwrap_or(i32::MAX);
    let height = i32::try_from(area.size.height).unwrap_or(i32::MAX);
    let x = area.position.x + (width - pixels(WIDTH)) / 2;
    let y = match at {
        OverlayAt::Bottom => area.position.y + height - pixels(HEIGHT) - pixels(MARGIN),
        OverlayAt::Top => area.position.y + pixels(MARGIN),
    };
    window.set_position(PhysicalPosition::new(x, y))?;
    window.set_size(LogicalSize::new(WIDTH, HEIGHT))
}

#[cfg(windows)]
#[allow(unsafe_code, reason = "shows a window without activating it")]
mod platform {
    use tauri::WebviewWindow;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        HWND_TOPMOST, SW_HIDE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
        SetWindowPos, ShowWindow,
    };

    /// On top of other always-on-top windows, and not active.
    pub fn show(window: &WebviewWindow) -> tauri::Result<()> {
        let hwnd = window.hwnd()?.0;
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
        unsafe { SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, flags) };
        Ok(())
    }

    /// Hidden the same way, since Tauri does not know it is shown.
    pub fn hide(window: &WebviewWindow) -> tauri::Result<()> {
        let hwnd = window.hwnd()?.0;
        unsafe { ShowWindow(hwnd, SW_HIDE) };
        Ok(())
    }
}

/// Elsewhere the window cannot take focus, and the desktop decides the
/// rest. GNOME may not keep it on top.
#[cfg(not(windows))]
mod platform {
    use tauri::WebviewWindow;

    pub fn show(window: &WebviewWindow) -> tauri::Result<()> {
        window.show()
    }

    pub fn hide(window: &WebviewWindow) -> tauri::Result<()> {
        window.hide()
    }
}
