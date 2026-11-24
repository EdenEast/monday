//! Monday's global shortcuts, registered with the system.

use global_hotkey::GlobalHotKeyManager;
use global_hotkey::hotkey::HotKey;

use crate::settings::{self, PerShortcut, Settings, Shortcut};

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
