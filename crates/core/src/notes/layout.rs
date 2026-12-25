//! The sections a template's notes have (ARCHITECTURE D4).
//!
//! - A template declares them with `## Heading` lines. A heading that ends in
//!   `(tasks)` holds tasks, which go to People and become Obsidian tasks.
//! - A template with no `## ` line gets the classic three: Summary,
//!   Decisions and Action items, under the keys prompts have always named.
//!
//! Sections are read from the template as written, before its placeholders
//! are filled, so a title or a transcript line can never add one.

use std::fmt::Write as _;

use serde_json::{Value, json};

use super::NotesError;

/// A part of a meeting's notes: its heading, and whether its items are tasks.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Section {
    pub heading: String,
    pub tasks: bool,
}

impl Section {
    pub fn new(heading: impl Into<String>, tasks: bool) -> Self {
        Self {
            heading: heading.into(),
            tasks,
        }
    }
}

/// The most sections a template may have. More only gives a model more
/// lists to fill, and it repeats itself.
pub const MAX_SECTIONS: usize = 8;

const TASKS_MARK: &str = "(tasks)";

/// A template's sections, with the JSON key the model writes each under,
/// and the prompt as it goes to the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    sections: Vec<(String, Section)>,
    prompt: String,
}

impl Layout {
    /// Reads `template`'s sections. A template with none gets the classic
    /// three. Rejects a heading that is empty or repeated, and more than
    /// [`MAX_SECTIONS`].
    pub fn parse(template: &str) -> Result<Self, NotesError> {
        let mut sections: Vec<(String, Section)> = Vec::new();
        let mut prompt = String::with_capacity(template.len());
        let mut first_heading = None;
        for line in template.split_inclusive('\n') {
            // A bare `##` is a heading too, an empty one, so trimming a
            // prompt cannot turn `##   ` into text.
            let rest = match line.strip_prefix("## ") {
                Some(rest) => rest,
                None if line.trim_end() == "##" => "",
                None => {
                    prompt.push_str(line);
                    continue;
                }
            };
            let rest = rest.trim();
            let (heading, tasks) = match rest.strip_suffix(TASKS_MARK) {
                Some(heading) => (heading.trim(), true),
                None => (rest, false),
            };
            if heading.is_empty() {
                return Err(template_error("a section heading is empty"));
            }
            if let Some((_, same)) = sections
                .iter()
                .find(|(_, s)| s.heading.to_lowercase() == heading.to_lowercase())
            {
                return Err(template_error(&format!(
                    "two sections are called \"{}\"",
                    same.heading
                )));
            }
            if sections.len() == MAX_SECTIONS {
                return Err(template_error(&format!(
                    "a template can have at most {MAX_SECTIONS} sections"
                )));
            }
            first_heading.get_or_insert(prompt.len());
            let key = key(sections.len() + 1, heading);
            sections.push((key, Section::new(heading, tasks)));
            // The model is told which sections hold tasks; the mark is for
            // Stenna.
            let _ = write!(
                prompt,
                "## {heading}{}",
                if line.ends_with('\n') { "\n" } else { "" }
            );
        }
        if sections.is_empty() {
            return Ok(Self::classic(template));
        }
        // The transcript goes before the sections, so their instructions
        // are what a small model reads last.
        if let Some(at) = first_heading.filter(|_| !prompt.contains("{{TRANSCRIPT}}")) {
            prompt.insert_str(at, "Transcript:\n\n{{TRANSCRIPT}}\n\n");
        }
        Ok(Self { sections, prompt })
    }

    /// Summary, Decisions and Action items, under the keys prompts written
    /// before sections name. [`super::expand`] adds the transcript at the end
    /// if the prompt does not place it.
    fn classic(template: &str) -> Self {
        let sections = [
            ("summary", "Summary", false),
            ("decisions", "Decisions", false),
            ("actions", "Action items", true),
        ]
        .map(|(key, heading, tasks)| (key.to_owned(), Section::new(heading, tasks)));
        Self {
            sections: sections.into(),
            prompt: template.to_owned(),
        }
    }

    pub fn sections(&self) -> impl Iterator<Item = &Section> {
        self.sections.iter().map(|(_, section)| section)
    }

    /// The template as it goes to the model, before [`super::expand`]: task
    /// marks removed, and a place for the transcript.
    pub fn prompt(&self) -> &str {
        &self.prompt
    }

    pub(crate) fn keyed(&self) -> impl Iterator<Item = (&str, &Section)> {
        self.sections
            .iter()
            .map(|(key, section)| (key.as_str(), section))
    }

    fn has_tasks(&self) -> bool {
        self.sections().any(|section| section.tasks)
    }

    /// The rules every reply follows, whatever the template says: how to
    /// read the transcript, the sections to fill, and what a task is. Sent as
    /// the system prompt, so an edited template cannot lose them.
    pub fn system(&self) -> String {
        let mut out = String::from(
            "\
You write notes for a meeting from its transcript.

Each transcript line starts with its id in square brackets, then the time and the speaker. \
\"Me\" is the person who recorded the meeting.

Reply with one JSON object with exactly these keys, one list for each section:
",
        );
        for (key, section) in self.keyed() {
            let tasks = if section.tasks { " (tasks)" } else { "" };
            let _ = writeln!(out, "- {key}: {}{tasks}", section.heading);
        }
        out.push_str(
            "
Each item has text, and sources: the ids of the transcript lines it is based on, as numbers. \
Use only ids that appear in the transcript.

Rules for every section:
- Write only what the transcript says. Do not guess.
- If nothing in the transcript fits a section, leave its list empty.
- Put each point in one section only. Do not repeat it.
- Keep each item short: one to three sentences, unless the request asks for another length.
- Write in the language of the transcript, unless the request asks for another.
- Items are read as Markdown. Use formatting only when it helps. Most items need none. \
Do not start an item with a bullet, a number or a heading, since each item is already a list item.
",
        );
        if self.has_tasks() {
            out.push_str(
                "
Rules for a section marked (tasks):
- A task is work someone said they would do, work clearly assigned to someone, not just asked about, \
or work the group agreed must be done.
- Leave out requests with no clear acceptance or assignment, ideas, suggestions, and work already done.
- If the transcript says who will do it, start with their name or speaker label as the transcript writes it, \
then a colon, then the task.
- If nobody was named, write only the task.
- Include a due date only if the transcript gives one for that task.
",
            );
        }
        out
    }

    /// The JSON schema the reply must follow: one list of items for each
    /// section. Every field is required and no others are allowed, as Codex's
    /// structured output demands.
    pub fn schema(&self) -> Value {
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
        let properties: serde_json::Map<String, Value> = self
            .keyed()
            .map(|(key, _)| (key.to_owned(), list.clone()))
            .collect();
        let required: Vec<&str> = self.keyed().map(|(key, _)| key).collect();
        json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false
        })
    }
}

/// The JSON key for the `number`th section: `s1`, plus a slug of the
/// heading when it is plain ASCII with a letter, such as
/// `s2_candidates_answers`. Never the heading itself, which is the user's.
fn key(number: usize, heading: &str) -> String {
    let mut key = format!("s{number}");
    if !heading.is_ascii() || !heading.bytes().any(|b| b.is_ascii_alphabetic()) {
        return key;
    }
    let mut slug = String::new();
    for c in heading.chars().filter(|&c| c != '\'') {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('_') {
            slug.push('_');
        }
    }
    let mut slug = slug.trim_end_matches('_').to_owned();
    slug.truncate(40);
    let slug = slug.trim_end_matches('_');
    if !slug.is_empty() {
        key.push('_');
        key.push_str(slug);
    }
    key
}

fn template_error(why: &str) -> NotesError {
    NotesError::Template(format!("The template can't be used: {why}."))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(layout: &Layout) -> Vec<&str> {
        layout.keyed().map(|(key, _)| key).collect()
    }

    #[test]
    fn headings_declare_sections_and_a_mark_makes_tasks() {
        let layout = Layout::parse(
            "Notes, please.\n\n{{TRANSCRIPT}}\n\n## Candidate's answers\nWhat they said.\n\n\
             ## Next steps (tasks)\nWho does what.\n### Not a section\n",
        )
        .unwrap();
        assert_eq!(
            layout.sections().cloned().collect::<Vec<_>>(),
            [
                Section::new("Candidate's answers", false),
                Section::new("Next steps", true)
            ]
        );
        assert_eq!(keys(&layout), ["s1_candidates_answers", "s2_next_steps"]);
        assert_eq!(
            layout.prompt(),
            "Notes, please.\n\n{{TRANSCRIPT}}\n\n## Candidate's answers\nWhat they said.\n\n\
             ## Next steps\nWho does what.\n### Not a section\n"
        );
        let system = layout.system();
        assert!(
            system.contains("- s2_next_steps: Next steps (tasks)\n"),
            "{system}"
        );
        assert!(
            system.contains("Rules for a section marked (tasks)"),
            "{system}"
        );
        assert_eq!(
            layout.schema()["required"],
            json!(["s1_candidates_answers", "s2_next_steps"])
        );
    }

    #[test]
    fn the_transcript_goes_before_the_sections_when_the_template_does_not_place_it() {
        let layout = Layout::parse("Be brief.\n\n## Points\nThe points.").unwrap();
        assert_eq!(
            layout.prompt(),
            "Be brief.\n\nTranscript:\n\n{{TRANSCRIPT}}\n\n## Points\nThe points."
        );
        // No task section, so no task rules.
        assert!(!layout.system().contains("(tasks)"));
    }

    #[test]
    fn a_template_without_headings_has_the_classic_three() {
        let layout = Layout::parse("- summary: the main points.\n# One hash is text").unwrap();
        assert_eq!(keys(&layout), ["summary", "decisions", "actions"]);
        assert_eq!(
            layout.sections().cloned().collect::<Vec<_>>(),
            [
                Section::new("Summary", false),
                Section::new("Decisions", false),
                Section::new("Action items", true)
            ]
        );
        assert_eq!(
            layout.prompt(),
            "- summary: the main points.\n# One hash is text"
        );
    }

    #[test]
    fn keys_are_numbered_and_only_plain_headings_add_a_slug() {
        assert_eq!(key(1, "Décisions"), "s1");
        assert_eq!(key(2, "!!!"), "s2");
        assert_eq!(key(3, "  Q&A -- round 2 "), "s3_q_a_round_2");
        assert_eq!(
            key(4, &"long ".repeat(20)),
            format!("s4_{}", "long_".repeat(8).trim_end_matches('_'))
        );
    }

    #[test]
    fn bad_sections_are_refused() {
        let ten = (1..=MAX_SECTIONS + 1).fold(String::new(), |mut text, n| {
            let _ = writeln!(text, "## S{n}");
            text
        });
        for bad in [
            "## (tasks)\n",
            "##   \n",
            "## Outcome\n##",
            "## Next\n## next (tasks)\n",
            ten.as_str(),
        ] {
            let error = Layout::parse(bad).unwrap_err();
            assert!(matches!(error, NotesError::Template(_)), "{bad}");
        }
    }
}
