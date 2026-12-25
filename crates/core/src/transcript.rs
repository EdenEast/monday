//! A meeting's transcript as people read it: speaker names, timestamps,
//! pauses in order, and export to Markdown or plain text, with the notes
//! and then the person's own notes above the transcript. A recap is the
//! written notes alone, as plain text.
//!
//! Every UI uses these rules, so a copied or saved transcript reads the
//! same as the one on screen.

use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::meeting::{Meeting, MeetingId, Pause, Segment, Speaker, Voice, format_utc};
use crate::notes::Notes;
use crate::store::{Store, StoreError};

/// One row of a transcript: a line, or a mark where the recording paused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row<'a> {
    Line(&'a Segment),
    Pause(Pause),
}

/// Lines and pauses in meeting-clock order. Both come sorted. A pause goes
/// before the lines that start at or after it: a line never spans a pause,
/// because a paused track ends its open line.
pub fn rows<'a>(segments: &'a [Segment], pauses: &[Pause]) -> Vec<Row<'a>> {
    let mut rows = Vec::with_capacity(segments.len() + pauses.len());
    let mut pauses = pauses.iter().peekable();
    for segment in segments {
        while let Some(pause) = pauses.next_if(|p| p.at <= segment.span.start) {
            rows.push(Row::Pause(*pause));
        }
        rows.push(Row::Line(segment));
    }
    rows.extend(pauses.map(|p| Row::Pause(*p)));
    rows
}

/// `m:ss`, or `h:mm:ss` past an hour.
pub fn clock(at: Duration) -> String {
    let seconds = at.as_secs();
    let (h, m, s) = (seconds / 3_600, seconds / 60 % 60, seconds % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// The speaker's name, or "Speaker N".
pub fn speaker_name(speaker: &Speaker) -> String {
    speaker
        .name
        .clone()
        .unwrap_or_else(|| format!("Speaker {}", speaker.ordinal))
}

/// "Me", the speaker's name, "Speaker N", or [`UNKNOWN`] before
/// diarization.
pub fn voice_name(speakers: &[Speaker], voice: Voice) -> String {
    match voice {
        Voice::Me => "Me".into(),
        Voice::Remote(None) => UNKNOWN.into(),
        Voice::Remote(Some(id)) => speakers
            .iter()
            .find(|s| s.id == id)
            .map_or_else(|| UNKNOWN.into(), speaker_name),
    }
}

/// A system-track speaker not yet told apart. On Android that track is the
/// room's microphone, not a call (see `capture::cpal`).
const UNKNOWN: &str = if cfg!(target_os = "android") {
    "Room"
} else {
    "Remote"
};

/// The meeting's title, or "Meeting N".
pub fn meeting_title(meeting: &Meeting) -> String {
    meeting
        .title
        .clone()
        .unwrap_or_else(|| format!("Meeting {}", meeting.id))
}

/// How a meeting is exported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Markdown,
    Text,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Markdown => "md",
            Self::Text => "txt",
        }
    }

    /// The format a file name asks for: `.txt` is text, and anything else
    /// is Markdown.
    pub fn for_path(path: &Path) -> Self {
        let text = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("txt"));
        if text { Self::Text } else { Self::Markdown }
    }
}

/// Everything an export shows, borrowed from wherever it was loaded.
#[derive(Debug, Clone, Copy)]
pub struct Transcript<'a> {
    pub meeting: &'a Meeting,
    pub segments: &'a [Segment],
    pub speakers: &'a [Speaker],
    pub pauses: &'a [Pause],
    pub notes: Option<&'a Notes>,
    /// What the person typed, as they typed it; empty if nothing.
    pub my_notes: &'a str,
}

/// A meeting loaded from the store for export.
#[derive(Debug, Clone)]
pub struct Loaded {
    pub meeting: Meeting,
    pub segments: Vec<Segment>,
    pub speakers: Vec<Speaker>,
    pub pauses: Vec<Pause>,
    pub notes: Option<Notes>,
    pub my_notes: String,
}

impl Loaded {
    pub fn load(store: &Store, meeting: MeetingId) -> Result<Self, StoreError> {
        Ok(Self {
            meeting: store
                .meeting(meeting)?
                .ok_or(StoreError::NotFound("meeting"))?,
            segments: store.transcript(meeting)?,
            speakers: store.speakers(meeting)?,
            pauses: store.pauses(meeting)?,
            notes: store.notes(meeting)?,
            my_notes: store.my_notes(meeting)?,
        })
    }

    pub fn transcript(&self) -> Transcript<'_> {
        Transcript {
            meeting: &self.meeting,
            segments: &self.segments,
            speakers: &self.speakers,
            pauses: &self.pauses,
            notes: self.notes.as_ref(),
            my_notes: &self.my_notes,
        }
    }
}

impl Transcript<'_> {
    /// The whole meeting in `format`: a heading with the title, date,
    /// length and speakers, the notes and the person's own notes if there
    /// are any, then every line with its time and speaker.
    pub fn render(&self, format: Format) -> String {
        let markdown = format == Format::Markdown;
        let title = meeting_title(self.meeting);
        let mut facts = vec![format_utc(self.meeting.started_at)];
        if let Some(length) = self.length() {
            facts.push(clock(length));
        }
        let mut names = vec![];
        if self
            .segments
            .iter()
            .any(|s| s.voice == Voice::Me && !s.dictation)
        {
            names.push("Me".to_owned());
        }
        names.extend(self.speakers.iter().map(speaker_name));
        if !names.is_empty() {
            facts.push(names.join(", "));
        }

        let facts = facts.join(" · ");
        let mut out = if markdown {
            format!("# {}\n\n{}\n\n", escape(&title), escape(&facts))
        } else {
            format!("{title}\n{facts}\n\n")
        };
        let notes = self.notes.filter(|notes| !notes.items.is_empty());
        if let Some(notes) = notes {
            out += &render_notes(notes, format);
        }
        // Typed as Markdown, so it is not escaped. It stays its own section,
        // apart from what a model wrote.
        let my_notes = self.my_notes.trim();
        if !my_notes.is_empty() {
            out += if markdown {
                "## My notes\n\n"
            } else {
                "My notes\n"
            };
            out += my_notes;
            out += "\n\n";
        }
        if markdown {
            out += "## Transcript\n\n";
        } else if notes.is_some() || !my_notes.is_empty() {
            // Plain text needs the heading only to end the notes.
            out += "Transcript\n";
        }
        for row in rows(self.segments, self.pauses) {
            let line = match row {
                Row::Line(segment) if segment.dictation => continue,
                Row::Line(segment) => {
                    let at = clock(segment.span.start);
                    let who = voice_name(self.speakers, segment.voice);
                    if markdown {
                        format!("**[{at}] {}:** {}", escape(&who), escape(&segment.text))
                    } else {
                        format!("[{at}] {who}: {}", segment.text)
                    }
                }
                Row::Pause(pause) => {
                    let paused = match pause.length {
                        Some(length) => format!("Paused for {}", clock(length)),
                        None => "Paused".to_owned(),
                    };
                    if markdown {
                        format!("*[{}] {paused}.*", clock(pause.at))
                    } else {
                        format!("[{}] ({paused})", clock(pause.at))
                    }
                }
            };
            out += &line;
            // Markdown needs a blank line between paragraphs.
            out += if markdown { "\n\n" } else { "\n" };
        }
        if markdown {
            out.truncate(out.trim_end().len());
            out.push('\n');
        }
        out
    }

    /// The notes alone as plain text, for pasting anywhere: the title and
    /// date, then each kind of note under its heading. Leaves out the
    /// transcript, who wrote the notes, and what the person typed, which may
    /// be private. `None` when there are no notes.
    pub fn recap(&self) -> Option<String> {
        let notes = self.notes.filter(|notes| !notes.items.is_empty())?;
        let mut out = format!(
            "{}\n{}\n\n",
            meeting_title(self.meeting),
            format_utc(self.meeting.started_at)
        );
        out += &render_sections(notes, Format::Text);
        out.truncate(out.trim_end().len());
        out.push('\n');
        Some(out)
    }

    /// Wall-clock length, pauses included, as the window shows it.
    fn length(&self) -> Option<Duration> {
        let ended = self.meeting.state.ended_at()?;
        ended.duration_since(self.meeting.started_at).ok()
    }

    /// A file name such as `2026-11-22 1400 Standup.md`. The date first, so
    /// a folder of meetings sorts by time; the title made safe for every
    /// file system.
    pub fn file_name(&self, format: Format) -> String {
        let when: String = format_utc(self.meeting.started_at)
            .trim_end_matches(" UTC")
            .chars()
            .filter(|&c| c != ':')
            .collect();
        let title: String = meeting_title(self.meeting)
            .chars()
            .map(|c| {
                if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                    '-'
                } else {
                    c
                }
            })
            .collect();
        // Windows drops trailing dots and spaces, so a name could change.
        let title = title.trim().trim_end_matches('.');
        format!("{when} {title}.{}", format.extension())
    }

    /// Writes the export into `folder`, replacing an earlier export of the
    /// same meeting and title. Writes a temporary file and renames it, so a
    /// crash never leaves half a file. Returns the file's path.
    pub fn save_into(&self, folder: &Path, format: Format) -> io::Result<PathBuf> {
        fs::create_dir_all(folder)?;
        let path = folder.join(self.file_name(format));
        let temporary = path.with_extension("tmp");
        fs::write(&temporary, self.render(format))?;
        fs::rename(&temporary, &path)?;
        Ok(path)
    }
}

/// The notes, each kind under its own heading, and who wrote them.
fn render_notes(notes: &Notes, format: Format) -> String {
    let markdown = format == Format::Markdown;
    let edited = if notes.edited { ", then edited" } else { "" };
    let by = format!("Written by {}{edited}.", notes.author);
    let mut out = if markdown {
        format!("## Notes\n\n*{}*\n\n", escape(&by))
    } else {
        format!("Notes. {by}\n\n")
    };
    out += &render_sections(notes, format);
    out
}

/// Each section of the notes under its own heading, with a blank line after
/// each. Items are Markdown already, so only headings, which the user wrote
/// in a template, are escaped.
fn render_sections(notes: &Notes, format: Format) -> String {
    let markdown = format == Format::Markdown;
    let mut out = String::new();
    for (section, items) in notes.sections() {
        if markdown {
            let _ = write!(out, "### {}\n\n", escape(&section.heading));
        } else {
            let _ = writeln!(out, "{}", section.heading);
        }
        // Plain text has no checkboxes, so its tasks are list items too.
        let mark = if markdown && section.tasks {
            "- [ ] "
        } else {
            "- "
        };
        for note in items {
            let _ = writeln!(out, "{mark}{}", note.text);
        }
        out.push('\n');
    }
    out
}

/// Backslash-escapes the characters Markdown would read as formatting.
pub(crate) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if r"\`*_[]<>#|~".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;
    use std::time::UNIX_EPOCH;

    use super::*;
    use crate::meeting::{MeetingState, NoteId, SegmentId, Span, SpeakerId};
    use crate::notes::{Author, Note, ProviderKind, Section};

    const M1: MeetingId = MeetingId::new(1);

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    fn line(id: u64, start: u64, voice: Voice, text: &str) -> Segment {
        Segment {
            id: SegmentId::new(id),
            meeting: M1,
            span: Span::between(secs(start), secs(start + 1)),
            text: text.into(),
            voice,
            dictation: false,
        }
    }

    fn pause(at: u64, length: Option<u64>) -> Pause {
        Pause {
            at: secs(at),
            length: length.map(secs),
        }
    }

    #[test]
    fn pauses_sit_between_the_lines_around_them() {
        let segments = [
            line(1, 0, Voice::Me, ""),
            line(2, 5, Voice::Me, ""),
            line(3, 9, Voice::Me, ""),
        ];
        let order: Vec<_> = rows(
            &segments,
            &[pause(0, None), pause(5, None), pause(12, None)],
        )
        .into_iter()
        .map(|row| match row {
            Row::Line(s) => format!("line {}", s.id),
            Row::Pause(p) => format!("pause {}", p.at.as_secs()),
        })
        .collect();
        // A pause at the very start, one right before the line that starts
        // where it ended, and one after everything said.
        assert_eq!(
            order,
            [
                "pause 0", "line 1", "pause 5", "line 2", "line 3", "pause 12"
            ]
        );
        assert_eq!(rows(&segments, &[]).len(), 3);
    }

    #[test]
    fn clock_formats() {
        assert_eq!(clock(secs(0)), "0:00");
        assert_eq!(clock(secs(75)), "1:15");
        assert_eq!(clock(secs(3_725)), "1:02:05");
    }

    struct Fixture {
        meeting: Meeting,
        segments: Vec<Segment>,
        speakers: Vec<Speaker>,
        pauses: Vec<Pause>,
        notes: Option<Notes>,
        my_notes: String,
    }

    impl Fixture {
        fn new(title: Option<&str>) -> Self {
            let ada = SpeakerId::new(7);
            Self {
                meeting: Meeting {
                    id: M1,
                    title: title.map(Into::into),
                    // 2024-02-29 13:37 UTC.
                    started_at: UNIX_EPOCH + secs(1_709_213_820),
                    state: MeetingState::Ready {
                        ended_at: UNIX_EPOCH + secs(1_709_213_820 + 125),
                    },
                    tags: Vec::new(),
                },
                segments: vec![
                    line(1, 3, Voice::Me, "Shall we start?"),
                    line(2, 65, Voice::Remote(Some(ada)), "Budget is *fine*."),
                    line(3, 70, Voice::Remote(None), "Agreed."),
                ],
                speakers: vec![Speaker {
                    id: ada,
                    meeting: M1,
                    ordinal: NonZeroU32::MIN,
                    name: Some("Ada".into()),
                }],
                pauses: vec![pause(30, Some(90))],
                notes: None,
                my_notes: String::new(),
            }
        }

        fn transcript(&self) -> Transcript<'_> {
            Transcript {
                meeting: &self.meeting,
                segments: &self.segments,
                speakers: &self.speakers,
                pauses: &self.pauses,
                notes: self.notes.as_ref(),
                my_notes: &self.my_notes,
            }
        }

        fn with_notes(mut self) -> Self {
            let note = |id, section, text: &str| Note {
                id: NoteId::new(id),
                section,
                text: text.into(),
                sources: vec![SegmentId::new(2)],
            };
            self.notes = Some(Notes {
                author: Author {
                    provider: ProviderKind::Ollama,
                    model: Some("qwen3.5:2b".into()),
                },
                template: None,
                written_at: UNIX_EPOCH,
                edited: true,
                items: vec![
                    note(1, Section::new("Summary", false), "The *budget* is fine."),
                    note(
                        2,
                        Section::new("Next *steps*", true),
                        "Ada: send the budget.",
                    ),
                ],
            });
            self
        }
    }

    #[test]
    fn notes_go_above_the_transcript() {
        let fixture = Fixture::new(Some("Standup")).with_notes();
        let markdown = fixture.transcript().render(Format::Markdown);
        assert!(
            markdown.starts_with(
                "# Standup\n\
                 \n\
                 2024-02-29 13:37 UTC · 2:05 · Me, Ada\n\
                 \n\
                 ## Notes\n\
                 \n\
                 *Written by qwen3.5:2b (Ollama), then edited.*\n\
                 \n\
                 ### Summary\n\
                 \n\
                 - The *budget* is fine.\n\
                 \n\
                 ### Next \\*steps\\*\n\
                 \n\
                 - [ ] Ada: send the budget.\n\
                 \n\
                 ## Transcript\n\
                 \n\
                 **[0:03] Me:** Shall we start?\n"
            ),
            "{markdown}"
        );
        let text = fixture.transcript().render(Format::Text);
        assert!(
            text.starts_with(
                "Standup\n\
                 2024-02-29 13:37 UTC · 2:05 · Me, Ada\n\
                 \n\
                 Notes. Written by qwen3.5:2b (Ollama), then edited.\n\
                 \n\
                 Summary\n\
                 - The *budget* is fine.\n\
                 \n\
                 Next *steps*\n\
                 - Ada: send the budget.\n\
                 \n\
                 Transcript\n\
                 [0:03] Me: Shall we start?\n"
            ),
            "{text}"
        );
    }

    #[test]
    fn my_notes_have_their_own_section_as_typed() {
        let mut fixture = Fixture::new(Some("Standup")).with_notes();
        fixture.my_notes = "- [ ] *Ask* Ada\n\nCall Bob\n".into();
        let markdown = fixture.transcript().render(Format::Markdown);
        assert!(
            markdown.contains(
                "- [ ] Ada: send the budget.\n\
                 \n\
                 ## My notes\n\
                 \n\
                 - [ ] *Ask* Ada\n\
                 \n\
                 Call Bob\n\
                 \n\
                 ## Transcript\n"
            ),
            "{markdown}"
        );

        fixture.notes = None;
        let text = fixture.transcript().render(Format::Text);
        assert!(
            text.contains(
                "Me, Ada\n\nMy notes\n- [ ] *Ask* Ada\n\nCall Bob\n\nTranscript\n[0:03] Me:"
            ),
            "{text}"
        );
    }

    #[test]
    fn a_recap_has_the_notes_without_the_transcript_or_my_notes() {
        let mut fixture = Fixture::new(Some("Standup")).with_notes();
        fixture.my_notes = "Private".into();
        assert_eq!(
            fixture.transcript().recap().as_deref(),
            Some(
                "Standup\n\
                 2024-02-29 13:37 UTC\n\
                 \n\
                 Summary\n\
                 - The *budget* is fine.\n\
                 \n\
                 Next *steps*\n\
                 - Ada: send the budget.\n"
            )
        );
        assert_eq!(Fixture::new(Some("Standup")).transcript().recap(), None);
    }

    #[test]
    fn markdown_and_text_render_heading_speakers_times_and_pauses() {
        let fixture = Fixture::new(Some("Q1 #planning"));
        assert_eq!(
            fixture.transcript().render(Format::Markdown),
            "# Q1 \\#planning\n\
             \n\
             2024-02-29 13:37 UTC · 2:05 · Me, Ada\n\
             \n\
             ## Transcript\n\
             \n\
             **[0:03] Me:** Shall we start?\n\
             \n\
             *[0:30] Paused for 1:30.*\n\
             \n\
             **[1:05] Ada:** Budget is \\*fine\\*.\n\
             \n\
             **[1:10] Remote:** Agreed.\n"
        );

        let untitled = Fixture::new(None);
        assert_eq!(
            untitled.transcript().render(Format::Text),
            "Meeting 1\n\
             2024-02-29 13:37 UTC · 2:05 · Me, Ada\n\
             \n\
             [0:03] Me: Shall we start?\n\
             [0:30] (Paused for 1:30)\n\
             [1:05] Ada: Budget is *fine*.\n\
             [1:10] Remote: Agreed.\n"
        );
    }

    #[test]
    fn file_names_sort_by_date_are_safe_and_match_extensions() {
        let fixture = Fixture::new(Some("a/b: c?. "));
        assert_eq!(
            fixture.transcript().file_name(Format::Markdown),
            "2024-02-29 1337 a-b- c-.md"
        );
        let untitled = Fixture::new(None);
        assert_eq!(
            untitled.transcript().file_name(Format::Text),
            "2024-02-29 1337 Meeting 1.txt"
        );
        assert_eq!(Format::for_path(Path::new("a.TXT")), Format::Text);
        assert_eq!(Format::for_path(Path::new("a.md")), Format::Markdown);
        assert_eq!(Format::for_path(Path::new("a")), Format::Markdown);
    }

    #[test]
    fn dictation_lines_are_skipped_in_exports() {
        let mut fixture = Fixture::new(Some("Standup"));
        fixture.segments[0].dictation = true;
        let markdown = fixture.transcript().render(Format::Markdown);
        assert!(!markdown.contains("Shall we start?"), "{markdown}");
        assert!(!markdown.contains("Me, Ada"), "{markdown}");
        assert!(markdown.contains("2:05 · Ada"), "{markdown}");
        let text = fixture.transcript().render(Format::Text);
        assert!(!text.contains("Shall we start?"), "{text}");
    }

    #[test]
    fn saving_replaces_an_earlier_export() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("vault");
        let mut fixture = Fixture::new(Some("Standup"));
        let first = fixture
            .transcript()
            .save_into(&folder, Format::Markdown)
            .unwrap();
        fixture.segments.truncate(1);
        let second = fixture
            .transcript()
            .save_into(&folder, Format::Markdown)
            .unwrap();
        assert_eq!(first, second);
        assert_eq!(
            fs::read_to_string(&second).unwrap(),
            fixture.transcript().render(Format::Markdown)
        );
        assert_eq!(
            fs::read_dir(&folder).unwrap().count(),
            1,
            "no temporary left"
        );
    }
}
