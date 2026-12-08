//! What a search asks for: words and phrases to find, and filters on the
//! meetings to look in. People type it as one line, such as
//!
//! ```text
//! budget "next quarter" tag:acme speaker:Ada from:2026-01 to:2026-03-15
//! ```
//!
//! - A word matches any word that starts with it. A word FTS5 splits, such
//!   as `can't` or `e-mail`, matches its parts as a phrase.
//! - A quoted phrase matches those whole words, in that order.
//! - `tag:` keeps meetings with that tag. Several must all apply.
//! - `speaker:` keeps lines said by a speaker whose name contains it. `me`
//!   and `you` are the microphone.
//! - `from:` and `to:` keep meetings that started in that range, both ends
//!   included. Each takes a year, a month or a day (`2026`, `2026-03`,
//!   `2026-03-15`) in the local time zone.
//!
//! Quote a filter's value to include spaces: `speaker:"Ada Lovelace"`. A
//! filter that cannot be read, such as `from:soon`, is searched as text.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::{Local, Months, NaiveDate};

/// A parsed search.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Query {
    /// Every term must match.
    pub terms: Vec<Term>,
    /// Every tag must apply.
    pub tags: Vec<String>,
    pub speaker: Option<String>,
    /// Meetings that started at or after this.
    pub from: Option<SystemTime>,
    /// Meetings that started before this.
    pub until: Option<SystemTime>,
}

/// Words to find next to each other, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Term {
    pub words: Vec<String>,
    /// The last word also matches longer words that start with it.
    pub prefix: bool,
}

impl Query {
    pub fn parse(input: &str) -> Self {
        let mut query = Self::default();
        let mut rest = input;
        loop {
            rest = rest.trim_start();
            if rest.is_empty() {
                return query;
            }
            let (key, after_key) = filter_key(rest).map_or((None, rest), |(k, a)| (Some(k), a));
            let (value, quoted, next) = if let Some(inner) = after_key.strip_prefix('"') {
                match inner.find('"') {
                    Some(end) => (&inner[..end], true, &inner[end + 1..]),
                    None => (inner, true, ""),
                }
            } else {
                let end = after_key
                    .find(char::is_whitespace)
                    .unwrap_or(after_key.len());
                (&after_key[..end], false, &after_key[end..])
            };
            let token = &rest[..rest.len() - next.len()];
            rest = next;
            let value = value.trim();
            match key {
                Some(Key::Tag) if !value.is_empty() => query.tags.push(value.to_owned()),
                Some(Key::Speaker) if !value.is_empty() => query.speaker = Some(value.to_owned()),
                Some(key @ (Key::From | Key::To)) => match period(value) {
                    Some((start, _)) if matches!(key, Key::From) => query.from = Some(start),
                    Some((_, end)) => query.until = Some(end),
                    None => query.push_words(token, false),
                },
                Some(Key::Tag | Key::Speaker) => query.push_words(token, false),
                None => query.push_words(value, quoted),
            }
        }
    }

    /// True if it finds and filters nothing, so every meeting matches.
    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
            && self.tags.is_empty()
            && self.speaker.is_none()
            && self.from.is_none()
            && self.until.is_none()
    }

    /// A phrase is one term. Other text is a term per word, where a word
    /// in several parts is a phrase of them.
    fn push_words(&mut self, text: &str, phrase: bool) {
        let chunks = if phrase {
            vec![text]
        } else {
            text.split_whitespace().collect()
        };
        for words in chunks.into_iter().map(words) {
            if !words.is_empty() {
                let prefix = !phrase && words.len() == 1;
                self.terms.push(Term { words, prefix });
            }
        }
    }

    /// The terms as an FTS5 query, or `None` if there are none. Each word
    /// is quoted, so FTS5 operators in the input are plain text.
    pub(crate) fn fts(&self) -> Option<String> {
        let terms: Vec<String> = self
            .terms
            .iter()
            .map(|term| {
                let star = if term.prefix { "*" } else { "" };
                format!("\"{}\"{star}", term.words.join(" ").replace('"', "\"\""))
            })
            .collect();
        (!terms.is_empty()).then(|| terms.join(" "))
    }

    /// Whether a title holds every term, ignoring case.
    pub(crate) fn matches_title(&self, title: &str) -> bool {
        if self.terms.is_empty() {
            return false;
        }
        let title = words(title).join(" ").to_lowercase();
        self.terms.iter().all(|term| {
            let wanted = term.words.join(" ").to_lowercase();
            title.match_indices(&wanted).any(|(at, _)| {
                let starts_word = title[..at].chars().next_back().is_none_or(|c| c == ' ');
                let ends_word = term.prefix
                    || title[at + wanted.len()..]
                        .chars()
                        .next()
                        .is_none_or(|c| c == ' ');
                starts_word && ends_word
            })
        })
    }
}

#[derive(Debug, Clone, Copy)]
enum Key {
    Tag,
    Speaker,
    From,
    To,
}

/// The filter `text` starts with, and the text after its colon.
fn filter_key(text: &str) -> Option<(Key, &str)> {
    [
        ("tag:", Key::Tag),
        ("speaker:", Key::Speaker),
        ("from:", Key::From),
        ("to:", Key::To),
    ]
    .into_iter()
    .find_map(|(name, key)| {
        let head = text.get(..name.len())?;
        head.eq_ignore_ascii_case(name)
            .then(|| (key, &text[name.len()..]))
    })
}

/// Searchable words: runs of letters and digits, as FTS5 splits them.
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The local year, month or day `text` names: its first moment, and the
/// first moment after it.
fn period(text: &str) -> Option<(SystemTime, SystemTime)> {
    let parts: Vec<&str> = text.split('-').collect();
    let number = |part: &str| part.parse::<u32>().ok().filter(|_| !part.is_empty());
    let (start, end) = match parts.as_slice() {
        [year] if year.len() == 4 => {
            let year = i32::try_from(number(year)?).ok()?;
            (
                NaiveDate::from_ymd_opt(year, 1, 1)?,
                NaiveDate::from_ymd_opt(year + 1, 1, 1)?,
            )
        }
        [year, month] if year.len() == 4 => {
            let start =
                NaiveDate::from_ymd_opt(i32::try_from(number(year)?).ok()?, number(month)?, 1)?;
            (start, start.checked_add_months(Months::new(1))?)
        }
        [year, month, day] if year.len() == 4 => {
            let start = NaiveDate::from_ymd_opt(
                i32::try_from(number(year)?).ok()?,
                number(month)?,
                number(day)?,
            )?;
            (start, start.succ_opt()?)
        }
        _ => return None,
    };
    Some((local_midnight(start)?, local_midnight(end)?))
}

/// The first moment of a local day. A day that starts in a clock change
/// starts at the earliest time it has.
fn local_midnight(date: NaiveDate) -> Option<SystemTime> {
    let local = date.and_hms_opt(0, 0, 0)?.and_local_timezone(Local);
    let moment = local.earliest().or_else(|| {
        // Midnight was skipped: the day starts an hour later.
        date.and_hms_opt(1, 0, 0)?
            .and_local_timezone(Local)
            .earliest()
    })?;
    let ms = u64::try_from(moment.timestamp_millis()).ok()?;
    Some(UNIX_EPOCH + Duration::from_millis(ms))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str) -> Term {
        Term {
            words: vec![text.into()],
            prefix: true,
        }
    }

    fn phrase(words: &[&str]) -> Term {
        Term {
            words: words.iter().map(|&w| w.into()).collect(),
            prefix: false,
        }
    }

    #[test]
    fn words_match_as_prefixes_and_quotes_as_phrases() {
        let query = Query::parse(r#"budg "next  quarter" q3"#);
        assert_eq!(
            query.terms,
            [word("budg"), phrase(&["next", "quarter"]), word("q3")]
        );
        assert_eq!(
            query.fts().as_deref(),
            Some(r#""budg"* "next quarter" "q3"*"#)
        );
    }

    #[test]
    fn fts_operators_are_plain_text() {
        let query = Query::parse(r#"budget OR NEAR(q3) "say "hi"#);
        assert_eq!(
            query.fts().as_deref(),
            Some(r#""budget"* "OR"* "NEAR q3" "say" "hi"*"#)
        );
        assert_eq!(Query::parse("  -*() ").fts(), None);
        assert!(Query::parse(r#"  "" "#).is_empty());
    }

    #[test]
    fn filters_come_out_of_the_text() {
        let query = Query::parse(r#"Tag:Acme budget speaker:"Ada Lovelace" tag:"big client""#);
        assert_eq!(query.terms, [word("budget")]);
        assert_eq!(query.tags, ["Acme", "big client"]);
        assert_eq!(query.speaker.as_deref(), Some("Ada Lovelace"));
    }

    #[test]
    fn dates_cover_whole_days_months_and_years() {
        let day = |y, m, d| local_midnight(NaiveDate::from_ymd_opt(y, m, d).unwrap());
        let query = Query::parse("from:2026-03-15 to:2026-03-15");
        assert_eq!(query.from, day(2026, 3, 15));
        assert_eq!(query.until, day(2026, 3, 16));
        let query = Query::parse("from:2026-02 to:2026-12");
        assert_eq!(query.from, day(2026, 2, 1));
        assert_eq!(query.until, day(2027, 1, 1));
        let query = Query::parse("to:2025");
        assert_eq!(query.until, day(2026, 1, 1));
        assert!(query.terms.is_empty());
    }

    #[test]
    fn a_filter_that_cannot_be_read_is_text() {
        let query = Query::parse("from:soon to:2026-02-30 tag:");
        assert_eq!(query.from, None);
        assert_eq!(query.until, None);
        assert!(query.tags.is_empty());
        let texts: Vec<_> = query.terms.iter().map(|t| t.words.join(" ")).collect();
        assert_eq!(texts, ["from soon", "to 2026 02 30", "tag"]);
    }

    #[test]
    fn a_word_in_parts_is_a_phrase() {
        let query = Query::parse("can't e-mail");
        assert_eq!(query.terms, [phrase(&["can", "t"]), phrase(&["e", "mail"])]);
        assert!(query.matches_title("Why we can't e-mail"));
        assert!(!query.matches_title("We can take e-mail"));
        assert!(Query::parse("roadmap").matches_title("Review 'roadmap'"));
    }

    #[test]
    fn titles_match_whole_words_and_prefixes() {
        assert!(Query::parse("plan acme").matches_title("Acme: Q3 planning"));
        assert!(Query::parse("\"q3 planning\"").matches_title("Acme: Q3 planning"));
        assert!(!Query::parse("\"q3 plan\"").matches_title("Acme: Q3 planning"));
        assert!(!Query::parse("cme").matches_title("Acme"));
        assert!(!Query::parse("tag:acme").matches_title("Acme"));
    }
}
