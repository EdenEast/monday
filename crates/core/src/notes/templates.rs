//! Note templates (#13): the prompts notes can be written with.
//!
//! - Five are built in. A user's edit of one is a file that replaces its
//!   prompt, and removing the file brings the built-in prompt back.
//! - The user's own are files too: the name as a `# heading`, a blank line,
//!   then the prompt.
//!
//! Prompts are read each time notes are written, so an edit applies at once.

use std::fmt;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::NotesError;
use crate::data_dir::DataDir;

/// A built-in prompt: what goes in each list, then what all of them share.
/// See [`super::expand`] for the placeholders.
macro_rules! prompt {
    ($($part:literal),+) => {
        concat!(
            $($part,)+
            "
Write only what the transcript says. Write in the language of the transcript. \
Keep each item to one or two sentences.

Meeting: {{TITLE}}
Date: {{DATE}}
Speakers: {{SPEAKERS}}

Transcript:
{{TRANSCRIPT}}
"
        )
    };
}

/// The prompt of the general template, used until the user picks or writes
/// another.
pub const DEFAULT_PROMPT: &str = prompt!(
    "\
Write notes for this meeting.

- summary: the main points of the meeting, as a few short sentences.
- decisions: what was agreed or decided. Leave it empty if nothing was.
- actions: tasks someone will do, each starting with who will do it, such as \"Ada: send the budget\". \
Leave it empty if there are none.
"
);

const ONE_ON_ONE_PROMPT: &str = prompt!(
    "\
Write notes for this one-on-one conversation.

- summary: what each person raised, such as progress, concerns, feedback and goals. \
Say who raised each point.
- decisions: what the two of them agreed. Leave it empty if nothing was.
- actions: what either of them will do before they next talk, each starting with who will do it, \
such as \"Ada: send the budget\". Leave it empty if there are none.
"
);

const STANDUP_PROMPT: &str = prompt!(
    "\
Write notes for this standup.

- summary: one item for each person who gave an update, starting with their name: what they did, \
what they will do next, and what blocks them.
- decisions: what the team agreed, such as a change of plan. Leave it empty if nothing was.
- actions: follow-ups beyond each person's own planned work, above all who will clear a blocker. \
Start each with who will do it, such as \"Ada: send the budget\". Leave it empty if there are none.
"
);

const INTERVIEW_PROMPT: &str = prompt!(
    "\
Write notes for this job interview.

- summary: what the candidate said about their experience, how they answered the main questions, \
and what they asked. Give the evidence, and do not judge the candidate yourself.
- decisions: what was agreed, such as a start date or the next stage. Leave it empty if nothing was.
- actions: what either side will do next, each starting with who will do it, \
such as \"Ada: send the budget\". Leave it empty if there are none.
"
);

const CLIENT_CALL_PROMPT: &str = prompt!(
    "\
Write notes for this call with a client.

- summary: the client's goals, needs, concerns and questions, and the answers they were given. \
Include any budgets, dates and names.
- decisions: what the client and the team agreed. Leave it empty if nothing was.
- actions: what either side promised, each starting with who will do it, \
such as \"Ada: send the budget\", and with the date if one was given. Leave it empty if there are none.
"
);

/// A template that comes with Monday.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum BuiltIn {
    #[default]
    General,
    OneOnOne,
    Standup,
    Interview,
    ClientCall,
}

impl BuiltIn {
    /// In the order they are listed.
    pub const ALL: [Self; 5] = [
        Self::General,
        Self::OneOnOne,
        Self::Standup,
        Self::Interview,
        Self::ClientCall,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::OneOnOne => "1:1",
            Self::Standup => "Standup",
            Self::Interview => "Interview",
            Self::ClientCall => "Client call",
        }
    }

    /// Its prompt until the user edits it.
    pub fn prompt(self) -> &'static str {
        match self {
            Self::General => DEFAULT_PROMPT,
            Self::OneOnOne => ONE_ON_ONE_PROMPT,
            Self::Standup => STANDUP_PROMPT,
            Self::Interview => INTERVIEW_PROMPT,
            Self::ClientCall => CLIENT_CALL_PROMPT,
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::OneOnOne => "one-on-one",
            Self::Standup => "standup",
            Self::Interview => "interview",
            Self::ClientCall => "client-call",
        }
    }
}

/// Names a template in settings, in the database and in file names, as
/// "standup" or "own-1763980000000". Only those forms parse, so an id never
/// names a file outside the templates folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(into = "String", try_from = "String")]
pub enum TemplateId {
    BuiltIn(BuiltIn),
    /// The user's own, numbered by when it was created. Never reused, since
    /// stored notes name the template they were written with.
    Own(u64),
}

impl Default for TemplateId {
    fn default() -> Self {
        Self::BuiltIn(BuiltIn::default())
    }
}

impl fmt::Display for TemplateId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BuiltIn(built_in) => f.write_str(built_in.key()),
            Self::Own(number) => write!(f, "own-{number}"),
        }
    }
}

impl FromStr for TemplateId {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let built_in = BuiltIn::ALL.into_iter().find(|b| b.key() == text);
        built_in
            .map(Self::BuiltIn)
            .or_else(|| Some(Self::Own(text.strip_prefix("own-")?.parse().ok()?)))
            .ok_or_else(|| format!("there is no note template {text:?}"))
    }
}

impl TryFrom<String> for TemplateId {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        text.parse()
    }
}

impl From<TemplateId> for String {
    fn from(id: TemplateId) -> Self {
        id.to_string()
    }
}

/// A template as it is listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    pub id: TemplateId,
    pub name: String,
}

/// Every template: the built-in ones, then the user's own, oldest first. A
/// file that cannot be read is logged and left out.
pub fn list(data_dir: &DataDir) -> Vec<Template> {
    let mut own = own_numbers(data_dir);
    own.sort_unstable();
    let own = own.into_iter().filter_map(|number| {
        let id = TemplateId::Own(number);
        match read_own(data_dir, number) {
            Ok((name, _)) => Some(Template { id, name }),
            Err(error) => {
                log::warn!("{error}");
                None
            }
        }
    });
    BuiltIn::ALL
        .into_iter()
        .map(|built_in| Template {
            id: TemplateId::BuiltIn(built_in),
            name: built_in.name().to_owned(),
        })
        .chain(own)
        .collect()
}

/// A template's prompt: the user's if they wrote one, or else the built-in
/// one. A blank file counts as none.
pub fn load_prompt(data_dir: &DataDir, id: TemplateId) -> Result<String, NotesError> {
    match id {
        TemplateId::BuiltIn(built_in) => {
            let edited = read(&file(data_dir, id))?.filter(|text| !text.trim().is_empty());
            Ok(edited.unwrap_or_else(|| built_in.prompt().to_owned()))
        }
        TemplateId::Own(number) => Ok(read_own(data_dir, number)?.1),
    }
}

/// Replaces a built-in template's prompt. The built-in text, or none, goes
/// back to it.
pub fn save_built_in(
    data_dir: &DataDir,
    built_in: BuiltIn,
    prompt: &str,
) -> Result<(), NotesError> {
    let path = file(data_dir, TemplateId::BuiltIn(built_in));
    let prompt = prompt.trim();
    if prompt.is_empty() || prompt == built_in.prompt().trim() {
        remove(&path)
    } else {
        write(&path, &format!("{prompt}\n"))
    }
}

/// Saves one of the user's own templates. `None` adds one.
pub fn save_own(
    data_dir: &DataDir,
    number: Option<u64>,
    name: &str,
    prompt: &str,
) -> Result<TemplateId, NotesError> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Err(NotesError::Template("a template needs a name".into()));
    }
    let prompt = prompt.trim();
    if prompt.is_empty() {
        return Err(NotesError::Template("a template needs a prompt".into()));
    }
    let id = TemplateId::Own(number.unwrap_or_else(|| new_number(data_dir)));
    write(&file(data_dir, id), &format!("# {name}\n\n{prompt}\n"))?;
    Ok(id)
}

/// Removes one of the user's own templates. Notes written with it stay.
pub fn delete_own(data_dir: &DataDir, number: u64) -> Result<(), NotesError> {
    remove(&file(data_dir, TemplateId::Own(number)))
}

/// Where a template's text is kept. The general one has the file that was
/// the only prompt before templates, which `monday-native` and the CLI use.
fn file(data_dir: &DataDir, id: TemplateId) -> PathBuf {
    match id {
        TemplateId::BuiltIn(BuiltIn::General) => data_dir.notes_prompt(),
        _ => data_dir.note_templates().join(format!("{id}.md")),
    }
}

fn own_numbers(data_dir: &DataDir) -> Vec<u64> {
    let folder = data_dir.note_templates();
    let entries = match fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(error) => {
            if error.kind() != ErrorKind::NotFound {
                log::warn!("could not read {}: {error}", folder.display());
            }
            return Vec::new();
        }
    };
    entries
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            if path.extension()? != "md" {
                return None;
            }
            match path.file_stem()?.to_str()?.parse() {
                Ok(TemplateId::Own(number)) => Some(number),
                _ => None,
            }
        })
        .collect()
}

/// The time, which no earlier template was created at, unless the clock was
/// set back: then the next number free.
fn new_number(data_dir: &DataDir) -> u64 {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| {
            u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
        });
    let newest = own_numbers(data_dir).into_iter().max().unwrap_or(0);
    now.max(newest.saturating_add(1))
}

/// One of the user's own templates, as its name and prompt.
fn read_own(data_dir: &DataDir, number: u64) -> Result<(String, String), NotesError> {
    let text = read(&file(data_dir, TemplateId::Own(number)))?.ok_or_else(|| {
        NotesError::Template("the template was deleted; choose another one".into())
    })?;
    // The user may have edited the file, so anything goes.
    let text = text.trim_start();
    let (name, prompt) = match text.strip_prefix('#') {
        Some(rest) => rest.split_once('\n').unwrap_or((rest, "")),
        None => ("", text),
    };
    let name = match name.trim() {
        "" => "Untitled template",
        name => name,
    };
    Ok((name.to_owned(), prompt.trim_start().to_owned()))
}

fn read(path: &Path) -> Result<Option<String>, NotesError> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(failed("read", path, &error)),
    }
}

/// Writes a temporary file and renames it over the old one, so a crash never
/// leaves half a prompt.
fn write(path: &Path, text: &str) -> Result<(), NotesError> {
    let temporary = path.with_extension("md.tmp");
    path.parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| fs::write(&temporary, text))
        .and_then(|()| fs::rename(&temporary, path))
        .map_err(|error| failed("save", path, &error))
}

fn remove(path: &Path) -> Result<(), NotesError> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(failed("remove", path, &error)),
        _ => Ok(()),
    }
}

fn failed(what: &str, path: &Path, error: &std::io::Error) -> NotesError {
    NotesError::Template(format!(
        "could not {what} the prompt {}: {error}",
        path.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> (tempfile::TempDir, DataDir) {
        let dir = tempfile::tempdir().unwrap();
        let data = DataDir::new(dir.path());
        (dir, data)
    }

    fn names(data: &DataDir) -> Vec<String> {
        list(data).into_iter().map(|t| t.name).collect()
    }

    #[test]
    fn ids_survive_as_text_and_nothing_else_parses() {
        for id in BuiltIn::ALL
            .map(TemplateId::BuiltIn)
            .into_iter()
            .chain([TemplateId::Own(42)])
        {
            assert_eq!(id.to_string().parse(), Ok(id));
        }
        for text in ["", "own-", "own-../x", "own--1", "../general", "Standup"] {
            assert!(text.parse::<TemplateId>().is_err(), "{text}");
        }
    }

    #[test]
    fn every_built_in_prompt_takes_the_transcript_and_says_what_each_list_holds() {
        for built_in in BuiltIn::ALL {
            let prompt = built_in.prompt();
            for part in ["- summary: ", "- decisions: ", "- actions: "] {
                assert!(prompt.contains(part), "{built_in:?}");
            }
            assert!(prompt.ends_with("Transcript:\n{{TRANSCRIPT}}\n"));
        }
    }

    #[test]
    fn a_built_in_prompt_can_be_edited_and_restored() {
        let (_dir, data) = data();
        for built_in in BuiltIn::ALL {
            let id = TemplateId::BuiltIn(built_in);
            assert_eq!(load_prompt(&data, id).unwrap(), built_in.prompt());
            // Restoring what was never edited is fine.
            save_built_in(&data, built_in, built_in.prompt()).unwrap();
            save_built_in(&data, built_in, "Only actions.").unwrap();
            assert_eq!(load_prompt(&data, id).unwrap(), "Only actions.\n");
            save_built_in(&data, built_in, built_in.prompt()).unwrap();
            assert!(!file(&data, id).exists());
            save_built_in(&data, built_in, "Again.").unwrap();
            save_built_in(&data, built_in, " \n").unwrap();
            assert_eq!(load_prompt(&data, id).unwrap(), built_in.prompt());
        }
        // A prompt from before templates is the general one.
        fs::write(data.notes_prompt(), "Mine.").unwrap();
        assert_eq!(load_prompt(&data, TemplateId::default()).unwrap(), "Mine.");
        assert_eq!(
            names(&data),
            ["General", "1:1", "Standup", "Interview", "Client call"]
        );
    }

    #[test]
    fn own_templates_are_added_changed_listed_and_deleted() {
        let (_dir, data) = data();
        let first = save_own(&data, None, " Sales:\n demo ", "Say #1.\n\nThen #2.").unwrap();
        let second = save_own(&data, None, "Retro", "What went well?").unwrap();
        assert_ne!(first, second);
        assert_eq!(names(&data)[5..], ["Sales: demo", "Retro"]);
        assert_eq!(load_prompt(&data, first).unwrap(), "Say #1.\n\nThen #2.\n");

        let TemplateId::Own(number) = first else {
            panic!("{first}")
        };
        let same = save_own(&data, Some(number), "Demo", "# Heading\nText").unwrap();
        assert_eq!(same, first);
        assert_eq!(names(&data)[5..], ["Demo", "Retro"]);
        assert_eq!(load_prompt(&data, first).unwrap(), "# Heading\nText\n");

        delete_own(&data, number).unwrap();
        delete_own(&data, number).unwrap();
        assert_eq!(names(&data)[5..], ["Retro"]);
        let error = load_prompt(&data, first).unwrap_err().to_string();
        assert!(error.contains("deleted"), "{error}");
    }

    #[test]
    fn an_own_template_needs_a_name_and_a_prompt() {
        let (_dir, data) = data();
        assert!(save_own(&data, None, " ", "Text").is_err());
        assert!(save_own(&data, None, "Name", "\n").is_err());
        assert_eq!(list(&data).len(), BuiltIn::ALL.len());
    }

    #[test]
    fn a_file_edited_by_hand_still_loads_and_others_are_ignored() {
        let (_dir, data) = data();
        let folder = data.note_templates();
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("own-1.md"), "No heading here.").unwrap();
        fs::write(folder.join("own-2.md"), "#Named\r\n\r\nText").unwrap();
        fs::write(folder.join("own-3.md.tmp"), "# Half").unwrap();
        fs::write(folder.join("readme.md"), "# Not one").unwrap();
        assert_eq!(names(&data)[5..], ["Untitled template", "Named"]);
        let prompt = |number| load_prompt(&data, TemplateId::Own(number)).unwrap();
        assert_eq!(prompt(1), "No heading here.");
        assert_eq!(prompt(2), "Text");
    }
}
