//! The dictation overlay: a small pill near the bottom, or top, of
//! the screen the pointer is on. It says "Listening" and "Transcribing",
//! and where the text went. It never takes focus, so the text still goes to
//! the app the user was typing in. While the list of dictation modes is
//! open the window is taller; the rest of the time it is kept small, since
//! even its clear parts take clicks from the windows below.
//!
//! It is a second window with its own page (`overlay.html`), created lazily
//! the first time it is shown so startup does not pay for a second `WebView`
//! process when dictation is unused (#78). The shell tells it what to show
//! with `pill` events, and how loud the microphone is with `level` events.
//!
//! Platform focus handling:
//! - Windows: shown with `SWP_NOACTIVATE` so it never becomes the active window.
//! - macOS: a non-activating panel, ordered to the front on every space and
//!   over full-screen apps. A click on it never brings Monday to the front.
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
/// With the list of modes open. A longer list scrolls.
const TALL_HEIGHT: u16 = 480;
/// From the screen's edge, or the taskbar, in logical pixels.
const MARGIN: u16 = 16;
/// How long the hidden overlay `WebView` stays warm between dictations before it
/// is destroyed to release its renderer process and memory (#21).
const IDLE_DESTROY: Duration = Duration::from_secs(30);

thread_local! {
    /// Where the overlay is currently visible on the main thread, or `None`
    /// while hidden. Prevents redundant `show()` calls on pill state updates
    /// (`Listening` -> `Transcribing` -> `Pasted`).
    static SHOWN: Cell<Option<Place>> = const { Cell::new(None) };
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

fn schedule_idle_destroy(app: &AppHandle, seq: u64) {
    let app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("overlay-idle".into())
        .spawn(move || {
            std::thread::sleep(IDLE_DESTROY);
            let main_app = app.clone();
            let _ = app.run_on_main_thread(move || {
                if SHOWN.get().is_some() || HIDE_SEQ.get() != seq {
                    return;
                }
                if let Some(window) = main_app.get_webview_window(LABEL) {
                    log::info!("dictation overlay idle for {IDLE_DESTROY:?}: closing window");
                    #[cfg(target_os = "macos")]
                    platform::release(&window);
                    if let Err(error) = window.close() {
                        log::error!("could not close the dictation overlay: {error}");
                    }
                }
            });
        });
    if let Err(error) = spawned {
        log::warn!("could not schedule dictation overlay idle destroy: {error}");
    }
}

/// Where the overlay is, and how much room it takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub at: OverlayAt,
    /// The list of modes is open.
    pub tall: bool,
}

impl Place {
    fn height(self) -> u16 {
        if self.tall { TALL_HEIGHT } else { HEIGHT }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    None,
    Show(Place),
    Move(Place),
    Hide,
}

fn transition(current: Option<Place>, wanted: Option<Place>) -> Action {
    match (current, wanted) {
        (None, None) => Action::None,
        (Some(now), Some(next)) if now == next => Action::None,
        (None, Some(place)) => Action::Show(place),
        (Some(_), Some(place)) => Action::Move(place),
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
        // On macOS the first click on a window without focus is dropped.
        .accept_first_mouse(true)
        .visible(false)
        .build()?;
    platform::configure(&window)?;
    Ok(window)
}

/// Shows the overlay at `place` on the active screen, moves it if that
/// changed, or hides it. No-op when already in the requested state. Call on the main
/// thread.
pub fn show(app: &AppHandle, place: Option<Place>) {
    let action = transition(SHOWN.get(), place);
    let result = match action {
        Action::None => return,
        Action::Show(place) => {
            let _ = next_seq();
            let window = match app.get_webview_window(LABEL) {
                Some(window) => Ok(window),
                None => create(app),
            };
            window.and_then(|window| {
                platform::place(app, &window, place).and_then(|()| platform::show(&window))
            })
        }
        Action::Move(place) => {
            let _ = next_seq();
            match app.get_webview_window(LABEL) {
                Some(window) => platform::place(app, &window, place),
                None => create(app).and_then(|window| {
                    platform::place(app, &window, place).and_then(|()| platform::show(&window))
                }),
            }
        }
        Action::Hide => {
            let seq = next_seq();
            match app.get_webview_window(LABEL) {
                Some(window) => {
                    let hidden = platform::hide(&window);
                    if hidden.is_ok() {
                        schedule_idle_destroy(app, seq);
                    }
                    hidden
                }
                None => Ok(()),
            }
        }
    };
    match result {
        Ok(()) => SHOWN.set(place),
        Err(error) => log::error!("could not update the dictation overlay: {error}"),
    }
}

fn place_by_coordinates(
    app: &AppHandle,
    window: &WebviewWindow,
    place: Place,
) -> tauri::Result<()> {
    // Once shown it stays on its screen, wherever the pointer goes.
    let screen = if SHOWN.get().is_some() {
        window.current_monitor()?
    } else {
        app.cursor_position()
            .ok()
            .and_then(|p| app.monitor_from_point(p.x, p.y).ok().flatten())
    };
    let Some(monitor) = screen.or(app.primary_monitor()?) else {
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
    let y = match place.at {
        OverlayAt::Bottom => area.position.y + height - pixels(place.height()) - pixels(MARGIN),
        OverlayAt::Top => area.position.y + pixels(MARGIN),
    };
    // The size first: macOS keeps a window's bottom left corner in place.
    window.set_size(LogicalSize::new(
        f64::from(WIDTH),
        f64::from(place.height()),
    ))?;
    window.set_position(PhysicalPosition::new(x, y))
}

#[cfg(windows)]
#[allow(unsafe_code, reason = "shows a window without activating it")]
mod platform {
    use tauri::{AppHandle, WebviewWindow};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        HWND_TOPMOST, SW_HIDE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
        SetWindowPos, ShowWindow,
    };

    use super::Place;

    #[expect(
        clippy::unnecessary_wraps,
        reason = "the same signature on every platform, and Linux's can fail"
    )]
    pub fn configure(_: &WebviewWindow) -> tauri::Result<()> {
        Ok(())
    }

    pub fn place(app: &AppHandle, window: &WebviewWindow, place: Place) -> tauri::Result<()> {
        super::place_by_coordinates(app, window, place)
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

    use super::{HEIGHT, MARGIN, Place, WIDTH};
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

    pub fn place(app: &AppHandle, window: &WebviewWindow, place: Place) -> tauri::Result<()> {
        let gtk_window = window.gtk_window()?;
        if gtk_window.is_layer_window() {
            // Leaving monitor unset (the default) lets the compositor place
            // the surface on the active output.
            let bottom = place.at == OverlayAt::Bottom;
            gtk_window.set_anchor(Edge::Bottom, bottom);
            gtk_window.set_anchor(Edge::Top, !bottom);
            // Leaving Left and Right unanchored centers the surface horizontally.
            gtk_window.set_anchor(Edge::Left, false);
            gtk_window.set_anchor(Edge::Right, false);
            let margin = i32::from(MARGIN);
            gtk_window.set_layer_shell_margin(Edge::Bottom, if bottom { margin } else { 0 });
            gtk_window.set_layer_shell_margin(Edge::Top, if bottom { 0 } else { margin });
            let height = i32::from(place.height());
            gtk_window.set_size_request(i32::from(WIDTH), height);
            gtk_window.resize(i32::from(WIDTH), height);
            return Ok(());
        }
        super::place_by_coordinates(app, window, place)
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

#[cfg(target_os = "macos")]
#[allow(unsafe_code, reason = "AppKit's window behind Tauri's")]
mod platform {
    use objc2::runtime::{AnyClass, NSObject};
    use objc2::{ClassType, MainThreadOnly, define_class, ffi};
    use objc2_app_kit::{
        NSPanel, NSResponder, NSStatusWindowLevel, NSWindow, NSWindowCollectionBehavior,
        NSWindowStyleMask,
    };
    use tauri::{AppHandle, WebviewWindow};

    use super::Place;

    define_class!(
        /// The overlay's class once configured: a panel that a click does
        /// not activate, and that never takes the keys.
        #[unsafe(super(NSPanel, NSWindow, NSResponder, NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "MondayOverlayPanel"]
        struct OverlayPanel;

        impl OverlayPanel {
            #[unsafe(method(canBecomeKeyWindow))]
            fn can_become_key_window(&self) -> bool {
                false
            }

            #[unsafe(method(canBecomeMainWindow))]
            fn can_become_main_window(&self) -> bool {
                false
            }
        }
    );

    fn window_ptr(window: &WebviewWindow) -> tauri::Result<*mut NSWindow> {
        Ok(window.ns_window()?.cast::<NSWindow>())
    }

    fn with_window(window: &WebviewWindow, act: impl FnOnce(&NSWindow)) -> tauri::Result<()> {
        // SAFETY: Tauri gives its live `NSWindow`, and this module is called
        // on the main thread.
        if let Some(window) = unsafe { window_ptr(window)?.as_ref() } {
            act(window);
        }
        Ok(())
    }

    /// Makes the window a non-activating panel (ARCHITECTURE D29). Only
    /// `NSPanel` honours that style, so the window's class is swapped for a
    /// panel's, as tauri-nspanel does. Tao's own class adds data but no
    /// behaviour the overlay needs; [`release`] swaps it back before closing,
    /// so tao frees that data.
    pub fn configure(window: &WebviewWindow) -> tauri::Result<()> {
        let ptr = window_ptr(window)?;
        if ptr.is_null() {
            return Ok(());
        }
        // SAFETY: a live window on the main thread. The panel class is a
        // subclass of `NSWindow` with no data of its own.
        let original = unsafe { ffi::object_setClass(ptr.cast(), OverlayPanel::class()) };
        TAO_CLASS.with(|class| class.set(Some(original)));
        with_window(window, |window| {
            window.setStyleMask(window.styleMask() | NSWindowStyleMask::NonactivatingPanel);
            // SAFETY: it is a panel now.
            let panel = unsafe { &*std::ptr::from_ref(window).cast::<NSPanel>() };
            // A panel hides whenever its app is not in front, which for
            // Monday is always.
            panel.setHidesOnDeactivate(false);
            panel.setBecomesKeyOnlyIfNeeded(true);
            window.setLevel(NSStatusWindowLevel);
            window.setCollectionBehavior(
                NSWindowCollectionBehavior::CanJoinAllSpaces
                    | NSWindowCollectionBehavior::FullScreenAuxiliary
                    | NSWindowCollectionBehavior::Stationary
                    | NSWindowCollectionBehavior::IgnoresCycle,
            );
        })
    }

    std::thread_local! {
        /// Tao's window class, which [`configure`] swapped out.
        static TAO_CLASS: std::cell::Cell<Option<*const AnyClass>> =
            const { std::cell::Cell::new(None) };
    }

    /// Gives the window its own class back before it closes.
    pub fn release(window: &WebviewWindow) {
        let Some(original) = TAO_CLASS.with(std::cell::Cell::take) else {
            return;
        };
        if let Ok(ptr) = window_ptr(window)
            && !ptr.is_null()
        {
            // SAFETY: the class [`configure`] replaced on this live window.
            unsafe { ffi::object_setClass(ptr.cast(), original) };
        }
    }

    pub fn place(app: &AppHandle, window: &WebviewWindow, place: Place) -> tauri::Result<()> {
        super::place_by_coordinates(app, window, place)
    }

    pub fn show(window: &WebviewWindow) -> tauri::Result<()> {
        with_window(window, NSWindow::orderFrontRegardless)
    }

    /// Hidden the same way, since Tauri does not know it is shown.
    pub fn hide(window: &WebviewWindow) -> tauri::Result<()> {
        with_window(window, |window| window.orderOut(None))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_transitions_skip_redundant_shows_and_hides() {
        let place = |at, tall| Place { at, tall };
        let bottom = place(OverlayAt::Bottom, false);
        let top = place(OverlayAt::Top, false);
        assert_eq!(transition(None, None), Action::None);
        assert_eq!(transition(None, Some(bottom)), Action::Show(bottom));
        // Pill state changes at the same edge must not re-show the window.
        assert_eq!(transition(Some(bottom), Some(bottom)), Action::None);
        // Changing Top <-> Bottom while visible moves without re-showing, and
        // so does opening the list of modes.
        assert_eq!(transition(Some(bottom), Some(top)), Action::Move(top));
        let tall = place(OverlayAt::Top, true);
        assert_eq!(transition(Some(top), Some(tall)), Action::Move(tall));
        assert_eq!(transition(Some(tall), None), Action::Hide);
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
