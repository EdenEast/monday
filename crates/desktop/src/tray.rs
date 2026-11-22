//! Tray icon and its menu.

use tray_icon::menu::{Menu, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

/// What a tray menu item does.
pub enum MenuAction {
    Open,
    Toggle,
    Settings,
    Quit,
}

/// The tray icon. Dropping it removes the icon from the notification area.
pub struct Tray {
    icon: TrayIcon,
    toggle_item: MenuItem,
    open: MenuId,
    toggle: MenuId,
    settings: MenuId,
    quit: MenuId,
}

impl Tray {
    pub fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let open_item = MenuItem::new("Open window", true, None);
        let toggle_item = MenuItem::new("Start recording", true, None);
        let settings_item = MenuItem::new("Settings", true, None);
        let quit_item = MenuItem::new("Quit", true, None);
        let menu = Menu::new();
        menu.append_items(&[
            &open_item,
            &toggle_item,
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
            settings: settings_item.id().clone(),
            quit: quit_item.id().clone(),
            toggle_item,
        })
    }

    pub fn action(&self, id: &MenuId) -> Option<MenuAction> {
        [
            (&self.open, MenuAction::Open),
            (&self.toggle, MenuAction::Toggle),
            (&self.settings, MenuAction::Settings),
            (&self.quit, MenuAction::Quit),
        ]
        .into_iter()
        .find_map(|(item, action)| (item == id).then_some(action))
    }

    /// Shows the app's state in the icon, tooltip and menu.
    pub fn show(&self, look: Look, tooltip: &str) {
        let (rgb, label) = match look {
            Look::Idle => (IDLE_RGB, "Start recording"),
            Look::Recording => (RECORDING_RGB, "Stop recording"),
            Look::Busy => (BUSY_RGB, "Start recording"),
        };
        self.toggle_item.set_text(label);
        let result = dot_icon(rgb)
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
    /// Processing a meeting or downloading models.
    Busy,
}

const IDLE_RGB: [u8; 3] = [0x9a, 0x9a, 0x9a];
const RECORDING_RGB: [u8; 3] = [0xe5, 0x48, 0x4d];
const BUSY_RGB: [u8; 3] = [0xf0, 0xa3, 0x3a];

/// A filled 32x32 circle in the given colour.
fn dot_icon([r, g, b]: [u8; 3]) -> Result<Icon, tray_icon::BadIcon> {
    const SIZE: u16 = 32;
    let center = f32::from(SIZE) / 2.0;
    let radius_sq = (center - 2.0).powi(2);
    let mut rgba = Vec::with_capacity(usize::from(SIZE) * usize::from(SIZE) * 4);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let (dx, dy) = (f32::from(x) + 0.5 - center, f32::from(y) + 0.5 - center);
            let alpha = if dx * dx + dy * dy <= radius_sq {
                255
            } else {
                0
            };
            rgba.extend_from_slice(&[r, g, b, alpha]);
        }
    }
    Icon::from_rgba(rgba, u32::from(SIZE), u32::from(SIZE))
}
