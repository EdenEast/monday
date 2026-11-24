//! Tray icon and its menu.

use tray_icon::menu::{Menu, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

/// What a tray menu item does.
pub enum MenuAction {
    Open,
    Toggle,
    /// Pause or resume the recording.
    Pause,
    Settings,
    Quit,
}

/// The tray icon. Dropping it removes the icon from the notification area.
pub struct Tray {
    icon: TrayIcon,
    toggle_item: MenuItem,
    pause_item: MenuItem,
    open: MenuId,
    toggle: MenuId,
    pause: MenuId,
    settings: MenuId,
    quit: MenuId,
}

impl Tray {
    pub fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let open_item = MenuItem::new("Open window", true, None);
        let toggle_item = MenuItem::new("Start recording", true, None);
        // Enabled only while recording.
        let pause_item = MenuItem::new("Pause recording", false, None);
        let settings_item = MenuItem::new("Settings", true, None);
        let quit_item = MenuItem::new("Quit", true, None);
        let menu = Menu::new();
        menu.append_items(&[
            &open_item,
            &toggle_item,
            &pause_item,
            &settings_item,
            &PredefinedMenuItem::separator(),
            &quit_item,
        ])?;

        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip("Monday: idle")
            .with_icon(dot_icon(IDLE_RGB)?)
            .build()?;

        Ok(Self {
            icon,
            open: open_item.id().clone(),
            toggle: toggle_item.id().clone(),
            pause: pause_item.id().clone(),
            settings: settings_item.id().clone(),
            quit: quit_item.id().clone(),
            toggle_item,
            pause_item,
        })
    }

    pub fn action(&self, id: &MenuId) -> Option<MenuAction> {
        [
            (&self.open, MenuAction::Open),
            (&self.toggle, MenuAction::Toggle),
            (&self.pause, MenuAction::Pause),
            (&self.settings, MenuAction::Settings),
            (&self.quit, MenuAction::Quit),
        ]
        .into_iter()
        .find_map(|(item, action)| (item == id).then_some(action))
    }

    /// Shows the app's state in the icon, tooltip and menu.
    pub fn show(&self, look: Look, tooltip: &str) {
        // Paused looks different in shape, not only colour, so it reads at
        // a glance and without colour vision.
        let (icon, label) = match look {
            Look::Idle => (dot_icon(IDLE_RGB), "Start recording"),
            Look::Recording => (dot_icon(RECORDING_RGB), "Stop recording"),
            Look::Paused => (pause_icon(PAUSED_RGB), "Stop recording"),
            Look::Busy => (dot_icon(BUSY_RGB), "Start recording"),
        };
        self.toggle_item.set_text(label);
        self.pause_item
            .set_enabled(matches!(look, Look::Recording | Look::Paused));
        self.pause_item.set_text(if look == Look::Paused {
            "Resume recording"
        } else {
            "Pause recording"
        });
        let result = icon
            .map_err(|error| error.to_string())
            .and_then(|icon| self.icon.set_icon(Some(icon)).map_err(|e| e.to_string()))
            .and_then(|()| {
                self.icon
                    .set_tooltip(Some(tooltip))
                    .map_err(|e| e.to_string())
            });
        if let Err(error) = result {
            log!("error: could not update tray icon: {error}");
        }
    }
}

/// The tray icon's colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Idle,
    Recording,
    /// Recording, but paused: nothing is captured.
    Paused,
    /// Processing a meeting or downloading models.
    Busy,
}

const IDLE_RGB: [u8; 3] = [0x9a, 0x9a, 0x9a];
const RECORDING_RGB: [u8; 3] = [0xe5, 0x48, 0x4d];
const BUSY_RGB: [u8; 3] = [0xf0, 0xa3, 0x3a];
const PAUSED_RGB: [u8; 3] = [0x5b, 0x8d, 0xf6];

const SIZE: u16 = 32;

/// A filled 32x32 circle in the given colour.
fn dot_icon(rgb: [u8; 3]) -> Result<Icon, tray_icon::BadIcon> {
    let center = f32::from(SIZE) / 2.0;
    let radius_sq = (center - 2.0).powi(2);
    icon(rgb, |x, y| {
        let (dx, dy) = (f32::from(x) + 0.5 - center, f32::from(y) + 0.5 - center);
        dx * dx + dy * dy <= radius_sq
    })
}

/// Two upright bars, the usual pause sign, in the given colour.
fn pause_icon(rgb: [u8; 3]) -> Result<Icon, tray_icon::BadIcon> {
    icon(rgb, |x, y| {
        (4..28).contains(&y) && ((6..13).contains(&x) || (19..26).contains(&x))
    })
}

/// A 32x32 icon, opaque where `inside` holds.
fn icon([r, g, b]: [u8; 3], inside: impl Fn(u16, u16) -> bool) -> Result<Icon, tray_icon::BadIcon> {
    let mut rgba = Vec::with_capacity(usize::from(SIZE) * usize::from(SIZE) * 4);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let alpha = if inside(x, y) { 255 } else { 0 };
            rgba.extend_from_slice(&[r, g, b, alpha]);
        }
    }
    Icon::from_rgba(rgba, u32::from(SIZE), u32::from(SIZE))
}
