//! Monday's global shortcuts, registered with the system.

use global_hotkey::GlobalHotKeyManager;
use global_hotkey::hotkey::{Code, HotKey};
use serde::Serialize;
#[cfg(test)]
use ts_rs::TS;

use crate::settings::{self, PerShortcut, Settings, Shortcut};

#[cfg(target_os = "linux")]
mod desktop_entry;
#[cfg(target_os = "linux")]
pub mod portal;

/// How global shortcuts work on this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub enum ShortcutsMode {
    /// Monday registers and captures shortcuts directly (Windows, macOS).
    Own,
    /// The desktop's XDG `GlobalShortcuts` portal manages shortcuts (KDE, GNOME, Hyprland, ...).
    Portal,
    /// Wayland without the `GlobalShortcuts` portal: bind desktop commands to `monday ...`.
    External,
}

impl ShortcutsMode {
    /// Initial mode before any asynchronous desktop portal probe finishes.
    pub const fn initial() -> Self {
        if settings::OWN_SHORTCUT {
            Self::Own
        } else {
            Self::External
        }
    }
}

/// Trigger descriptions currently assigned by the desktop portal. Empty strings
/// mean a shortcut has no key bound yet.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PortalTriggers {
    pub shortcuts: PerShortcut<String>,
    pub cancel: String,
}

/// Latest state reported by the XDG `GlobalShortcuts` portal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortalState {
    pub can_configure: bool,
    pub triggers: PortalTriggers,
    pub error: Option<String>,
}

/// Where shortcuts are registered.
pub trait Shortcuts {
    /// Gives `which` the keys in `text`. On failure the old keys stay
    /// registered, if they can.
    fn set(&mut self, which: Shortcut, text: &str) -> Result<(), String>;

    fn is_registered(&self, which: Shortcut) -> bool;
}

/// Dropping it unregisters every shortcut. On Windows it belongs to the
/// thread that made it, which must run a message loop.
pub struct Hotkeys {
    manager: GlobalHotKeyManager,
    /// The registered keys of each shortcut, if any.
    keys: PerShortcut<Option<HotKey>>,
    /// Escape, while it cancels a dictation.
    escape: Option<HotKey>,
}

impl Hotkeys {
    /// Registers the shortcuts in `settings`. Also returns why each one is
    /// not registered, if it is not.
    pub fn start(settings: &Settings) -> (Option<Self>, PerShortcut<Option<String>>) {
        let mut errors = PerShortcut::default();
        let hotkeys = match GlobalHotKeyManager::new() {
            Ok(manager) => {
                let mut hotkeys = Self {
                    manager,
                    keys: PerShortcut::default(),
                    escape: None,
                };
                for which in Shortcut::ALL {
                    *errors.get_mut(which) = hotkeys.set(which, settings.hotkey(which)).err();
                }
                Some(hotkeys)
            }
            Err(error) => {
                for which in Shortcut::ALL {
                    *errors.get_mut(which) = Some(error.to_string());
                }
                None
            }
        };
        for which in Shortcut::ALL {
            if let Some(error) = errors.get(which) {
                log::error!("{} unavailable: {error}", settings.hotkey(which));
            }
        }
        (hotkeys, errors)
    }

    /// Takes Escape from every app while `on`, so it cancels a dictation.
    /// Other apps keep it the rest of the time.
    pub fn hold_escape(&mut self, on: bool) {
        match (on, self.escape) {
            (true, None) => {
                let escape = HotKey::new(None, Code::Escape);
                match self.manager.register(escape) {
                    Ok(()) => self.escape = Some(escape),
                    Err(error) => log::warn!("could not take Escape: {error}"),
                }
            }
            (false, Some(escape)) => {
                if let Err(error) = self.manager.unregister(escape) {
                    log::error!("could not give Escape back: {error}");
                }
                self.escape = None;
            }
            _ => {}
        }
    }

    /// Whether a hotkey event is for Escape.
    pub fn is_escape(&self, id: u32) -> bool {
        self.escape.is_some_and(|escape| escape.id() == id)
    }

    /// The shortcut a hotkey event is for.
    pub fn which(&self, id: u32) -> Option<Shortcut> {
        Shortcut::ALL
            .into_iter()
            .find(|&which| self.keys.get(which).is_some_and(|key| key.id() == id))
    }
}

impl Shortcuts for Hotkeys {
    fn set(&mut self, which: Shortcut, text: &str) -> Result<(), String> {
        let new = settings::parse_hotkey(text)?;
        let old = *self.keys.get(which);
        if old == Some(new) {
            return Ok(());
        }
        if let Some(old) = old
            && let Err(error) = self.manager.unregister(old)
        {
            log::error!("could not unregister {old}: {error}");
        }
        match self.manager.register(new) {
            Ok(()) => {
                *self.keys.get_mut(which) = Some(new);
                Ok(())
            }
            Err(error) => {
                *self.keys.get_mut(which) = old.filter(|&old| self.manager.register(old).is_ok());
                Err(error.to_string())
            }
        }
    }

    fn is_registered(&self, which: Shortcut) -> bool {
        self.keys.get(which).is_some()
    }
}
