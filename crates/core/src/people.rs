//! People: the names typed when labelling speakers. Matching is on the text
//! of the name only, never the voice (D7).
//!
//! Two labels are the same person when they match after ignoring capitals
//! and extra spaces ([`key`]). Labels that only look alike, such as
//! "Priya S." and "Priya Shah", stay apart until the user joins them;
//! [`similar`] says which to offer.

/// A label as labels are compared: lower case, with single spaces.
pub fn key(name: &str) -> String {
    name.split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

/// A pair of labels that may be one person, and which way to join them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Similar {
    /// The label to rename.
    pub from: String,
    /// The label it becomes.
    pub into: String,
}

/// A label split into its first name and the rest.
struct Parts {
    first: String,
    /// Everything after the first name, without a closing full stop.
    /// Empty for a first name alone.
    surname: String,
}

impl Parts {
    fn new(name: &str) -> Self {
        let key = key(name);
        let (first, rest) = key.split_once(' ').unwrap_or((&key, ""));
        Self {
            first: first.to_owned(),
            surname: rest.trim_end_matches('.').to_owned(),
        }
    }

    /// "S" in "Priya S.".
    fn initial(&self) -> bool {
        self.surname.chars().count() == 1
    }
}

/// Which labels to offer as one person, given every label with the number
/// of meetings it is in. Labels are distinct by [`key`].
///
/// - Two full names are similar when the first names match and one surname
///   starts the other. An initial goes into the surname it starts; otherwise
///   the label in fewer meetings goes into the one in more, and a tie
///   offers nothing.
/// - A first name alone goes into a full name only when exactly one full
///   name has that first name.
///
/// So a rename never loses a surname. The pair whose kept label is in the
/// most meetings comes first.
pub fn similar(labels: &[(&str, usize)]) -> Vec<Similar> {
    let parts: Vec<Parts> = labels.iter().map(|(name, _)| Parts::new(name)).collect();
    let mut found: Vec<(usize, usize)> = Vec::new();
    for (a, pa) in parts.iter().enumerate() {
        if pa.surname.is_empty() {
            let mut full = parts
                .iter()
                .enumerate()
                .filter(|(_, pb)| pb.first == pa.first && !pb.surname.is_empty());
            if let (Some((b, _)), None) = (full.next(), full.next()) {
                found.push((a, b));
            }
            continue;
        }
        for (b, pb) in parts.iter().enumerate().skip(a + 1) {
            if pb.surname.is_empty()
                || pa.first != pb.first
                || !(pa.surname.starts_with(&pb.surname) || pb.surname.starts_with(&pa.surname))
            {
                continue;
            }
            let pair = match (pa.initial(), pb.initial()) {
                (true, false) => (a, b),
                (false, true) => (b, a),
                _ => match labels[a].1.cmp(&labels[b].1) {
                    std::cmp::Ordering::Less => (a, b),
                    std::cmp::Ordering::Greater => (b, a),
                    std::cmp::Ordering::Equal => continue,
                },
            };
            found.push(pair);
        }
    }
    found.sort_by(|&(fa, ia), &(fb, ib)| {
        labels[ib]
            .1
            .cmp(&labels[ia].1)
            .then(labels[fb].1.cmp(&labels[fa].1))
            .then_with(|| labels[ia].0.cmp(labels[ib].0))
    });
    found
        .into_iter()
        .map(|(from, into)| Similar {
            from: labels[from].0.to_owned(),
            into: labels[into].0.to_owned(),
        })
        .collect()
}

/// Whether `text` names `name`: its words appear together, ignoring
/// capitals and punctuation, so "Priya's" names "Priya".
pub fn names(text: &str, name: &str) -> bool {
    let text = words(text);
    let name = words(name);
    !name.is_empty() && text.windows(name.len()).any(|window| window == name)
}

/// Lower-case runs of letters and digits.
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// The first name of a label, as [`key`] writes it.
pub fn first_name(name: &str) -> String {
    Parts::new(name).first
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(labels: &[(&str, usize)]) -> Vec<(String, String)> {
        similar(labels)
            .into_iter()
            .map(|s| (s.from, s.into))
            .collect()
    }

    fn pair(from: &str, into: &str) -> (String, String) {
        (from.to_owned(), into.to_owned())
    }

    #[test]
    fn key_ignores_capitals_and_spaces() {
        assert_eq!(key("  Priya   SHAH "), "priya shah");
    }

    #[test]
    fn an_initial_goes_into_the_full_surname_however_many_meetings() {
        assert_eq!(
            pairs(&[("Priya Shah", 1), ("Priya S.", 5)]),
            [pair("Priya S.", "Priya Shah")]
        );
    }

    #[test]
    fn two_full_names_go_from_fewer_meetings_into_more_and_a_tie_offers_nothing() {
        assert_eq!(
            pairs(&[("Tom Ell", 1), ("Tom Ellis", 4)]),
            [pair("Tom Ell", "Tom Ellis")]
        );
        assert_eq!(
            pairs(&[("Tom Ell", 4), ("Tom Ellis", 1)]),
            [pair("Tom Ellis", "Tom Ell")]
        );
        assert_eq!(pairs(&[("Tom Ell", 2), ("Tom Ellis", 2)]), []);
    }

    #[test]
    fn different_surnames_or_first_names_are_not_similar() {
        assert_eq!(pairs(&[("Priya Shah", 3), ("Priya Rao", 1)]), []);
        assert_eq!(pairs(&[("Priya Shah", 3), ("Prya Shah", 1)]), []);
    }

    #[test]
    fn a_first_name_alone_joins_only_a_single_full_name() {
        assert_eq!(
            pairs(&[("Priya", 1), ("Priya Shah", 7)]),
            [pair("Priya", "Priya Shah")]
        );
        assert_eq!(
            pairs(&[("Priya", 1), ("Priya Shah", 7), ("Priya Rao", 2)]),
            []
        );
    }

    #[test]
    fn the_kept_label_in_most_meetings_comes_first() {
        assert_eq!(
            pairs(&[
                ("Tom E.", 1),
                ("Tom Ellis", 2),
                ("Priya S.", 1),
                ("Priya Shah", 7)
            ]),
            [pair("Priya S.", "Priya Shah"), pair("Tom E.", "Tom Ellis")]
        );
    }

    #[test]
    fn names_matches_whole_words_in_order() {
        assert!(names("Priya to send the build by Friday.", "priya"));
        assert!(names("Ask Priya Shah's team.", "Priya Shah"));
        assert!(!names("Priyanka sends it.", "Priya"));
        assert!(!names("Shah and Priya", "Priya Shah"));
        assert!(!names("anything", ""));
    }
}
