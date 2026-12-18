//! SKETCH OF CHANGES to crates/core/src/meeting.rs.

pub struct Meeting {
    pub id: MeetingId,
    pub title: Option<String>,
    pub started_at: SystemTime,
    pub state: MeetingState,
    pub tags: Vec<String>,
    /// The calendar event occurrence this was recorded for, if known. Stored
    /// (`meetings.calendar_event`), so the link survives restarts and many
    /// recordings can share one event. Written only through
    /// `Store::create_meeting` and `Store::set_calendar_event_if_unset`.
    pub calendar_event: Option<String>,
}
