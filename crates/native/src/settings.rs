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
use monday_core::capture::cpal::CpalSource;
use monday_core::notes::{DEFAULT_OLLAMA_URL, Provider, TemplateId};
use monday_core::{Compute, NotesSetup};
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
            Self::Record => "monday-native toggle",
            Self::Pause => "monday-native pause",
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

/// Who writes meeting notes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NotesChoice {
    #[default]
    Off,
    /// Ollama on this device. Notes are written as soon as a meeting is
    /// ready if [`Settings::auto_notes`] is on.
    Ollama,
    /// The user's `claude` command. The transcript leaves the device, so
    /// notes are written only on request.
    Claude,
    /// The user's `codex` command. The transcript leaves the device, so
    /// notes are written only on request.
    Codex,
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
    Notes(NotesChoice),
    OllamaModel(String),
    AutoNotes(bool),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a separate preference"
)]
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
    /// Who writes meeting notes.
    pub notes: NotesChoice,
    /// Writes notes as soon as a meeting is ready, when Ollama on this
    /// device writes them. Off by default: notes for a long meeting keep
    /// the computer busy for minutes.
    pub auto_notes: bool,
    /// The template for notes. Only `monday` uses it: this app has just the
    /// general one. Kept so a save here does not reset it.
    pub notes_template: String,
    /// Where Ollama listens. Only the settings file changes it.
    pub ollama_url: String,
    /// The Ollama model that writes notes. Ollama writes none until one is
    /// chosen.
    pub ollama_model: Option<String>,
    /// The model `claude` uses; `None` is its default. Only the settings
    /// file changes it.
    pub claude_model: Option<String>,
    /// The model `codex` uses; `None` is its default. Only the settings
    /// file changes it.
    pub codex_model: Option<String>,
    /// How fast meetings play, in percent. Only `monday` uses it. Kept so a
    /// save here does not reset it.
    pub playback_speed: u16,
    /// The start and stop chimes (#18). Only `monday` uses it. Kept so a
    /// save here does not reset it.
    pub chimes: bool,
    /// The consent reminder (#18). Only `monday` uses it. Kept so a save
    /// here does not reset it.
    pub consent_reminder: bool,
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
            notes: NotesChoice::Off,
            auto_notes: false,
            notes_template: TemplateId::default().to_string(),
            ollama_url: DEFAULT_OLLAMA_URL.to_owned(),
            ollama_model: None,
            claude_model: None,
            codex_model: None,
            playback_speed: 100,
            chimes: false,
            consent_reminder: true,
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

    /// Who writes notes, if anyone can: Ollama needs a model chosen.
    pub fn notes_provider(&self) -> Option<Provider> {
        match self.notes {
            NotesChoice::Off => None,
            NotesChoice::Ollama => self.ollama_model.clone().map(|model| Provider::Ollama {
                url: self.ollama_url.clone(),
                model,
            }),
            NotesChoice::Claude => Some(Provider::Claude {
                model: self.claude_model.clone(),
            }),
            NotesChoice::Codex => Some(Provider::Codex {
                model: self.codex_model.clone(),
            }),
        }
    }

    /// Who writes notes, and whether without asking.
    pub fn notes_setup(&self) -> NotesSetup {
        NotesSetup {
            provider: self.notes_provider(),
            automatic: self.auto_notes,
            template: TemplateId::default(),
        }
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
            notes: NotesChoice::Codex,
            auto_notes: true,
            notes_template: "standup".to_owned(),
            ollama_url: "http://127.0.0.1:9999".to_owned(),
            ollama_model: Some("qwen3.5:2b".to_owned()),
            claude_model: Some("claude-sonnet-5-5".to_owned()),
            codex_model: None,
            playback_speed: 150,
            chimes: true,
            consent_reminder: false,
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
        // A file from before notes existed writes none, and never on its own.
        assert_eq!(settings.notes_setup(), NotesSetup::default());
    }

    #[test]
    fn the_notes_choice_becomes_a_provider() {
        let mut settings = Settings {
            notes: NotesChoice::Ollama,
            ..Settings::default()
        };
        // Ollama writes nothing until a model is chosen.
        assert_eq!(settings.notes_provider(), None);
        settings.ollama_model = Some("qwen3.5:2b".to_owned());
        let local = settings.notes_provider().unwrap();
        assert_eq!(
            local,
            Provider::Ollama {
                url: "http://localhost:11434".to_owned(),
                model: "qwen3.5:2b".to_owned(),
            }
        );
        assert!(local.stays_on_device());
        settings.notes = NotesChoice::Claude;
        settings.claude_model = Some("claude-sonnet-5-5".to_owned());
        assert_eq!(
            settings.notes_provider(),
            Some(Provider::Claude {
                model: Some("claude-sonnet-5-5".to_owned())
            })
        );
        settings.notes = NotesChoice::Codex;
        assert_eq!(
            settings.notes_provider(),
            Some(Provider::Codex { model: None })
        );
        settings.notes = NotesChoice::Off;
        assert_eq!(settings.notes_provider(), None);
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
