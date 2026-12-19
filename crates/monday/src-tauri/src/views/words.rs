//! The word list (#19, #61), as Settings → Words shows it.

use monday_core::meeting::Meeting;
use monday_core::store::{HeardFound, HeardLine};
use monday_core::transcript;
use monday_core::word_list::{self, RuleKind};
use serde::{Deserialize, Serialize};
#[cfg(test)]
use ts_rs::TS;

/// One rule of the word list.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct WordRule {
    #[cfg_attr(test, ts(type = "number"))]
    pub id: u64,
    pub kind: WordKind,
    /// The phrases it replaces, as the model writes them.
    pub heard: Vec<String>,
    /// What it writes instead.
    pub write: String,
}

/// A fix corrects words in meetings and dictation. A snippet expands a
/// phrase, in dictation only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub enum WordKind {
    Fix,
    Snippet,
}

impl From<RuleKind> for WordKind {
    fn from(kind: RuleKind) -> Self {
        match kind {
            RuleKind::Fix => Self::Fix,
            RuleKind::Snippet => Self::Snippet,
        }
    }
}

impl From<WordKind> for RuleKind {
    fn from(kind: WordKind) -> Self {
        match kind {
            WordKind::Fix => Self::Fix,
            WordKind::Snippet => Self::Snippet,
        }
    }
}

impl From<&word_list::Rule> for WordRule {
    fn from(rule: &word_list::Rule) -> Self {
        Self {
            id: rule.id.get(),
            kind: rule.kind.into(),
            heard: rule.heard.clone(),
            write: rule.write.clone(),
        }
    }
}

/// Where phrases appear in past meetings, as the model wrote them.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct HeardPreview {
    /// How many times they appear.
    pub matches: u32,
    /// In how many meetings.
    pub meetings: u32,
    /// A few of them, newest meeting first.
    pub examples: Vec<HeardExample>,
}

/// A phrase in a line, with some words either side.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct HeardExample {
    pub meeting: String,
    /// Ends with "…" if the line goes on before it.
    pub before: String,
    pub heard: String,
    /// Ends with "…" if the line goes on after it.
    pub after: String,
}

/// Characters of context kept either side of a match.
const CONTEXT: usize = 32;

impl HeardPreview {
    pub fn new(found: &HeardFound, meetings: &[Meeting]) -> Self {
        let title = |line: &HeardLine| {
            meetings
                .iter()
                .find(|m| m.id == line.meeting)
                .map(transcript::meeting_title)
                .unwrap_or_default()
        };
        Self {
            matches: u32::try_from(found.matches).unwrap_or(u32::MAX),
            meetings: u32::try_from(found.meetings).unwrap_or(u32::MAX),
            examples: found
                .lines
                .iter()
                .flat_map(|line| {
                    line.matches
                        .iter()
                        .map(move |range| example(&line.heard, range.clone(), title(line)))
                })
                .collect(),
        }
    }
}

fn example(line: &str, range: std::ops::Range<usize>, meeting: String) -> HeardExample {
    let before = &line[..range.start];
    let after = &line[range.end..];
    let before_chars = before.chars().count();
    let before = if before_chars > CONTEXT {
        let kept: String = before.chars().skip(before_chars - CONTEXT).collect();
        format!("…{}", kept.trim_start())
    } else {
        before.to_owned()
    };
    let after = if after.chars().count() > CONTEXT {
        let kept: String = after.chars().take(CONTEXT).collect();
        format!("{}…", kept.trim_end())
    } else {
        after.to_owned()
    };
    HeardExample {
        meeting,
        before,
        heard: line[range].to_owned(),
        after,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_example_keeps_some_words_either_side() {
        let line = "We talked for a long while about whether the cube ernetes job should move, then lunch.";
        let start = line.find("cube").unwrap();
        let shown = example(line, start..start + 12, "Standup".into());
        assert_eq!(
            shown,
            HeardExample {
                meeting: "Standup".into(),
                before: "…a long while about whether the ".into(),
                heard: "cube ernetes".into(),
                after: " job should move, then lunch.".into(),
            }
        );
        let short = example("in gozi agrees", 0..7, String::new());
        assert_eq!(
            (short.before.as_str(), short.after.as_str()),
            ("", " agrees")
        );
    }
}
