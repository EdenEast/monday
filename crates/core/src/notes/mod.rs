//! Meeting notes (ARCHITECTURE D4): lists of Markdown items, written from
//! the labelled transcript by a language model, in the sections the
//! template declares ([`layout`]).
//!
//! - [`Provider`] says which model writes them: Ollama on this device, or the
//!   user's own `claude`, `codex` or `agy` (Gemini) command, which signs in
//!   with their subscription. Only a local Ollama keeps the transcript on the
//!   device.
//! - [`harness`] says which of those commands are ready, and their models.
//! - [`templates`] are the prompts to choose from, which the user may edit,
//!   and [`layout`] reads the sections a prompt declares.
//! - [`expand`] fills a prompt from a meeting, and [`parse_reply`]
//!   turns the model's JSON into notes. Both are pure, so they are tested
//!   without a model.
//! - [`write`] does the whole job for one meeting and stores the result.
//! - [`ask`] sends one request to a provider. Rewriting a selection
//!   ([`crate::rewrite`]) uses it too.
//!
//! Each transcript line goes to the model with its segment id, and each note
//! comes back with the ids it is based on. Ids the meeting does not have are
//! dropped, so a model cannot invent a source.

mod cli;
pub mod harness;
pub mod layout;
pub mod ollama;
pub mod templates;

use std::collections::HashSet;
use std::fmt::{self, Write as _};
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::meeting::{MeetingId, MeetingState, NoteId, SegmentId, format_utc};
use crate::store::{Store, StoreError};
use crate::transcript::{Loaded, Transcript, clock, meeting_title, voice_name};

pub use cli::finish_forgetting;
pub use layout::{Layout, Section};
pub use templates::{BuiltIn, DEFAULT_PROMPT, TemplateId, load_prompt};

/// Where Ollama listens unless the settings say otherwise.
pub const DEFAULT_OLLAMA_URL: &str = "http://localhost:11434";

/// One item of a meeting's notes, in Markdown, under its section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub id: NoteId,
    pub section: Section,
    pub text: String,
    /// The transcript lines it is based on, for source links.
    pub sources: Vec<SegmentId>,
}

/// A note before it is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewNote {
    pub section: Section,
    pub text: String,
    pub sources: Vec<SegmentId>,
}

/// A meeting's notes and who wrote them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notes {
    pub author: Author,
    /// The template they were written with. `None` for notes from before
    /// templates, or written with a prompt that is not one.
    pub template: Option<TemplateId>,
    pub written_at: SystemTime,
    /// The user changed them since they were written.
    pub edited: bool,
    /// In the template's section order, then as written.
    pub items: Vec<Note>,
}

impl Notes {
    /// Each section that has items, with its items, in order. The sections
    /// are the ones the notes were written with, whatever the template
    /// says now.
    pub fn sections(&self) -> Vec<(&Section, Vec<&Note>)> {
        let mut out: Vec<(&Section, Vec<&Note>)> = Vec::new();
        for note in &self.items {
            match out
                .iter_mut()
                .find(|(section, _)| **section == note.section)
            {
                Some((_, items)) => items.push(note),
                None => out.push((&note.section, vec![note])),
            }
        }
        out
    }

    /// The items that are tasks.
    pub fn tasks(&self) -> impl Iterator<Item = &Note> {
        self.items.iter().filter(|note| note.section.tasks)
    }
}

/// The model that wrote a meeting's notes, so the user can see where the
/// transcript went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Author {
    pub provider: ProviderKind,
    /// The model, when the provider says or the user chose one.
    pub model: Option<String>,
}

impl fmt::Display for Author {
    /// "qwen3.5:2b (Ollama)", or "Codex" when the model is not known.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.model {
            Some(model) => write!(f, "{model} ({})", self.provider.name()),
            None => f.write_str(self.provider.name()),
        }
    }
}

/// The kinds of [`Provider`], without their settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProviderKind {
    Ollama,
    Claude,
    Codex,
    Gemini,
}

impl ProviderKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Ollama => "Ollama",
            Self::Claude => "Claude",
            Self::Codex => "Codex",
            Self::Gemini => "Gemini",
        }
    }

    /// Who receives the transcript when it leaves the device.
    pub fn company(self) -> Option<&'static str> {
        match self {
            Self::Ollama => None,
            Self::Claude => Some("Anthropic"),
            Self::Codex => Some("OpenAI"),
            Self::Gemini => Some("Google"),
        }
    }

    /// The name stored in the database.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Ollama => "ollama",
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Gemini => "gemini",
        }
    }

    pub(crate) fn from_key(key: &str) -> Option<Self> {
        [Self::Ollama, Self::Claude, Self::Codex, Self::Gemini]
            .into_iter()
            .find(|kind| kind.key() == key)
    }
}

/// Which model writes notes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Provider {
    /// A model served by Ollama, through its own API.
    Ollama { url: String, model: String },
    /// The user's `claude` command (Claude Code), signed in with their own
    /// account. `None` uses its default model.
    Claude { model: Option<String> },
    /// The user's `codex` command, signed in with their own account. `None`
    /// uses its default model.
    Codex { model: Option<String> },
    /// The user's `agy` command (Google Antigravity), signed in with their
    /// own account. `None` uses its default model.
    Gemini { model: Option<String> },
}

/// How long a model thinks before it answers. Less is quicker. Gemini takes
/// this as part of the model's name, and Ollama is always asked not to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Thinking {
    Low,
    Medium,
    High,
}

impl Thinking {
    /// Its name on the `claude` and `codex` command lines.
    pub fn id(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

impl FromStr for Thinking {
    type Err = String;

    /// Parses an [`id`](Self::id).
    fn from_str(id: &str) -> Result<Self, String> {
        [Self::Low, Self::Medium, Self::High]
            .into_iter()
            .find(|thinking| thinking.id() == id)
            .ok_or_else(|| format!("unknown thinking level {id:?}; try low, medium or high"))
    }
}

impl Provider {
    pub fn kind(&self) -> ProviderKind {
        match self {
            Self::Ollama { .. } => ProviderKind::Ollama,
            Self::Claude { .. } => ProviderKind::Claude,
            Self::Codex { .. } => ProviderKind::Codex,
            Self::Gemini { .. } => ProviderKind::Gemini,
        }
    }

    /// Whether the transcript stays on this device: Ollama on this machine.
    /// Only then are notes written without the user asking (D4).
    pub fn stays_on_device(&self) -> bool {
        match self {
            Self::Ollama { url, .. } => is_loopback(url),
            Self::Claude { .. } | Self::Codex { .. } | Self::Gemini { .. } => false,
        }
    }
}

/// Whether a URL's host is this machine.
fn is_loopback(url: &str) -> bool {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let authority = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = if let Some(bracketed) = authority.strip_prefix('[') {
        bracketed.split(']').next().unwrap_or_default()
    } else {
        authority.split(':').next().unwrap_or_default()
    };
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

#[derive(Debug)]
pub enum NotesError {
    /// Notes are written for `Ready` meetings only.
    NotReady,
    /// The meeting has no transcript lines.
    NoTranscript,
    /// The engine is shutting down.
    Cancelled,
    /// The provider could not be reached, or refused.
    Provider(String),
    /// The model's reply was not notes.
    BadReply(String),
    /// The reply was notes, but every section was empty.
    NothingFound,
    /// A template could not be read or saved.
    Template(String),
    Store(StoreError),
}

impl fmt::Display for NotesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotReady => f.write_str("notes are written once the meeting is ready"),
            Self::NoTranscript => f.write_str("the meeting has no transcript to write notes from"),
            Self::Cancelled => f.write_str("writing notes was cancelled"),
            Self::Provider(why) | Self::Template(why) => f.write_str(why),
            Self::BadReply(why) => write!(f, "the model's reply was not usable: {why}"),
            Self::NothingFound => {
                f.write_str("the model found nothing for this template's sections")
            }
            Self::Store(error) => write!(f, "could not save the notes: {error}"),
        }
    }
}

impl std::error::Error for NotesError {}

impl From<StoreError> for NotesError {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

/// The placeholders a prompt may use, with what each becomes.
pub const PLACEHOLDERS: [(&str, &str); 4] = [
    ("{{TITLE}}", "the meeting's title"),
    ("{{DATE}}", "when it started"),
    ("{{SPEAKERS}}", "the names of everyone who spoke"),
    ("{{TRANSCRIPT}}", "the transcript, one line per segment"),
];

/// Fills a prompt's [`PLACEHOLDERS`] from the meeting. A prompt without
/// `{{TRANSCRIPT}}` gets the transcript at the end, since notes need it.
/// Other text, including unknown placeholders, is kept as written.
pub fn expand(template: &str, transcript: &Transcript<'_>) -> String {
    let lines = transcript_lines(transcript);
    let mut out = template
        .replace("{{TITLE}}", &meeting_title(transcript.meeting))
        .replace("{{DATE}}", &format_utc(transcript.meeting.started_at))
        .replace("{{SPEAKERS}}", &speaker_names(transcript));
    if out.contains("{{TRANSCRIPT}}") {
        out = out.replace("{{TRANSCRIPT}}", lines.trim_end());
    } else {
        out = format!("{}\n\nTranscript:\n{}", out.trim_end(), lines.trim_end());
    }
    out
}

/// Everyone who spoke, in the order they first spoke, such as "Me, Ada".
fn speaker_names(transcript: &Transcript<'_>) -> String {
    let mut names: Vec<String> = Vec::new();
    for segment in transcript.segments.iter().filter(|s| !s.dictation) {
        let name = voice_name(transcript.speakers, segment.voice);
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names.join(", ")
}

/// One line per segment, such as `[42] 1:05 Ada: Budget is fine.` Pauses
/// and dictation lines are left out; they are not part of the meeting.
fn transcript_lines(transcript: &Transcript<'_>) -> String {
    let mut out = String::new();
    for segment in transcript.segments.iter().filter(|s| !s.dictation) {
        let _ = writeln!(
            out,
            "[{}] {} {}: {}",
            segment.id,
            clock(segment.span.start),
            voice_name(transcript.speakers, segment.voice),
            segment.text.trim()
        );
    }
    out
}

/// An item as models write it. The schema asks for the full form, but a
/// model that ignores it may write plain strings.
#[derive(Deserialize)]
#[serde(untagged)]
enum WireItem {
    Full {
        text: String,
        #[serde(default)]
        sources: Vec<Value>,
    },
    Plain(String),
}

/// Turns the model's reply into notes, in `layout`'s sections. `known` holds
/// the meeting's segment ids; any other source is dropped. Keys the layout
/// does not have are ignored, a missing one counts as an empty list, and
/// blank items are dropped. A reply with no notes at all is an error.
pub fn parse_reply(
    reply: &str,
    known: &[SegmentId],
    layout: &Layout,
) -> Result<Vec<NewNote>, NotesError> {
    // A model may wrap the JSON in a code fence or a sentence.
    let json = match (reply.find('{'), reply.rfind('}')) {
        (Some(start), Some(end)) if start < end => &reply[start..=end],
        _ => return Err(NotesError::BadReply("it contained no JSON".into())),
    };
    let mut wire: serde_json::Map<String, Value> =
        serde_json::from_str(json).map_err(|error| NotesError::BadReply(error.to_string()))?;
    let known: HashSet<SegmentId> = known.iter().copied().collect();
    let mut notes = Vec::new();
    for (key, section) in layout.keyed() {
        let items: Vec<WireItem> = match wire.remove(key) {
            None => Vec::new(),
            Some(list) => serde_json::from_value(list)
                .map_err(|error| NotesError::BadReply(format!("{key}: {error}")))?,
        };
        for item in items {
            let (text, sources) = match item {
                WireItem::Full { text, sources } => (text, sources),
                WireItem::Plain(text) => (text, Vec::new()),
            };
            let text = clean(&text);
            if text.is_empty() {
                continue;
            }
            let mut ids: Vec<SegmentId> = Vec::new();
            for id in sources.iter().filter_map(source_id) {
                if known.contains(&id) && !ids.contains(&id) {
                    ids.push(id);
                }
            }
            notes.push(NewNote {
                section: section.clone(),
                text,
                sources: ids,
            });
        }
    }
    if notes.is_empty() {
        return Err(NotesError::NothingFound);
    }
    Ok(notes)
}

/// One line of Markdown: no list marker in front, since each note is a list
/// item already, and no line breaks, since a note is edited in a one-line
/// field. Emphasis such as `**Ada**` stays.
fn clean(text: &str) -> String {
    let mut text = text.trim();
    // A checkbox too: a section decides whether its items are tasks, and a
    // `[x]` left here would show as a ticked box in the summary.
    while let Some(rest) = ["- ", "* ", "• ", "[ ] ", "[x] ", "[X] "]
        .iter()
        .find_map(|mark| text.strip_prefix(mark))
    {
        text = rest.trim_start();
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A source as the model wrote it: `42`, or a string such as `"42"` or
/// `"[42]"`.
fn source_id(value: &Value) -> Option<SegmentId> {
    let raw = match value {
        Value::Number(number) => number.as_u64()?,
        Value::String(text) => text
            .trim_matches(|c: char| !c.is_ascii_digit())
            .parse()
            .ok()?,
        _ => return None,
    };
    Some(SegmentId::new(raw))
}

/// What a provider answered: the reply, and the model that wrote it when
/// the provider says.
pub(crate) struct Reply {
    pub text: String,
    pub model: Option<String>,
}

/// One request to a provider: fixed rules, the user's message, and the JSON
/// schema the reply must follow.
pub(crate) struct Ask<'a> {
    pub system: &'a str,
    pub message: &'a str,
    pub schema: Value,
    /// How long the model may take before the request fails.
    pub timeout: Duration,
    /// `None` leaves it to the model's own setting.
    pub thinking: Option<Thinking>,
    /// Leaves out the user's Codex configuration, which may start slow MCP
    /// servers. It may also say how to reach the model, so only dictation,
    /// where every second counts, does without it.
    pub skip_config: bool,
}

/// How long a model may take to write notes. Small models on a CPU are slow
/// on long meetings.
const NOTES_TIMEOUT: Duration = Duration::from_mins(30);

/// Sends `ask` to `provider` and waits for its reply. Blocks until the model
/// answers; `stop` abandons the request.
pub(crate) fn ask(
    provider: &Provider,
    ask: &Ask<'_>,
    stop: &AtomicBool,
) -> Result<Reply, NotesError> {
    match provider {
        Provider::Ollama { url, model } => ollama::chat(url, model, ask, stop),
        Provider::Claude { model } => cli::claude(model.as_deref(), ask, stop),
        Provider::Codex { model } => cli::codex(model.as_deref(), ask, stop),
        Provider::Gemini { model } => cli::gemini(model.as_deref(), ask, stop),
    }
}

/// Writes notes for a `Ready` meeting and stores them, replacing any it
/// had, in the sections `prompt` declares. A prompt whose sections are bad is
/// refused before anything is sent. `template` is recorded as the one
/// `prompt` came from. Blocks until the model answers. `stop` abandons the
/// work.
pub fn write(
    store: &Store,
    meeting: MeetingId,
    provider: &Provider,
    template: Option<TemplateId>,
    prompt: &str,
    stop: &AtomicBool,
) -> Result<(), NotesError> {
    let loaded = Loaded::load(store, meeting)?;
    if !matches!(loaded.meeting.state, MeetingState::Ready { .. }) {
        return Err(NotesError::NotReady);
    }
    if !loaded.segments.iter().any(|s| !s.dictation) {
        return Err(NotesError::NoTranscript);
    }
    let layout = Layout::parse(prompt)?;
    let request = expand(layout.prompt(), &loaded.transcript());
    let reply = ask(
        provider,
        &Ask {
            system: &layout.system(),
            message: &request,
            schema: layout.schema(),
            timeout: NOTES_TIMEOUT,
            thinking: None,
            skip_config: false,
        },
        stop,
    )?;

    let known: Vec<SegmentId> = loaded
        .segments
        .iter()
        .filter(|s| !s.dictation)
        .map(|s| s.id)
        .collect();
    let notes = parse_reply(&reply.text, &known, &layout)?;
    if stop.load(Ordering::Relaxed) {
        return Err(NotesError::Cancelled);
    }
    let author = Author {
        provider: provider.kind(),
        model: reply.model,
    };
    store.replace_notes(meeting, &author, template, SystemTime::now(), &notes)?;
    Ok(())
}

/// Runs blocking work on its own thread and waits for it, unless `stop` is
/// set first. Then the work is abandoned: its thread ends on its own, and
/// its result is dropped.
fn unless_stopped<T: Send + 'static>(
    stop: &AtomicBool,
    work: impl FnOnce() -> Result<T, NotesError> + Send + 'static,
) -> Result<T, NotesError> {
    let (done, result) = mpsc::channel();
    thread::Builder::new()
        .name("notes-request".into())
        .spawn(move || {
            let _ = done.send(work());
        })
        .map_err(|error| NotesError::Provider(format!("could not start a thread: {error}")))?;
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err(NotesError::Cancelled);
        }
        match result.recv_timeout(Duration::from_millis(100)) {
            Ok(result) => return result,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(NotesError::Provider(
                    "the request stopped unexpectedly".into(),
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;
    use std::time::UNIX_EPOCH;

    use super::*;
    use crate::meeting::{Meeting, Segment, Span, Speaker, SpeakerId, Voice};

    fn ids(raw: &[u64]) -> Vec<SegmentId> {
        raw.iter().copied().map(SegmentId::new).collect()
    }

    #[test]
    fn a_prompt_fills_its_placeholders_from_the_meeting() {
        let ada = SpeakerId::new(3);
        let meeting = Meeting {
            id: MeetingId::new(1),
            title: Some("Standup".into()),
            started_at: UNIX_EPOCH,
            state: MeetingState::Ready {
                ended_at: UNIX_EPOCH,
            },
            tags: Vec::new(),
        };
        let line = |id, at, voice, text: &str| Segment {
            id: SegmentId::new(id),
            meeting: meeting.id,
            span: Span::between(Duration::from_secs(at), Duration::from_secs(at + 1)),
            text: text.into(),
            voice,
            dictation: false,
        };
        let mut dictated = line(40, 1, Voice::Me, "Private Slack message.");
        dictated.dictation = true;
        let segments = [
            dictated,
            line(41, 3, Voice::Me, " Shall we start? "),
            line(42, 65, Voice::Remote(Some(ada)), "Budget is fine."),
        ];
        let speakers = [Speaker {
            id: ada,
            meeting: meeting.id,
            ordinal: NonZeroU32::MIN,
            name: Some("Ada".into()),
        }];
        let transcript = Transcript {
            meeting: &meeting,
            segments: &segments,
            speakers: &speakers,
            pauses: &[],
            notes: None,
            my_notes: "",
        };
        assert_eq!(
            expand(
                "{{TITLE}} on {{DATE}} with {{SPEAKERS}}:\n{{TRANSCRIPT}}\nKeep {{OTHER}}.",
                &transcript
            ),
            "Standup on 1970-01-01 00:00 UTC with Me, Ada:\n\
             [41] 0:03 Me: Shall we start?\n\
             [42] 1:05 Ada: Budget is fine.\n\
             Keep {{OTHER}}."
        );
        // Notes need the transcript, so a prompt without it gets it last.
        assert_eq!(
            expand("Be brief.\n", &transcript),
            "Be brief.\n\n\
             Transcript:\n\
             [41] 0:03 Me: Shall we start?\n\
             [42] 1:05 Ada: Budget is fine."
        );
    }

    #[test]
    fn a_reply_becomes_notes_with_only_real_sources() {
        let classic = Layout::parse("Notes, please.").unwrap();
        let reply = r#"```json
        {
          "summary": [{"text": "  - **Budget**\n is fine. ", "sources": [42, 999, "42", "[41]"]}],
          "decisions": [{"text": "[x] Ship on Friday.", "sources": []}, {"text": "  ", "sources": [41]}],
          "actions": ["- [ ] Ada: send the budget"]
        }
        ```"#;
        let notes = parse_reply(reply, &ids(&[41, 42]), &classic).unwrap();
        assert_eq!(
            notes,
            [
                NewNote {
                    section: Section::new("Summary", false),
                    text: "**Budget** is fine.".into(),
                    sources: ids(&[42, 41]),
                },
                NewNote {
                    section: Section::new("Decisions", false),
                    text: "Ship on Friday.".into(),
                    sources: vec![],
                },
                NewNote {
                    section: Section::new("Action items", true),
                    text: "Ada: send the budget".into(),
                    sources: vec![],
                },
            ]
        );

        let known = ids(&[1]);
        for bad in ["I cannot help with that.", r#"{"summary": "not a list"}"#] {
            assert!(
                matches!(
                    parse_reply(bad, &known, &classic),
                    Err(NotesError::BadReply(_))
                ),
                "{bad}"
            );
        }
        for empty in [r#"{"summary": [], "decisions": [], "actions": []}"#, "{}"] {
            assert!(
                matches!(
                    parse_reply(empty, &known, &classic),
                    Err(NotesError::NothingFound)
                ),
                "{empty}"
            );
        }
    }

    #[test]
    fn a_reply_fills_the_sections_a_template_declares() {
        let layout =
            Layout::parse("## Outcome\nWhat was decided.\n## Next steps (tasks)\nWork.").unwrap();
        // Extra keys are ignored, and a missing one is an empty list, since
        // not every provider enforces the schema.
        let reply =
            r#"{"s2_next_steps": ["* Tom: run the migration"], "summary": ["Not asked for."]}"#;
        assert_eq!(
            parse_reply(reply, &ids(&[1]), &layout).unwrap(),
            [NewNote {
                section: Section::new("Next steps", true),
                text: "Tom: run the migration".into(),
                sources: vec![],
            }]
        );
    }

    #[test]
    fn only_ollama_on_this_machine_stays_on_the_device() {
        let ollama = |url: &str| Provider::Ollama {
            url: url.into(),
            model: "m".into(),
        };
        for url in [
            DEFAULT_OLLAMA_URL,
            "http://127.0.0.1:11434/",
            "http://[::1]:11434",
            "LOCALHOST",
        ] {
            assert!(ollama(url).stays_on_device(), "{url}");
        }
        for url in [
            "http://192.168.1.5:11434",
            "https://ollama.example.com",
            "http://localhost.example.com",
            "http://localhost@example.com",
        ] {
            assert!(!ollama(url).stays_on_device(), "{url}");
        }
        assert!(!Provider::Claude { model: None }.stays_on_device());
        assert!(!Provider::Codex { model: None }.stays_on_device());
        assert!(!Provider::Gemini { model: None }.stays_on_device());
    }
}
