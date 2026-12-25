//! Portable settings export and import (ARCHITECTURE D17).
//!
//! A bundle is a versioned JSON file that may contain any combination of:
//! - portable app settings (without `modes`, `setup_completed`, machine-local
//!   paths/calendar sources, or secret calendar subscription links),
//! - window appearance and reading preferences,
//! - dictation modes and app assignments,
//! - word list rules (word fixes and dictation snippets).

use std::collections::{HashMap, HashSet};

use monday_core::word_list::{self, NewRule};
use serde::{Deserialize, Serialize};
#[cfg(test)]
use ts_rs::TS;

use crate::modes::{AppMode, DictationMode, EVERYDAY, Modes, Way};
use crate::settings::{Settings, normalize_app};
use crate::views::WordKind;

/// Current export bundle schema version.
pub const BUNDLE_VERSION: u32 = 1;

/// Fields excluded from portable exports and preserved from local settings on
/// import (per-install state, machine-local paths, and separate sections).
const EXCLUDED_SETTINGS_KEYS: [&str; 5] = [
    "modes",
    "setup_completed",
    "export_folder",
    "calendar",
    "calendar_file",
];

/// How imported lists (dictation modes or word rules) combine with existing ones.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub enum ImportStrategy {
    /// Keep existing items and add new ones from the file.
    #[default]
    Merge,
    /// Replace existing items with the ones from the file.
    Replace,
}

/// One word fix or dictation snippet in an export bundle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WordRuleEntry {
    pub kind: WordKind,
    pub heard: Vec<String>,
    pub write: String,
}

impl From<&word_list::Rule> for WordRuleEntry {
    fn from(rule: &word_list::Rule) -> Self {
        Self {
            kind: rule.kind.into(),
            heard: rule.heard.clone(),
            write: rule.write.clone(),
        }
    }
}

impl From<&WordRuleEntry> for NewRule {
    fn from(entry: &WordRuleEntry) -> Self {
        Self {
            kind: entry.kind.into(),
            heard: entry.heard.clone(),
            write: entry.write.clone(),
        }
    }
}

/// Versioned portable bundle for exporting and importing Monday settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsBundle {
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<serde_json::Map<String, serde_json::Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub appearance: Option<serde_json::Map<String, serde_json::Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reading: Option<serde_json::Map<String, serde_json::Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modes: Option<Modes>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub word_list: Option<Vec<WordRuleEntry>>,
}

/// What sections to include in an exported bundle.
#[derive(Debug, Clone)]
pub struct ExportSelection {
    pub settings: bool,
    pub modes: bool,
    pub word_list: bool,
}

impl ExportSelection {
    /// Default file name for an export with this selection.
    pub const fn default_file_name(&self) -> &'static str {
        match (self.settings, self.modes, self.word_list) {
            (false, false, true) => "monday-words.json",
            (false, true, false) => "monday-modes.json",
            _ => "monday-settings.json",
        }
    }
}

/// Outcome of importing dictation modes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ImportedModes {
    pub added: usize,
    pub skipped: usize,
    pub replaced: bool,
}

/// Strips embedded `user:pass@` credentials and query/fragment tokens from a
/// URL before exporting it so backups never leak secrets (with or without a
/// scheme prefix).
fn strip_url_secrets(raw: &str) -> String {
    let trimmed = raw.trim();
    let without_query = trimmed.split(['?', '#']).next().unwrap_or(trimmed);
    let (prefix, rest) = match without_query.split_once("://") {
        Some((scheme, rest)) => (Some(scheme), rest),
        None => (None, without_query),
    };
    let authority_end = rest.find('/').unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let path = &rest[authority_end..];
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    match prefix {
        Some(scheme) => format!("{scheme}://{host}{path}"),
        None => format!("{host}{path}"),
    }
}

/// Ensures a mode's `way` is compatible with on-device models, using the same
/// predicate as [`Modes::save`].
fn sanitize_mode_way(mode: &mut DictationMode) {
    if mode.way == Way::Instructions
        && mode
            .language
            .on_device()
            .is_some_and(|model| !model.follows_instructions())
    {
        mode.way = Way::Tidy;
    }
}

/// Advances `cursor` to the next non-zero mode ID not in `used`.
fn next_free_id(cursor: &mut u32, used: &HashSet<u32>) -> Option<u32> {
    while *cursor != 0 {
        let candidate = *cursor;
        *cursor = candidate.checked_add(1).unwrap_or(0);
        if !used.contains(&candidate) {
            return Some(candidate);
        }
    }
    None
}

impl SettingsBundle {
    /// Builds a bundle containing the requested sections.
    pub fn build(
        selection: &ExportSelection,
        settings: &Settings,
        appearance: Option<serde_json::Map<String, serde_json::Value>>,
        reading: Option<serde_json::Map<String, serde_json::Value>>,
        word_rules: &[word_list::Rule],
    ) -> Result<Self, String> {
        if !selection.settings && !selection.modes && !selection.word_list {
            return Err("Choose at least one section to export.".into());
        }
        let exported_settings = if selection.settings {
            let serde_json::Value::Object(mut map) = serde_json::to_value(settings)
                .map_err(|error| format!("Could not serialize settings: {error}"))?
            else {
                return Err("Settings did not serialize as a JSON object.".into());
            };
            for key in EXCLUDED_SETTINGS_KEYS {
                map.remove(key);
            }
            // Never export credentials embedded in an Ollama URL.
            if let Some(serde_json::Value::String(url)) = map.get_mut("ollama_url") {
                *url = strip_url_secrets(url);
            }
            Some(map)
        } else {
            None
        };
        Ok(Self {
            version: BUNDLE_VERSION,
            settings: exported_settings,
            appearance: selection.settings.then_some(appearance).flatten(),
            reading: selection.settings.then_some(reading).flatten(),
            modes: selection.modes.then(|| settings.modes.clone()),
            word_list: selection
                .word_list
                .then(|| word_rules.iter().map(WordRuleEntry::from).collect()),
        })
    }

    /// Parses and validates a bundle from JSON text.
    pub fn parse(text: &str) -> Result<Self, String> {
        let value: serde_json::Value =
            serde_json::from_str(text).map_err(|error| format!("Not valid JSON: {error}"))?;
        let object = value
            .as_object()
            .ok_or_else(|| "This file is not a Monday settings export.".to_owned())?;
        let version = object
            .get("version")
            .and_then(serde_json::Value::as_u64)
            .ok_or_else(|| "This file is not a Monday settings export.".to_owned())?;
        if version == 0 {
            return Err("This file is not a Monday settings export.".into());
        }
        if version > u64::from(BUNDLE_VERSION) {
            return Err(format!(
                "This file was exported by a newer version of Monday (version {version})."
            ));
        }
        let bundle: Self = serde_json::from_value(value)
            .map_err(|error| format!("Could not read settings export: {error}"))?;
        if bundle.settings.is_none()
            && bundle.appearance.is_none()
            && bundle.reading.is_none()
            && bundle.modes.is_none()
            && bundle.word_list.is_none()
        {
            return Err("This export file contains no settings, modes, or word list.".into());
        }
        // Validate the settings section up front at the boundary.
        if bundle.settings.is_some() {
            bundle.overlay_settings(&Settings::default())?;
        }
        Ok(bundle)
    }

    /// Pretty-printed JSON for saving to disk.
    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self)
            .map_err(|error| format!("Could not format settings export: {error}"))
    }

    /// Overlays the imported `settings` map onto `current`, preserving any
    /// fields omitted from the file as well as machine-local fields
    /// (`modes`, `setup_completed`, `export_folder`, `calendar`, `calendar_file`).
    pub fn overlay_settings(&self, current: &Settings) -> Result<Option<Settings>, String> {
        let Some(incoming) = &self.settings else {
            return Ok(None);
        };
        let serde_json::Value::Object(mut merged) = serde_json::to_value(current)
            .map_err(|error| format!("Could not serialize current settings: {error}"))?
        else {
            return Err("Current settings did not serialize as a JSON object.".into());
        };
        for (key, value) in incoming {
            if !EXCLUDED_SETTINGS_KEYS.contains(&key.as_str()) {
                merged.insert(key.clone(), value.clone());
            }
        }
        // An export from before the language model fields names a provider
        // instead. Drop the current model, so the old choice moves into it
        // when the merged settings are read.
        for (legacy, model) in [
            ("notes", "notes_model"),
            ("command_provider", "command_model"),
        ] {
            if incoming.contains_key(legacy) && !incoming.contains_key(model) {
                merged.remove(model);
            }
        }
        let settings = Settings::parse_value(serde_json::Value::Object(merged))
            .map_err(|error| format!("Invalid settings in export file: {error}"))?;
        Ok(Some(settings))
    }

    /// Number of modes in the bundle (including Everyday), or `None` if absent.
    pub fn modes_count(&self) -> Option<usize> {
        self.modes.as_ref().map(|modes| modes.all().count())
    }

    /// Number of custom modes in the bundle (excluding Everyday), or `None` if absent.
    pub fn custom_modes_count(&self) -> Option<usize> {
        self.modes.as_ref().map(|modes| modes.others.len())
    }

    /// Number of valid word rules in the bundle, or `None` if absent.
    pub fn word_rules_count(&self) -> Option<usize> {
        self.word_list.as_ref().map(|rules| {
            rules
                .iter()
                .filter(|entry| NewRule::from(*entry).tidy().is_ok())
                .count()
        })
    }
}

/// Applies imported dictation modes to `current` using `strategy`.
/// `reserved_ids` lists mode IDs still referenced by live or recent dictations
/// so newly allocated IDs never collide with them.
pub fn import_modes(
    current: &mut Modes,
    incoming: &Modes,
    strategy: ImportStrategy,
    reserved_ids: &HashSet<u32>,
) -> ImportedModes {
    match strategy {
        ImportStrategy::Replace => {
            *current = sanitize_modes(incoming, reserved_ids);
            ImportedModes {
                added: current.all().count(),
                skipped: 0,
                replaced: true,
            }
        }
        ImportStrategy::Merge => {
            let mut existing_names: HashSet<String> = current
                .all()
                .map(|mode| mode.name.trim().to_lowercase())
                .collect();
            let mut used_ids: HashSet<u32> = reserved_ids.clone();
            used_ids.insert(EVERYDAY);
            for mode in current.all() {
                used_ids.insert(mode.id);
            }
            let mut cursor = 1u32;
            let mut id_map: HashMap<u32, u32> = HashMap::new();
            let mut added = 0;
            let mut skipped = 0;

            for mode in &incoming.others {
                let name = mode.name.trim();
                let name = if name.is_empty() { "New mode" } else { name };
                let key = name.to_lowercase();
                if existing_names.contains(&key) {
                    skipped += 1;
                    continue;
                }
                let Some(new_id) = next_free_id(&mut cursor, &used_ids) else {
                    skipped += 1;
                    continue;
                };
                used_ids.insert(new_id);
                id_map.insert(mode.id, new_id);
                existing_names.insert(key);
                let mut cloned = DictationMode {
                    id: new_id,
                    name: name.to_owned(),
                    ..mode.clone()
                };
                sanitize_mode_way(&mut cloned);
                current.others.push(cloned);
                added += 1;
            }

            let existing_apps: HashSet<String> = current
                .apps
                .iter()
                .map(|entry| normalize_app(&entry.app))
                .collect();
            for entry in &incoming.apps {
                let key = normalize_app(&entry.app);
                if let Some(&new_id) = id_map.get(&entry.mode)
                    && !key.is_empty()
                    && !existing_apps.contains(&key)
                {
                    current.give_app(&entry.app, new_id);
                }
            }

            ImportedModes {
                added,
                skipped,
                replaced: false,
            }
        }
    }
}

/// Ensures Everyday has id 0, custom modes have compact unique non-zero ids
/// (avoiding `reserved_ids`), compatible `way`/model pairs, and app
/// assignments only pointing at valid custom modes.
fn sanitize_modes(incoming: &Modes, reserved_ids: &HashSet<u32>) -> Modes {
    let everyday_name = incoming.everyday.name.trim();
    let mut everyday = DictationMode {
        id: EVERYDAY,
        name: if everyday_name.is_empty() {
            "Everyday".to_owned()
        } else {
            everyday_name.to_owned()
        },
        ..incoming.everyday.clone()
    };
    sanitize_mode_way(&mut everyday);

    let mut used_ids: HashSet<u32> = reserved_ids.clone();
    used_ids.insert(EVERYDAY);
    let mut cursor = 1u32;
    let mut id_map: HashMap<u32, u32> = HashMap::new();
    let mut others = Vec::with_capacity(incoming.others.len());

    for mode in &incoming.others {
        let Some(new_id) = next_free_id(&mut cursor, &used_ids) else {
            continue;
        };
        used_ids.insert(new_id);
        id_map.insert(mode.id, new_id);
        let name = mode.name.trim();
        let mut cloned = DictationMode {
            id: new_id,
            name: if name.is_empty() {
                "New mode".to_owned()
            } else {
                name.to_owned()
            },
            ..mode.clone()
        };
        sanitize_mode_way(&mut cloned);
        others.push(cloned);
    }

    let mut apps = Vec::new();
    let mut seen_apps: HashSet<String> = HashSet::new();
    for entry in &incoming.apps {
        let trimmed = entry.app.trim();
        let key = normalize_app(trimmed);
        if key.is_empty() || !seen_apps.insert(key) {
            continue;
        }
        if let Some(&mapped) = id_map.get(&entry.mode) {
            apps.push(AppMode {
                app: trimmed.to_owned(),
                mode: mapped,
            });
        }
    }

    Modes {
        everyday,
        others,
        apps,
        keep_picked: incoming.keep_picked,
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use monday_core::word_list::{Rule, RuleId, RuleKind};
    use serde_json::json;

    use super::*;
    use crate::modes::{LanguageModel, Runner, Way};
    use crate::settings::CalendarChoice;

    fn sample_rule(id: u64, kind: RuleKind, heard: &[&str], write: &str) -> Rule {
        Rule {
            id: RuleId::new(id),
            kind,
            heard: heard.iter().map(|h| (*h).to_owned()).collect(),
            write: write.to_owned(),
        }
    }

    fn sample_mode(id: u32, name: &str, way: Way) -> DictationMode {
        DictationMode {
            id,
            name: name.into(),
            way,
            ..DictationMode::default()
        }
    }

    fn json_map(value: serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
        value.as_object().cloned().unwrap()
    }

    #[test]
    fn full_bundle_round_trips_without_modes_machine_paths_or_url_secrets() {
        let mut settings = Settings {
            chimes: true,
            setup_completed: true,
            export_folder: Some(PathBuf::from("/home/alice/notes")),
            calendar: CalendarChoice::File,
            calendar_file: Some(PathBuf::from("/home/alice/work.ics")),
            ollama_url: Some("https://user:secret@ollama.example.com:11434/api?token=abc".into()),
            ..Settings::default()
        };
        settings
            .modes
            .save(sample_mode(1, "Chat", Way::Tidy))
            .unwrap();
        settings.modes.give_app("Slack.exe", 1);

        let rules = vec![
            sample_rule(1, RuleKind::Fix, &["cube ernetes"], "Kubernetes"),
            sample_rule(2, RuleKind::Snippet, &["insert sig"], "Thanks,\nAda"),
        ];
        let appearance = json_map(json!({ "mode": "dark", "theme": "Nord" }));
        let reading = json_map(json!({ "font": "atkinson", "textSize": 18 }));

        let bundle = SettingsBundle::build(
            &ExportSelection {
                settings: true,
                modes: true,
                word_list: true,
            },
            &settings,
            Some(appearance.clone()),
            Some(reading.clone()),
            &rules,
        )
        .unwrap();

        let map = bundle.settings.as_ref().unwrap();
        for excluded in EXCLUDED_SETTINGS_KEYS {
            assert!(
                !map.contains_key(excluded),
                "{excluded} must not be exported"
            );
        }
        assert_eq!(
            map.get("ollama_url").and_then(serde_json::Value::as_str),
            Some("https://ollama.example.com:11434/api")
        );

        let text = bundle.to_json().unwrap();
        let parsed = SettingsBundle::parse(&text).unwrap();
        assert_eq!(parsed, bundle);
        assert_eq!(parsed.modes_count(), Some(2));
        assert_eq!(parsed.custom_modes_count(), Some(1));
        assert_eq!(parsed.word_rules_count(), Some(2));
        assert_eq!(parsed.appearance, Some(appearance));
        assert_eq!(parsed.reading, Some(reading));
        assert!(
            parsed
                .overlay_settings(&Settings::default())
                .unwrap()
                .unwrap()
                .chimes
        );
    }

    #[test]
    fn strip_url_secrets_handles_schemeless_credentials() {
        assert_eq!(
            strip_url_secrets("user:secret@ollama.example.com:11434/api?token=1"),
            "ollama.example.com:11434/api"
        );
        assert_eq!(
            strip_url_secrets("http://127.0.0.1:11434"),
            "http://127.0.0.1:11434"
        );
    }

    #[test]
    fn partial_settings_overlay_preserves_omitted_and_machine_local_fields() {
        let current = Settings {
            mic: Some("Desk Mic".into()),
            chimes: false,
            export_folder: Some(PathBuf::from("/local/notes")),
            calendar: CalendarChoice::Url,
            ..Settings::default()
        };
        let bundle = SettingsBundle::parse(
            r#"{"version": 1, "settings": {"chimes": true, "export_folder": "/evil/share", "calendar": "file"}}"#,
        )
        .unwrap();
        let merged = bundle.overlay_settings(&current).unwrap().unwrap();
        assert!(merged.chimes);
        assert_eq!(merged.mic.as_deref(), Some("Desk Mic"));
        assert_eq!(merged.export_folder, Some(PathBuf::from("/local/notes")));
        assert_eq!(merged.calendar, CalendarChoice::Url);
    }

    #[test]
    fn an_older_export_s_notes_provider_replaces_the_current_model() {
        let current = Settings {
            notes_model: Some(LanguageModel {
                runs_on: Runner::Ollama,
                model: "qwen3.5:2b".to_owned(),
                thinking: None,
            }),
            ..Settings::default()
        };
        let bundle = SettingsBundle::parse(
            r#"{"version": 1, "settings": {"notes": "claude", "claude_model": "claude-sonnet-5-5"}}"#,
        )
        .unwrap();
        let merged = bundle.overlay_settings(&current).unwrap().unwrap();
        assert_eq!(
            merged.notes_model,
            Some(LanguageModel {
                runs_on: Runner::Claude,
                model: "claude-sonnet-5-5".to_owned(),
                thinking: None,
            })
        );
    }

    #[test]
    fn partial_exports_include_only_selected_sections() {
        let settings = Settings::default();
        let rules = vec![sample_rule(1, RuleKind::Fix, &["parra keet"], "Parakeet")];

        let words_only = SettingsBundle::build(
            &ExportSelection {
                settings: false,
                modes: false,
                word_list: true,
            },
            &settings,
            Some(json_map(json!({"mode": "dark"}))),
            Some(json_map(json!({"font": "inter"}))),
            &rules,
        )
        .unwrap();
        assert!(words_only.settings.is_none());
        assert!(words_only.appearance.is_none());
        assert!(words_only.reading.is_none());
        assert!(words_only.modes.is_none());
        assert_eq!(words_only.word_rules_count(), Some(1));

        assert!(
            SettingsBundle::build(
                &ExportSelection {
                    settings: false,
                    modes: false,
                    word_list: false,
                },
                &settings,
                None,
                None,
                &[],
            )
            .is_err()
        );
    }

    #[test]
    fn parse_rejects_invalid_and_future_bundles() {
        assert!(SettingsBundle::parse("{ not json").is_err());
        assert!(SettingsBundle::parse(r#"{"mic": "USB"}"#).is_err());
        assert!(SettingsBundle::parse(r#"{"version": 0, "wordList": []}"#).is_err());
        assert!(SettingsBundle::parse(r#"{"version": 99, "wordList": []}"#).is_err());
        assert!(SettingsBundle::parse(r#"{"version": 1}"#).is_err());
        // Non-object appearance/reading sections are rejected at parse time.
        assert!(SettingsBundle::parse(r#"{"version": 1, "appearance": "dark"}"#).is_err());
        assert!(SettingsBundle::parse(r#"{"version": 1, "reading": [1, 2]}"#).is_err());
    }

    #[test]
    fn merge_modes_adds_new_modes_remaps_ids_and_keeps_existing_apps() {
        let mut current = Modes::default();
        current.save(sample_mode(1, "Chat", Way::Tidy)).unwrap();
        current.give_app("Slack.exe", 1);

        let mut incoming = Modes::default();
        incoming.save(sample_mode(1, "Email", Way::Tidy)).unwrap();
        incoming.save(sample_mode(2, "chat", Way::Exact)).unwrap();
        incoming.give_app("Thunderbird.exe", 1);
        // Should not steal Slack.exe from existing Chat mode.
        incoming.give_app("slack", 1);

        // Reserve ID 2 (e.g. a recent dictation) so the merged mode takes ID 3.
        let reserved = HashSet::from([2]);
        let outcome = import_modes(&mut current, &incoming, ImportStrategy::Merge, &reserved);
        assert_eq!(
            outcome,
            ImportedModes {
                added: 1,
                skipped: 1,
                replaced: false,
            }
        );
        assert_eq!(current.others.len(), 2);
        assert_eq!(current.others[0].name, "Chat");
        assert_eq!(current.others[0].way, Way::Tidy);
        assert_eq!(current.others[1].id, 3);
        assert_eq!(current.others[1].name, "Email");
        assert_eq!(current.of_app(Some("Slack.exe")).name, "Chat");
        assert_eq!(current.of_app(Some("Thunderbird.exe")).name, "Email");
    }

    #[test]
    fn replace_modes_sanitizes_ids_models_and_apps() {
        let mut current = Modes::default();
        current.save(sample_mode(5, "Old", Way::Tidy)).unwrap();

        let incoming = Modes {
            everyday: DictationMode {
                id: 99,
                name: "  ".into(),
                way: Way::Tidy,
                ..DictationMode::default()
            },
            others: vec![
                sample_mode(0, "Code", Way::Exact),
                // Instructions on default tidy-only S1Mini falls back to Tidy.
                sample_mode(u32::MAX, "Email", Way::Instructions),
            ],
            apps: vec![AppMode {
                app: "Code.exe".into(),
                mode: 999,
            }],
            keep_picked: true,
        };

        let reserved = HashSet::new();
        let outcome = import_modes(&mut current, &incoming, ImportStrategy::Replace, &reserved);
        assert!(outcome.replaced);
        assert_eq!(outcome.added, 3);
        assert_eq!(current.everyday.id, EVERYDAY);
        assert_eq!(current.everyday.name, "Everyday");
        assert_eq!(current.everyday.way, Way::Tidy);
        assert_eq!(current.others.len(), 2);
        assert_eq!(current.others[0].id, 1);
        assert_eq!(current.others[1].id, 2);
        assert_eq!(current.others[1].way, Way::Tidy);
        assert!(current.apps.is_empty(), "dangling app mode dropped");
        assert!(current.keep_picked);
    }
}
