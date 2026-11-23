//! The user's settings (ARCHITECTURE D17), kept in `settings.json` in the
//! data folder. Plain Rust with no GPUI types, so the rules are unit-tested.
//!
//! A missing file means the defaults. A missing field keeps its default and
//! an unknown one is ignored, so a file from an older or newer version still
//! loads. Saving writes a temporary file and renames it over the old one,
//! so a crash never leaves half a file.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use global_hotkey::hotkey::HotKey;
use monday_core::Compute;
use monday_core::capture::cpal::CpalSource;
use serde::{Deserialize, Serialize};

/// The recording shortcut until the user picks another.
pub const DEFAULT_HOTKEY: &str = "Ctrl+Alt+R";
/// The pause shortcut until the user picks another.
pub const DEFAULT_PAUSE_HOTKEY: &str = "Ctrl+Alt+P";

/// Whether Monday registers its shortcuts itself. Wayland gives global
/// shortcuts only to the compositor, so on Linux the user binds keys there
/// to [`Shortcut::command`] instead, and the hotkey settings are unused.
pub const OWN_SHORTCUT: bool = cfg!(not(target_os = "linux"));

/// Monday's global shortcuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    /// Starts and stops recording.
    Record,
    /// Pauses and resumes a recording (#15).
    Pause,
}

impl Shortcut {
    pub const ALL: [Self; 2] = [Self::Record, Self::Pause];

    pub fn default_keys(self) -> &'static str {
        match self {
            Self::Record => DEFAULT_HOTKEY,
            Self::Pause => DEFAULT_PAUSE_HOTKEY,
        }
    }

    /// What a compositor's key binding runs to do the same on Linux.
    pub fn command(self) -> &'static str {
        match self {
            Self::Record => "monday-desktop toggle",
            Self::Pause => "monday-desktop pause",
        }
    }

    /// "recording shortcut" or "pause shortcut", for messages.
    pub fn name(self) -> &'static str {
        match self {
            Self::Record => "recording shortcut",
            Self::Pause => "pause shortcut",
        }
    }
}

/// One value per [`Shortcut`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PerShortcut<T> {
    pub record: T,
    pub pause: T,
}

impl<T> PerShortcut<T> {
    pub fn get(&self, which: Shortcut) -> &T {
        match which {
            Shortcut::Record => &self.record,
            Shortcut::Pause => &self.pause,
        }
    }

    pub fn get_mut(&mut self, which: Shortcut) -> &mut T {
        match which {
            Shortcut::Record => &mut self.record,
            Shortcut::Pause => &mut self.pause,
        }
    }
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    Light,
    #[default]
    Dark,
}

/// One preference edit, applied to the latest settings by the shell.
#[derive(Debug)]
pub enum SettingsChange {
    Mic(Option<String>),
    Output(Option<String>),
    Hotkey(Shortcut, String),
    Theme(ThemeMode),
    Compute(Compute),
    ExportFolder(Option<PathBuf>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The microphone by name; `None` follows the system default.
    pub mic: Option<String>,
    /// The output by name: captured through loopback and used to play
    /// meeting audio. `None` follows the system default.
    pub output: Option<String>,
    /// The global shortcut that starts and stops recording, such as
    /// "Ctrl+Alt+R". See [`parse_hotkey`].
    pub hotkey: String,
    /// The global shortcut that pauses and resumes a recording.
    pub pause_hotkey: String,
    pub theme: ThemeMode,
    /// Runs speech and diarization on the graphics card (#34). Off by
    /// default: on the CPUs measured so far it is barely faster.
    pub gpu: bool,
    /// Where each meeting is saved as Markdown once it is ready, such as an
    /// Obsidian vault. `None` saves nothing.
    pub export_folder: Option<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mic: None,
            output: None,
            hotkey: DEFAULT_HOTKEY.to_owned(),
            pause_hotkey: DEFAULT_PAUSE_HOTKEY.to_owned(),
            theme: ThemeMode::default(),
            gpu: false,
            export_folder: None,
        }
    }
}

impl Settings {
    /// The capture devices these settings choose.
    pub fn devices(&self) -> CpalSource {
        CpalSource {
            mic: self.mic.clone(),
            system: self.output.clone(),
        }
    }

    /// The keys chosen for a shortcut.
    pub fn hotkey(&self, which: Shortcut) -> &str {
        match which {
            Shortcut::Record => &self.hotkey,
            Shortcut::Pause => &self.pause_hotkey,
        }
    }

    pub fn hotkey_mut(&mut self, which: Shortcut) -> &mut String {
        match which {
            Shortcut::Record => &mut self.hotkey,
            Shortcut::Pause => &mut self.pause_hotkey,
        }
    }

    /// Where these settings run speech and diarization. Stored as `gpu`.
    pub fn compute(&self) -> Compute {
        if self.gpu { Compute::Gpu } else { Compute::Cpu }
    }

    /// Reads the settings. Any problem is returned beside the defaults, so
    /// the app still starts.
    pub fn load(path: &Path) -> (Self, Option<String>) {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return (Self::default(), None);
            }
            Err(error) => {
                return (
                    Self::default(),
                    Some(format!("could not read settings: {error}")),
                );
            }
        };
        match serde_json::from_str(&text) {
            Ok(settings) => (settings, None),
            Err(error) => (
                Self::default(),
                Some(format!(
                    "settings file is damaged ({error}); using defaults"
                )),
            ),
        }
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let json = serde_json::to_string_pretty(self).map_err(io::Error::other)?;
        let temporary = path.with_extension("json.tmp");
        fs::write(&temporary, json)?;
        fs::rename(&temporary, path)
    }
}

/// Where the settings live in a data folder.
pub fn path(data_root: &Path) -> PathBuf {
    data_root.join("settings.json")
}

/// Parses a shortcut such as "Ctrl+Alt+R" for registration.
pub fn parse_hotkey(text: &str) -> Result<HotKey, String> {
    HotKey::from_str(text).map_err(|error| error.to_string())
}

/// Modifier keys held with a key press.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "one flag per modifier key")]
pub struct Held {
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
    /// The Windows or Command key.
    pub platform: bool,
}

/// Turns a key press into a shortcut, as the settings window records it.
/// `key` is GPUI's key name, such as "r", "f5" or "space".
///
/// A shortcut needs Ctrl, Alt or the Windows key: a global shortcut takes
/// the key away from every other app, so a bare letter (or Shift plus one)
/// would stop the user typing it.
pub fn shortcut(held: Held, key: &str) -> Result<String, String> {
    if !(held.control || held.alt || held.platform) {
        return Err("Hold Ctrl, Alt or the Windows key with the key.".to_owned());
    }
    if matches!(
        key,
        "control" | "alt" | "shift" | "platform" | "function" | ""
    ) {
        return Err("Press a key as well as the modifiers.".to_owned());
    }
    let mut parts = Vec::new();
    if held.control {
        parts.push("Ctrl".to_owned());
    }
    if held.alt {
        parts.push("Alt".to_owned());
    }
    if held.shift {
        parts.push("Shift".to_owned());
    }
    if held.platform {
        parts.push("Super".to_owned());
    }
    let mut chars = key.chars();
    let name = match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    };
    parts.push(name);
    let text = parts.join("+");
    parse_hotkey(&text).map_err(|_| format!("{text} cannot be used as a shortcut."))?;
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_file_gives_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let (settings, problem) = Settings::load(&path(dir.path()));
        assert_eq!(settings, Settings::default());
        assert_eq!(problem, None);
        assert_eq!(settings.hotkey, "Ctrl+Alt+R");
        assert_eq!(settings.theme, ThemeMode::Dark);
    }

    #[test]
    fn settings_round_trip_through_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = path(&dir.path().join("new folder"));
        let settings = Settings {
            mic: Some("Microphone (USB \"Pro\")".to_owned()),
            output: Some("Speakers".to_owned()),
            hotkey: "Ctrl+Shift+F9".to_owned(),
            pause_hotkey: "Alt+Super+P".to_owned(),
            theme: ThemeMode::Light,
            gpu: true,
            export_folder: Some(PathBuf::from("Notes/Meetings")),
        };
        settings.save(&file).unwrap();
        assert_eq!(Settings::load(&file), (settings.clone(), None));
        assert!(!file.with_extension("json.tmp").exists());
        assert_eq!(
            settings.devices(),
            CpalSource {
                mic: Some("Microphone (USB \"Pro\")".to_owned()),
                system: Some("Speakers".to_owned()),
            }
        );
        let dark = Settings {
            theme: ThemeMode::Dark,
            ..settings
        };
        dark.save(&file).unwrap();
        assert_eq!(Settings::load(&file), (dark, None));
    }

    #[test]
    fn missing_and_unknown_fields_keep_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let file = path(dir.path());
        fs::write(&file, r#"{ "mic": "Headset", "from_the_future": 1 }"#).unwrap();
        let (settings, problem) = Settings::load(&file);
        assert_eq!(problem, None);
        assert_eq!(settings.mic.as_deref(), Some("Headset"));
        assert_eq!(settings.output, None);
        assert_eq!(settings.hotkey, DEFAULT_HOTKEY);
        // A file from before pausing existed gets the default pause keys.
        assert_eq!(settings.hotkey(Shortcut::Pause), DEFAULT_PAUSE_HOTKEY);
        assert_eq!(settings.theme, ThemeMode::Dark);
        assert_eq!(settings.compute(), Compute::Cpu);
        assert_eq!(settings.export_folder, None);
    }

    #[test]
    fn a_damaged_file_gives_defaults_and_a_problem() {
        let dir = tempfile::tempdir().unwrap();
        let file = path(dir.path());
        fs::write(&file, "{ not json").unwrap();
        let (settings, problem) = Settings::load(&file);
        assert_eq!(settings, Settings::default());
        assert!(problem.unwrap().contains("damaged"));
    }

    #[test]
    fn the_default_hotkeys_parse() {
        for which in Shortcut::ALL {
            assert!(parse_hotkey(which.default_keys()).is_ok());
        }
        assert_ne!(DEFAULT_HOTKEY, DEFAULT_PAUSE_HOTKEY);
        assert!(parse_hotkey("Ctrl+Nonsense").is_err());
    }

    #[test]
    fn key_presses_become_shortcuts() {
        let ctrl_alt = Held {
            control: true,
            alt: true,
            ..Held::default()
        };
        assert_eq!(shortcut(ctrl_alt, "r").unwrap(), "Ctrl+Alt+R");
        let everything = Held {
            control: true,
            alt: true,
            shift: true,
            platform: true,
        };
        assert_eq!(
            shortcut(everything, "f9").unwrap(),
            "Ctrl+Alt+Shift+Super+F9"
        );
        assert_eq!(shortcut(ctrl_alt, "space").unwrap(), "Ctrl+Alt+Space");
        assert!(parse_hotkey(&shortcut(everything, "f9").unwrap()).is_ok());
    }

    #[test]
    fn shortcuts_need_a_modifier_and_a_real_key() {
        let shift = Held {
            shift: true,
            ..Held::default()
        };
        assert!(shortcut(shift, "r").is_err());
        let ctrl = Held {
            control: true,
            ..Held::default()
        };
        assert!(shortcut(ctrl, "control").is_err());
        assert!(shortcut(ctrl, "not-a-key").is_err());
    }
}
