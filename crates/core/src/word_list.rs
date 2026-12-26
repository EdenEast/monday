//! The word list (#19, #61): rules that fix words the speech model gets
//! wrong, and snippets that expand a phrase into longer text.
//!
//! A rule maps one or more phrases, as the model writes them, to the text
//! to write instead. A phrase matches whole words, ignoring case. Spaces,
//! hyphens and commas between its words all count as the same gap, so
//! "sign off" also matches "sign-off". Punctuation around a match stays.
//!
//! Fixes apply to meetings and dictation. Snippets apply to dictation only:
//! in a meeting they would put the user's text into what someone else said.
//!
//! The list is applied in one pass, left to right, taking the longest phrase
//! at each word. Replacements are never matched again, so rules cannot
//! chain.

use std::collections::HashMap;
use std::fmt;
use std::ops::Range;

/// Identifies one rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RuleId(u64);

impl RuleId {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for RuleId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RuleKind {
    /// Corrects a word or name, in meetings and dictation.
    Fix,
    /// Expands a phrase into longer text, in dictation only.
    Snippet,
}

impl RuleKind {
    pub const fn key(self) -> &'static str {
        match self {
            Self::Fix => "fix",
            Self::Snippet => "snippet",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "fix" => Some(Self::Fix),
            "snippet" => Some(Self::Snippet),
            _ => None,
        }
    }

    pub const fn applies_to(self, text: Use) -> bool {
        matches!(
            (self, text),
            (Self::Fix, _) | (Self::Snippet, Use::Dictation)
        )
    }
}

/// What the list is applied to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Use {
    Meeting,
    Dictation,
    /// A spoken command-mode instruction (#82). Fixes only: a snippet
    /// would put its text into the instruction.
    Instruction,
}

/// A rule as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub id: RuleId,
    pub kind: RuleKind,
    /// The phrases it replaces, as the model writes them. Never empty.
    pub heard: Vec<String>,
    /// What it writes instead, exactly, capitals included.
    pub write: String,
}

/// A rule before it is stored, as the user typed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewRule {
    pub kind: RuleKind,
    pub heard: Vec<String>,
    pub write: String,
}

impl NewRule {
    /// The rule tidied for storing: phrases trimmed, blank and repeated
    /// ones dropped. An error says what is missing.
    pub fn tidy(&self) -> Result<Self, String> {
        let write = match self.kind {
            // A fix is one line; a snippet keeps its lines.
            RuleKind::Fix => self.write.split_whitespace().collect::<Vec<_>>().join(" "),
            RuleKind::Snippet => self.write.trim().to_owned(),
        };
        if write.is_empty() {
            return Err("say what to write".into());
        }
        let mut heard: Vec<String> = Vec::new();
        let mut keys: Vec<String> = Vec::new();
        for phrase in &self.heard {
            let phrase = phrase.split_whitespace().collect::<Vec<_>>().join(" ");
            let Some(key) = phrase_key(&phrase) else {
                continue;
            };
            if !keys.contains(&key) {
                keys.push(key);
                heard.push(phrase);
            }
        }
        if heard.is_empty() {
            return Err("add what Stenna hears, with at least one letter or number".into());
        }
        Ok(Self {
            kind: self.kind,
            heard,
            write,
        })
    }
}

/// How a phrase compares with others: its words, lowercased, one space
/// apart. Two phrases with the same key match the same text. `None` if it
/// has no words.
pub fn phrase_key(phrase: &str) -> Option<String> {
    let words: Vec<String> = words(phrase).into_iter().map(|(_, word)| word).collect();
    (!words.is_empty()).then(|| words.join(" "))
}

/// One place a phrase matched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match<'a> {
    /// Byte range in the text that was matched.
    pub range: Range<usize>,
    pub rule: RuleId,
    pub write: &'a str,
}

/// The rules, ready to apply.
#[derive(Debug, Clone, Default)]
pub struct WordList {
    /// Phrases by their first word, longest first.
    by_first: HashMap<String, Vec<Phrase>>,
}

#[derive(Debug, Clone)]
struct Phrase {
    words: Vec<String>,
    rule: RuleId,
    kind: RuleKind,
    write: String,
}

impl WordList {
    pub fn new(rules: &[Rule]) -> Self {
        let mut by_first: HashMap<String, Vec<Phrase>> = HashMap::new();
        for rule in rules {
            for heard in &rule.heard {
                let words: Vec<String> = words(heard).into_iter().map(|(_, w)| w).collect();
                let Some(first) = words.first().cloned() else {
                    continue;
                };
                by_first.entry(first).or_default().push(Phrase {
                    words,
                    rule: rule.id,
                    kind: rule.kind,
                    write: rule.write.clone(),
                });
            }
        }
        for phrases in by_first.values_mut() {
            phrases.sort_by_key(|phrase| std::cmp::Reverse(phrase.words.len()));
        }
        Self { by_first }
    }

    pub fn is_empty(&self) -> bool {
        self.by_first.is_empty()
    }

    /// Where the list matches `text`, in order and never overlapping.
    pub fn find(&self, text: &str, used: Use) -> Vec<Match<'_>> {
        let words = words(text);
        let mut found = Vec::new();
        let mut i = 0;
        while i < words.len() {
            let matched = self.by_first.get(&words[i].1).and_then(|phrases| {
                phrases
                    .iter()
                    .filter(|phrase| phrase.kind.applies_to(used))
                    .find(|phrase| matches_at(text, &words, i, &phrase.words))
            });
            match matched {
                Some(phrase) => {
                    let last = i + phrase.words.len() - 1;
                    found.push(Match {
                        range: words[i].0.start..words[last].0.end,
                        rule: phrase.rule,
                        write: &phrase.write,
                    });
                    i = last + 1;
                }
                None => i += 1,
            }
        }
        found
    }

    /// `text` with every match replaced.
    pub fn apply(&self, text: &str, used: Use) -> String {
        let mut out = String::with_capacity(text.len());
        let mut last = 0;
        for found in self.find(text, used) {
            out.push_str(&text[last..found.range.start]);
            out.push_str(found.write);
            last = found.range.end;
        }
        out.push_str(&text[last..]);
        out
    }
}

/// True if `phrase` matches the words of `text` starting at word `at`, with
/// only spaces, hyphens and commas between them.
fn matches_at(text: &str, words: &[(Range<usize>, String)], at: usize, phrase: &[String]) -> bool {
    let Some(window) = words.get(at..at + phrase.len()) else {
        return false;
    };
    window
        .iter()
        .zip(phrase)
        .all(|((_, word), want)| word == want)
        && window.windows(2).all(|pair| {
            text[pair[0].0.end..pair[1].0.start]
                .chars()
                .all(|c| c.is_whitespace() || c == '-' || c == ',')
        })
}

/// The words of `text`, with their byte ranges, lowercased. A word is a run
/// of letters and numbers; an apostrophe between two of them stays inside
/// it, so "don't" is one word.
fn words(text: &str) -> Vec<(Range<usize>, String)> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let is_apostrophe = |c: char| c == '\'' || c == '\u{2019}';
    let mut words = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].1.is_alphanumeric() {
            i += 1;
            continue;
        }
        let start = chars[i].0;
        let mut word = String::new();
        while i < chars.len() {
            let c = chars[i].1;
            if c.is_alphanumeric() {
                word.extend(c.to_lowercase());
            } else if is_apostrophe(c) && chars.get(i + 1).is_some_and(|(_, n)| n.is_alphanumeric())
            {
                word.push('\'');
            } else {
                break;
            }
            i += 1;
        }
        let end = chars.get(i).map_or(text.len(), |(at, _)| *at);
        words.push((start..end, word));
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(id: u64, kind: RuleKind, heard: &[&str], write: &str) -> Rule {
        Rule {
            id: RuleId::new(id),
            kind,
            heard: heard.iter().map(|h| (*h).to_owned()).collect(),
            write: write.to_owned(),
        }
    }

    fn fix(id: u64, heard: &[&str], write: &str) -> Rule {
        rule(id, RuleKind::Fix, heard, write)
    }

    #[test]
    fn a_fix_replaces_whole_words_ignoring_case() {
        let list = WordList::new(&[fix(1, &["cube ernetes"], "Kubernetes")]);
        assert_eq!(
            list.apply("Is the Cube Ernetes job done?", Use::Meeting),
            "Is the Kubernetes job done?"
        );
    }

    #[test]
    fn a_phrase_never_matches_part_of_a_word() {
        let list = WordList::new(&[fix(1, &["tory"], "Tauri")]);
        assert_eq!(
            list.apply("history, tory. Tory's", Use::Meeting),
            "history, Tauri. Tory's"
        );
    }

    #[test]
    fn punctuation_around_a_match_stays() {
        let list = WordList::new(&[fix(1, &["in gozi"], "Ngozi")]);
        assert_eq!(
            list.apply("Thanks, in gozi. (in gozi)", Use::Meeting),
            "Thanks, Ngozi. (Ngozi)"
        );
    }

    #[test]
    fn spaces_hyphens_and_commas_between_words_are_one_gap() {
        let list = WordList::new(&[fix(1, &["sign off"], "sign-off")]);
        assert_eq!(
            list.apply("sign-off, sign  off, sign, off, sign. off", Use::Meeting),
            "sign-off, sign-off, sign-off, sign. off"
        );
    }

    #[test]
    fn every_heard_phrase_of_a_rule_matches() {
        let list = WordList::new(&[fix(1, &["in gozi", "and goes he"], "Ngozi")]);
        assert_eq!(
            list.apply("in gozi and and goes he", Use::Dictation),
            "Ngozi and Ngozi"
        );
    }

    #[test]
    fn the_longest_phrase_wins() {
        let list = WordList::new(&[
            fix(1, &["cube"], "Cube"),
            fix(2, &["cube ernetes"], "Kubernetes"),
        ]);
        assert_eq!(
            list.apply("a cube ernetes cube", Use::Meeting),
            "a Kubernetes Cube"
        );
    }

    #[test]
    fn replacements_are_not_matched_again() {
        let list = WordList::new(&[fix(1, &["foo"], "bar"), fix(2, &["bar"], "baz")]);
        assert_eq!(list.apply("foo bar", Use::Meeting), "bar baz");
    }

    #[test]
    fn snippets_apply_to_dictation_only() {
        let list = WordList::new(&[
            rule(
                1,
                RuleKind::Snippet,
                &["insert my address"],
                "12 Harbour Lane\nLeith",
            ),
            fix(2, &["parra keet"], "Parakeet"),
        ]);
        let said = "Send parra keet to insert my address.";
        assert_eq!(
            list.apply(said, Use::Dictation),
            "Send Parakeet to 12 Harbour Lane\nLeith."
        );
        assert_eq!(
            list.apply(said, Use::Meeting),
            "Send Parakeet to insert my address."
        );
    }

    #[test]
    fn find_reports_each_match_and_its_rule() {
        let list = WordList::new(&[fix(7, &["parra keet"], "Parakeet")]);
        let found = list.find("the parra keet pass", Use::Meeting);
        assert_eq!(
            found,
            [Match {
                range: 4..14,
                rule: RuleId::new(7),
                write: "Parakeet",
            }]
        );
    }

    #[test]
    fn an_apostrophe_inside_a_word_keeps_it_whole() {
        let list = WordList::new(&[fix(1, &["don"], "Don")]);
        assert_eq!(list.apply("don't ask don", Use::Meeting), "don't ask Don");
        let list = WordList::new(&[fix(1, &["dont"], "don't")]);
        assert_eq!(list.apply("I dont know", Use::Meeting), "I don't know");
    }

    #[test]
    fn tidy_trims_and_drops_blank_and_repeated_phrases() {
        let rule = NewRule {
            kind: RuleKind::Fix,
            heard: vec![
                " cube  ernetes ".into(),
                "Cube-Ernetes".into(),
                "  ".into(),
                "...".into(),
            ],
            write: "  Kubernetes ".into(),
        };
        assert_eq!(
            rule.tidy(),
            Ok(NewRule {
                kind: RuleKind::Fix,
                heard: vec!["cube ernetes".into()],
                write: "Kubernetes".into(),
            })
        );
    }

    #[test]
    fn tidy_needs_a_phrase_and_text_to_write() {
        let no_phrase = NewRule {
            kind: RuleKind::Fix,
            heard: vec!["?".into()],
            write: "Kubernetes".into(),
        };
        assert!(no_phrase.tidy().is_err());
        let no_text = NewRule {
            kind: RuleKind::Snippet,
            heard: vec!["insert my email".into()],
            write: " \n ".into(),
        };
        assert!(no_text.tidy().is_err());
    }

    #[test]
    fn a_snippet_keeps_its_lines() {
        let snippet = NewRule {
            kind: RuleKind::Snippet,
            heard: vec!["insert sign-off".into()],
            write: "Thanks,\nAlex\n".into(),
        };
        assert_eq!(snippet.tidy().map(|r| r.write), Ok("Thanks,\nAlex".into()));
    }
}
