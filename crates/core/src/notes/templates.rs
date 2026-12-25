//! Note templates (#13): the prompts notes can be written with.
//!
//! - Four are built in. A user's edit of one is a file that replaces its
//!   prompt, and removing the file brings the built-in prompt back.
//! - The user's own are files too: the name as a `# heading`, a blank line,
//!   then the prompt.
//! - A prompt is Markdown. Its `## ` headings are the sections its notes
//!   have ([`super::layout`]).
//!
//! Prompts are read each time notes are written, so an edit applies at once.

use std::fmt;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::{Layout, NotesError};
use crate::data_dir::DataDir;

// The built-in prompts, one Markdown file each, named by the template's key.
// Each says what the notes are for, the meeting, then the sections. The
// transcript comes before the sections, so their instructions are what a
// small model reads last. See [`super::expand`] for the placeholders. The
// rules every section follows are the system prompt's ([`Layout::system`]).

/// The prompt of the general template, used until the user picks or writes
/// another, and the one a new template starts from.
pub const DEFAULT_PROMPT: &str = include_str!("templates/general.md");
const ONE_ON_ONE_PROMPT: &str = include_str!("templates/one-on-one.md");
const INTERVIEW_PROMPT: &str = include_str!("templates/interview.md");
const DESIGN_REVIEW_PROMPT: &str = include_str!("templates/design-review.md");

/// A template that comes with Monday.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum BuiltIn {
    #[default]
    General,
    OneOnOne,
    Interview,
    DesignReview,
}

impl BuiltIn {
    /// In the order they are listed.
    pub const ALL: [Self; 4] = [
        Self::General,
        Self::OneOnOne,
        Self::Interview,
        Self::DesignReview,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::OneOnOne => "1:1",
            Self::Interview => "Job interview",
            Self::DesignReview => "Design review",
        }
    }

    /// Its prompt until the user edits it.
    pub fn prompt(self) -> &'static str {
        match self {
            Self::General => DEFAULT_PROMPT,
            Self::OneOnOne => ONE_ON_ONE_PROMPT,
            Self::Interview => INTERVIEW_PROMPT,
            Self::DesignReview => DESIGN_REVIEW_PROMPT,
        }
    }

    /// Kept as it was when a template is renamed, since settings, stored
    /// notes and edited prompt files name it.
    fn key(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::OneOnOne => "one-on-one",
            Self::Interview => "interview",
            Self::DesignReview => "design-review",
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
/// back to it. A prompt whose sections are bad is refused.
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
        Layout::parse(prompt)?;
        write(&path, &format!("{prompt}\n"))
    }
}

/// Saves one of the user's own templates. `None` adds one. A prompt whose
/// sections are bad is refused.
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
    Layout::parse(prompt)?;
    let id = TemplateId::Own(number.unwrap_or_else(|| new_number(data_dir)));
    write(&file(data_dir, id), &format!("# {name}\n\n{prompt}\n"))?;
    Ok(id)
}

/// Removes one of the user's own templates. Notes written with it stay.
pub fn delete_own(data_dir: &DataDir, number: u64) -> Result<(), NotesError> {
    remove(&file(data_dir, TemplateId::Own(number)))
}

/// Where a template's text is kept. The general one has the file that was
/// the only prompt before templates, which the CLI still uses.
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
    // A `## ` line is a section, not the name.
    let (name, prompt) = match text.strip_prefix('#').filter(|rest| !rest.starts_with('#')) {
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
        // Some editors start a file with a byte order mark, which would hide
        // a first `## ` heading.
        Ok(text) => Ok(Some(match text.strip_prefix('\u{feff}') {
            Some(rest) => rest.to_owned(),
            None => text,
        })),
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
            ["General", "1:1", "Job interview", "Design review"]
        );
    }

    #[test]
    fn own_templates_are_added_changed_listed_and_deleted() {
        let (_dir, data) = data();
        assert!(save_own(&data, None, " ", "Text").is_err());
        assert!(save_own(&data, None, "Name", "\n").is_err());
        assert_eq!(list(&data).len(), BuiltIn::ALL.len());

        let first = save_own(&data, None, " Sales:\n demo ", "Say #1.\n\nThen #2.").unwrap();
        let second = save_own(&data, None, "Retro", "What went well?").unwrap();
        assert_ne!(first, second);
        assert_eq!(names(&data)[4..], ["Sales: demo", "Retro"]);
        assert_eq!(load_prompt(&data, first).unwrap(), "Say #1.\n\nThen #2.\n");

        let TemplateId::Own(number) = first else {
            panic!("{first}")
        };
        let same = save_own(&data, Some(number), "Demo", "# Heading\nText").unwrap();
        assert_eq!(same, first);
        assert_eq!(names(&data)[4..], ["Demo", "Retro"]);
        assert_eq!(load_prompt(&data, first).unwrap(), "# Heading\nText\n");

        delete_own(&data, number).unwrap();
        delete_own(&data, number).unwrap();
        assert_eq!(names(&data)[4..], ["Retro"]);
        let error = load_prompt(&data, first).unwrap_err().to_string();
        assert!(error.contains("deleted"), "{error}");
    }

    #[test]
    fn a_file_edited_by_hand_still_loads_and_others_are_ignored() {
        let (_dir, data) = data();
        let folder = data.note_templates();
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("own-1.md"), "No heading here.").unwrap();
        fs::write(folder.join("own-2.md"), "#Named\r\n\r\nText").unwrap();
        // A section, not a name.
        fs::write(folder.join("own-4.md"), "\u{feff}## Points\nThe points.").unwrap();
        fs::write(folder.join("own-3.md.tmp"), "# Half").unwrap();
        fs::write(folder.join("readme.md"), "# Not one").unwrap();
        assert_eq!(
            names(&data)[4..],
            ["Untitled template", "Named", "Untitled template"]
        );
        let prompt = |number| load_prompt(&data, TemplateId::Own(number)).unwrap();
        assert_eq!(prompt(1), "No heading here.");
        assert_eq!(prompt(2), "Text");
        // A byte order mark does not hide the first section.
        assert_eq!(prompt(4), "## Points\nThe points.");
    }

    #[test]
    fn each_built_in_has_its_own_sections_with_one_for_tasks() {
        let headings = |built_in: BuiltIn| {
            let layout = Layout::parse(built_in.prompt()).unwrap();
            assert!(layout.prompt().contains("{{TRANSCRIPT}}"));
            layout
                .sections()
                .map(|s| format!("{}{}", s.heading, if s.tasks { " (tasks)" } else { "" }))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            headings(BuiltIn::General),
            ["Summary", "Decisions", "Action items (tasks)"]
        );
        assert_eq!(
            headings(BuiltIn::OneOnOne),
            [
                "What we discussed",
                "Feedback and advice",
                "Next steps (tasks)"
            ]
        );
        assert_eq!(
            headings(BuiltIn::Interview),
            [
                "Candidate's answers",
                "Candidate's questions",
                "Role and process",
                "Next steps (tasks)"
            ]
        );
        assert_eq!(
            headings(BuiltIn::DesignReview),
            [
                "Outcome",
                "Proposal",
                "Concerns and open questions",
                "Action items (tasks)"
            ]
        );
    }

    #[test]
    fn a_prompt_with_bad_sections_is_not_saved() {
        let (_dir, data) = data();
        let bad = "## Next\n## next (tasks)\n";
        let error = save_built_in(&data, BuiltIn::OneOnOne, bad).unwrap_err();
        assert!(error.to_string().contains("Next"), "{error}");
        assert_eq!(
            load_prompt(&data, TemplateId::BuiltIn(BuiltIn::OneOnOne)).unwrap(),
            BuiltIn::OneOnOne.prompt()
        );
        assert!(save_own(&data, None, "Mine", bad).is_err());
        // Saving trims the prompt, which must not turn an empty heading into
        // text.
        assert!(save_own(&data, None, "Mine", "## Outcome\nThe outcome.\n##   \n").is_err());
        assert_eq!(list(&data).len(), BuiltIn::ALL.len());
    }
}
