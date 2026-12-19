//! What a search found, as the page shows it.

use monday_core::search::Query;
use monday_core::store::{self, Place};
use serde::Serialize;
#[cfg(test)]
use ts_rs::TS;

use super::{Hit, ms};

/// What a search found, best first.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct Found {
    /// The words and phrases it looked for, to mark in what is shown.
    pub terms: Vec<Term>,
    pub meetings: Vec<FoundMeeting>,
}

/// Words next to each other, in order.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct Term {
    pub words: Vec<String>,
    /// The last word also matches longer words that start with it.
    pub prefix: bool,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(TS))]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct FoundMeeting {
    #[cfg_attr(test, ts(type = "number"))]
    pub meeting: u64,
    /// Transcript lines, in time order.
    pub hits: Vec<Hit>,
    /// Snippets of matching notes, in their order, then of the person's own.
    pub notes: Vec<String>,
}

impl Found {
    pub fn new(query: &Query, found: Vec<store::Found>) -> Self {
        Self {
            terms: query
                .terms
                .iter()
                .map(|term| Term {
                    words: term.words.clone(),
                    prefix: term.prefix,
                })
                .collect(),
            meetings: found.into_iter().map(FoundMeeting::new).collect(),
        }
    }
}

impl FoundMeeting {
    fn new(found: store::Found) -> Self {
        let meeting = found.meeting.get();
        let mut hits = Vec::new();
        let mut notes = Vec::new();
        for hit in found.hits {
            match hit.place {
                Place::Line { segment, start } => hits.push(Hit {
                    meeting,
                    segment: segment.get(),
                    at: ms(start),
                    snippet: hit.snippet,
                }),
                Place::Note(_) | Place::MyNotes => notes.push(hit.snippet),
            }
        }
        Self {
            meeting,
            hits,
            notes,
        }
    }
}
