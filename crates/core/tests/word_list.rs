//! The word list in the store: rules, and how they change stored lines.

use std::num::NonZeroU32;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use monday_core::data_dir::DataDir;
use monday_core::meeting::{MeetingId, Source, Span, Word};
use monday_core::search::Query;
use monday_core::store::{Processed, Relabel, Store, StoreError};
use monday_core::word_list::{NewRule, RuleKind};

fn secs(s: f64) -> Duration {
    Duration::from_secs_f64(s)
}

fn word(text: &str, start: f64, end: f64) -> Word {
    Word {
        text: text.into(),
        span: Span::between(secs(start), secs(end)),
    }
}

fn at(unix_s: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(unix_s)
}

fn open() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&DataDir::new(dir.path())).unwrap();
    (dir, store)
}

fn fix(heard: &[&str], write: &str) -> NewRule {
    NewRule {
        kind: RuleKind::Fix,
        heard: heard.iter().map(|h| (*h).to_owned()).collect(),
        write: write.into(),
    }
}

fn say(store: &Store, meeting: MeetingId, at_s: f64, text: &str) {
    let span = Span::between(secs(at_s), secs(at_s + 1.0));
    store
        .insert_segment(meeting, Source::Mic, span, text, &[])
        .unwrap();
}

fn texts(store: &Store, meeting: MeetingId) -> Vec<String> {
    store
        .transcript(meeting)
        .unwrap()
        .into_iter()
        .map(|s| s.text)
        .collect()
}

#[test]
fn rules_round_trip_tidied() {
    let (_dir, store) = open();
    let kube = store
        .add_word_rule(&fix(&[" cube ernetes", "cooper netties "], " Kubernetes"))
        .unwrap();
    let address = store
        .add_word_rule(&NewRule {
            kind: RuleKind::Snippet,
            heard: vec!["insert my address".into()],
            write: "12 Harbour Lane\nLeith\n".into(),
        })
        .unwrap();

    let rules = store.word_rules().unwrap();
    let summary: Vec<_> = rules
        .iter()
        .map(|r| (r.id, r.kind, r.heard.clone(), r.write.clone()))
        .collect();
    assert_eq!(
        summary,
        [
            (
                kube,
                RuleKind::Fix,
                vec!["cube ernetes".to_owned(), "cooper netties".to_owned()],
                "Kubernetes".to_owned()
            ),
            (
                address,
                RuleKind::Snippet,
                vec!["insert my address".to_owned()],
                "12 Harbour Lane\nLeith".to_owned()
            ),
        ]
    );

    store
        .change_word_rule(kube, &fix(&["cube ernetes"], "K8s"))
        .unwrap();
    store.remove_word_rule(address).unwrap();
    let rules = store.word_rules().unwrap();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].heard, ["cube ernetes"]);
    assert_eq!(rules[0].write, "K8s");
}

#[test]
fn a_phrase_belongs_to_one_rule() {
    let (_dir, store) = open();
    let ngozi = store.add_word_rule(&fix(&["in gozi"], "Ngozi")).unwrap();
    // Same words, other case and gap.
    let taken = store.add_word_rule(&fix(&["In-Gozi"], "Gozi"));
    assert!(
        matches!(&taken, Err(StoreError::Invalid(why)) if why.contains("Ngozi")),
        "{taken:?}"
    );
    assert_eq!(store.word_rules().unwrap().len(), 1);
    // A rule may keep its own phrase when it changes.
    store
        .change_word_rule(ngozi, &fix(&["in gozi", "and goes he"], "Ngozi"))
        .unwrap();
}

#[test]
fn new_lines_are_stored_fixed_and_searchable() {
    let (_dir, store) = open();
    store
        .add_word_rule(&fix(&["cube ernetes"], "Kubernetes"))
        .unwrap();
    store
        .add_word_rule(&NewRule {
            kind: RuleKind::Snippet,
            heard: vec!["insert my address".into()],
            write: "12 Harbour Lane".into(),
        })
        .unwrap();
    let meeting = store.create_meeting(at(1)).unwrap();
    let span = Span::between(secs(0.0), secs(1.0));
    let line = store
        .insert_segment(
            meeting,
            Source::Mic,
            span,
            "The cube ernetes job, insert my address.",
            &[],
        )
        .unwrap();

    // Snippets are for dictation; a meeting keeps the phrase.
    assert_eq!(line.text, "The Kubernetes job, insert my address.");
    assert_eq!(texts(&store, meeting), vec![line.text]);
    let found = store.find(&Query::parse("kubernetes"), 10).unwrap();
    assert_eq!(found.len(), 1);
}

#[test]
fn split_lines_keep_their_fixes() {
    let (_dir, store) = open();
    store
        .add_word_rule(&fix(&["cube ernetes"], "Kubernetes"))
        .unwrap();
    let meeting = store.create_meeting(at(1)).unwrap();
    let words = [
        word("Yes.", 0.0, 0.4),
        word("The", 1.0, 1.2),
        word("cube", 1.2, 1.5),
        word("ernetes", 1.5, 2.0),
        word("job.", 2.0, 2.4),
    ];
    let line = store
        .insert_segment(
            meeting,
            Source::System,
            Span::between(secs(0.0), secs(2.4)),
            "Yes. The cube ernetes job.",
            &words,
        )
        .unwrap();
    assert_eq!(line.text, "Yes. The Kubernetes job.");

    let processed = Processed {
        relabels: vec![Relabel::Split {
            segment: line.id,
            pieces: vec![
                (NonZeroU32::new(1), words[..1].to_vec()),
                (NonZeroU32::new(2), words[1..].to_vec()),
            ],
        }],
        duplicates: vec![],
    };
    store.finish_processing(meeting, &processed, at(9)).unwrap();

    assert_eq!(texts(&store, meeting), ["Yes.", "The Kubernetes job."]);
    // The words stay as heard, so the list can be applied again.
    let pieces = store.system_segments(meeting).unwrap();
    assert_eq!(pieces[1].words, words[1..]);
}

#[test]
fn refix_applies_a_changed_list_to_stored_lines() {
    let (_dir, store) = open();
    let old = store.create_meeting(at(1)).unwrap();
    let other = store.create_meeting(at(2)).unwrap();
    say(&store, old, 0.0, "Ask in gozi.");
    say(&store, old, 2.0, "Nothing to fix.");
    say(&store, other, 0.0, "in gozi agrees.");
    let ids_before: Vec<_> = store
        .transcript(old)
        .unwrap()
        .iter()
        .map(|s| s.id)
        .collect();

    let ngozi = store.add_word_rule(&fix(&["in gozi"], "Ngozi")).unwrap();
    // Adding a rule changes nothing stored until asked.
    assert_eq!(texts(&store, old), ["Ask in gozi.", "Nothing to fix."]);
    assert_eq!(store.stale_lines(old).unwrap(), 1);

    assert_eq!(store.refix(Some(old)).unwrap(), 1);
    assert_eq!(texts(&store, old), ["Ask Ngozi.", "Nothing to fix."]);
    assert_eq!(texts(&store, other), ["in gozi agrees."]);
    assert_eq!(store.stale_lines(old).unwrap(), 0);
    let ids_after: Vec<_> = store
        .transcript(old)
        .unwrap()
        .iter()
        .map(|s| s.id)
        .collect();
    assert_eq!(ids_after, ids_before);

    // A changed rule rewrites from what was heard, not from the fixed text.
    store
        .change_word_rule(ngozi, &fix(&["in gozi"], "Ngozi Adeyemi"))
        .unwrap();
    assert_eq!(store.refix(None).unwrap(), 2);
    assert_eq!(
        texts(&store, old),
        ["Ask Ngozi Adeyemi.", "Nothing to fix."]
    );
    assert_eq!(texts(&store, other), ["Ngozi Adeyemi agrees."]);

    // Removing the rule brings back what was heard.
    store.remove_word_rule(ngozi).unwrap();
    assert_eq!(store.refix(None).unwrap(), 2);
    assert_eq!(texts(&store, old), ["Ask in gozi.", "Nothing to fix."]);
    assert_eq!(texts(&store, other), ["in gozi agrees."]);
}

#[test]
fn find_heard_counts_matches_newest_meeting_first() {
    let (_dir, store) = open();
    let old = store.create_meeting(at(1)).unwrap();
    let new = store.create_meeting(at(2)).unwrap();
    say(&store, old, 0.0, "in gozi and in-gozi");
    say(&store, new, 0.0, "and goes he starts Monday.");
    say(&store, new, 2.0, "Nobody else.");

    let phrases = ["in gozi".to_owned(), "and goes he".to_owned()];
    let found = store.find_heard(&phrases, 1).unwrap();
    assert_eq!((found.matches, found.meetings), (3, 2));
    assert_eq!(found.lines.len(), 1);
    let line = &found.lines[0];
    assert_eq!(line.meeting, new);
    assert_eq!(line.heard, "and goes he starts Monday.");
    assert_eq!(line.matches, vec![0..11]);

    // A fixed line is still found by what was heard.
    store.add_word_rule(&fix(&["in gozi"], "Ngozi")).unwrap();
    store.refix(None).unwrap();
    let found = store.find_heard(&["in gozi".to_owned()], 10).unwrap();
    assert_eq!((found.matches, found.meetings), (2, 1));
}

#[test]
fn import_word_rules_merges_and_replaces() {
    let (_dir, store) = open();
    store.add_word_rule(&fix(&["in gozi"], "Ngozi")).unwrap();

    // Merge keeps existing rules, skips full duplicates, and trims partial conflicts.
    let imported = store
        .import_word_rules(
            &[
                fix(&["In-Gozi"], "Other"),
                fix(&["in gozi", "and goes he"], "Ngozi Adeyemi"),
                fix(&["cube ernetes"], "Kubernetes"),
                fix(&["cube-ernetes"], "K8s"),
                NewRule {
                    kind: RuleKind::Snippet,
                    heard: vec!["insert sign-off".into()],
                    write: "Thanks,\nAda".into(),
                },
                fix(&["..."], "Invalid"),
            ],
            false,
        )
        .unwrap();
    assert_eq!((imported.added, imported.skipped), (3, 3));

    let rules = store.word_rules().unwrap();
    assert_eq!(rules.len(), 4);
    assert_eq!(rules[0].write, "Ngozi");
    assert_eq!(rules[1].heard, ["and goes he"]);
    assert_eq!(rules[1].write, "Ngozi Adeyemi");
    assert_eq!(rules[2].write, "Kubernetes");
    assert_eq!(rules[3].kind, RuleKind::Snippet);

    // Replace with only invalid rules refuses to wipe existing rules.
    assert!(
        store
            .import_word_rules(&[fix(&["..."], "Invalid")], true)
            .is_err()
    );
    assert_eq!(store.word_rules().unwrap().len(), 4);

    // Replace wipes existing rules and inserts the imported set.
    let replaced = store
        .import_word_rules(&[fix(&["parra keet"], "Parakeet")], true)
        .unwrap();
    assert_eq!(
        (replaced.added, replaced.skipped, replaced.removed),
        (1, 0, 4)
    );
    let rules = store.word_rules().unwrap();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].write, "Parakeet");
}
