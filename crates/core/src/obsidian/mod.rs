//! Meeting notes in the user's Obsidian vault (docs/ideas/2026-12-18-*).
//!
//! One note per meeting, or per calendar event. The user writes in it;
//! Monday owns one marked block per recording at the bottom, and a few
//! frontmatter properties. Monday never changes anything else in the note.
//!
//! The whole integration is one engine thread, `monday-obsidian`, next to
//! the notes and calendar threads. Callers see:
//! - [`ObsidianSetup`], sent with `Command::UseObsidian` (settings, D17);
//! - `Command::PrepNote` and `Command::SendToObsidian`;
//! - [`ObsidianEvent`], arriving as `Event::Obsidian`;
//! - [`NoteLink`], read from the store per meeting.
//!
//! Everything else is private: the CLI runner and its output parsing
//! (`cli`), the script that runs inside Obsidian (`note.js`), block
//! rendering (`block`) and the worker (`worker`).
//!
//! Invariants this module owns:
//! - Every write to a note's text goes through `note.js`, run by the CLI's
//!   `eval` inside Obsidian. It has two operations, and running either twice
//!   changes nothing: an exclusive create whose first text already carries
//!   the note's hidden key, and an upsert that replaces this recording's
//!   block or appends it, inside `app.vault.process`. Rewriting a note from
//!   CLI `read` would lose what the user is typing (spike, 2026-12-18).
//! - Whether a block needs writing is decided by comparing the hash of the
//!   block rendered from the store now with the hash last confirmed.
//! - Content never travels in the command line: the CLI rewrites `\n` and
//!   `\t` in every argument and caps its length.
//! - `vault=` is always the first CLI argument, and success is decided by
//!   what the CLI prints, not by its exit code.
//! - Background writes never launch Obsidian, and never name a vault that is
//!   not the active one (that opens a window). User actions may.

mod block;
mod cli;
mod worker;

use std::fmt;
use std::path::PathBuf;
use std::time::SystemTime;

pub(crate) use worker::{ObsidianRequest, run_obsidian};

use crate::meeting::MeetingId;

/// How Monday writes to Obsidian. `None` in `Command::UseObsidian` turns the
/// integration off.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObsidianSetup {
    /// The CLI program: [`ObsidianSetup::PROGRAM`] on the PATH by default.
    pub program: PathBuf,
    /// The vault for new notes. `None` uses the vault active in Obsidian.
    /// Existing notes keep the vault they were made in.
    pub vault: Option<VaultName>,
    /// The folder inside the vault for new notes.
    pub folder: VaultFolder,
    /// How a new note is named.
    pub name: NamePattern,
    /// A template from the vault's templates, or `None` for none.
    pub template: Option<String>,
    /// Makes the note when a recording starts, if it has none yet.
    pub create_on_record: bool,
    /// Writes the transcript in each block, under the meeting's notes.
    /// A change applies to the notes Monday already made, too.
    pub include_transcript: bool,
}

impl ObsidianSetup {
    /// The CLI program Monday runs when none is configured. On Windows it
    /// is `Obsidian.com`, the console twin of the app: Rust would otherwise
    /// pick `Obsidian.exe`, whose replies are not reliable.
    pub const PROGRAM: &str = if cfg!(windows) {
        "obsidian.com"
    } else {
        "obsidian"
    };
}

/// A vault's name, as `vault=` takes it. Never blank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultName(String);

impl VaultName {
    /// `None` for a blank name: blank means "the active vault".
    pub fn new(name: &str) -> Option<Self> {
        let name = name.trim();
        (!name.is_empty()).then(|| Self(name.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A folder inside a vault: `/`-separated, relative, no `.` or `..` parts,
/// and none of the characters Obsidian refuses in names. Empty is the vault
/// root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultFolder(String);

impl VaultFolder {
    pub const DEFAULT: &str = "calendar/meetings";

    /// Accepts `\` as a separator too, and trims spaces and slashes.
    pub fn parse(folder: &str) -> Result<Self, String> {
        let mut parts = Vec::new();
        for part in folder.split(['/', '\\']) {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            if part == "." || part == ".." {
                return Err(format!("The folder cannot contain “{part}”."));
            }
            if let Some(c) = part
                .chars()
                .find(|&c| c.is_control() || FORBIDDEN.contains(c))
            {
                return Err(format!("The folder cannot contain “{c}”."));
            }
            parts.push(part);
        }
        Ok(Self(parts.join("/")))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for VaultFolder {
    fn default() -> Self {
        Self(Self::DEFAULT.to_owned())
    }
}

/// Characters Obsidian refuses in file names, or that break `[[links]]`.
const FORBIDDEN: &str = "*\"\\/<>:|?#^[]";

/// How a new note is named, from `{date}` (`2026-12-18`), `{time}` (`1400`),
/// `{title}`, or standard date formats like `{{YYYY-MM-DD}}`, in local time.
/// Unknown tokens are refused when parsed, so rendering cannot fail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamePattern(String);

impl NamePattern {
    /// Like **Save…** (`2026-12-18 1400 Standup`), in local time.
    pub const DEFAULT: &str = "{date} {time} {title}";
    const TOKENS: [&str; 3] = ["date", "time", "title"];

    pub fn parse(pattern: &str) -> Result<Self, String> {
        let pattern = pattern.trim();
        let mut rest = pattern;
        let mut tokens = 0;
        while let Some(open) = rest.find('{') {
            if rest[open..].starts_with("{{") {
                let after = &rest[open + 2..];
                let Some(close) = after.find("}}") else {
                    return Err("A “{{” in the name has no “}}”.".into());
                };
                let inner = after[..close].trim();
                if !Self::TOKENS.contains(&inner) && date_format_to_chrono(inner).is_none() {
                    return Err(format!(
                        "Unknown token “{{{{{inner}}}}}”. Use {{date}}, {{time}}, {{title}}, or a date format like {{{{YYYY-MM-DD}}}}."
                    ));
                }
                tokens += 1;
                rest = &after[close + 2..];
            } else {
                let after = &rest[open + 1..];
                let Some(close) = after.find('}') else {
                    return Err("A “{” in the name has no “}”.".into());
                };
                let inner = &after[..close];
                if !Self::TOKENS.contains(&inner) {
                    return Err(format!(
                        "The name can use {{date}}, {{time}}, {{title}}, or a date format like {{{{YYYY-MM-DD}}}}, not {{{inner}}}."
                    ));
                }
                tokens += 1;
                rest = &after[close + 1..];
            }
        }
        if tokens == 0 {
            return Err(
                "The name needs {date}, {time}, {title}, or a date format like {{YYYY-MM-DD}}, so notes differ."
                    .into(),
            );
        }
        Ok(Self(pattern.to_owned()))
    }

    /// The note's file name without `.md`, safe for every file system and
    /// for `[[links]]`. Never empty.
    pub fn render(&self, start: SystemTime, title: &str) -> String {
        let local: chrono::DateTime<chrono::Local> = start.into();
        let date = local.format("%Y-%m-%d").to_string();
        let time = local.format("%H%M").to_string();
        let title = title.trim();
        let mut out = String::with_capacity(self.0.len() + title.len());
        let mut rest = self.0.as_str();
        while let Some(open) = rest.find('{') {
            out.push_str(&rest[..open]);
            if rest[open..].starts_with("{{") {
                let after = &rest[open + 2..];
                if let Some(close) = after.find("}}") {
                    let inner = after[..close].trim();
                    match inner {
                        "date" => out.push_str(&date),
                        "time" => out.push_str(&time),
                        "title" => out.push_str(title),
                        fmt => {
                            if let Some(chrono_fmt) = date_format_to_chrono(fmt) {
                                out.push_str(&local.format(&chrono_fmt).to_string());
                            }
                        }
                    }
                    rest = &after[close + 2..];
                    continue;
                }
            } else if let Some(close) = rest[open + 1..].find('}') {
                let inner = &rest[open + 1..open + 1 + close];
                match inner {
                    "date" => out.push_str(&date),
                    "time" => out.push_str(&time),
                    "title" => out.push_str(title),
                    _ => {}
                }
                rest = &rest[open + 1 + close + 1..];
                continue;
            }
            out.push('{');
            rest = &rest[open + 1..];
        }
        out.push_str(rest);
        let name: String = out
            .chars()
            .map(|c| {
                if c.is_control() || FORBIDDEN.contains(c) {
                    '-'
                } else {
                    c
                }
            })
            .collect();
        // Windows drops trailing dots and spaces; a leading dot hides a file.
        let name = name.trim().trim_end_matches('.').trim_start_matches('.');
        if name.is_empty() {
            "Meeting".to_owned()
        } else {
            name.to_owned()
        }
    }
}

/// Converts a standard date/time pattern such as `YYYY-MM-DD` or `HH-mm` into
/// a `chrono` format string. Returns `None` if empty, contains unknown letters,
/// or has no date/time tokens.
fn date_format_to_chrono(expr: &str) -> Option<String> {
    const MAP: [(&str, &str); 18] = [
        ("YYYY", "%Y"),
        ("MMMM", "%B"),
        ("dddd", "%A"),
        ("MMM", "%b"),
        ("ddd", "%a"),
        ("YY", "%y"),
        ("MM", "%m"),
        ("DD", "%d"),
        ("HH", "%H"),
        ("hh", "%I"),
        ("mm", "%M"),
        ("ss", "%S"),
        ("M", "%-m"),
        ("D", "%-d"),
        ("H", "%-H"),
        ("h", "%-I"),
        ("A", "%p"),
        ("a", "%P"),
    ];
    let mut rest = expr;
    let mut out = String::with_capacity(expr.len());
    let mut matched = false;
    while !rest.is_empty() {
        if let Some((token, spec)) = MAP.iter().find(|(token, _)| rest.starts_with(token)) {
            out.push_str(spec);
            rest = &rest[token.len()..];
            matched = true;
            continue;
        }
        let ch = rest.chars().next()?;
        if ch.is_ascii_alphabetic() {
            return None;
        }
        if ch == '%' {
            out.push_str("%%");
        } else {
            out.push(ch);
        }
        rest = &rest[ch.len_utf8()..];
    }
    matched.then_some(out)
}

impl Default for NamePattern {
    fn default() -> Self {
        Self(Self::DEFAULT.to_owned())
    }
}

/// Where a meeting's block stands, read from the store for the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoteLink {
    /// The note shows the meeting's current block.
    Sent { vault: String, path: String },
    /// The block is not written yet, or the last write did not happen and
    /// will be retried. `reason` says why, for the meeting's status line.
    Waiting {
        vault: String,
        path: String,
        reason: String,
    },
}

/// News from the Obsidian thread. Every `PrepNote` and `SendToObsidian`
/// ends in exactly one `NoteOpened` or `Failed`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ObsidianEvent {
    /// A user action finished, and the note is open in Obsidian.
    NoteOpened { subject: Subject, path: String },
    /// A meeting's [`NoteLink`] changed; read it again.
    LinkChanged { meeting: MeetingId },
    /// Something the user has to fix. Background retries do not send this
    /// for "Obsidian is closed"; they only change the meeting's `NoteLink`.
    Failed {
        subject: Subject,
        error: ObsidianError,
    },
}

/// What a user action, or a failure, was about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Subject {
    /// A calendar event occurrence, by id.
    Event(String),
    Meeting(MeetingId),
    /// The setup itself, such as listing templates.
    Setup,
}

/// Why Monday could not write to Obsidian. `Display` says what to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ObsidianError {
    /// The Obsidian integration is turned off in settings.
    Off,
    /// The `obsidian` command is not on the PATH.
    NotInstalled,
    /// Obsidian's command line interface is turned off.
    CliOff,
    /// Obsidian is not running, and was not started in time.
    NotRunning,
    /// The note's vault is not the vault open in Obsidian. Background writes
    /// wait for it rather than open a window.
    VaultNotActive(String),
    /// Obsidian knows no vault by this name.
    VaultMissing(String),
    /// Obsidian is older than Monday needs.
    TooOld(String),
    /// The note was deleted from the vault.
    NoteGone,
    /// The calendar event is no longer in the calendar.
    EventGone,
    /// The user edited one of Monday's block markers, so Monday cannot tell
    /// where its block ends. Nothing was written.
    MarkersDamaged(String),
    /// Any other refusal, as Obsidian or Monday worded it.
    Refused(String),
}

impl ObsidianError {
    /// Fixed by waiting or by the user opening Obsidian: retried quietly.
    /// The others need the user to change something.
    pub fn is_transient(&self) -> bool {
        matches!(
            self,
            Self::NotRunning | Self::CliOff | Self::NotInstalled | Self::VaultNotActive(_)
        )
    }
}

impl fmt::Display for ObsidianError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Off => write!(f, "Obsidian notes are turned off in Settings."),
            Self::NotInstalled => write!(
                f,
                "The obsidian command was not found. In Obsidian, turn on \
                 Settings → General → Command line interface, and register it."
            ),
            Self::CliOff => write!(
                f,
                "Obsidian's command line is off. Turn it on in Obsidian: \
                 Settings → General → Command line interface."
            ),
            Self::NotRunning => write!(f, "Obsidian is not open."),
            Self::VaultNotActive(vault) => {
                write!(f, "Waiting for the “{vault}” vault to be open in Obsidian.")
            }
            Self::VaultMissing(vault) => write!(f, "Obsidian has no vault named “{vault}”."),
            Self::TooOld(version) => {
                let (major, minor, patch) = MIN_VERSION;
                write!(
                    f,
                    "Monday needs Obsidian {major}.{minor}.{patch} or newer; \
                     this is {version}. Update Obsidian."
                )
            }
            Self::NoteGone => write!(f, "The note was deleted from the vault."),
            Self::EventGone => write!(f, "That event is no longer in the calendar."),
            Self::MarkersDamaged(path) => write!(
                f,
                "Monday's block in “{path}” was edited, so Monday left the note alone. \
                 Delete the block to have Monday write it again."
            ),
            Self::Refused(why) => write!(f, "Obsidian refused: {why}"),
        }
    }
}

impl std::error::Error for ObsidianError {}

/// The oldest Obsidian whose `eval` awaits and returns a value (spike).
pub const MIN_VERSION: (u32, u32, u32) = (1, 15, 1);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_are_normalised_and_unsafe_ones_refused() {
        assert_eq!(
            VaultFolder::parse(" /calendar\\meetings/ ")
                .unwrap()
                .as_str(),
            "calendar/meetings"
        );
        assert_eq!(VaultFolder::parse("").unwrap().as_str(), "");
        assert!(VaultFolder::parse("../outside").is_err());
        assert!(VaultFolder::parse("a/b:c").is_err());
    }

    #[test]
    fn name_patterns_take_only_known_tokens() {
        assert!(NamePattern::parse("{date} {time} {title}").is_ok());
        assert!(NamePattern::parse("{title}").is_ok());
        assert!(NamePattern::parse("{{YYYY-MM-DD}} {title}").is_ok());
        assert!(NamePattern::parse("{{YYYY-MM-DD}} {{HH-mm}} {{title}}").is_ok());
        assert!(NamePattern::parse("{{YYYY}}").is_ok());
        assert!(NamePattern::parse("{day} {title}").is_err());
        assert!(NamePattern::parse("{{unknown}} {title}").is_err());
        assert!(NamePattern::parse("{{}} {title}").is_err());
        assert!(NamePattern::parse("{{YYYY-MM-DD").is_err());
        assert!(NamePattern::parse("Meeting").is_err());
        assert!(NamePattern::parse("{title").is_err());
    }

    #[test]
    fn names_render_in_local_time_and_are_safe_for_links() {
        let start = chrono::Local
            .with_ymd_and_hms(2026, 12, 18, 14, 5, 0)
            .single()
            .unwrap();
        let pattern = NamePattern::parse(NamePattern::DEFAULT).unwrap();
        assert_eq!(
            pattern.render(start.into(), "Q4: plan [draft] #1 / v2"),
            "2026-12-18 1405 Q4- plan -draft- -1 - v2"
        );
        assert_eq!(
            NamePattern::parse("{{YYYY-MM-DD}} {{HH}}-{{mm}} {{title}}")
                .unwrap()
                .render(start.into(), "Standup"),
            "2026-12-18 14-05 Standup"
        );
        assert_eq!(
            NamePattern::parse("{{MMM D, YYYY}} {title}")
                .unwrap()
                .render(start.into(), "Sync"),
            "Dec 18, 2026 Sync"
        );
        assert_eq!(
            NamePattern::parse("{title}")
                .unwrap()
                .render(start.into(), " .. "),
            "Meeting"
        );
    }

    #[test]
    fn blank_vault_means_active() {
        assert_eq!(VaultName::new("  "), None);
        assert_eq!(VaultName::new(" Work ").unwrap().as_str(), "Work");
    }

    use chrono::TimeZone as _;
}
