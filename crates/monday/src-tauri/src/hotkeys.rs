//! Monday's global shortcuts, registered with the system.

use global_hotkey::GlobalHotKeyManager;
use global_hotkey::hotkey::{Code, HotKey};
use serde::Serialize;
#[cfg(test)]
use ts_rs::TS;

use crate::settings::{self, PerShortcut, Settings, Shortcut};

#[cfg(target_os = "linux")]
pub(crate) mod desktop_entry;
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

    /// Applies several shortcut changes together, releasing changed bindings
    /// first so swapped or chained shortcuts succeed.
    fn set_all(&mut self, changes: &[(Shortcut, &str)]) -> PerShortcut<Option<String>> {
        let mut errors = PerShortcut::default();
        for &(which, text) in changes {
            *errors.get_mut(which) = self.set(which, text).err();
        }
        errors
    }

    /// Whether Monday has working keys for `which`.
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
    /// The change-mode keys are registered: a dictation's mode can change.
    changing: bool,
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
                    changing: false,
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

    /// Takes the change-mode keys from every app while `on`, when there is a
    /// dictation whose mode they can change.
    pub fn hold_change_mode(&mut self, on: bool) {
        let Some(keys) = self.keys.change_mode.filter(|_| on != self.changing) else {
            return;
        };
        let held = if on {
            self.manager.register(keys)
        } else {
            self.manager.unregister(keys)
        };
        match held {
            Ok(()) => self.changing = on,
            Err(error) => log::warn!("change-mode shortcut: {error}"),
        }
    }

    /// Whether `which` is registered whenever Monday has keys for it.
    fn is_held(&self, which: Shortcut) -> bool {
        which != Shortcut::ChangeMode || self.changing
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
        // The system says so too, but not of keys held only at times.
        if let Some(other) = Shortcut::ALL
            .into_iter()
            .find(|&other| other != which && *self.keys.get(other) == Some(new))
        {
            return Err(format!("it is the {}", other.name()));
        }
        let held = self.is_held(which);
        if let Some(old) = old.filter(|_| held)
            && let Err(error) = self.manager.unregister(old)
        {
            log::error!("could not unregister {old}: {error}");
        }
        match self.manager.register(new) {
            Ok(()) => {
                // Registered only to find out that it can be.
                if !held && let Err(error) = self.manager.unregister(new) {
                    log::error!("could not give {new} back: {error}");
                }
                *self.keys.get_mut(which) = Some(new);
                Ok(())
            }
            Err(error) => {
                *self.keys.get_mut(which) =
                    old.filter(|&old| !held || self.manager.register(old).is_ok());
                Err(error.to_string())
            }
        }
    }

    fn set_all(&mut self, changes: &[(Shortcut, &str)]) -> PerShortcut<Option<String>> {
        let changing = self.changing;
        apply_shortcut_batch(
            &mut self.keys,
            |which| which != Shortcut::ChangeMode || changing,
            |key| self.manager.register(key).map_err(|e| e.to_string()),
            |key| self.manager.unregister(key).map_err(|e| e.to_string()),
            changes,
        )
    }

    fn is_registered(&self, which: Shortcut) -> bool {
        self.keys.get(which).is_some()
    }
}

/// Validates and applies a batch of shortcut changes atomically, releasing
/// changing held keys before registering new ones so swaps and chains succeed.
fn apply_shortcut_batch(
    keys: &mut PerShortcut<Option<HotKey>>,
    is_held: impl Fn(Shortcut) -> bool,
    mut register: impl FnMut(HotKey) -> Result<(), String>,
    mut unregister: impl FnMut(HotKey) -> Result<(), String>,
    changes: &[(Shortcut, &str)],
) -> PerShortcut<Option<String>> {
    let mut errors = PerShortcut::default();
    let mut parsed: Vec<(Shortcut, HotKey, Option<HotKey>)> = Vec::new();
    let mut final_keys = keys.clone();

    for &(which, text) in changes {
        match settings::validate_shortcut(text) {
            Ok(new) => {
                let old = *keys.get(which);
                if old != Some(new) {
                    *final_keys.get_mut(which) = Some(new);
                    parsed.push((which, new, old));
                }
            }
            Err(error) => {
                *errors.get_mut(which) = Some(error);
            }
        }
    }

    // Reject duplicates within the resulting shortcut set (iterating to a
    // fixed point so restoring a rejected shortcut cannot re-introduce a
    // collision with another accepted change).
    let mut to_apply = parsed;
    loop {
        let mut removed_any = false;
        let mut next = Vec::with_capacity(to_apply.len());
        for (which, new, old) in to_apply {
            if let Some(other) = Shortcut::ALL
                .into_iter()
                .find(|&other| other != which && *final_keys.get(other) == Some(new))
            {
                *final_keys.get_mut(which) = old;
                *errors.get_mut(which) = Some(format!("it is the {}", other.name()));
                removed_any = true;
            } else {
                next.push((which, new, old));
            }
        }
        to_apply = next;
        if !removed_any {
            break;
        }
    }

    // Unregister all changing held keys first so swaps and chains succeed.
    for &(which, _, old) in &to_apply {
        if is_held(which)
            && let Some(old) = old
            && let Err(error) = unregister(old)
        {
            log::error!("could not unregister {old}: {error}");
        }
        *keys.get_mut(which) = None;
    }

    for (which, new, old) in to_apply {
        let held = is_held(which);
        // Re-check against live keys in case an earlier failure rolled back onto `new`.
        if let Some(other) = Shortcut::ALL
            .into_iter()
            .find(|&other| other != which && *keys.get(other) == Some(new))
        {
            restore_old(keys, which, old, held, &mut register);
            *errors.get_mut(which) = Some(format!("it is the {}", other.name()));
            continue;
        }
        match register(new) {
            Ok(()) => {
                if !held && let Err(error) = unregister(new) {
                    log::error!("could not give {new} back: {error}");
                }
                *keys.get_mut(which) = Some(new);
            }
            Err(error) => {
                restore_old(keys, which, old, held, &mut register);
                *errors.get_mut(which) = Some(error);
            }
        }
    }

    errors
}

fn restore_old(
    keys: &mut PerShortcut<Option<HotKey>>,
    which: Shortcut,
    old: Option<HotKey>,
    held: bool,
    register: &mut impl FnMut(HotKey) -> Result<(), String>,
) {
    let taken = old.is_some_and(|old| {
        Shortcut::ALL
            .into_iter()
            .any(|other| other != which && *keys.get(other) == Some(old))
    });
    *keys.get_mut(which) = old
        .filter(|_| !taken)
        .filter(|&old| !held || register(old).is_ok());
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::HashSet;

    use super::*;

    fn initial_keys() -> PerShortcut<Option<HotKey>> {
        let mut keys = PerShortcut::default();
        for which in Shortcut::ALL {
            *keys.get_mut(which) = Some(settings::parse_hotkey(which.default_keys()).unwrap());
        }
        keys
    }

    #[test]
    fn batch_swaps_and_chains_shortcuts_cleanly() {
        let mut keys = initial_keys();
        let os_held: RefCell<HashSet<HotKey>> = RefCell::new(
            Shortcut::ALL
                .into_iter()
                .filter(|&w| w != Shortcut::ChangeMode)
                .filter_map(|w| *keys.get(w))
                .collect(),
        );

        let errors = apply_shortcut_batch(
            &mut keys,
            |w| w != Shortcut::ChangeMode,
            |k| {
                if os_held.borrow_mut().insert(k) {
                    Ok(())
                } else {
                    Err("already registered".into())
                }
            },
            |k| {
                os_held.borrow_mut().remove(&k);
                Ok(())
            },
            &[
                (Shortcut::Record, Shortcut::Pause.default_keys()),
                (Shortcut::Pause, Shortcut::Record.default_keys()),
            ],
        );

        assert!(Shortcut::ALL.into_iter().all(|w| errors.get(w).is_none()));
        assert_eq!(
            *keys.get(Shortcut::Record),
            Some(settings::parse_hotkey(Shortcut::Pause.default_keys()).unwrap())
        );
        assert_eq!(
            *keys.get(Shortcut::Pause),
            Some(settings::parse_hotkey(Shortcut::Record.default_keys()).unwrap())
        );
    }

    #[test]
    fn batch_rejects_bare_keys_and_partial_rollback_never_duplicates() {
        let mut keys = initial_keys();
        let blocked = settings::parse_hotkey("Ctrl+Alt+Z").unwrap();
        let mut initial_os: HashSet<HotKey> = Shortcut::ALL
            .into_iter()
            .filter(|&w| w != Shortcut::ChangeMode)
            .filter_map(|w| *keys.get(w))
            .collect();
        initial_os.insert(blocked);
        let os_held = RefCell::new(initial_os);

        // Record tries blocked Ctrl+Alt+Z (fails -> rolls back to Record's old key);
        // Pause tries Record's old key (must see collision with rolled-back Record);
        // Mark tries bare "M" (rejected by modifier check).
        let errors = apply_shortcut_batch(
            &mut keys,
            |w| w != Shortcut::ChangeMode,
            |k| {
                if os_held.borrow_mut().insert(k) {
                    Ok(())
                } else {
                    Err("in use".into())
                }
            },
            |k| {
                os_held.borrow_mut().remove(&k);
                Ok(())
            },
            &[
                (Shortcut::Record, "Ctrl+Alt+Z"),
                (Shortcut::Pause, Shortcut::Record.default_keys()),
                (Shortcut::Mark, "M"),
            ],
        );

        assert!(errors.get(Shortcut::Record).is_some());
        assert!(errors.get(Shortcut::Pause).is_some());
        assert!(errors.get(Shortcut::Mark).is_some());
        // No two shortcuts share a key.
        let unique: HashSet<HotKey> = Shortcut::ALL
            .into_iter()
            .filter_map(|w| *keys.get(w))
            .collect();
        assert_eq!(unique.len(), Shortcut::ALL.len());
    }
}
