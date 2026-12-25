//! The user's settings (ARCHITECTURE D17), kept in `settings.json` in the
//! data folder.
//!
//! A missing file means the defaults. A missing field keeps its default and
//! an unknown one is ignored, so a file from an older or newer version still
//! loads. Saving writes a temporary file and renames it over the old one,
//! so a crash never leaves half a file.

use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Duration;

use global_hotkey::hotkey::HotKey;
use monday_core::calendar::{CalendarSource, url_host};
use monday_core::capture::cpal::CpalSource;
use monday_core::models::SpeechModel;
use monday_core::notes::{DEFAULT_OLLAMA_URL, Provider, TemplateId};
use monday_core::obsidian::{NamePattern, ObsidianSetup, VaultFolder, VaultName};

use monday_core::NotesSetup;
use serde::{Deserialize, Serialize};

use crate::modes::{DictationMode, LanguageModel, Modes, OldCleanup, Runner};

/// The recording shortcut until the user picks another.
pub const DEFAULT_HOTKEY: &str = "Ctrl+Alt+R";
/// The pause shortcut until the user picks another.
pub const DEFAULT_PAUSE_HOTKEY: &str = "Ctrl+Alt+P";
/// The mark-moment shortcut until the user picks another (#108).
pub const DEFAULT_MARK_HOTKEY: &str = "Ctrl+Alt+M";
/// The dictation shortcut until the user picks another.
pub const DEFAULT_DICTATE_HOTKEY: &str = "Ctrl+Alt+D";
/// The command-mode shortcut until the user picks another (#82): E for edit.
pub const DEFAULT_COMMAND_HOTKEY: &str = "Ctrl+Alt+E";
/// The paste-last shortcut until the user picks another: Win+Alt+V, beside
/// Windows' own Win+V for clipboard history. On a Mac that would be ⌥⌘V, which
/// moves files in the Finder, so there it goes with the other shortcuts.
pub const DEFAULT_PASTE_LAST_HOTKEY: &str = if cfg!(target_os = "macos") {
    "Ctrl+Alt+V"
} else {
    "Alt+Super+V"
};
/// The change-mode shortcut until the user picks another: S for switch.
pub const DEFAULT_CHANGE_MODE_HOTKEY: &str = "Ctrl+Alt+S";

/// Whether Monday registers its shortcuts itself. Wayland gives global
/// shortcuts only to the compositor, so on Linux the user binds keys there
/// to `monday toggle`, `monday pause`, `monday dictate`, `monday command`,
/// `monday change-mode`, `monday cancel` and `monday paste-last` instead, and the hotkey settings
/// are unused. Android has no global shortcuts.
pub const OWN_SHORTCUT: bool = cfg!(not(any(target_os = "linux", mobile)));

/// Whether this build is the mobile (Android) app.
pub const MOBILE: bool = cfg!(mobile);

/// Monday's global shortcuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    /// Starts and stops recording.
    Record,
    /// Pauses and resumes a recording (#15).
    Pause,
    /// Marks a moment in the active recording (#108).
    Mark,
    /// Dictates into any app: hold to talk, or tap to talk
    /// hands-free.
    Dictate,
    /// Pastes the last dictation again.
    PasteLast,
    /// Rewrites the selected text as a spoken instruction asks (#82).
    /// Held or tapped like [`Self::Dictate`].
    Command,
    /// Opens the list of dictation modes, then moves down it. Taken from
    /// other apps only while dictating.
    ChangeMode,
}

impl Shortcut {
    pub const ALL: [Self; 7] = [
        Self::Record,
        Self::Pause,
        Self::Mark,
        Self::Dictate,
        Self::PasteLast,
        Self::Command,
        Self::ChangeMode,
    ];

    pub fn default_keys(self) -> &'static str {
        match self {
            Self::Record => DEFAULT_HOTKEY,
            Self::Pause => DEFAULT_PAUSE_HOTKEY,
            Self::Mark => DEFAULT_MARK_HOTKEY,
            Self::Dictate => DEFAULT_DICTATE_HOTKEY,
            Self::PasteLast => DEFAULT_PASTE_LAST_HOTKEY,
            Self::Command => DEFAULT_COMMAND_HOTKEY,
            Self::ChangeMode => DEFAULT_CHANGE_MODE_HOTKEY,
        }
    }

    /// "recording shortcut" and the like, for messages.
    pub fn name(self) -> &'static str {
        match self {
            Self::Record => "recording shortcut",
            Self::Pause => "pause shortcut",
            Self::Mark => "mark moment shortcut",
            Self::Dictate => "dictation shortcut",
            Self::PasteLast => "paste-last shortcut",
            Self::Command => "command shortcut",
            Self::ChangeMode => "change-mode shortcut",
        }
    }
}

/// One value per [`Shortcut`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PerShortcut<T> {
    pub record: T,
    pub pause: T,
    pub mark: T,
    pub dictate: T,
    pub paste_last: T,
    pub command: T,
    pub change_mode: T,
}

impl<T> PerShortcut<T> {
    pub fn get(&self, which: Shortcut) -> &T {
        match which {
            Shortcut::Record => &self.record,
            Shortcut::Pause => &self.pause,
            Shortcut::Mark => &self.mark,
            Shortcut::Dictate => &self.dictate,
            Shortcut::PasteLast => &self.paste_last,
            Shortcut::Command => &self.command,
            Shortcut::ChangeMode => &self.change_mode,
        }
    }

    pub fn get_mut(&mut self, which: Shortcut) -> &mut T {
        match which {
            Shortcut::Record => &mut self.record,
            Shortcut::Pause => &mut self.pause,
            Shortcut::Mark => &mut self.mark,
            Shortcut::Dictate => &mut self.dictate,
            Shortcut::PasteLast => &mut self.paste_last,
            Shortcut::Command => &mut self.command,
            Shortcut::ChangeMode => &mut self.change_mode,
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

/// Where Monday reads calendar events from to name untitled meetings (#33).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub enum CalendarChoice {
    #[default]
    Off,
    /// A local `.ics` file on this machine.
    File,
    /// An HTTPS `.ics` subscription link stored in `calendar-links.json`.
    Url,
}

/// String wrapper whose `Debug` output is always `[redacted]`.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SecretUrl(pub String);

impl SecretUrl {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<String> for SecretUrl {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for SecretUrl {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

impl fmt::Debug for SecretUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}

/// How meeting notes go to Obsidian. Desktop only. Kept as typed, and
/// checked by [`ObsidianSettings::setup`] before it is saved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ObsidianSettings {
    pub on: bool,
    /// Empty: the vault open in Obsidian.
    pub vault: String,
    /// The folder in the vault for new notes.
    pub folder: String,
    /// How new notes are named, from `{date}`, `{time}` and `{title}`.
    pub name: String,
    /// One of the vault's templates for new notes, or none.
    pub template: Option<String>,
    /// Makes the note when a recording starts, if it has none.
    pub create_on_record: bool,
    /// Puts the transcript in the note, under the summary.
    pub include_transcript: bool,
}

impl Default for ObsidianSettings {
    fn default() -> Self {
        Self {
            on: false,
            vault: String::new(),
            folder: VaultFolder::DEFAULT.to_owned(),
            name: NamePattern::DEFAULT.to_owned(),
            template: None,
            create_on_record: false,
            include_transcript: true,
        }
    }
}

impl ObsidianSettings {
    /// The engine's setup, or why the folder or name cannot be used.
    pub fn setup(&self) -> Result<ObsidianSetup, String> {
        Ok(ObsidianSetup {
            program: PathBuf::from(ObsidianSetup::PROGRAM),
            vault: VaultName::new(&self.vault),
            folder: VaultFolder::parse(&self.folder)?,
            name: NamePattern::parse(&self.name)?,
            template: self
                .template
                .as_deref()
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(str::to_owned),
            create_on_record: self.create_on_record,
            include_transcript: self.include_transcript,
        })
    }
}

/// Temporary store for calendar subscription links, kept out of `settings.json`
/// until Monday has OS secret management (#33).
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CalendarLinks {
    pub url: Option<String>,
}

impl fmt::Debug for CalendarLinks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CalendarLinks")
            .field("url", &self.url.as_ref().map(|_| "[redacted]"))
            .finish()
    }
}

impl CalendarLinks {
    pub fn has_url(&self) -> bool {
        self.url.as_deref().is_some_and(|u| !u.trim().is_empty())
    }

    pub fn host(&self) -> Option<String> {
        self.url.as_deref().and_then(url_host)
    }

    /// Reads the temporary calendar links file. Any problem is returned beside
    /// empty links, so the app still starts.
    pub fn load(path: &Path) -> (Self, Option<String>) {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return (Self::default(), None);
            }
            Err(error) => {
                return (
                    Self::default(),
                    Some(format!("could not read calendar links: {error}")),
                );
            }
        };
        match serde_json::from_str(&text) {
            Ok(links) => (links, None),
            Err(error) => (
                Self::default(),
                Some(format!(
                    "calendar links file is damaged ({error}); ignoring it"
                )),
            ),
        }
    }

    /// Writes `calendar-links.json` atomically, or removes it when no link is saved.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if !self.has_url() {
            return match fs::remove_file(path) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(error),
            };
        }
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let json = serde_json::to_string_pretty(self).map_err(io::Error::other)?;
        let temporary = path.with_extension("json.tmp");
        let write_result = (|| -> io::Result<()> {
            let mut options = OpenOptions::new();
            options.write(true).create(true).truncate(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt as _;
                // Create with 0600 before writing secret bytes so other users
                // on the machine never see the link even briefly.
                options.mode(0o600);
            }
            let mut file = options.open(&temporary)?;
            file.write_all(json.as_bytes())?;
            file.sync_all()
        })();
        if let Err(error) = write_result {
            let _ = fs::remove_file(&temporary);
            return Err(error);
        }
        if let Err(error) = fs::rename(&temporary, path) {
            let _ = fs::remove_file(&temporary);
            return Err(error);
        }
        Ok(())
    }
}

/// Who wrote meeting notes, or rewrote text in command mode, in settings
/// files from before both took a [`LanguageModel`]. Read only to move it
/// over.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NotesChoice {
    #[default]
    Off,
    /// Ollama at the configured address.
    Ollama,
    /// The user's `claude` command. The transcript leaves the device.
    Claude,
    /// The user's `codex` command. The transcript leaves the device.
    Codex,
    /// The user's `agy` command. The transcript leaves the device, and `agy`
    /// keeps a copy of it on the computer.
    Gemini,
}

/// The keys that paste dictated text. A Mac has one set, ⌘V, so there all but
/// [`Self::CopyOnly`] mean that.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub enum PasteWith {
    #[default]
    CtrlV,
    /// Suits most terminals.
    CtrlShiftV,
    ShiftInsert,
    /// Leaves the text on the clipboard and presses nothing.
    CopyOnly,
}

/// A paste-key override for one application (#83).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct PasteApp {
    /// Executable name on Windows (such as `WindowsTerminal.exe`), the name
    /// in the Dock on macOS (such as `Terminal`), or Wayland `app_id` / X11 `WM_CLASS` on Linux (such as `Alacritty` or
    /// `org.wezfurlong.wezterm`).
    pub app: String,
    pub with: PasteWith,
}

/// Where the dictation overlay shows on the screen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub enum OverlayAt {
    #[default]
    Bottom,
    /// Suits chat apps and terminals, which type at the bottom.
    Top,
}

/// One preference edit, applied to the latest settings by the shell.
#[derive(Debug)]
pub enum SettingsChange {
    Mic(Option<String>),
    Output(Option<String>),
    Hotkey(Shortcut, String),
    ExportFolder(Option<PathBuf>),
    Calendar(CalendarChoice),
    CalendarFile(Option<PathBuf>),
    CalendarUrl(SecretUrl),
    Obsidian(ObsidianSettings),
    /// The language model that writes meeting notes; `None` writes none.
    NotesModel(Option<LanguageModel>),
    OllamaUrl(String),
    AutoNotes(bool),
    CommandModel(Option<LanguageModel>),
    NotesTemplate(TemplateId),
    /// In percent.
    PlaybackSpeed(u16),
    Chimes(bool),
    ConsentReminder(bool),
    CheckUpdates(bool),
    ReleaseWindowMemory(bool),
    PasteWith(PasteWith),
    SetPasteApp {
        app: String,
        with: PasteWith,
    },
    RemovePasteApp {
        app: String,
    },
    PasteSpace(bool),
    PasteEnter(bool),
    DictationOverlay(bool),
    OverlayAt(OverlayAt),
    /// Minutes; `None` keeps the model loaded.
    UnloadSpeechModel(Option<u16>),
    SpeechModel(SpeechModel),
    /// Switches to this speech model once its download finishes, keeping the
    /// currently installed model active meanwhile.
    SpeechModelWhenReady(SpeechModel),
    /// Internal: switches to `speech` only if it is still the pending download
    /// switch and installed, checked atomically inside `apply_settings`.
    ActivatePendingSpeech(SpeechModel),
    /// Adds a dictation mode, or changes the one with its id.
    SaveMode(DictationMode),
    DeleteMode(u32),
    /// Makes an app use a mode, and no other.
    GiveApp {
        app: String,
        mode: u32,
    },
    /// Makes an app use Everyday again.
    TakeApp {
        app: String,
    },
    KeepPickedMode(bool),
    RecordDictationInMeeting(bool),
    SetupCompleted(bool),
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
    /// The global shortcut that marks a moment during a recording (#108).
    pub mark_hotkey: String,
    /// The global shortcut that dictates into any app.
    pub dictate_hotkey: String,
    /// The global shortcut that pastes the last dictation again.
    pub paste_last_hotkey: String,
    /// The global shortcut that rewrites the selected text (#82).
    pub command_hotkey: String,
    /// The shortcut that changes the mode of a dictation.
    pub change_mode_hotkey: String,
    /// Legacy theme preference, preserved when saving existing settings.
    pub theme: ThemeMode,
    /// Where each meeting is saved as Markdown once it is ready, such as an
    /// Obsidian vault. `None` saves nothing.
    pub export_folder: Option<PathBuf>,
    /// Where calendar events come from to name untitled meetings (#33).
    pub calendar: CalendarChoice,
    /// Local `.ics` file used when `calendar` is `CalendarChoice::File`.
    pub calendar_file: Option<PathBuf>,
    /// Meeting notes in an Obsidian vault.
    pub obsidian: ObsidianSettings,
    /// Legacy field kept for loading older settings files; migrated into `notes_model`.
    #[serde(default, skip_serializing)]
    pub notes: NotesChoice,
    /// The language model that writes meeting notes (#31). `None` writes
    /// none. Only Ollama, Claude, Codex and Gemini write notes.
    #[serde(default)]
    pub notes_model: Option<LanguageModel>,
    /// Writes notes as soon as a meeting is ready, when Ollama on this
    /// device writes them.
    pub auto_notes: bool,
    /// The template for notes unless the user picks another for a meeting.
    /// Text, so a template this version does not know is kept.
    pub notes_template: String,
    /// Where Ollama listens. Defaults to localhost on desktop; `None` on
    /// mobile until the user sets one.
    pub ollama_url: Option<String>,
    /// Legacy fields kept for loading older settings files: the models
    /// that wrote notes for each provider. Migrated into `notes_model`, and
    /// `command_model` from `command_provider`.
    #[serde(default, skip_serializing)]
    pub ollama_model: Option<String>,
    #[serde(default, skip_serializing)]
    pub claude_model: Option<String>,
    #[serde(default, skip_serializing)]
    pub codex_model: Option<String>,
    #[serde(default, skip_serializing)]
    pub gemini_model: Option<String>,
    /// Legacy field kept for loading older settings files; migrated into `command_model`.
    #[serde(default, skip_serializing)]
    pub command_provider: NotesChoice,
    /// Language model or provider that rewrites selected text in command mode (#82).
    /// `None` turns command mode off.
    #[serde(default)]
    pub command_model: Option<LanguageModel>,
    /// How fast meetings play, in percent of how fast they were recorded.
    pub playback_speed: u16,
    /// Plays a short sound when a recording starts and when it stops (#18).
    pub chimes: bool,
    /// Reminds the user to tell people they are being recorded, when a
    /// recording starts (#18).
    pub consent_reminder: bool,
    /// Checks GitHub for a new version once a day (ARCHITECTURE D28).
    pub check_updates: bool,
    /// Destroys the main window's `WebView` when closed to the tray to free
    /// browser memory, recreating it on reopen (#21). Desktop only.
    pub release_window_memory: bool,
    /// How dictated text is pasted.
    pub paste_with: PasteWith,
    /// Per-application paste-key overrides (#83).
    pub paste_apps: Vec<PasteApp>,
    /// Adds a space after dictated text.
    pub paste_space: bool,
    /// Presses Enter after pasting dictated text.
    pub paste_enter: bool,
    /// Shows "Listening" and "Transcribing" while dictating. Problems
    /// show either way.
    pub dictation_overlay: bool,
    pub overlay_at: OverlayAt,
    /// Unloads dictation's speech model after this many minutes unused;
    /// `None` keeps it loaded.
    pub unload_speech_model: Option<u16>,
    /// The speech-to-text model, by id. Text, so a model this version does
    /// not know is kept.
    pub speech_model: String,
    /// The dictation modes. A file without them says how dictations were
    /// tidied before: see [`OldCleanup`].
    pub modes: Modes,
    /// Records dictation into the meeting's mic track (labeled as dictation)
    /// while a meeting records; `false` mutes the meeting's mic during dictation (#64).
    pub record_dictation_in_meeting: bool,
    /// Whether the first-run setup guide has been completed or skipped.
    /// Existing settings files that predate this field deserialize as `true`
    /// so upgrading users are not interrupted; a brand-new install starts `false`.
    #[serde(default = "default_true")]
    pub setup_completed: bool,
}

const fn default_true() -> bool {
    true
}

/// `T`, or its default if the value is not one this version knows.
pub fn or_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(T::deserialize(value).unwrap_or_default())
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mic: None,
            output: None,
            hotkey: DEFAULT_HOTKEY.to_owned(),
            pause_hotkey: DEFAULT_PAUSE_HOTKEY.to_owned(),
            mark_hotkey: DEFAULT_MARK_HOTKEY.to_owned(),
            dictate_hotkey: DEFAULT_DICTATE_HOTKEY.to_owned(),
            paste_last_hotkey: DEFAULT_PASTE_LAST_HOTKEY.to_owned(),
            command_hotkey: DEFAULT_COMMAND_HOTKEY.to_owned(),
            change_mode_hotkey: DEFAULT_CHANGE_MODE_HOTKEY.to_owned(),
            theme: ThemeMode::default(),
            export_folder: None,
            calendar: CalendarChoice::Off,
            calendar_file: None,
            obsidian: ObsidianSettings::default(),
            notes: NotesChoice::Off,
            notes_model: None,
            auto_notes: false,
            notes_template: TemplateId::default().to_string(),
            ollama_url: default_ollama_url(MOBILE),
            ollama_model: None,
            claude_model: None,
            codex_model: None,
            gemini_model: None,
            command_provider: NotesChoice::Off,
            command_model: None,
            playback_speed: 100,
            chimes: false,
            consent_reminder: true,
            check_updates: true,
            release_window_memory: false,
            paste_with: PasteWith::default(),
            paste_apps: Vec::new(),
            paste_space: true,
            paste_enter: false,
            dictation_overlay: true,
            overlay_at: OverlayAt::default(),
            // Unload the speech model after 5 minutes idle by default, matching
            // `CLEANER_IDLE` in `monday_core::dictation`, so Monday does not
            // hold ~680 MB of private RAM between bursts of dictation (#22).
            unload_speech_model: Some(5),
            speech_model: SpeechModel::default().id().to_owned(),
            modes: Modes::default(),
            record_dictation_in_meeting: false,
            setup_completed: false,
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
            Shortcut::Mark => &self.mark_hotkey,
            Shortcut::Dictate => &self.dictate_hotkey,
            Shortcut::PasteLast => &self.paste_last_hotkey,
            Shortcut::Command => &self.command_hotkey,
            Shortcut::ChangeMode => &self.change_mode_hotkey,
        }
    }

    pub fn hotkey_mut(&mut self, which: Shortcut) -> &mut String {
        match which {
            Shortcut::Record => &mut self.hotkey,
            Shortcut::Pause => &mut self.pause_hotkey,
            Shortcut::Mark => &mut self.mark_hotkey,
            Shortcut::Dictate => &mut self.dictate_hotkey,
            Shortcut::PasteLast => &mut self.paste_last_hotkey,
            Shortcut::Command => &mut self.command_hotkey,
            Shortcut::ChangeMode => &mut self.change_mode_hotkey,
        }
    }

    /// The speech model to run. One this version does not know is the default.
    pub fn speech_model(&self) -> SpeechModel {
        self.speech_model.parse().unwrap_or_default()
    }

    /// Adds or updates a per-app paste override. Blank names are ignored.
    pub fn set_paste_app(&mut self, app: &str, with: PasteWith) {
        let trimmed = app.trim();
        let key = normalize_app(trimmed);
        if key.is_empty() {
            return;
        }
        if let Some(existing) = self
            .paste_apps
            .iter_mut()
            .find(|entry| normalize_app(&entry.app) == key)
        {
            existing.with = with;
        } else {
            self.paste_apps.push(PasteApp {
                app: trimmed.to_owned(),
                with,
            });
        }
    }

    /// Removes the per-app paste override for `app`, if any.
    pub fn remove_paste_app(&mut self, app: &str) {
        let key = normalize_app(app);
        self.paste_apps
            .retain(|entry| normalize_app(&entry.app) != key);
    }

    /// How long dictation keeps its speech model unused; `None` keeps it.
    pub fn keep_speech_model(&self) -> Option<Duration> {
        self.unload_speech_model
            .map(|minutes| Duration::from_secs(u64::from(minutes) * 60))
    }

    /// The template for notes, or the general one if it is not known.
    pub fn notes_template(&self) -> TemplateId {
        self.notes_template.parse().unwrap_or_default()
    }

    /// How many times as fast as recorded meetings play, within what still
    /// sounds like speech.
    pub fn playback_speed(&self) -> f64 {
        f64::from(self.playback_speed.clamp(50, 300)) / 100.0
    }

    /// Where Ollama listens, if an address is set. Blank values count as unset.
    pub fn ollama_url(&self) -> Option<&str> {
        self.ollama_url
            .as_deref()
            .map(str::trim)
            .filter(|url| !url.is_empty())
    }

    /// The provider that writes notes with `language`. `None` for one that
    /// cannot write them: Monday's own models, or Ollama without an
    /// address or model.
    pub fn notes_provider(&self, language: &LanguageModel) -> Option<Provider> {
        let model = Some(language.model.trim().to_owned()).filter(|model| !model.is_empty());
        match language.runs_on {
            Runner::Ollama => Some(Provider::Ollama {
                url: self.ollama_url()?.to_owned(),
                model: model?,
            }),
            Runner::Claude => Some(Provider::Claude { model }),
            Runner::Codex => Some(Provider::Codex { model }),
            Runner::Gemini => Some(Provider::Gemini { model }),
            Runner::Device => None,
        }
    }

    /// What rewrites selected text in command mode, if enabled.
    pub fn command_writer(&self) -> Option<monday_core::dictation::Writer> {
        let language = self.command_model.as_ref()?;
        if language.runs_on == Runner::Ollama
            && (self.ollama_url().is_none() || language.model.trim().is_empty())
        {
            return None;
        }
        Some(self.writer(language))
    }

    /// Who receives selected text in command mode.
    pub fn command_recipient(&self) -> crate::dictation::Recipient {
        match self.command_writer() {
            Some(monday_core::dictation::Writer::Provider { provider, .. }) => {
                crate::dictation::Recipient::of(&provider)
            }
            Some(monday_core::dictation::Writer::Device(_)) | None => {
                crate::dictation::Recipient::ThisDevice
            }
        }
    }

    /// Who receives text sent to Ollama at its address.
    pub fn ollama_recipient(&self) -> crate::dictation::Recipient {
        let url = self.ollama_url().unwrap_or(DEFAULT_OLLAMA_URL).to_owned();
        crate::dictation::Recipient::of(&Provider::Ollama {
            url,
            model: String::new(),
        })
    }

    /// Who writes notes, and how without asking.
    pub fn notes_setup(&self) -> NotesSetup {
        NotesSetup {
            provider: self
                .notes_model
                .as_ref()
                .and_then(|language| self.notes_provider(language)),
            automatic: self.auto_notes,
            template: self.notes_template(),
        }
    }

    /// The active calendar source for the engine (#33). Desktop only for v1.
    pub fn calendar_source(&self, links: &CalendarLinks) -> CalendarSource {
        if MOBILE {
            return CalendarSource::Off;
        }
        match self.calendar {
            CalendarChoice::Off => CalendarSource::Off,
            CalendarChoice::File => self
                .calendar_file
                .clone()
                .map_or(CalendarSource::Off, CalendarSource::File),
            CalendarChoice::Url => links
                .url
                .as_deref()
                .map(str::trim)
                .filter(|u| !u.is_empty())
                .map_or(CalendarSource::Off, |u| CalendarSource::Url(u.to_owned())),
        }
    }

    /// The Obsidian setup for the engine: `None` when it is off, on Android,
    /// or (in a hand-edited file) not valid.
    pub fn obsidian_setup(&self) -> Option<ObsidianSetup> {
        if MOBILE || !self.obsidian.on {
            return None;
        }
        self.obsidian
            .setup()
            .map_err(|error| log::warn!("Obsidian settings: {error}"))
            .ok()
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
        match Self::parse(&text) {
            Ok(settings) => (settings, None),
            Err(error) => (
                Self::default(),
                Some(format!(
                    "settings file is damaged ({error}); using defaults"
                )),
            ),
        }
    }

    fn parse(text: &str) -> serde_json::Result<Self> {
        let value: serde_json::Value = serde_json::from_str(text)?;
        Self::parse_value(value)
    }

    pub(crate) fn parse_value(value: serde_json::Value) -> serde_json::Result<Self> {
        let old = value.get("modes").is_none().then(|| value.clone());
        let mut settings: Self = serde_json::from_value(value)?;
        if let Some(old) = old {
            settings.modes = serde_json::from_value::<OldCleanup>(old)?.into();
        }
        if settings.command_model.is_none() {
            settings.command_model = settings.legacy_language(settings.command_provider);
        }
        settings.command_provider = NotesChoice::Off;
        if settings.notes_model.is_none() {
            settings.notes_model = settings.legacy_language(settings.notes);
        }
        settings.notes = NotesChoice::Off;
        (
            settings.ollama_model,
            settings.claude_model,
            settings.codex_model,
            settings.gemini_model,
        ) = (None, None, None, None);
        Ok(settings)
    }

    /// The language model an old provider choice meant, with the model the
    /// settings named for that provider.
    fn legacy_language(&self, choice: NotesChoice) -> Option<LanguageModel> {
        let (runs_on, model) = match choice {
            NotesChoice::Off => return None,
            NotesChoice::Ollama => (Runner::Ollama, self.ollama_model.clone()?),
            NotesChoice::Claude => (
                Runner::Claude,
                self.claude_model.clone().unwrap_or_default(),
            ),
            NotesChoice::Codex => (Runner::Codex, self.codex_model.clone().unwrap_or_default()),
            NotesChoice::Gemini => (
                Runner::Gemini,
                self.gemini_model.clone().unwrap_or_default(),
            ),
        };
        Some(LanguageModel {
            runs_on,
            model,
            thinking: None,
        })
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

/// Canonical key for comparing application names across case and common
/// platform suffixes (`.exe` on Windows, `.desktop` on Linux).
pub fn normalize_app(name: &str) -> String {
    let lower = name.trim().to_ascii_lowercase();
    lower
        .strip_suffix(".exe")
        .or_else(|| lower.strip_suffix(".desktop"))
        .unwrap_or(&lower)
        .to_owned()
}

/// The entry for `app` in a list of things the user set for some apps, or
/// `None` if `app` is unknown or not in it.
///
/// Matches case-insensitively and ignores `.exe` / `.desktop` suffixes. If no
/// exact match exists and `app` is a reverse-DNS Wayland `app_id` (such as
/// `org.wezfurlong.wezterm`), an entry without dots matches its last segment
/// (`wezterm`).
pub fn app_entry<'a, T>(
    entries: &'a [T],
    app: Option<&str>,
    name: impl Fn(&T) -> &str,
) -> Option<&'a T> {
    let detected = app.map(normalize_app).filter(|name| !name.is_empty())?;
    let find = |wanted: &str| {
        entries
            .iter()
            .find(|entry| normalize_app(name(entry)) == wanted)
    };
    find(&detected).or_else(|| {
        // A tail has no dots, so it only matches an entry without any.
        let (_, tail) = detected.rsplit_once('.')?;
        (!tail.is_empty()).then(|| find(tail)).flatten()
    })
}

/// The paste key for `app`: its own in `overrides`, or `default`.
pub fn paste_with_for_app(
    overrides: &[PasteApp],
    app: Option<&str>,
    default: PasteWith,
) -> PasteWith {
    app_entry(overrides, app, |entry| &entry.app).map_or(default, |entry| entry.with)
}

/// The default Ollama address for a platform: localhost on desktop, none on
/// mobile (where no Ollama runs on the device).
pub fn default_ollama_url(mobile: bool) -> Option<String> {
    (!mobile).then(|| DEFAULT_OLLAMA_URL.to_owned())
}

/// Cleans up a user-entered Ollama address. Blank goes back to the platform
/// default (`DEFAULT_OLLAMA_URL` on desktop, `None` on mobile), and a bare
/// host gets `http://` so the client can connect.
pub fn normalize_ollama_url(raw: &str, mobile: bool) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        default_ollama_url(mobile)
    } else if trimmed.contains("://") {
        Some(trimmed.to_owned())
    } else {
        Some(format!("http://{trimmed}"))
    }
}

/// Where the settings live in a data folder.
pub fn path(data_root: &Path) -> PathBuf {
    data_root.join("settings.json")
}

/// Where calendar subscription links live, separate from `settings.json` (#33).
pub fn calendar_links_path(data_root: &Path) -> PathBuf {
    data_root.join("calendar-links.json")
}

/// Parses a shortcut such as "Ctrl+Alt+R" for registration.
pub fn parse_hotkey(text: &str) -> Result<HotKey, String> {
    HotKey::from_str(text).map_err(|error| error.to_string())
}

/// Validates that `text` is a usable global shortcut (includes Ctrl, Alt, or
/// Super so a bare key or Shift+key cannot steal normal typing, per D17).
pub fn validate_shortcut(text: &str) -> Result<HotKey, String> {
    use global_hotkey::hotkey::Modifiers;
    let key = parse_hotkey(text)?;
    let required = Modifiers::CONTROL | Modifiers::ALT | Modifiers::META;
    if !key.mods.intersects(required) {
        return Err("shortcut must include Ctrl, Alt or the Windows key".into());
    }
    Ok(key)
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
/// `key` is the key's name in any case, such as "R", "F5" or "Space".
///
/// A shortcut needs Ctrl, Alt or the Windows or Command key: a global shortcut takes
/// the key away from every other app, so a bare letter (or Shift plus one)
/// would stop the user typing it.
pub fn shortcut(held: Held, key: &str) -> Result<String, String> {
    if !(held.control || held.alt || held.platform) {
        let advice = if cfg!(target_os = "macos") {
            "Hold Control, Option or Command with the key."
        } else {
            "Hold Ctrl, Alt or the Windows key with the key."
        };
        return Err(advice.to_owned());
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
    use monday_core::cleanup::{Style, Styling, Task};
    use monday_core::dictation::{Recipe, Writer, Writing};
    use monday_core::models::CleanupModel;
    use monday_core::notes::Thinking;

    use super::*;
    use crate::modes::{AppMode, LanguageModel, Runner, Way};

    #[test]
    fn missing_and_damaged_files_give_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let file = path(dir.path());
        let (settings, problem) = Settings::load(&file);
        assert_eq!(settings, Settings::default());
        assert_eq!(problem, None);

        fs::write(&file, "{ not json").unwrap();
        let (settings, problem) = Settings::load(&file);
        assert_eq!(settings, Settings::default());
        assert!(problem.unwrap().contains("damaged"));
    }

    #[test]
    fn an_unknown_model_runs_the_default_but_is_kept() {
        let settings: Settings = serde_json::from_str(r#"{"speech_model": "whisper-9"}"#).unwrap();
        assert_eq!(settings.speech_model(), SpeechModel::ParakeetUltra);
        assert_eq!(settings.speech_model, "whisper-9");
        let chosen: Settings = serde_json::from_str(r#"{"speech_model": "parakeet-v2"}"#).unwrap();
        assert_eq!(chosen.speech_model(), SpeechModel::ParakeetV2);
    }

    #[test]
    fn a_file_from_before_modes_dictates_as_it_did() {
        let dir = tempfile::tempdir().unwrap();
        let file = path(dir.path());
        let load = |text: &str| {
            fs::write(&file, text).unwrap();
            let (settings, problem) = Settings::load(&file);
            assert_eq!(problem, None);
            settings
        };
        let recipe = |settings: &Settings| settings.recipe(settings.modes.of_app(None));
        let settings = load(
            r#"{"cleanup": true, "cleanup_model": "qwen2b", "cleanup_style": {"styling": "casual"}}"#,
        );
        let style = Style {
            styling: Styling::Casual,
            ..Style::default()
        };
        assert_eq!(
            recipe(&settings),
            Recipe {
                speech: SpeechModel::default(),
                writing: Some(Writing {
                    task: Task::Tidy(style),
                    writer: Writer::Device(CleanupModel::Qwen2b),
                }),
            }
        );
        settings.save(&file).unwrap();
        assert_eq!(Settings::load(&file).0, settings, "read once");

        // Off, the words stay as heard, and the style waits.
        let off = load(r#"{"cleanup": false, "cleanup_style": {"styling": "casual"}}"#);
        assert_eq!(recipe(&off), Recipe::exact(SpeechModel::default()));
        assert_eq!(off.modes.everyday.style, style);
        let unknown = load(r#"{"cleanup": true, "cleanup_style": {"styling": "pirate"}}"#);
        assert_eq!(unknown.modes.everyday.style, Style::default());
    }

    #[test]
    fn a_mode_from_a_later_version_still_loads() {
        let settings: Settings = serde_json::from_str(
            r#"{"modes": {"others": [{"id": 4, "name": "Verse", "way": "rhyme",
                "language": {"runsOn": "mainframe", "model": "s9", "thinking": "deep"}}]}}"#,
        )
        .unwrap();
        let verse = settings.modes.get(4);
        assert_eq!(verse.name, "Verse");
        assert_eq!(verse.way, Way::Exact);
        assert_eq!(verse.language.model, "s9", "kept as text");
    }

    #[test]
    fn command_mode_is_off_until_a_model_is_chosen() {
        let mut settings = Settings::default();
        assert_eq!(settings.command_writer(), None);
        assert_eq!(settings.hotkey(Shortcut::Command), "Ctrl+Alt+E");
        settings.command_model = Some(LanguageModel {
            runs_on: Runner::Codex,
            model: String::new(),
            thinking: None,
        });
        assert_eq!(
            settings.command_writer(),
            Some(Writer::Provider {
                provider: Provider::Codex { model: None },
                thinking: None,
            })
        );
        assert_eq!(
            settings.command_recipient(),
            crate::dictation::Recipient::OpenAi
        );

        // On-device instruction-following model stays on this device.
        settings.command_model = Some(LanguageModel {
            runs_on: Runner::Device,
            model: CleanupModel::Qwen4b.id().into(),
            thinking: None,
        });
        assert_eq!(
            settings.command_writer(),
            Some(Writer::Device(CleanupModel::Qwen4b))
        );
        assert_eq!(
            settings.command_recipient(),
            crate::dictation::Recipient::ThisDevice
        );

        // Ollama needs a model name and uses the configured server URL.
        settings.command_model = Some(LanguageModel {
            runs_on: Runner::Ollama,
            model: String::new(),
            thinking: None,
        });
        assert_eq!(settings.command_writer(), None);
        settings.command_model = Some(LanguageModel {
            runs_on: Runner::Ollama,
            model: "qwen3:4b".into(),
            thinking: None,
        });
        assert!(settings.command_writer().is_some());
        assert_eq!(
            settings.command_recipient(),
            crate::dictation::Recipient::ThisDevice
        );
        settings.ollama_url = Some("http://192.168.1.5:11434".into());
        assert_eq!(
            settings.command_recipient(),
            crate::dictation::Recipient::AnotherComputer
        );
    }

    #[test]
    fn gemini_writes_notes_through_google_and_never_without_asking() {
        let settings = Settings {
            notes_model: Some(LanguageModel {
                runs_on: Runner::Gemini,
                model: "gemini-helium-low".to_owned(),
                thinking: None,
            }),
            auto_notes: true,
            ..Settings::default()
        };
        let setup = settings.notes_setup();
        let provider = setup.provider.expect("Gemini needs no setup");
        assert_eq!(
            provider,
            Provider::Gemini {
                model: Some("gemini-helium-low".to_owned())
            }
        );
        assert_eq!(provider.kind().company(), Some("Google"));
        // The engine writes automatic notes only with a provider that keeps the
        // transcript on the device.
        assert!(setup.automatic && !provider.stays_on_device());
    }

    #[test]
    #[expect(clippy::too_many_lines, reason = "it sets every setting")]
    fn settings_round_trip_through_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = path(&dir.path().join("new folder"));
        let settings = Settings {
            mic: Some("Microphone (USB \"Pro\")".to_owned()),
            output: Some("Speakers".to_owned()),
            hotkey: "Ctrl+Shift+F9".to_owned(),
            pause_hotkey: "Alt+Super+P".to_owned(),
            mark_hotkey: "Alt+Super+M".to_owned(),
            dictate_hotkey: "Ctrl+Super+D".to_owned(),
            paste_last_hotkey: "Ctrl+Super+L".to_owned(),
            command_hotkey: "Ctrl+Super+E".to_owned(),
            change_mode_hotkey: "Ctrl+Super+S".to_owned(),
            theme: ThemeMode::Light,
            export_folder: Some(PathBuf::from("Notes/Meetings")),
            calendar: CalendarChoice::File,
            calendar_file: Some(PathBuf::from("work.ics")),
            obsidian: ObsidianSettings {
                on: true,
                vault: "Work".into(),
                folder: "meetings".into(),
                name: "{date} {title}".into(),
                template: Some("Meeting".into()),
                create_on_record: true,
                include_transcript: false,
            },
            notes: NotesChoice::Off,
            notes_model: Some(LanguageModel {
                runs_on: Runner::Gemini,
                model: "gemini-helium-low".to_owned(),
                thinking: None,
            }),
            auto_notes: true,
            notes_template: "standup".to_owned(),
            ollama_url: Some("http://127.0.0.1:9999".to_owned()),
            ollama_model: None,
            claude_model: None,
            codex_model: None,
            gemini_model: None,
            command_provider: NotesChoice::Off,
            command_model: Some(LanguageModel {
                runs_on: Runner::Claude,
                model: "claude-sonnet-5-5".into(),
                thinking: None,
            }),
            playback_speed: 150,

            chimes: true,
            consent_reminder: false,
            check_updates: false,
            release_window_memory: true,
            paste_with: PasteWith::CtrlShiftV,
            paste_apps: vec![
                PasteApp {
                    app: "WindowsTerminal.exe".to_owned(),
                    with: PasteWith::CtrlShiftV,
                },
                PasteApp {
                    app: "Code.exe".to_owned(),
                    with: PasteWith::CtrlV,
                },
            ],
            paste_space: false,
            paste_enter: true,
            dictation_overlay: false,
            overlay_at: OverlayAt::Top,
            unload_speech_model: Some(30),
            speech_model: "orukeet".to_owned(),
            modes: Modes {
                others: vec![DictationMode {
                    id: 3,
                    name: "Chat".into(),
                    way: Way::Instructions,
                    instructions: "Write one to-do.".into(),
                    voice: Some("orukeet".into()),
                    language: LanguageModel {
                        runs_on: Runner::Codex,
                        model: "gpt-6-luna".into(),
                        thinking: Some(Thinking::Low),
                    },
                    ..DictationMode::default()
                }],
                apps: vec![AppMode {
                    app: "Slack.exe".into(),
                    mode: 3,
                }],
                keep_picked: true,
                ..Modes::default()
            },
            record_dictation_in_meeting: true,
            setup_completed: true,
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
    fn obsidian_settings_from_before_the_transcript_toggle_keep_the_transcript() {
        let dir = tempfile::tempdir().unwrap();
        let file = path(dir.path());
        fs::write(&file, r#"{ "obsidian": { "on": true, "vault": "Work" } }"#).unwrap();
        let (settings, problem) = Settings::load(&file);
        assert_eq!(problem, None);
        assert!(settings.obsidian.setup().unwrap().include_transcript);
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
        assert_eq!(settings.export_folder, None);
        // A file from before sounds existed stays quiet but reminds.
        assert!(!settings.chimes);
        assert!(settings.consent_reminder);
        // One from before updates existed checks for them.
        assert!(settings.check_updates);
        // One from before the performance toggle existed keeps hide-on-close.
        assert!(!settings.release_window_memory);
        // A file from before notes existed writes none, and never on its own.
        assert_eq!(settings.notes_setup(), NotesSetup::default());
        // One from before dictation pastes with Ctrl+V, adds a space, shows
        // the overlay and unloads the speech model after 5 minutes idle.
        assert_eq!(settings.hotkey(Shortcut::Dictate), DEFAULT_DICTATE_HOTKEY);
        assert_eq!(settings.paste_with, PasteWith::CtrlV);
        assert!(settings.paste_apps.is_empty());
        assert!(settings.paste_space && !settings.paste_enter);
        assert!(settings.dictation_overlay);
        assert_eq!(settings.keep_speech_model(), Some(Duration::from_mins(5)));

        // An explicit `null` ("Always") in settings.json overrides the 5-minute default.
        fs::write(&file, r#"{ "unload_speech_model": null }"#).unwrap();
        assert_eq!(Settings::load(&file).0.keep_speech_model(), None);

        // Notes configured by another app build are honoured with default template.
        let json = r#"{ "notes": "ollama", "auto_notes": true, "ollama_model": "qwen3.5:2b" }"#;
        fs::write(&file, json).unwrap();
        let setup = Settings::load(&file).0.notes_setup();
        assert!(setup.automatic);
        assert_eq!(setup.template, TemplateId::default());
        assert!(setup.provider.unwrap().stays_on_device());
    }

    #[test]
    fn an_old_notes_provider_becomes_the_meetings_language_model() {
        let dir = tempfile::tempdir().unwrap();
        let file = path(dir.path());
        let language = |json: &str| {
            fs::write(&file, json).unwrap();
            let (settings, problem) = Settings::load(&file);
            assert_eq!(problem, None);
            settings.notes_model
        };
        let model = |runs_on, model: &str| {
            Some(LanguageModel {
                runs_on,
                model: model.to_owned(),
                thinking: None,
            })
        };
        assert_eq!(
            language(r#"{ "notes": "ollama", "ollama_model": "qwen3.5:2b" }"#),
            model(Runner::Ollama, "qwen3.5:2b")
        );
        assert_eq!(
            language(r#"{ "notes": "claude", "claude_model": "claude-sonnet-5-5" }"#),
            model(Runner::Claude, "claude-sonnet-5-5")
        );
        assert_eq!(
            language(r#"{ "notes": "gemini", "gemini_model": "gemini-helium-low" }"#),
            model(Runner::Gemini, "gemini-helium-low")
        );
        // No model named: the command picks its own.
        assert_eq!(
            language(r#"{ "notes": "codex" }"#),
            model(Runner::Codex, "")
        );
        // Ollama without a model wrote nothing, and still writes nothing.
        assert_eq!(language(r#"{ "notes": "ollama" }"#), None);
        assert_eq!(
            language(r#"{ "notes": "off", "ollama_model": "qwen3.5:2b" }"#),
            None
        );

        // Saved again, only the new field is written.
        language(r#"{ "notes": "claude", "claude_model": "claude-sonnet-5-5" }"#);
        let (settings, _) = Settings::load(&file);
        settings.save(&file).unwrap();
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains("notes_model"), "{text}");
        assert!(!text.contains("claude_model"), "{text}");
        assert_eq!(Settings::load(&file).0, settings);
    }

    #[test]
    fn an_unknown_template_is_the_general_one_and_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let file = path(dir.path());
        fs::write(&file, r#"{ "notes_template": "from-the-future" }"#).unwrap();
        let (settings, problem) = Settings::load(&file);
        assert_eq!(problem, None);
        assert_eq!(settings.notes_setup().template, TemplateId::default());
        settings.save(&file).unwrap();
        assert_eq!(Settings::load(&file).0, settings);
    }

    #[test]
    fn the_default_hotkeys_parse() {
        for which in Shortcut::ALL {
            assert!(parse_hotkey(which.default_keys()).is_ok());
        }
        let defaults = Shortcut::ALL.map(Shortcut::default_keys);
        assert!(!defaults[1..].contains(&defaults[0]) && defaults[1] != defaults[2]);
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

    #[test]
    fn ollama_urls_are_normalised() {
        assert_eq!(
            normalize_ollama_url("", false),
            Some(DEFAULT_OLLAMA_URL.to_owned())
        );
        assert_eq!(
            normalize_ollama_url("   ", false),
            Some(DEFAULT_OLLAMA_URL.to_owned())
        );
        assert_eq!(normalize_ollama_url("", true), None);
        assert_eq!(normalize_ollama_url("   ", true), None);
        for mobile in [false, true] {
            assert_eq!(
                normalize_ollama_url(" 192.168.1.10:11434 ", mobile),
                Some("http://192.168.1.10:11434".to_owned())
            );
            assert_eq!(
                normalize_ollama_url("https://ollama.example.ts.net", mobile),
                Some("https://ollama.example.ts.net".to_owned())
            );
        }
    }

    #[test]
    fn ollama_notes_stay_off_without_an_address() {
        let mut settings = Settings {
            notes_model: Some(LanguageModel {
                runs_on: Runner::Ollama,
                model: "qwen3.5:2b".to_owned(),
                thinking: None,
            }),
            ollama_url: None,
            ..Settings::default()
        };
        assert_eq!(settings.ollama_url(), None);
        assert_eq!(settings.notes_setup().provider, None);

        // A blank string from a hand-edited file also counts as unset.
        settings.ollama_url = Some("   ".to_owned());
        assert_eq!(settings.ollama_url(), None);
        assert_eq!(settings.notes_setup().provider, None);

        settings.ollama_url = Some("http://100.64.0.5:11434".to_owned());
        assert_eq!(
            settings.notes_setup().provider,
            Some(Provider::Ollama {
                url: "http://100.64.0.5:11434".to_owned(),
                model: "qwen3.5:2b".to_owned(),
            })
        );
    }

    #[test]
    fn exact_paste_override_wins_over_a_short_name_in_either_order() {
        let mut settings = Settings::default();
        settings.set_paste_app("wezterm", PasteWith::CtrlShiftV);
        settings.set_paste_app("org.wezfurlong.wezterm", PasteWith::CopyOnly);
        for _ in 0..2 {
            assert_eq!(
                paste_with_for_app(
                    &settings.paste_apps,
                    Some("ORG.WEZFURLONG.WEZTERM.desktop"),
                    PasteWith::CtrlV
                ),
                PasteWith::CopyOnly
            );
            assert_eq!(
                paste_with_for_app(
                    &settings.paste_apps,
                    Some("com.other.wezterm"),
                    PasteWith::CtrlV
                ),
                PasteWith::CtrlShiftV
            );
            // Partial names and missing destinations use the global choice.
            for app in [Some("wezterm-helper"), Some(""), None] {
                assert_eq!(
                    paste_with_for_app(&settings.paste_apps, app, PasteWith::ShiftInsert),
                    PasteWith::ShiftInsert
                );
            }
            settings.paste_apps.reverse();
        }
        settings.remove_paste_app("wezterm");
        // A fully qualified override must not match another app with
        // the same tail.
        assert_eq!(
            paste_with_for_app(
                &settings.paste_apps,
                Some("com.other.wezterm"),
                PasteWith::CtrlV
            ),
            PasteWith::CtrlV
        );
    }

    #[test]
    fn per_app_paste_overrides_match_and_update() {
        let mut settings = Settings::default();
        settings.set_paste_app("  ", PasteWith::CtrlShiftV);
        settings.set_paste_app(".exe", PasteWith::CtrlShiftV);
        assert!(settings.paste_apps.is_empty());

        settings.set_paste_app(" WindowsTerminal.exe ", PasteWith::CtrlShiftV);
        settings.set_paste_app("wezterm", PasteWith::ShiftInsert);
        settings.set_paste_app("org.gnome.Terminal", PasteWith::CopyOnly);
        assert_eq!(settings.paste_apps.len(), 3);
        assert_eq!(settings.paste_apps[0].app, "WindowsTerminal.exe");

        // Exact match, case-insensitive, ignoring .exe.
        assert_eq!(
            paste_with_for_app(
                &settings.paste_apps,
                Some("windowsterminal"),
                PasteWith::CtrlV
            ),
            PasteWith::CtrlShiftV
        );
        assert_eq!(
            paste_with_for_app(
                &settings.paste_apps,
                Some("WindowsTerminal.EXE"),
                PasteWith::CtrlV
            ),
            PasteWith::CtrlShiftV
        );
        // Reverse-DNS Wayland app_id matches tail when no exact match exists.
        assert_eq!(
            paste_with_for_app(
                &settings.paste_apps,
                Some("org.wezfurlong.wezterm"),
                PasteWith::CtrlV
            ),
            PasteWith::ShiftInsert
        );
        // Exact reverse-DNS match works (and ignores .desktop suffix).
        assert_eq!(
            paste_with_for_app(
                &settings.paste_apps,
                Some("org.gnome.Terminal.desktop"),
                PasteWith::CtrlV
            ),
            PasteWith::CopyOnly
        );
        // Unmatched or unknown app falls back to the global setting.
        assert_eq!(
            paste_with_for_app(&settings.paste_apps, Some("notepad.exe"), PasteWith::CtrlV),
            PasteWith::CtrlV
        );
        assert_eq!(
            paste_with_for_app(&settings.paste_apps, None, PasteWith::CtrlV),
            PasteWith::CtrlV
        );

        // Updating an existing app (even with different casing / suffix) replaces in place.
        settings.set_paste_app("windowsterminal", PasteWith::CopyOnly);
        assert_eq!(settings.paste_apps.len(), 3);
        assert_eq!(settings.paste_apps[0].app, "WindowsTerminal.exe");
        assert_eq!(settings.paste_apps[0].with, PasteWith::CopyOnly);

        // Removing matches normalized name.
        settings.remove_paste_app("windowsterminal");
        assert_eq!(settings.paste_apps.len(), 2);
        assert_eq!(
            paste_with_for_app(
                &settings.paste_apps,
                Some("WindowsTerminal.exe"),
                PasteWith::CtrlV
            ),
            PasteWith::CtrlV
        );
    }

    #[test]
    fn calendar_links_stay_separate_and_redacted() {
        let dir = tempfile::tempdir().unwrap();
        let settings_file = path(dir.path());
        let links_file = calendar_links_path(dir.path());
        let secret = "https://calendar.example.com/private/secret-token.ics";

        let links = CalendarLinks {
            url: Some(secret.to_owned()),
        };
        assert!(!format!("{links:?}").contains("secret-token"));
        assert_eq!(links.host().as_deref(), Some("calendar.example.com"));
        links.save(&links_file).unwrap();

        let settings = Settings {
            calendar: CalendarChoice::Url,
            ..Settings::default()
        };
        settings.save(&settings_file).unwrap();

        let settings_json = fs::read_to_string(&settings_file).unwrap();
        assert!(!settings_json.contains("secret-token"));
        assert!(!settings_json.contains("calendar.example.com"));

        let (loaded, problem) = CalendarLinks::load(&links_file);
        assert_eq!(problem, None);
        assert_eq!(loaded, links);

        CalendarLinks::default().save(&links_file).unwrap();
        assert!(!links_file.exists());

        let change = SettingsChange::CalendarUrl(secret.into());
        assert!(!format!("{change:?}").contains("secret-token"));
        assert!(format!("{change:?}").contains("[redacted]"));

        let view = crate::views::SettingChange::CalendarUrl { url: secret.into() };
        assert!(!format!("{view:?}").contains("secret-token"));
        assert!(format!("{view:?}").contains("[redacted]"));
    }

    #[test]
    fn setup_completed_is_false_only_on_fresh_install() {
        let dir = tempfile::tempdir().unwrap();
        let file = path(dir.path());

        let (fresh, problem) = Settings::load(&file);
        assert_eq!(problem, None);
        assert!(!fresh.setup_completed);

        // An existing settings.json written before `setup_completed` existed
        // migrates as already set up so upgrades do not interrupt users.
        fs::write(&file, r#"{"chimes": true}"#).unwrap();
        let (existing, problem) = Settings::load(&file);
        assert_eq!(problem, None);
        assert!(existing.setup_completed);

        // An explicit `false` is respected.
        fs::write(&file, r#"{"setup_completed": false}"#).unwrap();
        let (explicit, problem) = Settings::load(&file);
        assert_eq!(problem, None);
        assert!(!explicit.setup_completed);
    }
}
