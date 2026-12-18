//! SKETCH OF CHANGES to crates/core/src/calendar.rs.

pub struct CalendarEvent {
    pub id: String,
    pub title: String,
    pub start: SystemTime,
    pub end: SystemTime,
    /// People invited, as names for `[[Name]]` links: each ATTENDEE's (and
    /// the ORGANIZER's) `CN` parameter; without a CN, nothing (an email
    /// address would make a junk person note). Deduped, original order.
    /// Read via `icalendar` `multi_properties()["ATTENDEE"]`.
    pub attendees: Vec<String>,
}

/// The one event a recording that starts at `at` belongs to, or `None`.
/// Occurrence-level, unlike `best_match` (which only tells competing TITLES
/// apart and is fine for auto-titling): two events containing `at` → `None`,
/// even with the same title, so a recording never joins the wrong prep note.
/// "Contains" allows starting up to `EARLY` (5 min) before the event.
/// (Cross-judge correction: matching with start == end is rejected by
/// `best_match`'s `end <= start` guard, so a start-instant match needs this.)
pub fn sole_event_at(events: &[CalendarEvent], at: SystemTime) -> Option<&CalendarEvent> {
    todo!()
}

/// Same rule over a whole span, for linking after processing: the one event
/// that overlaps `start..end` by at least half the meeting, else `None`.
pub fn sole_event_over(events: &[CalendarEvent], start: SystemTime, end: SystemTime) -> Option<&CalendarEvent> {
    todo!()
}

/// TODO in the parser: fill `attendees`. Unchecked against the user's real
/// export (brief: "Assumptions to check"); if their `.ics` carries no CN,
/// attendees simply stay empty and nothing else changes.
fn attendees(event: &icalendar::Event) -> Vec<String> {
    todo!()
}
