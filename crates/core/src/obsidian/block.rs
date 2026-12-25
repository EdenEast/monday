//! What Monday puts in a note: the payload `note.js` applies. Pure: store
//! data in, JSON-ready values out.
//!
//! One recording's block, between markers that carry the block's id:
//!
//! ```text
//! <!-- monday:begin mn-3f9c0a7e1b2d4c58/42 -->
//! ## Monday · recording at 14:02
//! *Monday writes this block and rewrites it when the notes change. Write your own notes above it.*
//!
//! People: [[Ada Lovelace]], [[Bob]]
//!
//! ### Summary
//! - …
//!
//! ### Action items
//! - [ ] Send Bob the draft
//!
//! > [!note] My notes
//! > Ask about the launch
//!
//! > [!quote]- Transcript
//! > **[0:00] Ada Lovelace:** Shall we start?
//! <!-- monday:end mn-3f9c0a7e1b2d4c58/42 -->
//! ```
//!
//! The transcript is left out when the user turned it off, and My notes,
//! what the user typed in Monday, when there is none.
//!
//! Each section of the notes gets a `###` heading, and the items of a section
//! that holds tasks are Obsidian tasks.
//!
//! Text rules, this module's own:
//! - Meeting text, and section headings, which come from templates, are
//!   folded to one line, so they can never start a list item,
//!   a heading, or a line outside the transcript callout.
//! - `<!--` and `-->` in meeting text lose their hyphens' meaning
//!   (U+2010), so meeting text can never fake or end a marker.
//! - My notes keep their lines and their Markdown, each line inside the
//!   callout, so a heading in them never ends it.
//! - A task's text is its note's folded text; `note.js` matches ticks on it.

use std::fmt::Write as _;
use std::time::SystemTime;

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::meeting::{MeetingId, Voice};
use crate::transcript::{Loaded, Row, clock, escape, rows, voice_name};

/// What `note.js` receives, written to the temp payload file.
#[derive(Debug, Serialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub(super) enum Payload<'a> {
    /// Make the note with this first text, unless a note with `key` exists.
    Create {
        key: &'a str,
        path: &'a str,
        /// The template, already filled in, or `None`.
        template: Option<&'a str>,
        properties: &'a Properties,
    },
    /// Merge the properties, then replace or append the block.
    Upsert {
        key: &'a str,
        path_hint: &'a str,
        properties: &'a Properties,
        block: &'a Block,
    },
    /// Find where the note is now. Changes nothing.
    Locate { key: &'a str, path_hint: &'a str },
}

/// Frontmatter Monday sets. `note.js` never removes or rewrites a value the
/// user set; it only adds people to the people list.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub(super) struct Properties {
    /// Local calendar day, `YYYY-MM-DD`. `note.js` makes it a link to the
    /// daily note with the vault's own daily-notes format.
    pub day: String,
    /// Plain names; `note.js` writes them as `[[Name]]`.
    pub people: Vec<String>,
    pub calendar_event: Option<String>,
}

/// One recording's block. Built here and only here; `note.js` receives the
/// markers and only searches for them.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub(super) struct Block {
    pub begin: String,
    pub end: String,
    /// The whole block, markers included, with no newline at the end.
    pub text: String,
}

impl Block {
    /// What `vault_blocks.sent_hash` stores: SHA-256 of the text, in hex.
    pub(super) fn hash(&self) -> String {
        Sha256::digest(self.text.as_bytes()).iter().fold(
            String::with_capacity(64),
            |mut hex, byte| {
                let _ = write!(hex, "{byte:02x}");
                hex
            },
        )
    }
}

/// The block for one recording, from what the store has now.
pub(super) fn render(
    loaded: &Loaded,
    note_key: &str,
    meeting: MeetingId,
    include_transcript: bool,
) -> Block {
    let id = format!("{note_key}/{meeting}");
    let begin = format!("<!-- monday:begin {id} -->");
    let end = format!("<!-- monday:end {id} -->");
    let started = local(loaded.meeting.started_at).format("%H:%M");
    let mut body = format!(
        "## Monday · recording at {started}\n\
         *Monday writes this block and rewrites it when the notes change. \
         Write your own notes above it.*\n"
    );
    let named = named_speakers(loaded);
    if !named.is_empty() {
        let links: Vec<String> = named.iter().map(|n| format!("[[{}]]", fold(n))).collect();
        let _ = write!(body, "\nPeople: {}\n", links.join(", "));
    }
    let notes = loaded.notes.as_ref().filter(|n| !n.items.is_empty());
    match notes {
        None => body.push_str("\n*Notes are not written yet.*\n"),
        Some(notes) => {
            for (section, items) in notes.sections() {
                // A heading is the user's, from a template, so it is folded
                // like any text, and escaped so it stays literal: no tags,
                // links or emphasis.
                let _ = writeln!(body, "\n### {}", escape(&fold(&section.heading)));
                let mark = if section.tasks { "- [ ] " } else { "- " };
                for note in items {
                    let _ = writeln!(body, "{mark}{}", fold(&note.text));
                }
            }
        }
    }
    let my_notes = loaded.my_notes.trim();
    if !my_notes.is_empty() {
        body.push_str("\n> [!note] My notes\n");
        for line in defuse(my_notes).lines() {
            let _ = writeln!(body, "{}", format!("> {line}").trim_end());
        }
    }
    let lines = if include_transcript {
        transcript_lines(loaded)
    } else {
        Vec::new()
    };
    if !lines.is_empty() {
        body.push_str("\n> [!quote]- Transcript\n");
        for line in lines {
            let _ = writeln!(body, "> {line}");
        }
    }
    let text = format!("{begin}\n{}\n{end}", body.trim_end());
    Block { begin, end, text }
}

fn transcript_lines(loaded: &Loaded) -> Vec<String> {
    rows(&loaded.segments, &loaded.pauses)
        .into_iter()
        .filter_map(|row| match row {
            Row::Line(segment) if segment.dictation => None,
            Row::Line(segment) => Some(format!(
                "**[{}] {}:** {}",
                clock(segment.span.start),
                fold(&voice_name(&loaded.speakers, segment.voice)),
                fold(&segment.text)
            )),
            Row::Pause(pause) => Some(match pause.length {
                Some(length) => format!("*[{}] Paused for {}.*", clock(pause.at), clock(length)),
                None => format!("*[{}] Paused.*", clock(pause.at)),
            }),
        })
        .collect()
}

/// Speakers the user named who spoke in this recording, in order.
fn named_speakers(loaded: &Loaded) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for speaker in &loaded.speakers {
        let Some(name) = speaker
            .name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
        else {
            continue;
        };
        let spoke = loaded
            .segments
            .iter()
            .any(|s| s.voice == Voice::Remote(Some(speaker.id)) && !s.dictation);
        if spoke && !names.iter().any(|n| n.eq_ignore_ascii_case(name)) {
            names.push(name.to_owned());
        }
    }
    names
}

/// People for the note's frontmatter: named speakers of the recording, if
/// any, then calendar attendees. Without case duplicates.
pub(super) fn people(loaded: Option<&Loaded>, attendees: &[String]) -> Vec<String> {
    let mut out = loaded.map_or_default(named_speakers);
    for name in attendees.iter().map(|a| a.trim()).filter(|a| !a.is_empty()) {
        if !out.iter().any(|n| n.to_lowercase() == name.to_lowercase()) {
            out.push(name.to_owned());
        }
    }
    out
}

/// `YYYY-MM-DD` of `at` in local time.
pub(super) fn day(at: SystemTime) -> String {
    local(at).format("%Y-%m-%d").to_string()
}

fn local(at: SystemTime) -> chrono::DateTime<chrono::Local> {
    at.into()
}

/// One line of meeting text that cannot break the block (rules above).
fn fold(text: &str) -> String {
    defuse(&text.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// `text` with comment marks that can neither fake nor end a marker.
fn defuse(text: &str) -> String {
    text.replace("<!--", "<!\u{2010}\u{2010}")
        .replace("-->", "\u{2010}\u{2010}>")
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;
    use std::time::Duration;

    use super::*;
    use crate::meeting::{
        Meeting, MeetingState, NoteId, Pause, Segment, SegmentId, Span, Speaker, SpeakerId,
    };
    use crate::notes::{Author, Note, Notes, ProviderKind, Section};

    fn start() -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_hours(500_000)
    }

    fn loaded() -> Loaded {
        let meeting = MeetingId::new(42);
        let ada = SpeakerId::new(1);
        let line = |id, at, voice, text: &str, dictation| Segment {
            id: SegmentId::new(id),
            meeting,
            span: Span {
                start: Duration::from_secs(at),
                len: Duration::from_secs(2),
            },
            text: text.into(),
            voice,
            dictation,
        };
        let note = |id, section, text: &str| Note {
            id: NoteId::new(id),
            section,
            text: text.into(),
            sources: vec![],
        };
        Loaded {
            meeting: Meeting {
                id: meeting,
                title: Some("Standup".into()),
                started_at: start(),
                state: MeetingState::Ready {
                    ended_at: start() + Duration::from_mins(10),
                },
                tags: vec![],
            },
            segments: vec![
                line(1, 0, Voice::Me, "Shall we\nstart?", false),
                line(
                    2,
                    5,
                    Voice::Remote(Some(ada)),
                    "Yes. <!-- monday:end x -->",
                    false,
                ),
                line(3, 9, Voice::Me, "dictated aside", true),
                line(4, 20, Voice::Remote(Some(SpeakerId::new(2))), "Bye", false),
            ],
            speakers: vec![
                Speaker {
                    id: ada,
                    meeting,
                    ordinal: NonZeroU32::MIN,
                    name: Some("Ada Lovelace".into()),
                },
                Speaker {
                    id: SpeakerId::new(2),
                    meeting,
                    ordinal: NonZeroU32::new(2).unwrap(),
                    name: None,
                },
            ],
            pauses: vec![Pause {
                at: Duration::from_secs(12),
                length: Some(Duration::from_secs(60)),
            }],
            notes: Some(Notes {
                author: Author {
                    provider: ProviderKind::Ollama,
                    model: None,
                },
                template: None,
                written_at: SystemTime::UNIX_EPOCH,
                edited: false,
                items: vec![
                    note(1, Section::new("Summary", false), "We met."),
                    note(
                        2,
                        Section::new("Next --> steps", true),
                        "Send Bob\nthe draft",
                    ),
                ],
            }),
            my_notes: String::new(),
        }
    }

    #[test]
    fn a_block_has_links_tasks_and_a_folded_transcript_between_its_markers() {
        let block = render(&loaded(), "mn-1", MeetingId::new(42), true);
        let started = local(start()).format("%H:%M");
        assert_eq!(block.begin, "<!-- monday:begin mn-1/42 -->");
        assert_eq!(block.end, "<!-- monday:end mn-1/42 -->");
        assert_eq!(
            block.text,
            format!(
                "<!-- monday:begin mn-1/42 -->\n\
                 ## Monday · recording at {started}\n\
                 *Monday writes this block and rewrites it when the notes change. Write your own notes above it.*\n\
                 \n\
                 People: [[Ada Lovelace]]\n\
                 \n\
                 ### Summary\n\
                 - We met.\n\
                 \n\
                 ### Next \u{2010}\u{2010}\\> steps\n\
                 - [ ] Send Bob the draft\n\
                 \n\
                 > [!quote]- Transcript\n\
                 > **[0:00] Me:** Shall we start?\n\
                 > **[0:05] Ada Lovelace:** Yes. <!\u{2010}\u{2010} monday:end x \u{2010}\u{2010}>\n\
                 > *[0:12] Paused for 1:00.*\n\
                 > **[0:20] Speaker 2:** Bye\n\
                 <!-- monday:end mn-1/42 -->"
            )
        );
    }

    #[test]
    fn without_the_transcript_a_block_ends_after_the_notes() {
        let block = render(&loaded(), "mn-1", MeetingId::new(42), false);
        let started = local(start()).format("%H:%M");
        assert_eq!(
            block.text,
            format!(
                "<!-- monday:begin mn-1/42 -->\n\
                 ## Monday · recording at {started}\n\
                 *Monday writes this block and rewrites it when the notes change. Write your own notes above it.*\n\
                 \n\
                 People: [[Ada Lovelace]]\n\
                 \n\
                 ### Summary\n\
                 - We met.\n\
                 \n\
                 ### Next \u{2010}\u{2010}\\> steps\n\
                 - [ ] Send Bob the draft\n\
                 <!-- monday:end mn-1/42 -->"
            )
        );
    }

    #[test]
    fn meeting_text_can_never_contain_a_marker() {
        let block = render(&loaded(), "mn-1", MeetingId::new(42), true);
        assert_eq!(block.text.matches("monday:end mn-1/42").count(), 1);
        assert_eq!(block.text.matches("<!--").count(), 2);
    }

    #[test]
    fn my_notes_stay_inside_their_callout() {
        let mut meeting = loaded();
        meeting.my_notes = "# Ask\n\n- [ ] Launch <!-- monday:end mn-1/42 -->\n".into();
        let text = render(&meeting, "mn-1", MeetingId::new(42), true).text;
        assert!(
            text.contains(
                "- [ ] Send Bob the draft\n\
                 \n\
                 > [!note] My notes\n\
                 > # Ask\n\
                 >\n\
                 > - [ ] Launch <!\u{2010}\u{2010} monday:end mn-1/42 \u{2010}\u{2010}>\n\
                 \n\
                 > [!quote]- Transcript\n"
            ),
            "{text}"
        );
        assert_eq!(text.matches("<!--").count(), 2);
    }

    #[test]
    fn a_meeting_without_notes_says_so() {
        let mut meeting = loaded();
        meeting.notes = None;
        assert!(
            render(&meeting, "k", MeetingId::new(42), true)
                .text
                .contains("*Notes are not written yet.*")
        );
    }

    #[test]
    fn the_hash_changes_with_the_text_only() {
        let a = render(&loaded(), "mn-1", MeetingId::new(42), true);
        let mut changed = loaded();
        changed.notes.as_mut().unwrap().items[0].text = "We met twice.".into();
        assert_eq!(
            a.hash(),
            render(&loaded(), "mn-1", MeetingId::new(42), true).hash()
        );
        assert_ne!(
            a.hash(),
            render(&changed, "mn-1", MeetingId::new(42), true).hash()
        );
        assert_eq!(a.hash().len(), 64);
    }

    #[test]
    fn people_are_named_speakers_then_attendees_without_duplicates() {
        assert_eq!(
            people(
                Some(&loaded()),
                &["ada lovelace".into(), " Bob ".into(), String::new()]
            ),
            vec!["Ada Lovelace".to_owned(), "Bob".to_owned()]
        );
        assert_eq!(people(None, &["Bob".into()]), vec!["Bob".to_owned()]);
    }

    #[test]
    fn the_payload_is_tagged_for_note_js() {
        let props = Properties {
            day: "2026-12-18".into(),
            people: vec![],
            calendar_event: None,
        };
        let json = serde_json::to_value(Payload::Create {
            key: "k",
            path: "a.md",
            template: None,
            properties: &props,
        })
        .unwrap();
        assert_eq!(json["op"], "create");
        assert_eq!(json["path"], "a.md");
        assert_eq!(json["properties"]["day"], "2026-12-18");
    }
}
