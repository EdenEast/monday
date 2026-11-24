//! Meeting notes (ARCHITECTURE D4): a summary, decisions and action
//! items, written from the labelled transcript by a language model.
//!
//! - [`Provider`] says which model writes them: Ollama on this device, or the
//!   user's own `claude` or `codex` command, which signs in with their
//!   subscription. Only a local Ollama keeps the transcript on the device.
//! - [`expand`] fills the user's prompt from a meeting, and [`parse_reply`]
//!   turns the model's JSON into notes. Both are pure, so they are tested
//!   without a model.
//! - [`write`] does the whole job for one meeting and stores the result.
//!
//! Each transcript line goes to the model with its segment id, and each note
//! comes back with the ids it is based on. Ids the meeting does not have are
//! dropped, so a model cannot invent a source.

mod cli;
pub mod ollama;

use std::collections::HashSet;
use std::fmt::{self, Write as _};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, SystemTime};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::data_dir::DataDir;
use crate::meeting::{MeetingId, MeetingState, NoteId, SegmentId, format_utc};
use crate::store::{Store, StoreError};
use crate::transcript::{Loaded, Transcript, clock, meeting_title, voice_name};

/// Where Ollama listens unless the settings say otherwise.
pub const DEFAULT_OLLAMA_URL: &str = "http://localhost:11434";

/// The parts of a meeting's notes, in the order they are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NoteKind {
    Summary,
    Decision,
    Action,
}

impl NoteKind {
    pub const ALL: [Self; 3] = [Self::Summary, Self::Decision, Self::Action];

    /// The heading the part is shown under.
    pub fn heading(self) -> &'static str {
        match self {
            Self::Summary => "Summary",
            Self::Decision => "Decisions",
            Self::Action => "Action items",
        }
    }

    /// The name stored in the database.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Summary => "summary",
            Self::Decision => "decision",
            Self::Action => "action",
        }
    }

    pub(crate) fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.key() == key)
    }
}

/// One item of a meeting's notes: a summary point, a decision or an action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub id: NoteId,
    pub kind: NoteKind,
    pub text: String,
    /// The transcript lines it is based on, for source links.
    pub sources: Vec<SegmentId>,
}

/// A note before it is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewNote {
    pub kind: NoteKind,
    pub text: String,
    pub sources: Vec<SegmentId>,
}

/// A meeting's notes and who wrote them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notes {
    pub author: Author,
    pub written_at: SystemTime,
    /// The user changed them since they were written.
    pub edited: bool,
    /// Grouped by kind, in [`NoteKind::ALL`] order, then as written.
    pub items: Vec<Note>,
}

impl Notes {
    pub fn of_kind(&self, kind: NoteKind) -> impl Iterator<Item = &Note> {
        self.items.iter().filter(move |note| note.kind == kind)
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
}

impl ProviderKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Ollama => "Ollama",
            Self::Claude => "Claude",
            Self::Codex => "Codex",
        }
    }

    /// Who receives the transcript when it leaves the device.
    pub fn company(self) -> Option<&'static str> {
        match self {
            Self::Ollama => None,
            Self::Claude => Some("Anthropic"),
            Self::Codex => Some("OpenAI"),
        }
    }

    /// The name stored in the database.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Ollama => "ollama",
            Self::Claude => "claude",
            Self::Codex => "codex",
        }
    }

    pub(crate) fn from_key(key: &str) -> Option<Self> {
        [Self::Ollama, Self::Claude, Self::Codex]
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
}

impl Provider {
    pub fn kind(&self) -> ProviderKind {
        match self {
            Self::Ollama { .. } => ProviderKind::Ollama,
            Self::Claude { .. } => ProviderKind::Claude,
            Self::Codex { .. } => ProviderKind::Codex,
        }
    }

    /// Whether the transcript stays on this device: Ollama on this machine.
    /// Only then are notes written without the user asking (D4).
    pub fn stays_on_device(&self) -> bool {
        match self {
            Self::Ollama { url, .. } => is_loopback(url),
            Self::Claude { .. } | Self::Codex { .. } => false,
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
    Store(StoreError),
}

impl fmt::Display for NotesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotReady => f.write_str("notes are written once the meeting is ready"),
            Self::NoTranscript => f.write_str("the meeting has no transcript to write notes from"),
            Self::Cancelled => f.write_str("writing notes was cancelled"),
            Self::Provider(why) => f.write_str(why),
            Self::BadReply(why) => write!(f, "the model's reply was not usable: {why}"),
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

/// The rules every reply follows, whatever the user's prompt says: how to
/// read the transcript and the shape of the answer. Sent as the system
/// prompt; the expanded user prompt follows as its own message.
pub(crate) const FORMAT: &str = "\
You write notes for a meeting from its transcript.

Each transcript line starts with its id in square brackets, then the time and the speaker. \
\"Me\" is the person who recorded the meeting.

Reply with JSON that has three lists: summary, decisions and actions. \
Each item has its text, and sources: the ids of the transcript lines it is based on. \
Use only ids that appear in the transcript. A list may be empty.";

/// The prompt used until the user writes their own. See [`expand`] for the
/// placeholders.
pub const DEFAULT_PROMPT: &str = "\
Write notes for this meeting.

- summary: the main points of the meeting, as a few short sentences.
- decisions: what was agreed or decided. Leave it empty if nothing was.
- actions: tasks someone will do, each starting with who will do it, such as \"Ada: send the budget\". \
Leave it empty if there are none.

Write only what the transcript says. Write in the language of the transcript. \
Keep each item to one or two sentences.

Meeting: {{TITLE}}
Date: {{DATE}}
Speakers: {{SPEAKERS}}

Transcript:
{{TRANSCRIPT}}
";

/// The placeholders a prompt may use, with what each becomes.
pub const PLACEHOLDERS: [(&str, &str); 4] = [
    ("{{TITLE}}", "the meeting's title"),
    ("{{DATE}}", "when it started"),
    ("{{SPEAKERS}}", "the names of everyone who spoke"),
    ("{{TRANSCRIPT}}", "the transcript, one line per segment"),
];

/// The user's prompt: `notes-prompt.md` in the data folder, or
/// [`DEFAULT_PROMPT`] if that file is missing or blank. Read each time notes
/// are written, so edits apply without a restart.
pub fn load_prompt(data_dir: &DataDir) -> Result<String, NotesError> {
    let path = data_dir.notes_prompt();
    match std::fs::read_to_string(&path) {
        Ok(text) if !text.trim().is_empty() => Ok(text),
        Ok(_) => Ok(DEFAULT_PROMPT.to_owned()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(DEFAULT_PROMPT.to_owned()),
        Err(error) => Err(NotesError::Provider(format!(
            "could not read the prompt {}: {error}",
            path.display()
        ))),
    }
}

/// The JSON schema the reply must follow. Every field is required and no
/// others are allowed, as Codex's structured output demands.
pub(crate) fn schema() -> Value {
    let item = json!({
        "type": "object",
        "properties": {
            "text": { "type": "string" },
            "sources": { "type": "array", "items": { "type": "integer" } }
        },
        "required": ["text", "sources"],
        "additionalProperties": false
    });
    let list = json!({ "type": "array", "items": item });
    json!({
        "type": "object",
        "properties": { "summary": list, "decisions": list, "actions": list },
        "required": ["summary", "decisions", "actions"],
        "additionalProperties": false
    })
}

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
    for segment in transcript.segments {
        let name = voice_name(transcript.speakers, segment.voice);
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names.join(", ")
}

/// One line per segment, such as `[42] 1:05 Ada: Budget is fine.` Pauses are
/// left out; they say nothing about the meeting.
fn transcript_lines(transcript: &Transcript<'_>) -> String {
    let mut out = String::new();
    for segment in transcript.segments {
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

#[derive(Deserialize)]
struct Wire {
    #[serde(default)]
    summary: Vec<WireItem>,
    #[serde(default)]
    decisions: Vec<WireItem>,
    #[serde(default)]
    actions: Vec<WireItem>,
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

/// Turns the model's reply into notes. `known` holds the meeting's segment
/// ids; any other source is dropped. Blank items are dropped too, and a
/// reply with no notes at all is an error.
pub fn parse_reply(reply: &str, known: &[SegmentId]) -> Result<Vec<NewNote>, NotesError> {
    // A model may wrap the JSON in a code fence or a sentence.
    let json = match (reply.find('{'), reply.rfind('}')) {
        (Some(start), Some(end)) if start < end => &reply[start..=end],
        _ => return Err(NotesError::BadReply("it contained no JSON".into())),
    };
    let wire: Wire =
        serde_json::from_str(json).map_err(|error| NotesError::BadReply(error.to_string()))?;
    let known: HashSet<SegmentId> = known.iter().copied().collect();
    let mut notes = Vec::new();
    for (kind, items) in [
        (NoteKind::Summary, wire.summary),
        (NoteKind::Decision, wire.decisions),
        (NoteKind::Action, wire.actions),
    ] {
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
                kind,
                text,
                sources: ids,
            });
        }
    }
    if notes.is_empty() {
        return Err(NotesError::BadReply("it held no notes".into()));
    }
    Ok(notes)
}

/// One line of text: no list markers, and no line breaks, since a note is
/// edited in a one-line field.
fn clean(text: &str) -> String {
    let text = text.trim().trim_start_matches(['-', '*', '•']).trim();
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

/// Writes notes for a `Ready` meeting and stores them, replacing any it
/// had. Blocks until the model answers. `stop` abandons the work.
pub fn write(
    store: &Store,
    meeting: MeetingId,
    provider: &Provider,
    prompt: &str,
    stop: &AtomicBool,
) -> Result<(), NotesError> {
    let loaded = Loaded::load(store, meeting)?;
    if !matches!(loaded.meeting.state, MeetingState::Ready { .. }) {
        return Err(NotesError::NotReady);
    }
    if loaded.segments.is_empty() {
        return Err(NotesError::NoTranscript);
    }
    let request = expand(prompt, &loaded.transcript());
    let reply = match provider {
        Provider::Ollama { url, model } => ollama::chat(url, model, &request, stop)?,
        Provider::Claude { model } => cli::claude(model.as_deref(), &request, stop)?,
        Provider::Codex { model } => cli::codex(model.as_deref(), &request, stop)?,
    };
    let known: Vec<SegmentId> = loaded.segments.iter().map(|s| s.id).collect();
    let notes = parse_reply(&reply.text, &known)?;
    if stop.load(Ordering::Relaxed) {
        return Err(NotesError::Cancelled);
    }
    let author = Author {
        provider: provider.kind(),
        model: reply.model,
    };
    store.replace_notes(meeting, &author, SystemTime::now(), &notes)?;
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
        };
        let line = |id, at, voice, text: &str| Segment {
            id: SegmentId::new(id),
            meeting: meeting.id,
            span: Span::between(Duration::from_secs(at), Duration::from_secs(at + 1)),
            text: text.into(),
            voice,
        };
        let segments = [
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
        let reply = r#"```json
        {
          "summary": [{"text": "  - Budget\n is fine. ", "sources": [42, 999, "42", "[41]"]}],
          "decisions": [{"text": "Ship on Friday.", "sources": []}, {"text": "  ", "sources": [41]}],
          "actions": ["Ada: send the budget"]
        }
        ```"#;
        let notes = parse_reply(reply, &ids(&[41, 42])).unwrap();
        assert_eq!(
            notes,
            [
                NewNote {
                    kind: NoteKind::Summary,
                    text: "Budget is fine.".into(),
                    sources: ids(&[42, 41]),
                },
                NewNote {
                    kind: NoteKind::Decision,
                    text: "Ship on Friday.".into(),
                    sources: vec![],
                },
                NewNote {
                    kind: NoteKind::Action,
                    text: "Ada: send the budget".into(),
                    sources: vec![],
                },
            ]
        );
    }

    #[test]
    fn a_reply_without_notes_is_an_error() {
        let known = ids(&[1]);
        for reply in [
            "I cannot help with that.",
            r#"{"summary": [], "decisions": [], "actions": []}"#,
            r#"{"summary": "not a list"}"#,
        ] {
            assert!(
                matches!(parse_reply(reply, &known), Err(NotesError::BadReply(_))),
                "{reply}"
            );
        }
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
    }

    #[test]
    fn the_schema_requires_every_field() {
        let schema = schema();
        assert_eq!(
            schema["required"],
            json!(["summary", "decisions", "actions"])
        );
        let item = &schema["properties"]["summary"]["items"];
        assert_eq!(item["required"], json!(["text", "sources"]));
        assert_eq!(item["additionalProperties"], json!(false));
    }

    #[test]
    fn authors_name_the_model_and_where_it_ran() {
        let author = Author {
            provider: ProviderKind::Ollama,
            model: Some("qwen3.5:2b".into()),
        };
        assert_eq!(author.to_string(), "qwen3.5:2b (Ollama)");
        let author = Author {
            provider: ProviderKind::Codex,
            model: None,
        };
        assert_eq!(author.to_string(), "Codex");
    }
}
