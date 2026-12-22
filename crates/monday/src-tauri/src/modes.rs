//! Dictation modes (ARCHITECTURE D27): saved ways of turning speech into
//! text. The app in front picks one; a dictation can be moved to another
//! while the user talks.
//!
//! The engine knows nothing of them. [`Settings::recipe`] turns a mode into
//! the [`Recipe`] the engine works from.

use monday_core::cleanup::{Style, Task};
use monday_core::dictation::{Recipe, Writer, Writing};
use monday_core::models::{CleanupModel, Pack, SpeechModel};
use monday_core::notes::{DEFAULT_OLLAMA_URL, Provider, Thinking};
use serde::{Deserialize, Serialize};
#[cfg(test)]
use ts_rs::TS;

use crate::dictation::Recipient;
use crate::settings::{Settings, app_entry, normalize_app, or_default};

/// Everyday's id. It covers every app no other mode has, and stays.
pub const EVERYDAY: u32 = 0;

/// What a mode does with the words it heard.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub enum Way {
    /// Keeps them all.
    #[default]
    Exact,
    /// Removes slips and lays the text out, as the mode's style says.
    Tidy,
    /// Follows the mode's instructions.
    Instructions,
}

/// What runs a language model.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub enum Runner {
    /// Monday, with a downloaded model.
    #[default]
    Device,
    /// Ollama at the address in the settings.
    Ollama,
    Claude,
    Codex,
    Gemini,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
#[serde(default, rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct LanguageModel {
    #[serde(deserialize_with = "or_default")]
    pub runs_on: Runner,
    /// What its runner calls it. Text, so a model this version does not know
    /// is kept.
    pub model: String,
    /// Only for Claude and Codex.
    #[serde(deserialize_with = "or_default")]
    #[cfg_attr(test, ts(type = r#""low" | "medium" | "high" | null"#))]
    pub thinking: Option<Thinking>,
}

impl Default for LanguageModel {
    fn default() -> Self {
        Self {
            runs_on: Runner::Device,
            model: CleanupModel::default().id().to_owned(),
            thinking: None,
        }
    }
}

impl LanguageModel {
    /// The downloaded model it names. One this version does not know is the
    /// default.
    pub(crate) fn on_device(&self) -> Option<CleanupModel> {
        (self.runs_on == Runner::Device).then(|| self.model.parse().unwrap_or_default())
    }
}

/// A saved way of turning speech into text. The style and the instructions
/// are both kept whichever is in use, so trying another way loses nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
#[serde(default, rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct DictationMode {
    pub id: u32,
    pub name: String,
    #[serde(deserialize_with = "or_default")]
    pub way: Way,
    #[serde(deserialize_with = "or_default")]
    #[cfg_attr(test, ts(type = "CleanupStyle"))]
    pub style: Style,
    pub instructions: String,
    /// The speech model by id. `None` is the one recordings use. Text, so a
    /// model this version does not know is kept.
    #[cfg_attr(test, ts(type = "SpeechModel | null"))]
    pub voice: Option<String>,
    pub language: LanguageModel,
}

impl DictationMode {
    fn everyday() -> Self {
        Self {
            id: EVERYDAY,
            name: "Everyday".into(),
            ..Self::default()
        }
    }

    /// What a language model is asked, if this mode uses one. Instructions
    /// nobody has written yet ask for nothing.
    fn task(&self) -> Option<Task> {
        match self.way {
            Way::Exact => None,
            Way::Tidy => Some(Task::Tidy(self.style)),
            Way::Instructions => {
                let text = self.instructions.trim();
                (!text.is_empty()).then(|| Task::Follow(text.to_owned()))
            }
        }
    }

    /// Whether it needs `pack`. The speech model of recordings is not a
    /// mode's own, so a mode that shares it does not count.
    pub fn needs(&self, pack: Pack) -> bool {
        match pack {
            Pack::Speech(speech) => self.voice.as_deref() == Some(speech.id()),
            Pack::Cleanup(cleanup) => {
                self.way != Way::Exact && self.language.on_device() == Some(cleanup)
            }
        }
    }
}

/// An app, and the mode it uses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppMode {
    /// As [`crate::settings::PasteApp::app`].
    pub app: String,
    pub mode: u32,
}

/// The modes, as `settings.json` keeps them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Modes {
    pub everyday: DictationMode,
    pub others: Vec<DictationMode>,
    /// One entry per app, so an app cannot have two modes.
    pub apps: Vec<AppMode>,
    /// A mode picked while talking stays for that app until Monday quits,
    /// instead of being used once.
    pub keep_picked: bool,
}

impl Default for Modes {
    fn default() -> Self {
        Self {
            everyday: DictationMode::everyday(),
            others: Vec::new(),
            apps: Vec::new(),
            keep_picked: false,
        }
    }
}

/// How dictations were written before there were modes. Read once, to make
/// Everyday do the same.
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct OldCleanup {
    cleanup: bool,
    cleanup_model: Option<String>,
    #[serde(deserialize_with = "or_default")]
    cleanup_style: Style,
}

impl From<OldCleanup> for Modes {
    fn from(old: OldCleanup) -> Self {
        let mut modes = Self::default();
        if old.cleanup {
            modes.everyday.way = Way::Tidy;
        }
        modes.everyday.style = old.cleanup_style;
        if let Some(model) = old.cleanup_model {
            modes.everyday.language.model = model;
        }
        modes
    }
}

impl Modes {
    /// Every mode, Everyday first.
    pub fn all(&self) -> impl Iterator<Item = &DictationMode> {
        std::iter::once(&self.everyday).chain(&self.others)
    }

    /// The mode `id`, or Everyday if it is gone.
    pub fn get(&self, id: u32) -> &DictationMode {
        self.others
            .iter()
            .find(|mode| mode.id == id)
            .unwrap_or(&self.everyday)
    }

    /// The mode of `app`. Everyday, if it has none of its own.
    pub fn of_app(&self, app: Option<&str>) -> &DictationMode {
        app_entry(&self.apps, app, |entry| &entry.app)
            .map_or(&self.everyday, |entry| self.get(entry.mode))
    }

    /// The mode after `id` in the list, going round.
    pub fn after(&self, id: u32) -> u32 {
        self.all()
            .skip_while(|mode| mode.id != id)
            .nth(1)
            .map_or(EVERYDAY, |mode| mode.id)
    }

    /// The apps that use mode `id`.
    pub fn apps_of(&self, id: u32) -> Vec<String> {
        self.apps
            .iter()
            .filter(|entry| entry.mode == id)
            .map(|entry| entry.app.clone())
            .collect()
    }

    /// Adds a mode, or changes the one with its id. Refused if its model
    /// cannot do what the mode asks.
    pub fn save(&mut self, mode: DictationMode) -> Result<(), String> {
        if mode.way == Way::Instructions
            && let Some(model) = mode.language.on_device()
            && !model.follows_instructions()
        {
            return Err(format!(
                "{} can only tidy. Pick another language model to use your own instructions.",
                model.name()
            ));
        }
        let name = mode.name.trim();
        let old = if mode.id == EVERYDAY {
            Some(&mut self.everyday)
        } else {
            self.others.iter_mut().find(|old| old.id == mode.id)
        };
        // A blank name leaves the one it had.
        let named = old.as_ref().map_or("New mode", |old| &old.name);
        let name = if name.is_empty() { named } else { name }.to_owned();
        let mode = DictationMode { name, ..mode };
        if let Some(old) = old {
            *old = mode;
        } else {
            self.others.push(mode);
        }
        Ok(())
    }

    /// Removes a mode. Its apps use Everyday again, which itself stays.
    pub fn delete(&mut self, id: u32) {
        self.others.retain(|mode| mode.id != id);
        self.apps.retain(|entry| entry.mode != id);
    }

    /// Makes `app` use mode `id`, and no other. Blank names are ignored.
    pub fn give_app(&mut self, app: &str, id: u32) {
        self.take_app(app);
        let app = app.trim();
        if id != EVERYDAY && !normalize_app(app).is_empty() {
            self.apps.push(AppMode {
                app: app.to_owned(),
                mode: id,
            });
        }
    }

    /// Makes `app` use Everyday.
    pub fn take_app(&mut self, app: &str) {
        let key = normalize_app(app);
        self.apps.retain(|entry| normalize_app(&entry.app) != key);
    }
}

impl Settings {
    /// What the engine does for a dictation in `mode`.
    pub fn recipe(&self, mode: &DictationMode) -> Recipe {
        let own = mode.voice.as_deref().and_then(|id| id.parse().ok());
        Recipe {
            speech: own
                .filter(|speech: &SpeechModel| speech.is_available())
                .unwrap_or_else(|| self.speech_model()),
            writing: mode.task().map(|task| Writing {
                task,
                writer: self.writer(&mode.language),
            }),
        }
    }

    pub(crate) fn writer(&self, language: &LanguageModel) -> Writer {
        if let Some(model) = language.on_device() {
            return Writer::Device(model);
        }
        let model = Some(language.model.trim().to_owned()).filter(|model| !model.is_empty());
        let (provider, thinking) = match language.runs_on {
            Runner::Device | Runner::Ollama => (
                Provider::Ollama {
                    url: self.ollama_url().unwrap_or(DEFAULT_OLLAMA_URL).to_owned(),
                    model: model.unwrap_or_default(),
                },
                None,
            ),
            Runner::Claude => (Provider::Claude { model }, language.thinking),
            Runner::Codex => (Provider::Codex { model }, language.thinking),
            Runner::Gemini => (Provider::Gemini { model }, None),
        };
        Writer::Provider { provider, thinking }
    }

    /// Who reads the words of a dictation in `mode`.
    pub fn mode_recipient(&self, mode: &DictationMode) -> Recipient {
        match self.recipe(mode).writing.map(|writing| writing.writer) {
            Some(Writer::Provider { provider, .. }) => Recipient::of(&provider),
            Some(Writer::Device(_)) | None => Recipient::ThisDevice,
        }
    }
}

/// Why a dictation uses its mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub enum Why {
    /// No other mode has the app.
    Everyday,
    /// The app is in the mode's list.
    App,
    /// Picked while talking, now or earlier, and the app keeps it.
    Kept,
    /// Picked for this dictation.
    Picked,
}

/// The modes kept for apps while Monday runs. A lasting change belongs in
/// the mode's own apps, so these are never saved.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Kept(Vec<AppMode>);

impl Kept {
    fn get(&self, app: Option<&str>) -> Option<u32> {
        let app = normalize_app(app?);
        self.0.iter().find(|kept| kept.app == app).map(|k| k.mode)
    }

    /// Keeps `mode` for `app`, or forgets the one kept when `mode` is what
    /// the app uses anyway.
    pub fn set(&mut self, modes: &Modes, app: &str, mode: u32) {
        self.forget(app);
        if modes.of_app(Some(app)).id != mode {
            let app = normalize_app(app);
            self.0.push(AppMode { app, mode });
        }
    }

    /// Forgets the mode kept for `app`, as the user just gave it another.
    pub fn forget(&mut self, app: &str) {
        let key = normalize_app(app);
        self.0.retain(|kept| kept.app != key);
    }

    /// Forgets modes that are gone, and all of them once keeping is off.
    pub fn follow(&mut self, modes: &Modes) {
        self.0
            .retain(|kept| modes.keep_picked && modes.get(kept.mode).id == kept.mode);
    }
}

/// The mode of the dictation under way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Using {
    pub mode: u32,
    /// The app it started in, if the desktop said.
    pub app: Option<String>,
    /// The user picked it, so the app no longer decides.
    pub picked: bool,
    /// The list of modes was opened. See
    /// [`lists_modes`](crate::dictation::Dictation::lists_modes).
    pub listed: bool,
}

impl Using {
    /// The mode for a dictation starting in `app`: the one kept for it, then
    /// its own, then Everyday.
    pub fn start(modes: &Modes, kept: &Kept, app: Option<String>) -> Self {
        let mode = kept
            .get(app.as_deref())
            .unwrap_or_else(|| modes.of_app(app.as_deref()).id);
        Self {
            mode: modes.get(mode).id,
            app,
            picked: false,
            listed: false,
        }
    }

    pub fn why(&self, modes: &Modes, kept: &Kept) -> Why {
        let app = self.app.as_deref();
        if kept.get(app) == Some(self.mode) {
            Why::Kept
        } else if modes.of_app(app).id != self.mode {
            if modes.keep_picked && app.is_some() {
                Why::Kept
            } else {
                Why::Picked
            }
        } else if self.mode == EVERYDAY {
            Why::Everyday
        } else {
            Why::App
        }
    }
}

#[cfg(test)]
mod tests {
    use monday_core::cleanup::Styling;

    use super::*;

    fn mode(id: u32, name: &str) -> DictationMode {
        DictationMode {
            id,
            name: name.into(),
            ..DictationMode::default()
        }
    }

    fn chat_and_email() -> Modes {
        let mut modes = Modes::default();
        modes.save(mode(1, "Chat")).unwrap();
        modes.save(mode(2, "Email")).unwrap();
        modes.give_app("Slack.exe", 1);
        modes
    }

    #[test]
    fn the_app_in_front_picks_the_mode() {
        let mut modes = chat_and_email();
        let name = |modes: &Modes, app| modes.of_app(app).name.clone();
        assert_eq!(name(&modes, Some("slack.EXE")), "Chat");
        assert_eq!(name(&modes, Some("Notepad.exe")), "Everyday");
        assert_eq!(name(&modes, None), "Everyday");
        // Wayland names apps by a longer id.
        assert_eq!(name(&modes, Some("com.example.Slack")), "Chat");

        // An app has one mode, so giving it to another takes it away.
        modes.give_app("slack", 2);
        assert_eq!(name(&modes, Some("Slack.exe")), "Email");
        assert!(modes.apps_of(1).is_empty());
        assert_eq!(modes.apps_of(2), ["slack"]);

        modes.delete(2);
        assert_eq!(name(&modes, Some("Slack.exe")), "Everyday");
        modes.delete(EVERYDAY);
        assert_eq!(modes.all().count(), 2, "Everyday stays");
    }

    #[test]
    fn moving_down_the_list_goes_round() {
        let modes = chat_and_email();
        assert_eq!(modes.after(EVERYDAY), 1);
        assert_eq!(modes.after(1), 2);
        assert_eq!(modes.after(2), EVERYDAY);
    }

    #[test]
    fn a_kept_mode_is_used_first_until_it_is_gone() {
        let mut modes = chat_and_email();
        modes.keep_picked = true;
        let mut kept = Kept::default();
        let start = |modes: &Modes, kept: &Kept, app: &str| {
            let using = Using::start(modes, kept, Some(app.into()));
            (using.mode, using.why(modes, kept))
        };
        assert_eq!(start(&modes, &kept, "Slack.exe"), (1, Why::App));
        let picked = Using {
            mode: 2,
            ..Using::start(&modes, &kept, Some("Slack.exe".into()))
        };
        assert_eq!(picked.why(&modes, &kept), Why::Kept, "it will be");
        modes.keep_picked = false;
        assert_eq!(picked.why(&modes, &kept), Why::Picked, "just this time");
        modes.keep_picked = true;
        kept.set(&modes, "Slack.exe", 2);
        assert_eq!(start(&modes, &kept, "slack"), (2, Why::Kept));
        assert_eq!(start(&modes, &kept, "Notepad.exe").1, Why::Everyday);
        // Picking the app's own mode again ends it.
        kept.set(&modes, "Slack.exe", 1);
        assert_eq!(start(&modes, &kept, "Slack.exe"), (1, Why::App));

        kept.set(&modes, "Slack.exe", 2);
        modes.delete(2);
        kept.follow(&modes);
        assert_eq!(start(&modes, &kept, "Slack.exe"), (1, Why::App));
        kept.set(&modes, "Slack.exe", EVERYDAY);
        modes.keep_picked = false;
        kept.follow(&modes);
        assert_eq!(start(&modes, &kept, "Slack.exe"), (1, Why::App));
    }

    #[test]
    fn a_mode_becomes_what_the_engine_works_from() {
        let settings = Settings::default();
        let mut mode = DictationMode::everyday();
        assert_eq!(
            settings.recipe(&mode),
            Recipe::exact(settings.speech_model())
        );
        assert_eq!(settings.mode_recipient(&mode), Recipient::ThisDevice);

        mode.way = Way::Tidy;
        mode.style.styling = Styling::Casual;
        mode.voice = Some(SpeechModel::ParakeetV2.id().into());
        mode.language = LanguageModel {
            runs_on: Runner::Claude,
            model: "claude-haiku-5-5".into(),
            thinking: Some(Thinking::Low),
        };
        assert_eq!(
            settings.recipe(&mode),
            Recipe {
                speech: SpeechModel::ParakeetV2,
                writing: Some(Writing {
                    task: Task::Tidy(mode.style),
                    writer: Writer::Provider {
                        provider: Provider::Claude {
                            model: Some("claude-haiku-5-5".into())
                        },
                        thinking: Some(Thinking::Low),
                    },
                }),
            }
        );
        assert_eq!(settings.mode_recipient(&mode), Recipient::Anthropic);

        // Instructions not written yet send nothing anywhere.
        mode.way = Way::Instructions;
        mode.instructions = "  ".into();
        assert_eq!(settings.recipe(&mode).writing, None);
        assert_eq!(settings.mode_recipient(&mode), Recipient::ThisDevice);
        // A model from a later version hears nothing here.
        mode.voice = Some("whisper-9".into());
        assert_eq!(settings.recipe(&mode).speech, settings.speech_model());
    }

    #[test]
    fn instructions_need_a_model_that_follows_them() {
        let mut modes = chat_and_email();
        let mut own = mode(1, "Chat");
        own.way = Way::Instructions;
        own.language.model = CleanupModel::S1Mini.id().into();
        assert!(modes.save(own.clone()).is_err());
        assert_eq!(modes.get(1).way, Way::Exact, "unchanged");
        own.language.model = CleanupModel::Qwen4b.id().into();
        own.name = "  ".into();
        modes.save(own).unwrap();
        assert_eq!(modes.get(1).way, Way::Instructions);
        assert_eq!(modes.get(1).name, "Chat", "a blank name keeps the old one");
    }
}
