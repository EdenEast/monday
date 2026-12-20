//! Tray icon and its menu.

use crate::look::Look;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Wry};

use crate::shell::Shell;

pub struct Tray {
    icon: TrayIcon,
    toggle: MenuItem<Wry>,
    pause: MenuItem<Wry>,
    copy: MenuItem<Wry>,
}

impl Tray {
    pub fn new(app: &AppHandle) -> tauri::Result<Self> {
        let item =
            |id: &str, text: &str, enabled| MenuItem::with_id(app, id, text, enabled, None::<&str>);
        let open = item("open", "Open window", true)?;
        let toggle = item("toggle", Look::Idle.toggle_label(), true)?;
        // Enabled only while recording.
        let pause = item("pause", Look::Idle.pause_label(), false)?;
        // Enabled once there is a dictation. It copies rather than pastes:
        // clicking the tray takes focus from the app the user was in.
        let copy = item("copy", "Copy last dictation", false)?;
        let settings = item("settings", "Settings", true)?;
        // For when the user's own CSS hides what they need in the window.
        let reset = item("reset", "Reset appearance", true)?;
        let quit = item("quit", "Quit", true)?;
        let separator = PredefinedMenuItem::separator(app)?;
        let menu = Menu::with_items(
            app,
            &[
                &open, &toggle, &pause, &copy, &settings, &reset, &separator, &quit,
            ],
        )?;
        let icon = TrayIconBuilder::new()
            .menu(&menu)
            .show_menu_on_left_click(false)
            .tooltip("Monday: idle")
            .icon(Look::Idle.icon())
            .on_menu_event(|app, event| {
                let Some(shell) = app.try_state::<Shell>() else {
                    return;
                };
                match event.id().as_ref() {
                    "open" => shell.show_window(),
                    "toggle" => shell.toggle_recording(),
                    "pause" => shell.toggle_pause(),
                    "copy" => shell.copy_last(),
                    "settings" => {
                        shell.show_window();
                        if let Err(error) = app.emit("open-settings", ()) {
                            log::error!("could not open the settings: {error}");
                        }
                    }
                    "reset" => shell.reset_appearance(),
                    "quit" => app.exit(0),
                    _ => {}
                }
            })
            .on_tray_icon_event(|icon, event| {
                if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } = event
                    && let Some(shell) = icon.app_handle().try_state::<Shell>()
                {
                    shell.show_window();
                }
            })
            .build(app)?;
        Ok(Self {
            icon,
            toggle,
            pause,
            copy,
        })
    }

    /// Shows the app's state in the icon, tooltip and menu. Call it on the
    /// main thread; from any other, each step would wait for that thread.
    pub fn show(&self, look: Look, tooltip: &str, can_copy: bool) {
        let shown = self
            .icon
            .set_icon(Some(look.icon()))
            .and_then(|()| self.icon.set_tooltip(Some(tooltip)))
            .and_then(|()| self.toggle.set_text(look.toggle_label()))
            .and_then(|()| self.pause.set_text(look.pause_label()))
            .and_then(|()| self.pause.set_enabled(look.can_pause()))
            .and_then(|()| self.copy.set_enabled(can_copy));
        if let Err(error) = shown {
            log::error!("could not update the tray icon: {error}");
        }
    }
}
