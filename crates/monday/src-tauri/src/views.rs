//! What the window is told, as plain data. `cargo test` writes the matching
//! TypeScript types to `src/bindings.ts`.
//!
//! Times are milliseconds. Ids are SQLite row ids, far below the 2^53 that
//! JavaScript numbers hold exactly.

use std::collections::BTreeMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::dictation::{Dictated, LiveDictation, Pill, Recipient};
use crate::hotkeys::ShortcutsMode;
use crate::library;
use crate::modes::{DictationMode, LanguageModel, Runner, Way, Why};
use crate::settings::{
    self, CalendarChoice, OverlayAt, PasteApp, PasteWith, SecretUrl, SettingsChange, Shortcut,
};
pub use crate::settings_bundle::ImportStrategy;
use crate::state::AppState;
use crate::updates::{self, UpdateStatus};
use monday_core::audio::opus_file;
use monday_core::capture::{cpal, mic_test};
#[cfg(test)]
use monday_core::cleanup;
use monday_core::meeting::{self, Voice};
use monday_core::models;
use monday_core::notes::harness::{self, Harness};
use monday_core::notes::{self, TemplateId};
use monday_core::obsidian;
use monday_core::transcript::{self, Row};
use serde::{Deserialize, Serialize};
#[cfg(test)]
use ts_rs::TS;

mod people;
mod search;
mod words;
pub use people::{People, PersonMeetingView};
pub use search::Found;
pub use words::{HeardPreview, WordKind, WordRule};

/// Everything but transcripts, sent on every change.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct Overview {
    /// Grows with every overview.
    pub seq: u32,
    /// Grows when a stored meeting changes.
    pub revision: u32,
    /// The meeting on screen.
    #[cfg_attr(test, ts(type = "number | null"))]
    pub shown: Option<u64>,
    /// Newest first.
    pub meetings: Vec<MeetingItem>,
    /// Every tag in use, sorted without case.
    pub tags: Vec<Tag>,
    /// A recording is on its way: its chime is playing, or its devices are
    /// opening.
    pub starting: bool,
    pub recording: Option<Recording>,
    pub processing: Vec<Processing>,
    /// Ready meetings being transcribed or having speakers found again.
    pub redoing: Vec<Redoing>,
    pub import: Option<Import>,
    pub models: Models,
    /// Newest first.
    pub problems: Vec<String>,
    /// The latest capture notice, such as a device switch.
    pub notice: Option<String>,
    /// The meeting being listened to.
    pub playhead: Option<Playhead>,
    pub settings: Settings,
    #[cfg_attr(test, ts(type = "number[]"))]
    pub writing_notes: Vec<u64>,
    pub notes_failure: Option<NotesFailure>,
    /// Recent dictations, newest first. Kept in memory only.
    pub dictations: Vec<Dictated>,
    /// The dictation or command under way.
    pub dictating: Option<LiveDictation>,
    /// Show the first-run setup guide.
    pub show_welcome: bool,
    /// Setup guide is open in non-destructive preview mode (`--welcome-preview`).
    pub welcome_preview: bool,
    pub update: Update,
}

/// A newer version of Monday (ARCHITECTURE D28).
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct Update {
    /// This copy's version.
    pub version: String,
    /// An installed copy, which can replace itself: the Windows
    /// installer's or the `AppImage`.
    pub supported: bool,
    pub status: UpdateStatus,
    pub banner: bool,
    /// Nothing is recording or busy, so Monday may restart to install.
    pub can_restart: bool,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct MeetingItem {
    #[cfg_attr(test, ts(type = "number"))]
    pub id: u64,
    pub title: String,
    /// Since 1970, UTC.
    #[cfg_attr(test, ts(type = "number"))]
    pub started_at: u64,
    /// Wall-clock length, pauses included. `null` until it has ended.
    #[cfg_attr(test, ts(type = "number | null"))]
    pub length: Option<u64>,
    pub state: MeetingState,
    /// Sorted without case.
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct Tag {
    pub name: String,
    /// How many meetings have it.
    pub count: u32,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub enum MeetingState {
    Recording,
    Interrupted,
    Processing,
    Ready,
    Failed { error: String },
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct Recording {
    #[cfg_attr(test, ts(type = "number"))]
    pub meeting: u64,
    pub paused: bool,
    /// Time recorded when this was sent, pauses excluded.
    #[cfg_attr(test, ts(type = "number"))]
    pub recorded: u64,
    /// Shows "Let people know you're recording" (#18).
    pub remind: bool,
    /// Calendar event occurrence id if this recording was started from the calendar.
    pub calendar_event_id: Option<String>,
}

/// Where the player is in a meeting. While it plays, `playhead` events say
/// where it has got to.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct Playhead {
    #[cfg_attr(test, ts(type = "number"))]
    pub meeting: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub at: u64,
    /// False while paused.
    pub playing: bool,
    pub example: Option<PlayingExample>,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct PlayingExample {
    #[cfg_attr(test, ts(type = "number"))]
    pub speaker: u64,
    pub clip: SpeakerExample,
    #[cfg_attr(test, ts(type = "number | null"))]
    #[serde(rename = "returnTo")]
    pub return_to: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct Processing {
    #[cfg_attr(test, ts(type = "number"))]
    pub meeting: u64,
    /// From 0 to 1.
    pub progress: f32,
}

/// What a ready meeting has done again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "lowercase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub enum Redo {
    /// Transcribed again, keeping the speakers.
    Transcript,
    /// Speakers found again, keeping the text.
    Speakers,
}

impl From<monday_core::redo::Redo> for Redo {
    fn from(redo: monday_core::redo::Redo) -> Self {
        match redo {
            monday_core::redo::Redo::Transcript => Self::Transcript,
            monday_core::redo::Redo::Speakers => Self::Speakers,
        }
    }
}

impl From<Redo> for monday_core::redo::Redo {
    fn from(redo: Redo) -> Self {
        match redo {
            Redo::Transcript => Self::Transcript,
            Redo::Speakers => Self::Speakers,
        }
    }
}

/// A ready meeting having part of its processing done again.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct Redoing {
    #[cfg_attr(test, ts(type = "number"))]
    pub meeting: u64,
    pub redo: Redo,
    /// From 0 to 1.
    pub progress: f32,
}

impl From<&crate::state::Redoing> for Redoing {
    fn from(redoing: &crate::state::Redoing) -> Self {
        Self {
            meeting: redoing.meeting.get(),
            redo: redoing.redo.into(),
            progress: redoing.progress,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct Import {
    pub name: String,
    pub state: ImportState,
}

/// Percentages describe the current stage, never the whole import.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub enum ImportState {
    Transcribing {
        progress: f32,
    },
    Identifying {
        progress: Option<f32>,
    },
    Cancelling,
    Ready {
        #[cfg_attr(test, ts(type = "number"))]
        meeting: u64,
    },
    Failed {
        error: String,
    },
    Cancelled,
}

impl Import {
    fn new(state: &AppState) -> Option<Self> {
        use crate::state::ImportOutcome;
        if let Some(import) = &state.import {
            let phase = if import.cancelling {
                ImportState::Cancelling
            } else if let Some(meeting) = import.meeting {
                ImportState::Identifying {
                    progress: state
                        .processing
                        .iter()
                        .find(|p| p.meeting == meeting)
                        .map(|p| p.progress),
                }
            } else {
                ImportState::Transcribing {
                    progress: import.progress,
                }
            };
            return Some(Self {
                name: import.name.clone(),
                state: phase,
            });
        }
        let (import, outcome) = state.import_result.as_ref()?;
        let phase = match outcome {
            ImportOutcome::Ready(meeting) => ImportState::Ready {
                meeting: meeting.get(),
            },
            ImportOutcome::Failed(error) => ImportState::Failed {
                error: error.clone(),
            },
            ImportOutcome::Cancelled => ImportState::Cancelled,
        };
        Some(Self {
            name: import.name.clone(),
            state: phase,
        })
    }
}

/// The models: which speech model runs, which models are on this device,
/// and the download running.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct Models {
    /// The speech model in use, whether or not it is installed.
    pub in_use: SpeechModel,
    /// The model in use, and the models every one shares, are installed.
    pub ready: bool,
    /// Bytes on disk for the shared diarization and VAD files.
    #[cfg_attr(test, ts(type = "number"))]
    pub shared_size: u64,
    /// Every speech model Monday offers here, in order.
    pub speech: Vec<SpeechModelInfo>,
    /// Every model that tidies dictations on this device, in order.
    pub cleanup: Vec<CleanupModelInfo>,
    pub download: Option<ModelDownload>,
    /// Packs queued to download after the active one finishes.
    pub queued: Vec<Pack>,
    pub failed: Option<ModelFailure>,
}

impl Models {
    fn new(state: &AppState) -> Self {
        Self {
            in_use: state.settings.speech_model().into(),
            ready: state.models_ready(),
            shared_size: models::SHARED.iter().map(|file| file.size).sum(),
            speech: models::SpeechModel::ALL
                .into_iter()
                .map(|speech| SpeechModelInfo {
                    id: speech.into(),
                    name: speech.name().to_owned(),
                    languages: speech.spec().languages.to_owned(),
                    about: speech.spec().about.to_owned(),
                    credit: speech.file().credit.to_owned(),
                    size: speech.size(),
                    installed: state.models.installed.contains(&speech.into()),
                    used_by: state.modes_needing(speech.into()),
                    brief: speech.spec().brief.to_owned(),
                    tags: speech
                        .spec()
                        .tags
                        .iter()
                        .map(|&tag| tag.to_owned())
                        .collect(),
                    recommended: speech == models::SpeechModel::default(),
                })
                .collect(),
            cleanup: models::CleanupModel::ALL
                .into_iter()
                .map(|cleanup| CleanupModelInfo {
                    id: cleanup.into(),
                    name: cleanup.name().to_owned(),
                    languages: cleanup.spec().languages.to_owned(),
                    about: cleanup.spec().about.to_owned(),
                    credit: cleanup.file().credit.to_owned(),
                    size: cleanup.file().size,
                    installed: state.models.installed.contains(&cleanup.into()),
                    follows_instructions: cleanup.follows_instructions(),
                    used_by: state.modes_needing(cleanup.into()),
                    command_mode: state.command_needs(cleanup.into()),
                    brief: cleanup.spec().brief.to_owned(),
                    tags: cleanup
                        .spec()
                        .tags
                        .iter()
                        .map(|&tag| tag.to_owned())
                        .collect(),
                    recommended: cleanup == models::CleanupModel::default(),
                })
                .collect(),
            download: state.models.download.map(|(pack, progress)| ModelDownload {
                pack: pack.into(),
                done: progress.done,
                total: progress.total,
            }),
            queued: state
                .models
                .queued
                .iter()
                .copied()
                .map(Pack::from)
                .collect(),
            failed: state
                .models
                .failed
                .as_ref()
                .map(|(pack, error)| ModelFailure {
                    pack: (*pack).into(),
                    error: error.clone(),
                }),
        }
    }
}

/// A speech model's id. Mirrors `monday_core::models::SpeechModel`, which
/// has no TypeScript type of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "kebab-case")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub enum SpeechModel {
    ParakeetUltra,
    ParakeetV3,
    ParakeetV2,
    Orukeet,
    CohereV2,
    CohereV2Nano,
    #[serde(rename = "parakeet-110m")]
    Parakeet110m,
    MoonshineBase,
    WhisperLargeV3Turbo,
    WhisperLargeV3,
    WhisperSmall,
    WhisperBase,
}

impl From<models::SpeechModel> for SpeechModel {
    fn from(speech: models::SpeechModel) -> Self {
        match speech {
            models::SpeechModel::ParakeetUltra => Self::ParakeetUltra,
            models::SpeechModel::ParakeetV3 => Self::ParakeetV3,
            models::SpeechModel::ParakeetV2 => Self::ParakeetV2,
            models::SpeechModel::Orukeet => Self::Orukeet,
            models::SpeechModel::CohereV2 => Self::CohereV2,
            models::SpeechModel::CohereV2Nano => Self::CohereV2Nano,
            models::SpeechModel::Parakeet110m => Self::Parakeet110m,
            models::SpeechModel::MoonshineBase => Self::MoonshineBase,
            models::SpeechModel::WhisperLargeV3Turbo => Self::WhisperLargeV3Turbo,
            models::SpeechModel::WhisperLargeV3 => Self::WhisperLargeV3,
            models::SpeechModel::WhisperSmall => Self::WhisperSmall,
            models::SpeechModel::WhisperBase => Self::WhisperBase,
        }
    }
}

impl From<SpeechModel> for models::SpeechModel {
    fn from(speech: SpeechModel) -> Self {
        match speech {
            SpeechModel::ParakeetUltra => Self::ParakeetUltra,
            SpeechModel::ParakeetV3 => Self::ParakeetV3,
            SpeechModel::ParakeetV2 => Self::ParakeetV2,
            SpeechModel::Orukeet => Self::Orukeet,
            SpeechModel::CohereV2 => Self::CohereV2,
            SpeechModel::CohereV2Nano => Self::CohereV2Nano,
            SpeechModel::Parakeet110m => Self::Parakeet110m,
            SpeechModel::MoonshineBase => Self::MoonshineBase,
            SpeechModel::WhisperLargeV3Turbo => Self::WhisperLargeV3Turbo,
            SpeechModel::WhisperLargeV3 => Self::WhisperLargeV3,
            SpeechModel::WhisperSmall => Self::WhisperSmall,
            SpeechModel::WhisperBase => Self::WhisperBase,
        }
    }
}

/// What downloads as one: a speech model with the files every speech model
/// shares, or a cleanup model. Mirrors `monday_core::models::Pack` by its
/// id, so the window sees one string: the model's id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
#[serde(untagged)]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub enum Pack {
    Speech(SpeechModel),
    Cleanup(CleanupModel),
}

/// A cleanup model's id. Mirrors `monday_core::models::CleanupModel`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "kebab-case")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub enum CleanupModel {
    S1Mini,
    Cleanup1,
    Qwen2b,
    Qwen4b,
}

impl From<models::CleanupModel> for CleanupModel {
    fn from(cleanup: models::CleanupModel) -> Self {
        match cleanup {
            models::CleanupModel::S1Mini => Self::S1Mini,
            models::CleanupModel::Cleanup1 => Self::Cleanup1,
            models::CleanupModel::Qwen2b => Self::Qwen2b,
            models::CleanupModel::Qwen4b => Self::Qwen4b,
        }
    }
}

impl From<CleanupModel> for models::CleanupModel {
    fn from(cleanup: CleanupModel) -> Self {
        match cleanup {
            CleanupModel::S1Mini => Self::S1Mini,
            CleanupModel::Cleanup1 => Self::Cleanup1,
            CleanupModel::Qwen2b => Self::Qwen2b,
            CleanupModel::Qwen4b => Self::Qwen4b,
        }
    }
}

impl From<models::Pack> for Pack {
    fn from(pack: models::Pack) -> Self {
        match pack {
            models::Pack::Speech(speech) => Self::Speech(speech.into()),
            models::Pack::Cleanup(cleanup) => Self::Cleanup(cleanup.into()),
        }
    }
}

impl From<Pack> for models::Pack {
    fn from(pack: Pack) -> Self {
        match pack {
            Pack::Speech(speech) => Self::Speech(speech.into()),
            Pack::Cleanup(cleanup) => Self::Cleanup(cleanup.into()),
        }
    }
}

/// A dictation cleanup model. The licence of S1-mini asks that it is always
/// named "S1-mini" by "Superwhisper".
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a separate fact about the model"
)]
pub struct CleanupModelInfo {
    pub id: CleanupModel,
    pub name: String,
    pub languages: String,
    pub about: String,
    /// Licence and credit.
    pub credit: String,
    /// Bytes on disk.
    #[cfg_attr(test, ts(type = "number"))]
    pub size: u64,
    pub installed: bool,
    /// It can follow a mode's own instructions. The others only tidy.
    pub follows_instructions: bool,
    /// The modes that need it, by name. It is not deleted while there are any.
    pub used_by: Vec<String>,
    /// Command mode rewrites with it, so it is not deleted either.
    pub command_mode: bool,
    /// One short sentence: what it is good for.
    pub brief: String,
    /// A few words each, on what sets it apart.
    pub tags: Vec<String>,
    /// Monday's default.
    pub recommended: bool,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct SpeechModelInfo {
    pub id: SpeechModel,
    pub name: String,
    pub languages: String,
    pub about: String,
    /// Licence and credit; CC-BY needs attribution.
    pub credit: String,
    /// Bytes on disk.
    #[cfg_attr(test, ts(type = "number"))]
    pub size: u64,
    pub installed: bool,
    /// The modes that need it, by name. It is not deleted while there are any.
    pub used_by: Vec<String>,
    /// One short sentence: what it is good for.
    pub brief: String,
    /// A few words each, on what sets it apart.
    pub tags: Vec<String>,
    /// Monday's default.
    pub recommended: bool,
}

/// In bytes.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct ModelDownload {
    pub pack: Pack,
    #[cfg_attr(test, ts(type = "number"))]
    pub done: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub total: u64,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct ModelFailure {
    pub pack: Pack,
    pub error: String,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a separate fact for the window"
)]
pub struct Settings {
    pub mic: Option<String>,
    pub output: Option<String>,
    pub export_folder: Option<String>,
    /// How global shortcuts work on this machine.
    pub shortcuts: ShortcutsMode,
    /// Whether the desktop portal can open a shortcut configuration dialog.
    pub can_configure_shortcuts: bool,
    /// Portal-level shortcut error, such as a dismissed approval dialog.
    pub shortcuts_error: Option<String>,
    /// The Android app: no system audio, shortcuts, file dialogs or
    /// command-line notes providers (ARCHITECTURE D6).
    pub mobile: bool,
    pub record: ShortcutSetting,
    pub pause: ShortcutSetting,
    pub mark: ShortcutSetting,
    pub dictate: ShortcutSetting,
    pub paste_last: ShortcutSetting,
    /// Rewrites the selected text as a spoken instruction asks (#82).
    pub command: ShortcutSetting,
    /// Changes the mode while dictating.
    pub change_mode: ShortcutSetting,
    /// Portal-managed shortcut that cancels dictation on Wayland.
    pub cancel: ShortcutSetting,
    pub dictation: DictationSettings,
    pub notes: NotesSettings,
    pub calendar: CalendarSettings,
    pub obsidian: ObsidianSettings,
    /// In percent.
    pub playback_speed: u16,
    /// A sound when a recording starts and stops.
    pub chimes: bool,
    /// "Let people know you're recording" when a recording starts.
    pub consent_reminder: bool,
    /// Checks for a new version daily.
    pub check_updates: bool,
    /// Releases the main window's `WebView` memory when closed to the tray.
    pub release_window_memory: bool,
}

/// Meeting notes in an Obsidian vault. Desktop only.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct ObsidianSettings {
    pub on: bool,
    /// Empty: the vault open in Obsidian.
    pub vault: String,
    pub folder: String,
    /// From `{date}`, `{time}` and `{title}`.
    pub name: String,
    pub template: Option<String>,
    pub create_on_record: bool,
    pub include_transcript: bool,
    /// Why the last change was refused.
    pub error: Option<String>,
}

/// How calendar events are read to title untitled meetings (#33).
/// The raw subscription link is never sent back to the page.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct CalendarSettings {
    pub choice: CalendarChoice,
    /// True on desktop when a file or subscription link is actively configured.
    pub configured: bool,
    /// Short display label: file name or link host (never a full URL).
    pub source_label: Option<String>,
    pub file: Option<String>,
    pub has_url: bool,
    pub url_host: Option<String>,
    pub status: Option<String>,
    #[cfg_attr(test, ts(type = "number | null"))]
    pub updated_at: Option<u64>,
    pub error: Option<String>,
    /// URL input validation or save error, separate from feed refresh errors.
    pub url_error: Option<String>,
    /// Incremented whenever the active source changes (including URL replacement).
    #[cfg_attr(test, ts(type = "number"))]
    pub source_seq: u64,
    /// Grows when a recording or an Obsidian note may have joined an event.
    #[cfg_attr(test, ts(type = "number"))]
    pub links_seq: u64,
}

impl CalendarSettings {
    fn from_state(state: &AppState) -> Self {
        let cal = &state.calendar;
        let source = state.settings.calendar_source(&cal.links);
        let configured = !matches!(source, monday_core::calendar::CalendarSource::Off);
        let source_label = match &source {
            monday_core::calendar::CalendarSource::Off => None,
            monday_core::calendar::CalendarSource::File(path) => path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned()),
            monday_core::calendar::CalendarSource::Url(_) => cal.links.host(),
        };
        Self {
            choice: state.settings.calendar,
            configured,
            source_label,
            file: state
                .settings
                .calendar_file
                .as_ref()
                .map(|path| path.display().to_string()),
            has_url: cal.links.has_url(),
            url_host: cal.links.host(),
            status: cal.status.clone(),
            updated_at: cal.updated_at.map(unix_ms),
            error: cal.feed_error.clone(),
            url_error: cal.url_error.clone(),
            source_seq: cal.source_seq,
            links_seq: cal.links_seq,
        }
    }
}

/// One timed, non-cancelled calendar event instance for the UI (#33).
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct CalendarEvent {
    pub id: String,
    pub title: String,
    #[cfg_attr(test, ts(type = "number"))]
    pub start_ms: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub end_ms: u64,
}

/// Expanded events for a requested time window.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct CalendarListing {
    pub events: Vec<CalendarEvent>,
    #[cfg_attr(test, ts(type = "number | null"))]
    pub updated_at: Option<u64>,
    pub error: Option<String>,
    /// Event occurrence id → its latest recording.
    #[cfg_attr(test, ts(type = "Record<string, number>"))]
    pub event_meetings: BTreeMap<String, u64>,
    /// Event occurrence id → path of its Obsidian note.
    pub event_notes: BTreeMap<String, String>,
}

impl CalendarListing {
    pub fn from_core(
        listing: monday_core::calendar::CalendarListing,
        meetings: &BTreeMap<String, Vec<meeting::MeetingId>>,
        event_notes: BTreeMap<String, String>,
    ) -> Self {
        Self {
            events: listing
                .events
                .into_iter()
                .map(|event| CalendarEvent {
                    id: event.id,
                    title: event.title,
                    start_ms: unix_ms(event.start),
                    end_ms: unix_ms(event.end),
                })
                .collect(),
            updated_at: listing.updated_at.map(unix_ms),
            error: listing.error,
            event_meetings: meetings
                .iter()
                .filter_map(|(event, ids)| Some((event.clone(), ids.last()?.get())))
                .collect(),
            event_notes,
        }
    }
}

/// How dictated text is pasted, and what shows meanwhile.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a separate preference"
)]
pub struct DictationSettings {
    pub paste_with: PasteWith,
    pub paste_apps: Vec<PasteApp>,
    pub paste_space: bool,
    pub paste_enter: bool,
    pub overlay: bool,
    pub overlay_at: OverlayAt,
    /// Minutes; `null` keeps the speech model loaded.
    pub unload_speech_model: Option<u16>,
    /// Everyday first. The overlay lists them in the same order.
    pub modes: Vec<ModeInfo>,
    /// A mode picked while talking stays for that app until Monday quits.
    pub keep_picked: bool,
    /// Model or provider that rewrites selected text in command mode (`null` = off).
    pub command_model: Option<LanguageModel>,
    /// Who receives the selected text in command mode.
    pub command_recipient: Recipient,
    /// Records dictation into the meeting's mic track (labeled as dictation)
    /// while a meeting records (#64).
    pub record_in_meeting: bool,
}

/// How a dictation is tidied. Mirrors `monday_core::cleanup::Style`,
/// whose values serialize the same. Only its TypeScript is used.
#[cfg(test)]
#[derive(TS)]
#[ts(export, export_to = "../../src/bindings.ts")]
#[expect(dead_code, reason = "only its type is used")]
pub struct CleanupStyle {
    #[cfg_attr(
        test,
        ts(type = r#""casual" | "semi-casual" | "semi-formal" | "formal""#)
    )]
    pub styling: cleanup::Styling,
    #[cfg_attr(test, ts(type = r#""prose" | "lists""#))]
    pub structure: cleanup::Structure,
    #[cfg_attr(test, ts(type = r#""general" | "email""#))]
    pub context: cleanup::Context,
}

/// A dictation mode, and what it means here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct ModeInfo {
    pub mode: DictationMode,
    /// Covers every app no other mode has, and cannot be deleted.
    pub everyday: bool,
    /// The apps that use it.
    pub apps: Vec<String>,
    /// Who reads the words.
    pub to: Recipient,
}

impl ModeInfo {
    fn all(settings: &settings::Settings) -> Vec<Self> {
        let modes = &settings.modes;
        modes
            .all()
            .map(|mode| Self {
                mode: mode.clone(),
                everyday: mode.id == modes.everyday.id,
                apps: modes.apps_of(mode.id),
                to: settings.mode_recipient(mode),
            })
            .collect()
    }
}

/// A command Monday can have write text, and the models it offers.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct HarnessView {
    pub id: Runner,
    pub name: String,
    /// Who receives the text.
    pub company: String,
    /// The command it runs.
    pub program: String,
    pub readiness: Readiness,
    /// Empty if it would not list them.
    pub models: Vec<HarnessModel>,
    /// Quick enough for dictation.
    pub suggested: LanguageModel,
    /// The thinking level is chosen beside the model.
    pub has_thinking: bool,
    /// It stores the text on this computer, and Monday cannot delete all of it.
    pub keeps_copy: bool,
}

/// Whether a harness can be asked to write.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub enum Readiness {
    Ready,
    SignedOut,
    NotInstalled,
    Unknown { why: String },
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct HarnessModel {
    pub id: String,
    pub name: String,
}

impl From<harness::HarnessStatus> for HarnessView {
    fn from(status: harness::HarnessStatus) -> Self {
        let harness = status.harness;
        let kind = harness.kind();
        let runs_on = runner(harness);
        let (model, thinking) = harness.suggested();
        Self {
            id: runs_on,
            name: kind.name().to_owned(),
            company: kind.company().unwrap_or_default().to_owned(),
            program: harness.program().to_owned(),
            readiness: match status.readiness {
                harness::Readiness::Ready => Readiness::Ready,
                harness::Readiness::SignedOut => Readiness::SignedOut,
                harness::Readiness::NotInstalled => Readiness::NotInstalled,
                harness::Readiness::Unknown(why) => Readiness::Unknown { why },
            },
            models: status
                .models
                .into_iter()
                .map(|model| HarnessModel {
                    id: model.id,
                    name: model.name,
                })
                .collect(),
            suggested: LanguageModel {
                runs_on,
                model: model.unwrap_or_default().to_owned(),
                thinking,
            },
            has_thinking: harness.has_thinking(),
            keeps_copy: harness == Harness::Gemini,
        }
    }
}

fn runner(harness: Harness) -> Runner {
    match harness {
        Harness::Claude => Runner::Claude,
        Harness::Codex => Runner::Codex,
        Harness::Gemini => Runner::Gemini,
    }
}

impl Runner {
    /// The command behind it, if it is one.
    pub fn harness(self) -> Option<Harness> {
        Harness::ALL
            .into_iter()
            .find(|&harness| runner(harness) == self)
    }
}

/// The mode of the dictation the overlay shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct OverlayMode {
    pub id: u32,
    pub name: String,
    pub way: Way,
    pub why: Why,
    /// The app it started in, if the desktop said.
    pub app: Option<String>,
    /// Who reads the words.
    pub to: Recipient,
}

/// A line of the overlay's list of modes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct ModeChoice {
    pub id: u32,
    pub name: String,
    pub apps: Vec<String>,
    /// Who reads the words.
    pub to: Recipient,
}

/// What the dictation overlay shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct OverlayView {
    pub pill: Pill,
    /// Escape stops a dictation; Monday cannot take Escape on Wayland.
    pub escape: bool,
    /// Whether Monday receives key release events for hold-to-talk dictation.
    pub hold_to_talk: bool,
    /// The edge of the screen it is at. The list grows away from it.
    pub at: OverlayAt,
    /// `null` for a command, and until the desktop says which app is in front.
    pub mode: Option<OverlayMode>,
    /// The list to pick from, while it is open.
    pub choices: Option<Vec<ModeChoice>>,
    /// The keys that move down the list. Empty if Monday does not know them.
    pub change_keys: String,
}

impl OverlayView {
    /// `None` hides the overlay.
    pub fn new(state: &AppState) -> Option<Self> {
        let settings = &state.settings;
        let modes = &settings.modes;
        let dictation = &state.dictation;
        let using = dictation.using.as_ref();
        Some(Self {
            pill: dictation.pill?,
            escape: state.shortcuts_mode == ShortcutsMode::Own,
            hold_to_talk: state.shortcuts_mode != ShortcutsMode::External,
            at: settings.overlay_at,
            mode: using.map(|using| {
                let mode = modes.get(using.mode);
                OverlayMode {
                    id: mode.id,
                    name: mode.name.clone(),
                    way: mode.way,
                    why: using.why(modes, &dictation.kept),
                    app: using.app.clone(),
                    to: settings.mode_recipient(mode),
                }
            }),
            choices: dictation.lists_modes().then(|| {
                modes
                    .all()
                    .map(|mode| ModeChoice {
                        id: mode.id,
                        name: mode.name.clone(),
                        apps: modes.apps_of(mode.id),
                        to: settings.mode_recipient(mode),
                    })
                    .collect()
            }),
            change_keys: shortcut_keys(state, Shortcut::ChangeMode),
        })
    }

    /// Shown even with the overlay turned off: a problem, or a list the user
    /// opened.
    pub fn always_shows(&self) -> bool {
        self.pill.always_shows() || self.choices.is_some()
    }
}

/// The keys of a shortcut, where Monday or the desktop's portal knows them.
fn shortcut_keys(state: &AppState, which: Shortcut) -> String {
    match state.shortcuts_mode {
        ShortcutsMode::Portal => state.portal_triggers.shortcuts.get(which).clone(),
        ShortcutsMode::Own => state.settings.hotkey(which).to_owned(),
        ShortcutsMode::External => String::new(),
    }
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct NotesSettings {
    /// The language model that writes notes for new meetings; `None` writes
    /// none.
    pub language: Option<LanguageModel>,
    pub ollama_url: Option<String>,
    /// Who reads what Ollama is sent: this device, or another computer.
    pub ollama_to: Recipient,
    pub auto_notes: bool,
    /// The template used unless another is picked for a meeting.
    #[cfg_attr(test, ts(type = "string"))]
    pub template: TemplateId,
    /// The built-in ones, then the user's own.
    pub templates: Vec<Template>,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct Template {
    #[cfg_attr(test, ts(type = "string"))]
    pub id: TemplateId,
    pub name: String,
}

/// A template as it is edited.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct TemplateText {
    pub name: String,
    pub prompt: String,
    /// What to restore a built-in template to. `null` for the user's own.
    pub built_in_prompt: Option<&'static str>,
    pub placeholders: Vec<Placeholder>,
}

/// Text in a prompt that is replaced when notes are written.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct Placeholder {
    pub text: &'static str,
    /// What it becomes, such as "the meeting's title".
    pub meaning: &'static str,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct ShortcutSetting {
    pub keys: String,
    pub default_keys: String,
    /// Why the system last refused it.
    pub error: Option<String>,
    /// Monday is waiting for new keys.
    pub capturing: bool,
}

/// One meeting with its transcript and saved notes.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct Detail {
    pub meeting: MeetingItem,
    /// The title the user gave, if any. The meeting's own falls back to
    /// "Meeting N".
    pub given_title: Option<String>,
    #[cfg_attr(test, ts(type = "number"))]
    pub paused: u64,
    /// Where its audio ends on the meeting clock, or its last line while it
    /// is being recorded.
    #[cfg_attr(test, ts(type = "number"))]
    pub end: u64,
    pub speakers: Vec<Speaker>,
    /// Marked moments on the meeting clock, in time order (#108).
    pub moments: Vec<Moment>,
    pub rows: Vec<TranscriptRow>,
    pub notes: Option<MeetingNotes>,
    /// The speech model that wrote the transcript, if known (#31).
    pub speech_model: Option<SpeechModel>,
    /// What the person typed, apart from the written notes.
    pub my_notes: String,
    /// Lines the word list would now write differently, because it changed
    /// since they were stored.
    pub stale_lines: u32,
    /// Its Obsidian note, if it has one.
    pub obsidian: Option<NoteLink>,
}

/// Where a meeting's Obsidian note stands.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub enum NoteLink {
    /// The note shows the meeting's current notes and transcript.
    Sent { vault: String, path: String },
    /// Not written yet, or waiting to be written again; `reason` says why.
    Waiting {
        vault: String,
        path: String,
        reason: String,
    },
}

impl From<&obsidian::NoteLink> for NoteLink {
    fn from(link: &obsidian::NoteLink) -> Self {
        match link.clone() {
            obsidian::NoteLink::Sent { vault, path } => Self::Sent { vault, path },
            obsidian::NoteLink::Waiting {
                vault,
                path,
                reason,
            } => Self::Waiting {
                vault,
                path,
                reason,
            },
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct MeetingNotes {
    pub author: String,
    /// The template they were written with, if known. It may be deleted.
    #[cfg_attr(test, ts(type = "string | null"))]
    pub template: Option<TemplateId>,
    pub edited: bool,
    /// The meeting was transcribed again after they were written.
    pub outdated: bool,
    pub sections: Vec<NotesSection>,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct NotesSection {
    pub kind: NoteKind,
    pub heading: &'static str,
    pub items: Vec<NoteItem>,
}

/// Which part of the notes a section is, so the window need not read its heading.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "lowercase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub enum NoteKind {
    Summary,
    Decision,
    Action,
}

impl From<notes::NoteKind> for NoteKind {
    fn from(kind: notes::NoteKind) -> Self {
        match kind {
            notes::NoteKind::Summary => Self::Summary,
            notes::NoteKind::Decision => Self::Decision,
            notes::NoteKind::Action => Self::Action,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct NoteItem {
    pub text: String,
    #[cfg_attr(test, ts(type = "number[]"))]
    pub sources: Vec<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct NotesFailure {
    #[cfg_attr(test, ts(type = "number"))]
    pub meeting: u64,
    pub error: String,
}

/// A remote speaker.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct Speaker {
    #[cfg_attr(test, ts(type = "number"))]
    pub id: u64,
    pub name: String,
    /// Stable label, even after the speaker is named.
    pub label: String,
    /// The name the user gave, if any. `name` falls back to "Speaker N".
    pub given_name: Option<String>,
    pub examples: Vec<SpeakerExample>,
}

/// A real speech span, capped for identification, in meeting milliseconds.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct SpeakerExample {
    #[cfg_attr(test, ts(type = "number"))]
    pub segment: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub at: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub end: u64,
}

impl From<crate::examples::Example> for SpeakerExample {
    fn from(example: crate::examples::Example) -> Self {
        Self {
            segment: example.segment.get(),
            at: ms(example.span.start),
            end: ms(example.span.end()),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub enum TranscriptRow {
    Line {
        #[cfg_attr(test, ts(type = "number"))]
        id: u64,
        #[cfg_attr(test, ts(type = "number"))]
        at: u64,
        text: String,
        voice: LineVoice,
        /// "Me", the speaker's name, or "Remote" (Android: "Room") before speakers
        /// are known.
        name: String,
        /// Spoken while dictating during the recording (#64).
        dictation: bool,
    },
    Pause {
        #[cfg_attr(test, ts(type = "number"))]
        at: u64,
        /// `null` while still paused, or if the app stopped during it.
        #[cfg_attr(test, ts(type = "number | null"))]
        length: Option<u64>,
    },
    Moment {
        #[cfg_attr(test, ts(type = "number"))]
        id: u64,
        #[cfg_attr(test, ts(type = "number"))]
        at: u64,
    },
}

/// One marked moment in a meeting (#108).
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct Moment {
    #[cfg_attr(test, ts(type = "number"))]
    pub id: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub at: u64,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub enum LineVoice {
    Me,
    Remote {
        #[cfg_attr(test, ts(type = "number | null"))]
        speaker: Option<u64>,
    },
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct Hit {
    #[cfg_attr(test, ts(type = "number"))]
    pub meeting: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub segment: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub at: u64,
    /// The matches are wrapped in `[` and `]`.
    pub snippet: String,
}

#[derive(Debug, Clone, Default, Serialize)]
#[cfg_attr(test, derive(TS))]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct Devices {
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
}

/// What the microphone test heard in the last moment.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct MicReading {
    /// Loudness from 0 (silence) to 1, as the dictation pill shows it.
    pub level: f32,
    /// The loudest sample, from 0 to 1.
    pub peak: f32,
    pub clipped: bool,
    /// `null` until audio arrives.
    pub sample_rate_hz: Option<u32>,
    pub channels: Option<u16>,
    /// Seconds of audio received.
    pub heard: f64,
    /// Why there is no audio, if capture said so.
    pub problem: Option<String>,
}

impl From<mic_test::Reading> for MicReading {
    fn from(reading: mic_test::Reading) -> Self {
        Self {
            level: reading.level,
            peak: reading.peak,
            clipped: reading.clipped,
            sample_rate_hz: reading.sample_rate_hz,
            channels: reading.channels,
            heard: reading.heard.as_secs_f64(),
            problem: reading.problem,
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub enum ShortcutName {
    Record,
    Pause,
    Mark,
    Dictate,
    PasteLast,
    Command,
    ChangeMode,
}

/// A preference the window may set directly. A new shortcut and the export
/// folder have their own commands, which check or ask for the value.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(test, derive(TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub enum SettingChange {
    Mic {
        device: Option<String>,
    },
    Output {
        device: Option<String>,
    },
    ExportOff,
    Calendar {
        choice: CalendarChoice,
    },
    CalendarFileOff,
    CalendarUrl {
        #[cfg_attr(test, ts(type = "string"))]
        url: SecretUrl,
    },
    /// The whole Obsidian section, checked together.
    Obsidian {
        on: bool,
        vault: String,
        folder: String,
        name: String,
        template: Option<String>,
        create: bool,
        transcript: bool,
    },
    NotesModel {
        language: Option<LanguageModel>,
    },
    OllamaUrl {
        url: String,
    },
    AutoNotes {
        on: bool,
    },
    CommandModel {
        language: Option<LanguageModel>,
    },
    NotesTemplate {
        #[cfg_attr(test, ts(type = "string"))]
        template: TemplateId,
    },
    DefaultShortcut {
        which: ShortcutName,
    },
    PlaybackSpeed {
        percent: u16,
    },
    Chimes {
        on: bool,
    },
    ConsentReminder {
        on: bool,
    },
    CheckUpdates {
        on: bool,
    },
    ReleaseWindowMemory {
        on: bool,
    },
    PasteWith {
        with: PasteWith,
    },
    SetPasteApp {
        app: String,
        with: PasteWith,
    },
    RemovePasteApp {
        app: String,
    },
    PasteSpace {
        on: bool,
    },
    PasteEnter {
        on: bool,
    },
    DictationOverlay {
        on: bool,
    },
    OverlayAt {
        at: OverlayAt,
    },
    UnloadSpeechModel {
        minutes: Option<u16>,
    },
    SpeechModel {
        speech: SpeechModel,
    },
    SpeechModelWhenReady {
        speech: SpeechModel,
    },
    /// Adds the mode if no mode has its id.
    SaveMode {
        mode: DictationMode,
    },
    DeleteMode {
        id: u32,
    },
    /// Makes an app use a mode, and no other.
    GiveApp {
        app: String,
        mode: u32,
    },
    /// Makes an app use Everyday again.
    TakeApp {
        app: String,
    },
    KeepPickedMode {
        on: bool,
    },
    RecordDictationInMeeting {
        on: bool,
    },
    SetupCompleted {
        done: bool,
    },
}

/// Keys held with a key press.
#[derive(Debug, Clone, Copy, Deserialize)]
#[cfg_attr(test, derive(TS))]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
#[expect(clippy::struct_excessive_bools, reason = "one flag per modifier key")]
pub struct HeldKeys {
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
    pub platform: bool,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub enum ExportFormat {
    Markdown,
    Text,
}

impl From<ShortcutName> for Shortcut {
    fn from(name: ShortcutName) -> Self {
        match name {
            ShortcutName::Record => Self::Record,
            ShortcutName::Pause => Self::Pause,
            ShortcutName::Mark => Self::Mark,
            ShortcutName::Dictate => Self::Dictate,
            ShortcutName::PasteLast => Self::PasteLast,
            ShortcutName::Command => Self::Command,
            ShortcutName::ChangeMode => Self::ChangeMode,
        }
    }
}

impl From<SettingChange> for SettingsChange {
    fn from(change: SettingChange) -> Self {
        match change {
            SettingChange::Mic { device } => Self::Mic(device),
            SettingChange::Output { device } => Self::Output(device),
            SettingChange::ExportOff => Self::ExportFolder(None),
            SettingChange::Calendar { choice } => Self::Calendar(choice),
            SettingChange::CalendarFileOff => Self::CalendarFile(None),
            SettingChange::CalendarUrl { url } => Self::CalendarUrl(url),
            SettingChange::Obsidian {
                on,
                vault,
                folder,
                name,
                template,
                create,
                transcript,
            } => Self::Obsidian(settings::ObsidianSettings {
                on,
                vault,
                folder,
                name,
                template,
                create_on_record: create,
                include_transcript: transcript,
            }),
            SettingChange::NotesModel { language } => Self::NotesModel(language),
            SettingChange::OllamaUrl { url } => Self::OllamaUrl(url),
            SettingChange::AutoNotes { on } => Self::AutoNotes(on),
            SettingChange::CommandModel { language } => Self::CommandModel(language),
            SettingChange::NotesTemplate { template } => Self::NotesTemplate(template),
            SettingChange::DefaultShortcut { which } => {
                let which = Shortcut::from(which);
                Self::Hotkey(which, which.default_keys().to_owned())
            }
            SettingChange::PlaybackSpeed { percent } => Self::PlaybackSpeed(percent),
            SettingChange::Chimes { on } => Self::Chimes(on),
            SettingChange::ConsentReminder { on } => Self::ConsentReminder(on),
            SettingChange::CheckUpdates { on } => Self::CheckUpdates(on),
            SettingChange::ReleaseWindowMemory { on } => Self::ReleaseWindowMemory(on),
            SettingChange::PasteWith { with } => Self::PasteWith(with),
            SettingChange::SetPasteApp { app, with } => Self::SetPasteApp { app, with },
            SettingChange::RemovePasteApp { app } => Self::RemovePasteApp { app },
            SettingChange::PasteSpace { on } => Self::PasteSpace(on),
            SettingChange::PasteEnter { on } => Self::PasteEnter(on),
            SettingChange::DictationOverlay { on } => Self::DictationOverlay(on),
            SettingChange::OverlayAt { at } => Self::OverlayAt(at),
            SettingChange::UnloadSpeechModel { minutes } => Self::UnloadSpeechModel(minutes),
            SettingChange::SpeechModel { speech } => Self::SpeechModel(speech.into()),
            SettingChange::SpeechModelWhenReady { speech } => {
                Self::SpeechModelWhenReady(speech.into())
            }
            SettingChange::SaveMode { mode } => Self::SaveMode(mode),
            SettingChange::DeleteMode { id } => Self::DeleteMode(id),
            SettingChange::GiveApp { app, mode } => Self::GiveApp { app, mode },
            SettingChange::TakeApp { app } => Self::TakeApp { app },
            SettingChange::KeepPickedMode { on } => Self::KeepPickedMode(on),
            SettingChange::RecordDictationInMeeting { on } => Self::RecordDictationInMeeting(on),
            SettingChange::SetupCompleted { done } => Self::SetupCompleted(done),
        }
    }
}

impl From<HeldKeys> for settings::Held {
    fn from(keys: HeldKeys) -> Self {
        Self {
            control: keys.control,
            alt: keys.alt,
            shift: keys.shift,
            platform: keys.platform,
        }
    }
}

impl From<ExportFormat> for transcript::Format {
    fn from(format: ExportFormat) -> Self {
        match format {
            ExportFormat::Markdown => Self::Markdown,
            ExportFormat::Text => Self::Text,
        }
    }
}

impl From<cpal::Devices> for Devices {
    fn from(devices: cpal::Devices) -> Self {
        Self {
            inputs: devices.inputs,
            outputs: devices.outputs,
        }
    }
}

impl Overview {
    pub fn new(state: &AppState, seq: u32, revision: u32) -> Self {
        Self {
            seq,
            revision,
            shown: state.shown().map(meeting::MeetingId::get),
            meetings: state
                .library
                .meetings
                .iter()
                .map(MeetingItem::new)
                .collect(),
            tags: state
                .library
                .tags
                .iter()
                .map(|(name, count)| Tag {
                    name: name.clone(),
                    count: u32::try_from(*count).unwrap_or(u32::MAX),
                })
                .collect(),
            starting: state.starting,
            recording: state.recording.as_ref().map(|live| Recording {
                meeting: live.meeting.get(),
                paused: live.is_paused(),
                recorded: ms(live.recorded()),
                remind: state.settings.consent_reminder && !live.reminder_dismissed,
                calendar_event_id: state.calendar.recording_event.clone(),
            }),
            processing: state
                .processing
                .iter()
                .map(|p| Processing {
                    meeting: p.meeting.get(),
                    progress: p.progress,
                })
                .collect(),
            redoing: state.redoing.iter().map(Redoing::from).collect(),
            import: Import::new(state),
            models: Models::new(state),
            writing_notes: state.writing_notes.iter().map(|id| id.get()).collect(),
            notes_failure: state
                .notes_failure
                .as_ref()
                .map(|(meeting, error)| NotesFailure {
                    meeting: meeting.get(),
                    error: error.clone(),
                }),
            problems: state.problems.clone(),
            notice: state.notice.clone(),
            playhead: state.playhead.map(|playhead| Playhead {
                meeting: playhead.meeting.get(),
                at: ms(playhead.at),
                playing: playhead.playing,
                example: playhead.example.map(|example| PlayingExample {
                    speaker: example.speaker.get(),
                    clip: example.clip.into(),
                    return_to: example.return_to.map(ms),
                }),
            }),
            settings: Settings::new(state),
            dictations: state.dictation.recent.iter().cloned().collect(),
            dictating: state.dictation.live(),
            show_welcome: state.show_welcome(),
            welcome_preview: state.welcome_preview(),
            update: Update {
                version: updates::VERSION.to_owned(),
                supported: updates::supported(),
                status: state.update.status.clone(),
                banner: state.update.banner(),
                can_restart: state.can_restart(),
            },
        }
    }
}

impl MeetingItem {
    fn new(meeting: &meeting::Meeting) -> Self {
        Self {
            id: meeting.id.get(),
            title: transcript::meeting_title(meeting),
            started_at: unix_ms(meeting.started_at),
            length: meeting
                .state
                .ended_at()
                .and_then(|end| end.duration_since(meeting.started_at).ok())
                .map(ms),
            state: match &meeting.state {
                meeting::MeetingState::Recording => MeetingState::Recording,
                meeting::MeetingState::Interrupted => MeetingState::Interrupted,
                meeting::MeetingState::Processing { .. } => MeetingState::Processing,
                meeting::MeetingState::Ready { .. } => MeetingState::Ready,
                meeting::MeetingState::Failed { error, .. } => MeetingState::Failed {
                    error: error.clone(),
                },
            },
            tags: meeting.tags.clone(),
        }
    }
}

impl Settings {
    fn new(state: &AppState) -> Self {
        let settings = &state.settings;
        let shortcut = |which: Shortcut| ShortcutSetting {
            keys: if state.shortcuts_mode == ShortcutsMode::Portal {
                state.portal_triggers.shortcuts.get(which).clone()
            } else {
                settings.hotkey(which).to_owned()
            },
            default_keys: which.default_keys().to_owned(),
            error: state.hotkey_errors.get(which).clone(),
            capturing: state.capturing_shortcut == Some(which),
        };
        let cancel = ShortcutSetting {
            keys: if state.shortcuts_mode == ShortcutsMode::Portal {
                state.portal_triggers.cancel.clone()
            } else {
                String::new()
            },
            default_keys: String::new(),
            error: None,
            capturing: false,
        };
        Self {
            mic: settings.mic.clone(),
            output: settings.output.clone(),
            export_folder: settings
                .export_folder
                .as_ref()
                .map(|folder| folder.display().to_string()),
            shortcuts: state.shortcuts_mode,
            can_configure_shortcuts: state.can_configure_shortcuts,
            shortcuts_error: state.portal_error.clone(),
            mobile: cfg!(mobile),
            record: shortcut(Shortcut::Record),
            pause: shortcut(Shortcut::Pause),
            mark: shortcut(Shortcut::Mark),
            dictate: shortcut(Shortcut::Dictate),
            paste_last: shortcut(Shortcut::PasteLast),
            command: shortcut(Shortcut::Command),
            change_mode: shortcut(Shortcut::ChangeMode),
            cancel,
            dictation: DictationSettings {
                paste_with: settings.paste_with,
                paste_apps: settings.paste_apps.clone(),
                paste_space: settings.paste_space,
                paste_enter: settings.paste_enter,
                overlay: settings.dictation_overlay,
                overlay_at: settings.overlay_at,
                unload_speech_model: settings.unload_speech_model,
                modes: ModeInfo::all(settings),
                keep_picked: settings.modes.keep_picked,
                command_model: settings.command_model.clone(),
                command_recipient: settings.command_recipient(),
                record_in_meeting: settings.record_dictation_in_meeting,
            },

            notes: NotesSettings {
                language: settings.notes_model.clone(),
                ollama_url: settings.ollama_url().map(str::to_owned),
                ollama_to: settings.ollama_recipient(),
                auto_notes: settings.auto_notes,
                template: settings.notes_template(),
                templates: state
                    .templates
                    .iter()
                    .map(|template| Template {
                        id: template.id,
                        name: template.name.clone(),
                    })
                    .collect(),
            },
            calendar: CalendarSettings::from_state(state),
            obsidian: ObsidianSettings {
                on: settings.obsidian.on,
                vault: settings.obsidian.vault.clone(),
                folder: settings.obsidian.folder.clone(),
                name: settings.obsidian.name.clone(),
                template: settings.obsidian.template.clone(),
                create_on_record: settings.obsidian.create_on_record,
                include_transcript: settings.obsidian.include_transcript,
                error: state.obsidian_error.clone(),
            },
            playback_speed: settings.playback_speed,
            chimes: settings.chimes,
            consent_reminder: settings.consent_reminder,
            check_updates: settings.check_updates,
            release_window_memory: settings.release_window_memory,
        }
    }
}

impl Detail {
    pub fn new(detail: &library::Detail) -> Self {
        let meeting = MeetingItem::new(&detail.meeting);
        let paused = ms(detail.pauses.iter().filter_map(|p| p.length).sum());
        let last_line = detail.segments.iter().map(|s| ms(s.span.end())).max();
        let recorded = match meeting.state {
            MeetingState::Interrupted => {
                let paths = detail.tracks.iter().map(|track| &track.audio_path);
                Some(ms(opus_file::longest(paths)))
            }
            _ => meeting.length.map(|length| length.saturating_sub(paused)),
        };
        Self {
            end: recorded.max(last_line).unwrap_or(0),
            meeting,
            given_title: detail.meeting.title.clone(),
            stale_lines: u32::try_from(detail.stale_lines).unwrap_or(u32::MAX),
            obsidian: detail.note.as_ref().map(NoteLink::from),
            notes: detail.notes.as_ref().map(|notes| MeetingNotes {
                author: notes.author.to_string(),
                template: notes.template,
                edited: notes.edited,
                outdated: detail
                    .transcription
                    .again_at
                    .is_some_and(|again| again > notes.written_at),
                sections: notes::NoteKind::ALL
                    .into_iter()
                    .filter_map(|kind| {
                        let items: Vec<_> = notes
                            .of_kind(kind)
                            .map(|note| NoteItem {
                                text: note.text.clone(),
                                sources: note.sources.iter().map(|id| id.get()).collect(),
                            })
                            .collect();
                        (!items.is_empty()).then_some(NotesSection {
                            kind: kind.into(),
                            heading: kind.heading(),
                            items,
                        })
                    })
                    .collect(),
            }),
            speech_model: detail.transcription.speech.map(SpeechModel::from),
            my_notes: detail.my_notes.clone(),
            paused,
            speakers: detail
                .speakers
                .iter()
                .map(|speaker| Speaker {
                    id: speaker.id.get(),
                    name: transcript::speaker_name(speaker),
                    label: format!("Speaker {}", speaker.ordinal),
                    given_name: speaker.name.clone(),
                    examples: crate::examples::for_speaker(
                        &detail.segments,
                        &detail.pauses,
                        speaker.id,
                    )
                    .into_iter()
                    .map(Into::into)
                    .collect(),
                })
                .collect(),
            moments: detail
                .moments
                .iter()
                .map(|moment| Moment {
                    id: moment.id.get(),
                    at: ms(moment.at),
                })
                .collect(),
            rows: transcript_rows(detail),
        }
    }
}

fn transcript_rows(detail: &library::Detail) -> Vec<TranscriptRow> {
    let mut rows =
        Vec::with_capacity(detail.segments.len() + detail.pauses.len() + detail.moments.len());
    let mut moments = detail.moments.iter().peekable();
    for row in transcript::rows(&detail.segments, &detail.pauses) {
        let row_at = match row {
            Row::Line(line) => line.span.start,
            Row::Pause(pause) => pause.at,
        };
        while let Some(moment) = moments.next_if(|m| m.at <= row_at) {
            rows.push(TranscriptRow::Moment {
                id: moment.id.get(),
                at: ms(moment.at),
            });
        }
        rows.push(match row {
            Row::Line(line) => TranscriptRow::Line {
                id: line.id.get(),
                at: ms(line.span.start),
                text: line.text.clone(),
                voice: match line.voice {
                    Voice::Me => LineVoice::Me,
                    Voice::Remote(speaker) => LineVoice::Remote {
                        speaker: speaker.map(meeting::SpeakerId::get),
                    },
                },
                name: detail.voice_name(line.voice),
                dictation: line.dictation,
            },
            Row::Pause(pause) => TranscriptRow::Pause {
                at: ms(pause.at),
                length: pause.length.map(ms),
            },
        });
    }
    rows.extend(moments.map(|moment| TranscriptRow::Moment {
        id: moment.id.get(),
        at: ms(moment.at),
    }));
    rows
}

/// Options for exporting settings, modes, and/or word list to a JSON file.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct SettingsExportOptions {
    pub include_settings: bool,
    pub include_modes: bool,
    pub include_word_list: bool,
    #[cfg_attr(test, ts(type = "Record<string, unknown> | null"))]
    pub appearance: Option<serde_json::Map<String, serde_json::Value>>,
    #[cfg_attr(test, ts(type = "Record<string, unknown> | null"))]
    pub reading: Option<serde_json::Map<String, serde_json::Value>>,
}

/// Summary of a chosen settings export file before the user confirms import.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct SettingsImportPreview {
    #[cfg_attr(test, ts(type = "number"))]
    pub token: u64,
    pub file_name: String,
    pub has_settings: bool,
    pub has_appearance: bool,
    pub has_reading: bool,
    pub modes_count: Option<u32>,
    pub custom_modes_count: Option<u32>,
    pub word_rules_count: Option<u32>,
}

/// What sections to apply from a staged settings import file.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is an independent import option"
)]
pub struct SettingsImportOptions {
    #[cfg_attr(test, ts(type = "number"))]
    pub token: u64,
    pub include_settings: bool,
    pub include_modes: bool,
    pub include_word_list: bool,
    pub modes_strategy: ImportStrategy,
    pub word_list_strategy: ImportStrategy,
    pub fix_past_meetings: bool,
}

/// Outcome of applying a staged settings import.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct SettingsImportResult {
    pub settings_imported: bool,
    #[cfg_attr(test, ts(type = "Record<string, unknown> | null"))]
    pub appearance: Option<serde_json::Map<String, serde_json::Value>>,
    #[cfg_attr(test, ts(type = "Record<string, unknown> | null"))]
    pub reading: Option<serde_json::Map<String, serde_json::Value>>,
    pub modes_added: u32,
    pub modes_skipped: u32,
    pub modes_replaced: bool,
    pub word_rules_added: u32,
    pub word_rules_skipped: u32,
    pub word_rules_replaced: bool,
    /// Non-fatal warnings from partial failures (e.g. refix or word-list error
    /// after settings already applied).
    pub warnings: Vec<String>,
}

pub fn ms(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

fn unix_ms(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, ms)
}

#[cfg(test)]
mod tests {
    use std::num::{NonZeroU16, NonZeroU32};

    use crate::library::Library;
    use monday_core::Event;
    use monday_core::audio::opus_file::OpusWriter;
    use monday_core::data_dir::DataDir;
    use monday_core::meeting::{MeetingId, Source, Span, Track};
    use monday_core::notes::{Author, NewNote, NoteKind, ProviderKind};
    use monday_core::store::{Processed, Store, track_path};

    use super::*;
    use crate::state::Playhead;

    fn at(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    #[test]
    fn model_ids_match_the_core() {
        for speech in models::SpeechModel::ALL {
            let mirror = SpeechModel::from(speech);
            assert_eq!(
                serde_json::to_string(&mirror).unwrap(),
                serde_json::to_string(&speech).unwrap()
            );
            assert_eq!(models::SpeechModel::from(mirror), speech);
        }
        // The TypeScript unions list every value the core has.
        let decl = CleanupStyle::decl(&ts_rs::Config::default());
        let values = cleanup::Styling::ALL.iter().map(|v| v.value());
        let values = values.chain(cleanup::Structure::ALL.iter().map(|v| v.value()));
        for value in values.chain(cleanup::Context::ALL.iter().map(|v| v.value())) {
            assert!(decl.contains(&format!("\"{value}\"")), "{value} in {decl}");
        }
        let packs = models::SpeechModel::ALL.map(models::Pack::from);
        let cleanup = models::CleanupModel::ALL.map(models::Pack::from);
        for pack in packs.into_iter().chain(cleanup) {
            let mirror = Pack::from(pack);
            let json = serde_json::to_string(&mirror).unwrap();
            assert_eq!(json, format!("\"{}\"", pack.id()));
            assert_eq!(serde_json::from_str::<Pack>(&json).unwrap(), mirror);
            assert_eq!(models::Pack::from(mirror), pack);
        }
    }

    fn setup() -> (tempfile::TempDir, Store, AppState) {
        let dir = tempfile::tempdir().unwrap();
        let data = DataDir::new(dir.path());
        let store = Store::open(&data).unwrap();
        let library = Library::open(&data).unwrap();
        let installed = vec![models::SpeechModel::default().into()];
        let state = AppState::new(
            installed,
            library,
            settings::Settings::default(),
            Vec::new(),
        );
        (dir, store, state)
    }

    fn shown(state: &AppState) -> Option<u64> {
        Overview::new(state, 0, 0).shown
    }

    #[test]
    fn importing_reports_stages_and_keeps_the_meeting_being_read() {
        let (_dir, store, mut state) = setup();
        let old = store.create_meeting(UNIX_EPOCH).unwrap();
        state.library.reload().unwrap();
        let file = std::path::PathBuf::from("Standup.m4a");
        state.apply(&Event::Importing {
            file: file.clone(),
            progress: 0.42,
        });
        let task = Overview::new(&state, 0, 0).import.unwrap();
        assert_eq!(task.name, "Standup.m4a");
        assert!(
            matches!(task.state, ImportState::Transcribing { progress } if (progress - 0.42).abs() < f32::EPSILON)
        );

        let imported = store.create_meeting(UNIX_EPOCH + at(60)).unwrap();
        state.apply(&Event::Imported { meeting: imported });
        assert_eq!(shown(&state), Some(old.get()));
        assert!(matches!(
            Overview::new(&state, 0, 0).import.unwrap().state,
            ImportState::Identifying { progress: None }
        ));
        state.apply(&Event::Processing {
            meeting: imported,
            progress: 0.25,
        });
        assert!(matches!(
            Overview::new(&state, 0, 0).import.unwrap().state,
            ImportState::Identifying {
                progress: Some(0.25)
            }
        ));

        state.apply(&Event::MeetingReady { meeting: imported });
        assert_eq!(shown(&state), Some(old.get()));
        assert!(!state.is_importing());
        assert!(
            matches!(Overview::new(&state, 0, 0).import.unwrap().state, ImportState::Ready { meeting } if meeting == imported.get())
        );

        state.apply(&Event::Importing {
            file,
            progress: 0.0,
        });
        assert!(state.import_result.is_none());
        state.import.as_mut().unwrap().cancelling = true;
        state.apply(&Event::Importing {
            file: "Standup.m4a".into(),
            progress: 0.1,
        });
        assert!(matches!(
            Overview::new(&state, 0, 0).import.unwrap().state,
            ImportState::Cancelling
        ));
        state.apply(&Event::ImportCancelled);
        assert!(matches!(
            Overview::new(&state, 0, 0).import.unwrap().state,
            ImportState::Cancelled
        ));
        state.import_result = None;
        assert!(Overview::new(&state, 0, 0).import.is_none());
    }

    #[test]
    fn a_failed_import_keeps_its_error_through_cleanup_failure_events() {
        let (_dir, _store, mut state) = setup();
        let meeting = meeting::MeetingId::new(1);
        state.apply(&Event::Importing {
            file: "Standup.m4a".into(),
            progress: 0.4,
        });
        state.apply(&Event::Imported { meeting });
        state.apply(&Event::MeetingFailed {
            meeting,
            error: "Could not remove unfinished meeting".into(),
        });
        state.apply(&Event::ImportFailed {
            error: "Could not remove unfinished meeting".into(),
        });
        assert!(matches!(Overview::new(&state, 0, 0).import.unwrap().state,
            ImportState::Failed { error } if error == "Could not remove unfinished meeting"));
        assert!(state.problems.is_empty());
    }

    #[test]
    fn the_meeting_shown_is_the_selected_one_then_the_live_one_then_the_newest() {
        let (_dir, store, mut state) = setup();
        assert_eq!(shown(&state), None);
        let old = store.create_meeting(UNIX_EPOCH).unwrap();
        let new = store.create_meeting(UNIX_EPOCH + at(60)).unwrap();
        state.library.reload().unwrap();
        assert_eq!(shown(&state), Some(new.get()));
        state.library.selection = library::Selection::Meeting(old);
        assert_eq!(shown(&state), Some(old.get()));

        // Closing the current meeting shows none selected, even when meetings exist.
        state.library.selection = library::Selection::None;
        assert_eq!(shown(&state), None);
        state.library.reload().unwrap();
        assert_eq!(shown(&state), None);

        // A recording comes to the front, and stays there once it stops.
        let live = store.create_meeting(UNIX_EPOCH + at(30)).unwrap();
        state.apply(&Event::RecordingStarted { meeting: live });
        assert_eq!(shown(&state), Some(live.get()));
        state.apply(&Event::RecordingStopped { meeting: live });
        assert_eq!(shown(&state), Some(live.get()));

        // Until it is deleted.
        store.delete_meeting(live).unwrap();
        state.apply(&Event::MeetingDeleted { meeting: live });
        assert_eq!(shown(&state), Some(new.get()));
    }

    #[test]
    fn a_detail_holds_lines_and_pauses_in_order() {
        let (_dir, store, state) = setup();
        let id = store.create_meeting(UNIX_EPOCH).unwrap();
        for (start, source, text) in [(0, Source::Mic, "Hello."), (9, Source::System, "Hi.")] {
            let span = Span::between(at(start), at(start + 1));
            store.insert_segment(id, source, span, text, &[]).unwrap();
        }
        store.start_pause(id, at(5)).unwrap();
        store.end_pause(id, at(30)).unwrap();
        let detail = Detail::new(&state.library.load(id).unwrap().unwrap());
        assert_eq!(detail.paused, 30_000);
        assert_eq!(detail.meeting.title, format!("Meeting {id}"));
        assert_eq!(detail.given_title, None);
        let rows: Vec<String> = detail
            .rows
            .iter()
            .map(|row| match row {
                TranscriptRow::Line { at, text, name, .. } => format!("{at} {name}: {text}"),
                TranscriptRow::Pause { at, length } => format!("{at} paused {length:?}"),
                TranscriptRow::Moment { id, at } => format!("{at} moment {id}"),
            })
            .collect();
        assert_eq!(
            rows,
            [
                "0 Me: Hello.",
                "5000 paused Some(30000)",
                "9000 Remote: Hi."
            ]
        );
        let missing = state.library.load(MeetingId::new(99)).unwrap();
        assert!(missing.is_none());
    }

    #[test]
    fn note_sources_identify_saved_lines_even_when_they_share_a_timestamp() {
        let (_dir, store, state) = setup();
        let meeting = store.create_meeting(UNIX_EPOCH).unwrap();
        let span = Span::between(at(15), at(16));
        let first = store
            .insert_segment(meeting, Source::Mic, span, "Can we start Monday?", &[])
            .unwrap();
        let second = store
            .insert_segment(meeting, Source::System, span, "Yes, Monday works.", &[])
            .unwrap();
        store
            .replace_notes(
                meeting,
                &Author {
                    provider: ProviderKind::Ollama,
                    model: None,
                },
                None,
                UNIX_EPOCH,
                &[NewNote {
                    kind: NoteKind::Decision,
                    text: "The pilot starts Monday.".into(),
                    sources: vec![first.id, second.id],
                }],
            )
            .unwrap();

        let detail = Detail::new(&state.library.load(meeting).unwrap().unwrap());
        let notes = serde_json::to_value(detail.notes.unwrap()).unwrap();
        assert_eq!(notes["sections"][0]["kind"], "decision");
        assert_eq!(
            notes["sections"][0]["items"][0],
            serde_json::json!({
                "text": "The pilot starts Monday.",
                "sources": [first.id.get(), second.id.get()],
            })
        );
        assert!(detail.rows.iter().any(|row| matches!(row,
            TranscriptRow::Line { id, at: 15_000, text, .. }
                if *id == second.id.get() && text == "Yes, Monday works."
        )));
    }

    #[test]
    fn only_the_meeting_on_screen_can_be_listened_to() {
        let (_dir, store, mut state) = setup();
        let left = store.create_meeting(UNIX_EPOCH).unwrap();
        let opened = store.create_meeting(UNIX_EPOCH + at(60)).unwrap();
        state.library.reload().unwrap();
        let playhead = |meeting| Playhead {
            meeting,
            at: at(3),
            playing: true,
            example: None,
        };
        state.library.selection = library::Selection::Meeting(opened);
        // A request on its way when its meeting was left.
        assert!(!state.place_player(playhead(left)));
        assert_eq!(state.playhead, None);
        assert!(state.place_player(playhead(opened)));
        assert_eq!(state.playhead, Some(playhead(opened)));
        assert!(!state.place_player(playhead(left)));
        assert_eq!(state.playhead, Some(playhead(opened)));
    }

    #[test]
    fn a_meeting_plays_to_the_end_of_what_was_recorded() {
        let (dir, store, mut state) = setup();
        let meeting = store.create_meeting(UNIX_EPOCH).unwrap();
        let end = |state: &mut AppState| {
            state.library.reload().unwrap();
            Detail::new(&state.library.load(meeting).unwrap().unwrap()).end
        };
        assert_eq!(end(&mut state), 0);
        let span = Span::between(at(8), at(10));
        store
            .insert_segment(meeting, Source::Mic, span, "Hello.", &[])
            .unwrap();
        assert_eq!(end(&mut state), 10_000);
        // After a crash, the audio runs on past the last line.
        store.recover().unwrap();
        assert_eq!(end(&mut state), 10_000);
        let data = DataDir::new(dir.path());
        for (source, seconds) in [(Source::Mic, 12), (Source::System, 11)] {
            let audio_path = track_path(&data, meeting, source);
            std::fs::create_dir_all(audio_path.parent().unwrap()).unwrap();
            let mut writer = OpusWriter::create(&audio_path, 1).unwrap();
            writer.write_silence(seconds * 48_000).unwrap();
            writer.finish().unwrap();
            store
                .add_track(&Track {
                    meeting,
                    source,
                    audio_path,
                    sample_rate_hz: NonZeroU32::new(48_000).unwrap(),
                    channels: NonZeroU16::MIN,
                })
                .unwrap();
        }
        assert_eq!(end(&mut state), 12_000);
        // Paused time is in its length and not in its audio.
        store.start_pause(meeting, at(12)).unwrap();
        store.end_pause(meeting, at(30)).unwrap();
        store
            .finish_processing(meeting, &Processed::default(), UNIX_EPOCH + at(50))
            .unwrap();
        assert_eq!(end(&mut state), 20_000);
    }

    #[test]
    fn ollama_recipient_reflects_whether_the_address_is_unset_local_or_remote() {
        let (_dir, _store, mut state) = setup();
        state.settings.ollama_url = None;
        let unset = Overview::new(&state, 0, 0).settings.notes;
        assert_eq!(unset.ollama_url, None);
        assert_eq!(unset.ollama_to, Recipient::ThisDevice);

        state.settings.ollama_url = Some("http://localhost:11434".to_owned());
        let local = Overview::new(&state, 0, 0).settings.notes;
        assert_eq!(local.ollama_url.as_deref(), Some("http://localhost:11434"));
        assert_eq!(local.ollama_to, Recipient::ThisDevice);

        state.settings.ollama_url = Some("http://100.64.0.5:11434".to_owned());
        let remote = Overview::new(&state, 0, 0).settings.notes;
        assert_eq!(
            remote.ollama_url.as_deref(),
            Some("http://100.64.0.5:11434")
        );
        assert_eq!(remote.ollama_to, Recipient::AnotherComputer);
    }

    #[test]
    fn portal_shortcuts_replace_stored_keys_in_overview() {
        use crate::hotkeys::{PortalState, PortalTriggers};
        use crate::settings::PerShortcut;

        let (_dir, _store, mut state) = setup();
        state.apply_portal_state(PortalState {
            can_configure: true,
            triggers: PortalTriggers {
                shortcuts: PerShortcut {
                    record: "Ctrl+Alt+R".to_owned(),
                    pause: "Ctrl+Alt+P".to_owned(),
                    mark: "Ctrl+Alt+M".to_owned(),
                    dictate: "Ctrl+Alt+D".to_owned(),
                    paste_last: "Meta+Alt+V".to_owned(),
                    command: "Ctrl+Alt+E".to_owned(),
                    change_mode: "Ctrl+Alt+S".to_owned(),
                },
                cancel: "Ctrl+Alt+X".to_owned(),
            },
            error: None,
        });
        let settings = Overview::new(&state, 0, 0).settings;
        assert_eq!(settings.shortcuts, ShortcutsMode::Portal);
        assert!(settings.can_configure_shortcuts);
        assert_eq!(settings.shortcuts_error, None);
        assert_eq!(settings.record.keys, "Ctrl+Alt+R");
        assert_eq!(settings.paste_last.keys, "Meta+Alt+V");
        assert_eq!(settings.cancel.keys, "Ctrl+Alt+X");

        state.clear_portal_state();
        let cleared = Overview::new(&state, 0, 0).settings;
        assert_eq!(cleared.shortcuts, ShortcutsMode::initial());
        assert!(!cleared.can_configure_shortcuts);
        assert_eq!(cleared.shortcuts_error, None);
        assert_eq!(cleared.cancel.keys, "");
    }

    #[test]
    fn moments_interleave_with_lines_and_pauses_in_meeting_order() {
        let (_dir, store, mut state) = setup();
        let meeting = store.create_meeting(SystemTime::UNIX_EPOCH).unwrap();
        store
            .insert_segment(
                meeting,
                Source::Mic,
                Span::between(at(5), at(8)),
                "First line",
                &[],
            )
            .unwrap();
        store
            .insert_segment(
                meeting,
                Source::Mic,
                Span::between(at(20), at(25)),
                "Second line",
                &[],
            )
            .unwrap();
        store.start_pause(meeting, at(15)).unwrap();
        store.end_pause(meeting, at(3)).unwrap();
        let m1 = store.add_moment(meeting, at(2)).unwrap();
        let m2 = store.add_moment(meeting, at(12)).unwrap();
        let m3 = store.add_moment(meeting, at(30)).unwrap();

        state.library.reload().unwrap();
        let loaded = state.library.load(meeting).unwrap().unwrap();
        let detail = Detail::new(&loaded);
        assert_eq!(
            detail
                .moments
                .iter()
                .map(|m| (m.id, m.at))
                .collect::<Vec<_>>(),
            [
                (m1.id.get(), 2_000),
                (m2.id.get(), 12_000),
                (m3.id.get(), 30_000)
            ]
        );
        let kinds: Vec<_> = detail
            .rows
            .iter()
            .map(|row| match row {
                TranscriptRow::Moment { at, .. } => format!("moment@{at}"),
                TranscriptRow::Line { at, .. } => format!("line@{at}"),
                TranscriptRow::Pause { at, .. } => format!("pause@{at}"),
            })
            .collect();
        assert_eq!(
            kinds,
            [
                "moment@2000",
                "line@5000",
                "moment@12000",
                "pause@15000",
                "line@20000",
                "moment@30000",
            ]
        );
    }
}
