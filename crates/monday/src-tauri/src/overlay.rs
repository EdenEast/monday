//! The dictation overlay: a small pill near the bottom, or top, of
//! the screen the pointer is on. It says "Listening" and "Transcribing",
//! and where the text went. It never takes focus, so the text still goes to
//! the app the user was typing in.
//!
//! It is a second window with its own page (`overlay.html`), created lazily
//! the first time it is shown so startup does not pay for a second `WebView`
//! process when dictation is unused (#78). The shell tells it what to show
//! with `pill` events, and how loud the microphone is with `level` events.
//!
//! Platform focus handling:
//! - Windows: shown with `SWP_NOACTIVATE` so it never becomes the active window.
//! - Linux (Wayland): initialized as a `wlr-layer-shell` overlay surface via
//!   `gtk-layer-shell` (`Layer::Overlay`, `KeyboardMode::None`, anchored top or
//!   bottom) before the GTK window is realized. Regular Wayland `xdg_toplevel`
//!   windows ignore `accept_focus(false)` on `KWin` and steal focus on show.
//!   Compositors without `wlr-layer-shell` (such as GNOME) fall back to a
//!   non-focusable window, and redundant `show()` calls while already visible
//!   are skipped on every platform.

use std::cell::Cell;
use std::time::Duration;

use tauri::webview::WebviewWindowBuilder;
use tauri::{AppHandle, LogicalSize, Manager, PhysicalPosition, WebviewUrl, WebviewWindow};

use crate::settings::OverlayAt;

pub const LABEL: &str = "overlay";
/// Room for the widest pill and its shadow, in logical pixels.
const WIDTH: u16 = 560;
const HEIGHT: u16 = 120;
/// From the screen's edge, or the taskbar, in logical pixels.
const MARGIN: u16 = 16;
/// How long the hidden overlay `WebView` stays warm between dictations before it
/// is destroyed to release its renderer process and memory (#86).
const IDLE_DESTROY: Duration = Duration::from_secs(30);

thread_local! {
    /// Where the overlay is currently visible on the main thread, or `None`
    /// while hidden. Prevents redundant `show()` calls on pill state updates
    /// (`Listening` -> `Transcribing` -> `Pasted`).
    static SHOWN: Cell<Option<OverlayAt>> = const { Cell::new(None) };
    /// Generation counter bumped on every show, hide, or destroy so an older
    /// idle-destroy timer never tears down a newly shown overlay.
    static HIDE_SEQ: Cell<u64> = const { Cell::new(0) };
}

fn next_seq() -> u64 {
    let next = HIDE_SEQ.get().wrapping_add(1);
    HIDE_SEQ.set(next);
    next
}

/// Resets local state when the overlay window is destroyed (idle timeout or
/// external close). Call on the main thread.
pub fn on_destroyed() {
    SHOWN.set(None);
    let _ = next_seq();
}

fn should_destroy_idle(shown: Option<OverlayAt>, current_seq: u64, scheduled_seq: u64) -> bool {
    shown.is_none() && current_seq == scheduled_seq
}

fn schedule_idle_destroy(app: &AppHandle, seq: u64) {
    let app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("overlay-idle".into())
        .spawn(move || {
            std::thread::sleep(IDLE_DESTROY);
            let main_app = app.clone();
            let _ = app.run_on_main_thread(move || {
                if !should_destroy_idle(SHOWN.get(), HIDE_SEQ.get(), seq) {
                    return;
                }
                if let Some(window) = main_app.get_webview_window(LABEL) {
                    log::info!("dictation overlay idle for {IDLE_DESTROY:?}: destroying window");
                    if let Err(error) = window.destroy() {
                        log::error!("could not destroy the dictation overlay: {error}");
                    }
                }
            });
        });
    if let Err(error) = spawned {
        log::warn!("could not schedule dictation overlay idle destroy: {error}");
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    None,
    Show(OverlayAt),
    Move(OverlayAt),
    Hide,
}

fn transition(current: Option<OverlayAt>, wanted: Option<OverlayAt>) -> Action {
    match (current, wanted) {
        (None, None) => Action::None,
        (Some(now), Some(next)) if now == next => Action::None,
        (None, Some(at)) => Action::Show(at),
        (Some(_), Some(at)) => Action::Move(at),
        (Some(_), None) => Action::Hide,
    }
}

/// Makes the hidden overlay window on first use and applies platform-specific
/// non-focusing configuration before it is ever shown or realized.
fn create(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    let window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("overlay.html".into()))
        .title("Monday dictation")
        .inner_size(f64::from(WIDTH), f64::from(HEIGHT))
        .resizable(false)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focusable(false)
        .focused(false)
        .visible(false)
        .build()?;
    platform::configure(&window)?;
    Ok(window)
}

/// Shows the overlay at `at` on the active screen, moves it if `at` changed,
/// or hides it. No-op when already in the requested state. Call on the main
/// thread.
pub fn show(app: &AppHandle, at: Option<OverlayAt>) {
    let action = transition(SHOWN.get(), at);
    let result = match action {
        Action::None => return,
        Action::Show(at) => {
            let _ = next_seq();
            let window = match app.get_webview_window(LABEL) {
                Some(window) => Ok(window),
                None => create(app),
            };
            window.and_then(|window| {
                platform::place(app, &window, at).and_then(|()| platform::show(&window))
            })
        }
        Action::Move(at) => {
            let _ = next_seq();
            match app.get_webview_window(LABEL) {
                Some(window) => platform::place(app, &window, at),
                None => create(app).and_then(|window| {
                    platform::place(app, &window, at).and_then(|()| platform::show(&window))
                }),
            }
        }
        Action::Hide => {
            let seq = next_seq();
            let hidden = match app.get_webview_window(LABEL) {
                Some(window) => platform::hide(&window),
                None => Ok(()),
            };
            if hidden.is_ok() && app.get_webview_window(LABEL).is_some() {
                schedule_idle_destroy(app, seq);
            }
            hidden
        }
    };
    match result {
        Ok(()) => SHOWN.set(at),
        Err(error) => log::error!("could not update the dictation overlay: {error}"),
    }
}

fn place_by_coordinates(
    app: &AppHandle,
    window: &WebviewWindow,
    at: OverlayAt,
) -> tauri::Result<()> {
    let pointer = app
        .cursor_position()
        .ok()
        .and_then(|p| app.monitor_from_point(p.x, p.y).ok().flatten());
    let Some(monitor) = pointer.or(app.primary_monitor()?) else {
        return Ok(());
    };
    let scale = monitor.scale_factor();
    let area = monitor.work_area();
    let pixels = |logical: u16| {
        // Window sizes in pixels are small.
        #[expect(clippy::cast_possible_truncation)]
        let pixels = (f64::from(logical) * scale).round() as i32;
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
    window.set_size(LogicalSize::new(f64::from(WIDTH), f64::from(HEIGHT)))
}

#[cfg(windows)]
#[allow(unsafe_code, reason = "shows a window without activating it")]
mod platform {
    use tauri::{AppHandle, WebviewWindow};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        HWND_TOPMOST, SW_HIDE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
        SetWindowPos, ShowWindow,
    };

    use crate::settings::OverlayAt;

    pub fn configure(_: &WebviewWindow) -> tauri::Result<()> {
        Ok(())
    }

    pub fn place(app: &AppHandle, window: &WebviewWindow, at: OverlayAt) -> tauri::Result<()> {
        super::place_by_coordinates(app, window, at)
    }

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

/// Linux (Wayland / X11): uses `gtk-layer-shell` (`wlr-layer-shell`) on
/// compositors that support it (KDE Plasma/`KWin`, Hyprland, Sway, niri, ...)
/// so the overlay sits on `Layer::Overlay` with `KeyboardMode::None`, never
/// stealing keyboard focus and anchoring cleanly at the top or bottom edge.
/// Falls back to coordinate placement on GNOME/Mutter and X11.
#[cfg(target_os = "linux")]
mod platform {
    use gtk::prelude::{GtkWindowExt, WidgetExt};
    use gtk_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
    use tauri::{AppHandle, WebviewWindow};

    use super::{HEIGHT, MARGIN, WIDTH};
    use crate::settings::OverlayAt;

    const NAMESPACE: &str = "monday-dictation-overlay";

    pub fn configure(window: &WebviewWindow) -> tauri::Result<()> {
        let gtk_window = window.gtk_window()?;
        gtk_window.set_accept_focus(false);
        if !gtk_layer_shell::is_supported() {
            log::info!("wlr-layer-shell unavailable; dictation overlay using standard window");
            return Ok(());
        }
        if gtk_window.is_realized() {
            log::warn!("dictation overlay GTK window was already realized before layer-shell init");
            return Ok(());
        }
        gtk_window.init_layer_shell();
        gtk_window.set_layer(Layer::Overlay);
        gtk_window.set_keyboard_mode(KeyboardMode::None);
        // Reserve no screen space, while avoiding panels such as Plasma's taskbar.
        gtk_window.set_exclusive_zone(0);
        gtk_window.set_namespace(NAMESPACE);
        gtk_window.set_size_request(i32::from(WIDTH), i32::from(HEIGHT));
        log::info!("dictation overlay initialized with wlr-layer-shell (KeyboardMode::None)");
        Ok(())
    }

    pub fn place(app: &AppHandle, window: &WebviewWindow, at: OverlayAt) -> tauri::Result<()> {
        let gtk_window = window.gtk_window()?;
        if gtk_window.is_layer_window() {
            // Leaving monitor unset (the default) lets the compositor place
            // the surface on the active output.
            let bottom = at == OverlayAt::Bottom;
            gtk_window.set_anchor(Edge::Bottom, bottom);
            gtk_window.set_anchor(Edge::Top, !bottom);
            // Leaving Left and Right unanchored centers the surface horizontally.
            gtk_window.set_anchor(Edge::Left, false);
            gtk_window.set_anchor(Edge::Right, false);
            let margin = i32::from(MARGIN);
            gtk_window.set_layer_shell_margin(Edge::Bottom, if bottom { margin } else { 0 });
            gtk_window.set_layer_shell_margin(Edge::Top, if bottom { 0 } else { margin });
            gtk_window.set_size_request(i32::from(WIDTH), i32::from(HEIGHT));
            gtk_window.resize(i32::from(WIDTH), i32::from(HEIGHT));
            return Ok(());
        }
        super::place_by_coordinates(app, window, at)
    }

    pub fn show(window: &WebviewWindow) -> tauri::Result<()> {
        let gtk_window = window.gtk_window()?;
        if gtk_window.is_layer_window() {
            gtk_window.show_all();
            return Ok(());
        }
        window.show()
    }

    pub fn hide(window: &WebviewWindow) -> tauri::Result<()> {
        let gtk_window = window.gtk_window()?;
        if gtk_window.is_layer_window() {
            gtk_window.hide();
            return Ok(());
        }
        window.hide()
    }
}

/// Elsewhere (macOS) the window cannot take focus, and the OS decides the rest.
#[cfg(not(any(windows, target_os = "linux")))]
mod platform {
    use tauri::{AppHandle, WebviewWindow};

    use crate::settings::OverlayAt;

    pub fn configure(_: &WebviewWindow) -> tauri::Result<()> {
        Ok(())
    }

    pub fn place(app: &AppHandle, window: &WebviewWindow, at: OverlayAt) -> tauri::Result<()> {
        super::place_by_coordinates(app, window, at)
    }

    pub fn show(window: &WebviewWindow) -> tauri::Result<()> {
        window.show()
    }

    pub fn hide(window: &WebviewWindow) -> tauri::Result<()> {
        window.hide()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_transitions_skip_redundant_shows_and_hides() {
        assert_eq!(transition(None, None), Action::None);
        assert_eq!(
            transition(None, Some(OverlayAt::Bottom)),
            Action::Show(OverlayAt::Bottom)
        );
        // Pill state changes at the same edge must not re-show the window.
        assert_eq!(
            transition(Some(OverlayAt::Bottom), Some(OverlayAt::Bottom)),
            Action::None
        );
        assert_eq!(
            transition(Some(OverlayAt::Top), Some(OverlayAt::Top)),
            Action::None
        );
        // Changing Top <-> Bottom while visible moves without re-showing.
        assert_eq!(
            transition(Some(OverlayAt::Bottom), Some(OverlayAt::Top)),
            Action::Move(OverlayAt::Top)
        );
        assert_eq!(
            transition(Some(OverlayAt::Top), Some(OverlayAt::Bottom)),
            Action::Move(OverlayAt::Bottom)
        );
        // Hiding transitions back to hidden.
        assert_eq!(transition(Some(OverlayAt::Bottom), None), Action::Hide);
    }

    #[test]
    fn idle_destroy_only_runs_when_still_hidden_at_same_generation() {
        assert!(should_destroy_idle(None, 3, 3));
        assert!(!should_destroy_idle(None, 4, 3));
        assert!(!should_destroy_idle(Some(OverlayAt::Bottom), 3, 3));
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires a live Wayland session with wlr-layer-shell (e.g. KDE Plasma)"]
    fn live_wayland_layer_shell_configures_non_focusing_overlay() {
        use gtk::prelude::{GtkWindowExt, WidgetExt};
        use gtk_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};

        gtk::init().expect("GTK should initialize on the live display");
        assert!(
            gtk_layer_shell::is_supported(),
            "expected wlr-layer-shell support on KDE Plasma Wayland"
        );
        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        assert!(!window.is_realized());
        window.set_accept_focus(false);
        window.init_layer_shell();
        assert!(window.is_layer_window());
        window.set_layer(Layer::Overlay);
        window.set_keyboard_mode(KeyboardMode::None);
        window.set_exclusive_zone(0);
        window.set_namespace("monday-dictation-overlay-test");
        window.set_anchor(Edge::Bottom, true);
        window.set_anchor(Edge::Top, false);
        window.set_anchor(Edge::Left, false);
        window.set_anchor(Edge::Right, false);
        window.set_layer_shell_margin(Edge::Bottom, i32::from(MARGIN));
        window.set_size_request(i32::from(WIDTH), i32::from(HEIGHT));

        assert_eq!(window.layer(), Layer::Overlay);
        assert_eq!(window.keyboard_mode(), KeyboardMode::None);
        assert_eq!(window.exclusive_zone(), 0);
        assert!(window.is_anchor(Edge::Bottom));
        assert!(!window.is_anchor(Edge::Top));
        assert_eq!(window.layer_shell_margin(Edge::Bottom), i32::from(MARGIN));
    }
}
