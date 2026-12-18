//! Reads `.ics` (iCalendar) calendars to automatically title untitled meetings
//! by time overlap (#33).
//!
//! Only local `.ics` files and HTTPS `.ics` subscription links are supported.
//! Parsed events stay in memory and are never saved to SQLite. Subscription
//! links act like bearer tokens, so [`CalendarSource`]'s `Debug` output and
//! every [`CalendarError`] redact them.

use std::collections::HashSet;
use std::fmt;
use std::fs::{self, File};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::str::FromStr as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use chrono::{DateTime, Local, TimeZone as _, Utc};
use chrono_tz::Tz as IanaTz;
use icalendar::{
    Calendar, CalendarDateTime, Component as _, DatePerhapsTime, EventLike as _, EventStatus, Tz,
};

/// Largest `.ics` file or response Monday will read (10 MiB).
const MAX_BYTES: usize = 10 * 1024 * 1024;
/// How long an HTTPS calendar fetch may take before failing.
const FETCH_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a fetched subscription feed stays fresh before re-checking.
const URL_TTL: Duration = Duration::from_mins(5);
/// Upper bound on expanded instances per recurring event inside one window.
const MAX_OCCURRENCES_PER_EVENT: u16 = 256;
/// Upper bound on total `rrule` iterator steps per recurring event so
/// pathological rules such as `FREQ=SECONDLY` starting years ago cannot stall
/// the calendar thread.
const MAX_RRULE_STEPS: usize = 100_000;
/// How long to wait before automatically retrying a failed source refresh.
/// Explicit manual refreshes bypass this backoff.
const FAILURE_BACKOFF: Duration = Duration::from_secs(60);

/// Where Monday reads calendar events from.
#[derive(Clone, Default, PartialEq, Eq)]
pub enum CalendarSource {
    #[default]
    Off,
    /// A local `.ics` file on this machine.
    File(PathBuf),
    /// An HTTPS `.ics` subscription link. Treated as a secret in `Debug`.
    Url(String),
}

impl fmt::Debug for CalendarSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Off => f.write_str("Off"),
            Self::File(path) => f.debug_tuple("File").field(path).finish(),
            Self::Url(_) => f.write_str("Url([redacted])"),
        }
    }
}

/// One timed, non-cancelled calendar event instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarEvent {
    /// Stable occurrence id (`<uid>@<start_ms>`, or `ev@<start_ms>:<title>`).
    pub id: String,
    pub title: String,
    pub start: SystemTime,
    pub end: SystemTime,
    /// Who is invited, as names: each ATTENDEE's and the ORGANIZER's `CN`,
    /// in order, without duplicates. People with no `CN` are left out, so
    /// an email address never becomes a person.
    pub attendees: Vec<String>,
}

/// Which one event occurrence to find. Each finds an event only when
/// exactly one fits, so a recording never joins the wrong event's note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Find {
    /// The occurrence with this id.
    Id(String),
    /// The event a recording starting now belongs to: see [`sole_event_at`].
    At(SystemTime),
    /// The event a finished recording belongs to: see [`sole_event_over`].
    Over(SystemTime, SystemTime),
}

/// How early a recording may start and still belong to the next event.
pub const EARLY: Duration = Duration::from_mins(5);

/// Expanded events for a requested time window, plus cache freshness and any
/// non-fatal refresh error (when stale cached events are still shown).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CalendarListing {
    pub events: Vec<CalendarEvent>,
    pub updated_at: Option<SystemTime>,
    pub error: Option<String>,
}

/// What went wrong while reading, fetching or parsing a calendar.
///
/// Messages never include a subscription URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CalendarError {
    NotConfigured,
    InvalidUrl(String),
    Io(String),
    Network(String),
    TooLarge,
    Parse,
    Cancelled,
}

impl fmt::Display for CalendarError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotConfigured => f.write_str("no calendar source is configured"),
            Self::InvalidUrl(why) => write!(f, "invalid calendar link: {why}"),
            Self::Io(why) => write!(f, "could not read calendar file: {why}"),
            Self::Network(why) => write!(f, "could not fetch calendar link: {why}"),
            Self::TooLarge => f.write_str("calendar is larger than 10 MB"),
            Self::Parse => f.write_str("could not read calendar data"),
            Self::Cancelled => f.write_str("calendar refresh was cancelled"),
        }
    }
}

impl std::error::Error for CalendarError {}

/// Checks that `raw` is a clean `https://` URL and normalizes its scheme.
pub fn validate_url(raw: &str) -> Result<String, CalendarError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CalendarError::InvalidUrl("link is empty".into()));
    }
    if trimmed
        .bytes()
        .any(|b| b.is_ascii_control() || b.is_ascii_whitespace())
    {
        return Err(CalendarError::InvalidUrl(
            "link cannot contain spaces".into(),
        ));
    }
    let Some(prefix) = trimmed.get(..8) else {
        return Err(CalendarError::InvalidUrl(
            "link must start with https://".into(),
        ));
    };
    if !prefix.eq_ignore_ascii_case("https://") {
        return Err(CalendarError::InvalidUrl(
            "link must start with https://".into(),
        ));
    }
    let normalized = format!("https://{}", &trimmed[8..]);
    let uri: ureq::http::Uri = normalized
        .parse()
        .map_err(|_| CalendarError::InvalidUrl("link is not a valid URL".into()))?;
    let Some(authority) = uri.authority() else {
        return Err(CalendarError::InvalidUrl("missing host name".into()));
    };
    if authority.as_str().contains('@') {
        return Err(CalendarError::InvalidUrl(
            "link cannot include a username or password".into(),
        ));
    }
    if authority.host().is_empty() {
        return Err(CalendarError::InvalidUrl("missing host name".into()));
    }
    Ok(normalized)
}

/// Returns only the host name of a validated `https://` calendar URL, so the
/// UI can identify a saved link without exposing its secret path or query.
pub fn url_host(url: &str) -> Option<String> {
    let uri: ureq::http::Uri = url.parse().ok()?;
    if !uri.scheme_str()?.eq_ignore_ascii_case("https") {
        return None;
    }
    let host = uri.host()?;
    (!host.is_empty()).then(|| host.to_owned())
}

/// Outcome of the most recent actual reload performed by [`CalendarCache`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CalendarUpdate {
    Refreshed(usize),
    Failed(String),
}

/// In-memory cache for one [`CalendarSource`].
#[derive(Default)]
pub struct CalendarCache {
    source: CalendarSource,
    calendar: Option<Calendar>,
    event_count: usize,
    etag: Option<String>,
    last_modified: Option<String>,
    fetched_at: Option<Instant>,
    updated_at: Option<SystemTime>,
    file_modified: Option<SystemTime>,
    failed_at: Option<Instant>,
    last_error: Option<CalendarError>,
    pending_update: Option<CalendarUpdate>,
}

impl CalendarCache {
    pub fn new(source: CalendarSource) -> Self {
        Self {
            source,
            ..Self::default()
        }
    }

    /// Replaces the source and drops any cached feed when it changed.
    pub fn set_source(&mut self, source: CalendarSource) {
        if self.source != source {
            self.source = source;
            self.calendar = None;
            self.event_count = 0;
            self.etag = None;
            self.last_modified = None;
            self.fetched_at = None;
            self.updated_at = None;
            self.file_modified = None;
            self.failed_at = None;
            self.last_error = None;
            self.pending_update = None;
        }
    }

    /// Returns and clears the outcome of the last actual refresh, if any.
    pub fn take_update(&mut self) -> Option<CalendarUpdate> {
        self.pending_update.take()
    }

    /// Reloads the current source (bypassing failure backoff), validates its
    /// `.ics` content, and returns how many resolvable timed events it contains.
    pub fn refresh(&mut self, stop: &AtomicBool) -> Result<usize, CalendarError> {
        let outcome = self.refresh_inner(stop);
        match &outcome {
            Ok(count) => {
                self.failed_at = None;
                self.last_error = None;
                self.pending_update = Some(CalendarUpdate::Refreshed(*count));
            }
            Err(CalendarError::Cancelled | CalendarError::NotConfigured) => {}
            Err(error) => {
                self.failed_at = Some(Instant::now());
                self.last_error = Some(error.clone());
                self.pending_update = Some(CalendarUpdate::Failed(error.to_string()));
            }
        }
        outcome
    }

    fn refresh_inner(&mut self, stop: &AtomicBool) -> Result<usize, CalendarError> {
        match &self.source {
            CalendarSource::Off => Err(CalendarError::NotConfigured),
            CalendarSource::File(path) => {
                let (text, modified) = read_file_limited(path)?;
                let calendar = parse_calendar(&text)?;
                let count = count_resolvable_events(&calendar);
                self.calendar = Some(calendar);
                self.event_count = count;
                self.file_modified = modified;
                self.updated_at = Some(SystemTime::now());
                Ok(count)
            }
            CalendarSource::Url(url) => {
                let outcome = fetch_url(
                    url,
                    self.etag.as_deref(),
                    self.last_modified.as_deref(),
                    stop,
                )?;
                match outcome {
                    FetchOutcome::NotModified => {
                        self.fetched_at = Some(Instant::now());
                        self.updated_at = Some(SystemTime::now());
                        Ok(self.event_count)
                    }
                    FetchOutcome::Updated {
                        body,
                        etag,
                        last_modified,
                    } => {
                        let calendar = parse_calendar(&body)?;
                        let count = count_resolvable_events(&calendar);
                        self.calendar = Some(calendar);
                        self.event_count = count;
                        self.etag = etag;
                        self.last_modified = last_modified;
                        self.fetched_at = Some(Instant::now());
                        self.updated_at = Some(SystemTime::now());
                        Ok(count)
                    }
                }
            }
        }
    }

    /// Ensures the cache is populated and within TTL without returning events.
    pub fn warm(&mut self, stop: &AtomicBool) -> Result<(), CalendarError> {
        self.ensure_fresh(stop)
    }

    /// Returns the best-matching event title for a meeting covering
    /// `start..end`, reloading the source first if it is missing or stale.
    /// When a reload fails (other than cancellation) and an earlier cached feed
    /// is in memory, matches against the cached feed.
    pub fn match_meeting(
        &mut self,
        start: SystemTime,
        end: SystemTime,
        stop: &AtomicBool,
    ) -> Result<Option<String>, CalendarError> {
        if matches!(self.source, CalendarSource::Off) || end <= start {
            return Ok(None);
        }
        let refresh_err = self.ensure_fresh(stop).err();
        if let Some(CalendarError::Cancelled) = refresh_err {
            return Err(CalendarError::Cancelled);
        }
        let Some(calendar) = self.calendar.as_ref() else {
            return match refresh_err {
                Some(error) => Err(error),
                None => Ok(None),
            };
        };
        let events = expand_events(calendar, start, end, stop)?;
        Ok(best_match(&events, start, end))
    }

    /// Lists timed, non-cancelled events overlapping `start..end`, sorted
    /// chronologically. When a refresh fails but an earlier cached feed is
    /// already in memory, returns the cached events alongside the error text.
    pub fn list_events(
        &mut self,
        start: SystemTime,
        end: SystemTime,
        stop: &AtomicBool,
    ) -> Result<CalendarListing, CalendarError> {
        if matches!(self.source, CalendarSource::Off) || end <= start {
            return Ok(CalendarListing::default());
        }
        let refresh_err = self.ensure_fresh(stop).err();
        if let Some(CalendarError::Cancelled) = refresh_err {
            return Err(CalendarError::Cancelled);
        }
        let Some(calendar) = self.calendar.as_ref() else {
            return match refresh_err {
                Some(error) => Err(error),
                None => Ok(CalendarListing::default()),
            };
        };
        let mut events = expand_events(calendar, start, end, stop)?;
        events.sort_by(|a, b| {
            a.start
                .cmp(&b.start)
                .then(a.end.cmp(&b.end))
                .then(a.id.cmp(&b.id))
        });
        Ok(CalendarListing {
            events,
            updated_at: self.updated_at,
            error: refresh_err.map(|error| error.to_string()),
        })
    }

    /// Finds one event occurrence, reloading the source first if stale.
    /// `None` when none fits, or more than one does.
    pub fn find_event(
        &mut self,
        find: &Find,
        stop: &AtomicBool,
    ) -> Result<Option<CalendarEvent>, CalendarError> {
        let (start, end) = match find {
            Find::Id(id) => {
                let Some(start) = occurrence_start(id) else {
                    return Ok(None);
                };
                (start, start + Duration::from_millis(1))
            }
            Find::At(at) => (*at, *at + EARLY + Duration::from_millis(1)),
            Find::Over(start, end) => (*start, *end),
        };
        let listing = self.list_events(start, end, stop)?;
        let events = listing.events;
        Ok(match find {
            Find::Id(id) => events.into_iter().find(|event| event.id == *id),
            Find::At(at) => sole_event_at(&events, *at).cloned(),
            Find::Over(start, end) => sole_event_over(&events, *start, *end).cloned(),
        })
    }

    fn ensure_fresh(&mut self, stop: &AtomicBool) -> Result<(), CalendarError> {
        let stale = match &self.source {
            CalendarSource::Off => return Ok(()),
            CalendarSource::File(path) => {
                if self.calendar.is_none() {
                    true
                } else {
                    let modified = fs::metadata(path).and_then(|meta| meta.modified()).ok();
                    modified != self.file_modified
                }
            }
            CalendarSource::Url(_) => {
                self.calendar.is_none()
                    || self.fetched_at.is_none_or(|when| when.elapsed() >= URL_TTL)
            }
        };
        if stale {
            if let Some(when) = self.failed_at
                && when.elapsed() < FAILURE_BACKOFF
                && let Some(error) = &self.last_error
            {
                return Err(error.clone());
            }
            let _ = self.refresh(stop)?;
        }
        Ok(())
    }
}

/// Parses `.ics` text and returns the best-matching event title for `start..end`.
#[cfg(test)]
pub fn match_ics(
    ics: &str,
    start: SystemTime,
    end: SystemTime,
) -> Result<Option<String>, CalendarError> {
    if end <= start {
        return Ok(None);
    }
    let calendar = parse_calendar(ics)?;
    let stop = AtomicBool::new(false);
    let events = expand_events(&calendar, start, end, &stop)?;
    Ok(best_match(&events, start, end))
}

/// Picks the title of the event with the longest overlap against `start..end`.
///
/// Returns `None` when nothing overlaps, or when a second event with a
/// different title overlaps at least 80% as much as the winner (including ties).
pub fn best_match(events: &[CalendarEvent], start: SystemTime, end: SystemTime) -> Option<String> {
    if end <= start {
        return None;
    }
    let mut scored: Vec<(Duration, &str)> = events
        .iter()
        .filter_map(|event| {
            let overlap = overlap_duration(event.start, event.end, start, end);
            (!overlap.is_zero()).then_some((overlap, event.title.as_str()))
        })
        .collect();
    scored.sort_by_key(|a| std::cmp::Reverse(a.0));
    let (best_overlap, best_title) = *scored.first()?;
    if let Some((second_overlap, _)) = scored
        .iter()
        .skip(1)
        .find(|(_, title)| *title != best_title)
        && second_overlap.saturating_mul(5) >= best_overlap.saturating_mul(4)
    {
        return None;
    }
    Some(best_title.to_owned())
}

/// The one event a recording starting at `at` belongs to: the event is on
/// at `at`, or starts within [`EARLY`] after it. Two such events, even with
/// one title, give `None`.
pub fn sole_event_at(events: &[CalendarEvent], at: SystemTime) -> Option<&CalendarEvent> {
    sole(
        events
            .iter()
            .filter(|e| e.start <= at + EARLY && at < e.end),
    )
}

/// The one event that overlaps at least half of the recording `start..end`.
pub fn sole_event_over(
    events: &[CalendarEvent],
    start: SystemTime,
    end: SystemTime,
) -> Option<&CalendarEvent> {
    let length = end.duration_since(start).ok()?;
    if length.is_zero() {
        return sole_event_at(events, start);
    }
    sole(
        events
            .iter()
            .filter(|e| overlap_duration(e.start, e.end, start, end) * 2 >= length),
    )
}

fn sole<'a>(mut found: impl Iterator<Item = &'a CalendarEvent>) -> Option<&'a CalendarEvent> {
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

/// The start of an occurrence, from its id (`<uid>@<start_ms>` or
/// `ev@<start_ms>:<title>`; see `push_if_overlapping`).
fn occurrence_start(id: &str) -> Option<SystemTime> {
    let ms: i64 = id
        .rsplit_once('@')
        .and_then(|(_, ms)| ms.parse().ok())
        .or_else(|| id.strip_prefix("ev@")?.split_once(':')?.0.parse().ok())?;
    DateTime::<Utc>::from_timestamp_millis(ms).map(Into::into)
}

/// Names of the people invited to `event`; see [`CalendarEvent::attendees`].
fn attendees(event: &icalendar::Event) -> Vec<String> {
    let organizer = event.properties().get("ORGANIZER");
    let invited = event
        .multi_properties()
        .get("ATTENDEE")
        .into_iter()
        .flatten();
    let mut names: Vec<String> = Vec::new();
    for prop in organizer.into_iter().chain(invited) {
        let Some(name) = prop
            .params()
            .get("CN")
            .map(|cn| cn.value().trim().trim_matches('"').trim())
        else {
            continue;
        };
        if !name.is_empty()
            && !name.contains('@')
            && !names.iter().any(|n| n.eq_ignore_ascii_case(name))
        {
            names.push(name.to_owned());
        }
    }
    names
}

fn overlap_duration(
    a_start: SystemTime,
    a_end: SystemTime,
    b_start: SystemTime,
    b_end: SystemTime,
) -> Duration {
    let start = a_start.max(b_start);
    let end = a_end.min(b_end);
    end.duration_since(start).unwrap_or(Duration::ZERO)
}

fn parse_calendar(ics: &str) -> Result<Calendar, CalendarError> {
    // Discard `icalendar`'s parser error text because `nom_language` embeds
    // raw offending input lines, which could leak attendee info or an echoed
    // subscription URL from an HTTP error page.
    let mut calendar = ics.parse::<Calendar>().map_err(|_| CalendarError::Parse)?;
    normalize_calendar_timezones(&mut calendar);
    Ok(calendar)
}

fn count_resolvable_events(calendar: &Calendar) -> usize {
    calendar
        .events()
        .filter(|event| {
            event.get_status() != Some(EventStatus::Cancelled)
                && event
                    .get_summary()
                    .map(str::trim)
                    .is_some_and(|s| !s.is_empty())
                && event
                    .get_start()
                    .and_then(|start| date_time_to_utc(&start))
                    .and_then(|start_utc| event_duration(event, start_utc))
                    .is_some_and(|duration| duration > chrono::Duration::zero())
        })
        .count()
}

fn normalize_calendar_timezones(calendar: &mut Calendar) {
    for event in calendar.events_mut() {
        for key in ["DTSTART", "DTEND", "RECURRENCE-ID"] {
            if let Some(prop) = event.properties().get(key)
                && let Some(updated) = normalized_property_tzid(prop)
            {
                event.append_property(updated);
            }
        }
        for key in ["RDATE", "EXDATE"] {
            if let Some(props) = event.multi_properties().get(key) {
                let mut changed = false;
                let updated: Vec<_> = props
                    .iter()
                    .map(|prop| match normalized_property_tzid(prop) {
                        Some(next) => {
                            changed = true;
                            next
                        }
                        None => prop.clone(),
                    })
                    .collect();
                if changed {
                    event.remove_multi_property(key);
                    for prop in updated {
                        event.append_multi_property(prop);
                    }
                }
            }
        }
    }
}

fn normalized_property_tzid(prop: &icalendar::Property) -> Option<icalendar::Property> {
    let raw = prop.params().get("TZID")?.value();
    let canonical = normalize_tzid(raw)?;
    if canonical == raw {
        return None;
    }
    let mut updated = prop.clone();
    updated.add_parameter("TZID", canonical);
    Some(updated)
}

fn expand_events(
    calendar: &Calendar,
    window_start: SystemTime,
    window_end: SystemTime,
    stop: &AtomicBool,
) -> Result<Vec<CalendarEvent>, CalendarError> {
    let window_start_utc: DateTime<Utc> = window_start.into();
    let window_end_utc: DateTime<Utc> = window_end.into();

    // Collect `RECURRENCE-ID` overrides so the master rule does not emit a
    // moved or cancelled occurrence a second time.
    let mut overridden: HashSet<(&str, DateTime<Utc>)> = HashSet::new();
    for event in calendar.events() {
        if let (Some(uid), Some(rec_id)) = (event.get_uid(), event.get_recurrence_id())
            && let Some(rec_utc) = date_time_to_utc(&rec_id)
        {
            overridden.insert((uid, rec_utc));
        }
    }

    let mut out = Vec::new();
    for event in calendar.events() {
        if stop.load(Ordering::Relaxed) {
            return Err(CalendarError::Cancelled);
        }
        if event.get_status() == Some(EventStatus::Cancelled) {
            continue;
        }
        let Some(title) = event.get_summary().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(start_prop) = event.get_start() else {
            continue;
        };
        let Some(start_utc) = date_time_to_utc(&start_prop) else {
            // Skip DATE-only (all-day) events and unresolvable timestamps.
            continue;
        };
        let Some(duration) = event_duration(event, start_utc) else {
            continue;
        };
        if duration <= chrono::Duration::zero() {
            continue;
        }

        let is_override = event.get_recurrence_id().is_some();
        let is_recurring = !is_override
            && (event.properties().contains_key("RRULE")
                || event.multi_properties().contains_key("RDATE"));

        let uid = event.get_uid();
        let details = Details::of(event, title);
        if is_recurring {
            let Ok(rrule_set) = event.get_recurrence() else {
                continue;
            };
            let Some(after_utc) = window_start_utc.checked_sub_signed(duration) else {
                continue;
            };
            let after = after_utc.with_timezone(&Tz::UTC);
            let before = window_end_utc.with_timezone(&Tz::UTC);
            let mut steps: usize = 0;
            let mut emitted: u16 = 0;
            for occ in &rrule_set {
                steps += 1;
                if steps.is_multiple_of(1024) && stop.load(Ordering::Relaxed) {
                    return Err(CalendarError::Cancelled);
                }
                if steps > MAX_RRULE_STEPS {
                    log::warn!(
                        "stopped expanding a recurring calendar event after {MAX_RRULE_STEPS} steps"
                    );
                    break;
                }
                if occ > before {
                    break;
                }
                if occ < after {
                    continue;
                }
                let occ_utc = occ.with_timezone(&Utc);
                if uid.is_some_and(|id| overridden.contains(&(id, occ_utc))) {
                    continue;
                }
                if push_if_overlapping(
                    &mut out,
                    &details,
                    occ_utc,
                    duration,
                    window_start,
                    window_end,
                ) {
                    emitted += 1;
                    if emitted >= MAX_OCCURRENCES_PER_EVENT {
                        break;
                    }
                }
            }
        } else {
            push_if_overlapping(
                &mut out,
                &details,
                start_utc,
                duration,
                window_start,
                window_end,
            );
        }
    }
    Ok(out)
}

/// What every occurrence of one event shares.
struct Details<'a> {
    uid: Option<&'a str>,
    title: &'a str,
    attendees: Vec<String>,
}

impl<'a> Details<'a> {
    fn of(event: &'a icalendar::Event, title: &'a str) -> Self {
        Self {
            uid: event.get_uid(),
            title,
            attendees: attendees(event),
        }
    }
}

fn push_if_overlapping(
    out: &mut Vec<CalendarEvent>,
    details: &Details<'_>,
    start_utc: DateTime<Utc>,
    duration: chrono::Duration,
    window_start: SystemTime,
    window_end: SystemTime,
) -> bool {
    let Some(end_utc) = start_utc.checked_add_signed(duration) else {
        return false;
    };
    let start: SystemTime = start_utc.into();
    let end: SystemTime = end_utc.into();
    if overlap_duration(start, end, window_start, window_end).is_zero() {
        return false;
    }
    let start_ms = start_utc.timestamp_millis();
    let title = details.title;
    let id = match details.uid.map(str::trim).filter(|s| !s.is_empty()) {
        Some(uid) => format!("{uid}@{start_ms}"),
        None => format!("ev@{start_ms}:{title}"),
    };
    out.push(CalendarEvent {
        id,
        title: title.to_owned(),
        start,
        end,
        attendees: details.attendees.clone(),
    });
    true
}

/// Converts a timed iCalendar value to UTC. Returns `None` for all-day `DATE`
/// values and unresolvable time zones so callers skip them.
fn date_time_to_utc(value: &DatePerhapsTime) -> Option<DateTime<Utc>> {
    match value {
        DatePerhapsTime::Date(_) => None,
        DatePerhapsTime::DateTime(dt) => match dt {
            CalendarDateTime::Utc(utc) => Some(*utc),
            CalendarDateTime::WithTimezone { date_time, tzid } => {
                let tz = parse_tz(tzid)?;
                // Pick the earlier offset during autumn DST fall-back instead
                // of dropping the event (matching `Floating` below).
                tz.from_local_datetime(date_time)
                    .earliest()
                    .map(|local| local.with_timezone(&Utc))
            }
            CalendarDateTime::Floating(naive) => Local
                .from_local_datetime(naive)
                .earliest()
                .map(|local| local.with_timezone(&Utc)),
        },
    }
}

fn parse_tz(raw: &str) -> Option<IanaTz> {
    let canonical = normalize_tzid(raw)?;
    IanaTz::from_str(canonical).ok()
}

/// Maps common non-IANA `TZID` values (quotes, Olson vendor prefixes, and
/// Outlook/Exchange Windows time zone names) to a canonical IANA identifier.
fn normalize_tzid(raw: &str) -> Option<&str> {
    let trimmed = raw.trim().trim_matches('"').trim();
    if trimmed.is_empty() {
        return None;
    }
    let stripped = strip_olson_prefix(trimmed);
    if IanaTz::from_str(stripped).is_ok() {
        return Some(stripped);
    }
    if let Some(iana) = windows_zone_to_iana(stripped) {
        return Some(iana);
    }
    None
}

fn strip_olson_prefix(tzid: &str) -> &str {
    let Some(rest) = tzid.strip_prefix('/') else {
        return tzid;
    };
    for prefix in [
        "freeassociation.sourceforge.net/Tzfile/",
        "freeassociation.sourceforge.net/",
    ] {
        if let Some(tail) = rest.strip_prefix(prefix) {
            return tail;
        }
    }
    for vendor in [
        "mozilla.org/",
        "citadel.org/",
        "ibm.com/",
        "softwarestudio.org/",
    ] {
        if let Some(after_vendor) = rest.strip_prefix(vendor)
            && let Some((_, tail)) = after_vendor.split_once('/')
        {
            return tail;
        }
    }
    tzid
}

/// Standard CLDR `windowsZones` mapping (territory `001`) for Outlook/Exchange.
#[expect(clippy::too_many_lines, reason = "flat lookup table")]
fn windows_zone_to_iana(name: &str) -> Option<&'static str> {
    Some(match name {
        "Dateline Standard Time" => "Etc/GMT+12",
        "UTC-11" => "Etc/GMT+11",
        "Aleutian Standard Time" => "America/Adak",
        "Hawaiian Standard Time" => "Pacific/Honolulu",
        "Marquesas Standard Time" => "Pacific/Marquesas",
        "Alaskan Standard Time" => "America/Anchorage",
        "UTC-09" => "Etc/GMT+9",
        "Pacific Standard Time (Mexico)" => "America/Tijuana",
        "UTC-08" => "Etc/GMT+8",
        "Pacific Standard Time" => "America/Los_Angeles",
        "US Mountain Standard Time" => "America/Phoenix",
        "Mountain Standard Time (Mexico)" => "America/Mazatlan",
        "Mountain Standard Time" => "America/Denver",
        "Yukon Standard Time" => "America/Whitehorse",
        "Central America Standard Time" => "America/Guatemala",
        "Central Standard Time" => "America/Chicago",
        "Easter Island Standard Time" => "Pacific/Easter",
        "Central Standard Time (Mexico)" => "America/Mexico_City",
        "Canada Central Standard Time" => "America/Regina",
        "SA Pacific Standard Time" => "America/Bogota",
        "Eastern Standard Time (Mexico)" => "America/Cancun",
        "Eastern Standard Time" => "America/New_York",
        "Haiti Standard Time" => "America/Port-au-Prince",
        "Cuba Standard Time" => "America/Havana",
        "US Eastern Standard Time" => "America/Indianapolis",
        "Turks And Caicos Standard Time" => "America/Grand_Turk",
        "Paraguay Standard Time" => "America/Asuncion",
        "Atlantic Standard Time" => "America/Halifax",
        "Venezuela Standard Time" => "America/Caracas",
        "Central Brazilian Standard Time" => "America/Cuiaba",
        "SA Western Standard Time" => "America/La_Paz",
        "Pacific SA Standard Time" => "America/Santiago",
        "Newfoundland Standard Time" => "America/St_Johns",
        "Tocantins Standard Time" => "America/Araguaina",
        "E. South America Standard Time" => "America/Sao_Paulo",
        "SA Eastern Standard Time" => "America/Cayenne",
        "Argentina Standard Time" => "America/Buenos_Aires",
        "Greenland Standard Time" => "America/Godthab",
        "Montevideo Standard Time" => "America/Montevideo",
        "Magallanes Standard Time" => "America/Punta_Arenas",
        "Saint Pierre Standard Time" => "America/Miquelon",
        "Bahia Standard Time" => "America/Bahia",
        "UTC-02" => "Etc/GMT+2",
        "Azores Standard Time" => "Atlantic/Azores",
        "Cape Verde Standard Time" => "Atlantic/Cape_Verde",
        "UTC" => "UTC",
        "GMT Standard Time" => "Europe/London",
        "Greenwich Standard Time" => "Atlantic/Reykjavik",
        "Sao Tome Standard Time" => "Africa/Sao_Tome",
        "Morocco Standard Time" => "Africa/Casablanca",
        "W. Europe Standard Time" => "Europe/Berlin",
        "Central Europe Standard Time" => "Europe/Budapest",
        "Romance Standard Time" => "Europe/Paris",
        "Central European Standard Time" => "Europe/Warsaw",
        "W. Central Africa Standard Time" => "Africa/Lagos",
        "GTB Standard Time" => "Europe/Bucharest",
        "Middle East Standard Time" => "Asia/Beirut",
        "Egypt Standard Time" => "Africa/Cairo",
        "E. Europe Standard Time" => "Europe/Chisinau",
        "Syria Standard Time" => "Asia/Damascus",
        "West Bank Standard Time" => "Asia/Hebron",
        "South Africa Standard Time" => "Africa/Johannesburg",
        "FLE Standard Time" => "Europe/Kiev",
        "Israel Standard Time" => "Asia/Jerusalem",
        "South Sudan Standard Time" => "Africa/Juba",
        "Kaliningrad Standard Time" => "Europe/Kaliningrad",
        "Sudan Standard Time" => "Africa/Khartoum",
        "Libya Standard Time" => "Africa/Tripoli",
        "Namibia Standard Time" => "Africa/Windhoek",
        "Jordan Standard Time" => "Asia/Amman",
        "Arabic Standard Time" => "Asia/Baghdad",
        "Turkey Standard Time" => "Europe/Istanbul",
        "Arab Standard Time" => "Asia/Riyadh",
        "Belarus Standard Time" => "Europe/Minsk",
        "Russian Standard Time" => "Europe/Moscow",
        "E. Africa Standard Time" => "Africa/Nairobi",
        "Volgograd Standard Time" => "Europe/Volgograd",
        "Iran Standard Time" => "Asia/Tehran",
        "Arabian Standard Time" => "Asia/Dubai",
        "Astrakhan Standard Time" => "Europe/Astrakhan",
        "Azerbaijan Standard Time" => "Asia/Baku",
        "Russia Time Zone 3" => "Europe/Samara",
        "Mauritius Standard Time" => "Indian/Mauritius",
        "Saratov Standard Time" => "Europe/Saratov",
        "Georgian Standard Time" => "Asia/Tbilisi",
        "Caucasus Standard Time" => "Asia/Yerevan",
        "Afghanistan Standard Time" => "Asia/Kabul",
        "West Asia Standard Time" => "Asia/Tashkent",
        "Ekaterinburg Standard Time" => "Asia/Yekaterinburg",
        "Pakistan Standard Time" => "Asia/Karachi",
        "Qyzylorda Standard Time" => "Asia/Qyzylorda",
        "India Standard Time" => "Asia/Calcutta",
        "Sri Lanka Standard Time" => "Asia/Colombo",
        "Nepal Standard Time" => "Asia/Katmandu",
        "Central Asia Standard Time" => "Asia/Almaty",
        "Bangladesh Standard Time" => "Asia/Dhaka",
        "Omsk Standard Time" => "Asia/Omsk",
        "Myanmar Standard Time" => "Asia/Rangoon",
        "SE Asia Standard Time" => "Asia/Bangkok",
        "Altai Standard Time" => "Asia/Barnaul",
        "W. Mongolia Standard Time" => "Asia/Hovd",
        "North Asia Standard Time" => "Asia/Krasnoyarsk",
        "N. Central Asia Standard Time" => "Asia/Novosibirsk",
        "Tomsk Standard Time" => "Asia/Tomsk",
        "China Standard Time" => "Asia/Shanghai",
        "North Asia East Standard Time" => "Asia/Irkutsk",
        "Singapore Standard Time" => "Asia/Singapore",
        "W. Australia Standard Time" => "Australia/Perth",
        "Taipei Standard Time" => "Asia/Taipei",
        "Ulaanbaatar Standard Time" => "Asia/Ulaanbaatar",
        "Aus Central W. Standard Time" => "Australia/Eucla",
        "Transbaikal Standard Time" => "Asia/Chita",
        "Tokyo Standard Time" => "Asia/Tokyo",
        "North Korea Standard Time" => "Asia/Pyongyang",
        "Korea Standard Time" => "Asia/Seoul",
        "Yakutsk Standard Time" => "Asia/Yakutsk",
        "Cen. Australia Standard Time" => "Australia/Adelaide",
        "AUS Central Standard Time" => "Australia/Darwin",
        "E. Australia Standard Time" => "Australia/Brisbane",
        "AUS Eastern Standard Time" => "Australia/Sydney",
        "West Pacific Standard Time" => "Pacific/Port_Moresby",
        "Tasmania Standard Time" => "Australia/Hobart",
        "Vladivostok Standard Time" => "Asia/Vladivostok",
        "Lord Howe Standard Time" => "Australia/Lord_Howe",
        "Bougainville Standard Time" => "Pacific/Bougainville",
        "Russia Time Zone 10" => "Asia/Srednekolymsk",
        "Magadan Standard Time" => "Asia/Magadan",
        "Norfolk Standard Time" => "Pacific/Norfolk",
        "Sakhalin Standard Time" => "Asia/Sakhalin",
        "Central Pacific Standard Time" => "Pacific/Guadalcanal",
        "Russia Time Zone 11" => "Asia/Kamchatka",
        "New Zealand Standard Time" => "Pacific/Auckland",
        "UTC+12" => "Etc/GMT-12",
        "Fiji Standard Time" => "Pacific/Fiji",
        "Chatham Islands Standard Time" => "Pacific/Chatham",
        "UTC+13" => "Etc/GMT-13",
        "Tonga Standard Time" => "Pacific/Tongatapu",
        "Samoa Standard Time" => "Pacific/Apia",
        "Line Islands Standard Time" => "Pacific/Kiritimati",
        _ => return None,
    })
}

fn event_duration(event: &icalendar::Event, start_utc: DateTime<Utc>) -> Option<chrono::Duration> {
    if let Some(end_prop) = event.get_end() {
        let end_utc = date_time_to_utc(&end_prop)?;
        return Some(end_utc.signed_duration_since(start_utc));
    }
    event
        .property_value("DURATION")
        .and_then(parse_ical_duration)
}

/// Parses a positive RFC 5545 `DURATION` value such as `PT30M`, `PT1H15M`, `P1D`, or `P1W`.
fn parse_ical_duration(raw: &str) -> Option<chrono::Duration> {
    let rest = raw.trim().strip_prefix('+').unwrap_or(raw.trim());
    let rest = rest.strip_prefix('P')?;
    if rest.is_empty() {
        return None;
    }
    let mut total_secs: i64 = 0;
    let mut in_time = false;
    let mut num = String::new();
    for ch in rest.chars() {
        if ch == 'T' {
            if !num.is_empty() || in_time {
                return None;
            }
            in_time = true;
            continue;
        }
        if ch.is_ascii_digit() {
            num.push(ch);
            continue;
        }
        let value: i64 = num.parse().ok()?;
        num.clear();
        let factor = match (in_time, ch) {
            (false, 'W') => 7 * 86_400,
            (false, 'D') => 86_400,
            (true, 'H') => 3_600,
            (true, 'M') => 60,
            (true, 'S') => 1,
            _ => return None,
        };
        total_secs = total_secs.checked_add(value.checked_mul(factor)?)?;
    }
    if !num.is_empty() {
        return None;
    }
    chrono::Duration::try_seconds(total_secs)
}

fn read_file_limited(path: &Path) -> Result<(String, Option<SystemTime>), CalendarError> {
    let file = File::open(path).map_err(|error| CalendarError::Io(error.to_string()))?;
    let modified = file.metadata().and_then(|meta| meta.modified()).ok();
    let mut bytes = Vec::new();
    let limit = (MAX_BYTES + 1) as u64;
    file.take(limit)
        .read_to_end(&mut bytes)
        .map_err(|error| CalendarError::Io(error.to_string()))?;
    if bytes.len() > MAX_BYTES {
        return Err(CalendarError::TooLarge);
    }
    let text = String::from_utf8(bytes).map_err(|_| CalendarError::Parse)?;
    Ok((text, modified))
}

enum FetchOutcome {
    NotModified,
    Updated {
        body: String,
        etag: Option<String>,
        last_modified: Option<String>,
    },
}

fn fetch_url(
    url: &str,
    etag: Option<&str>,
    last_modified: Option<&str>,
    stop: &AtomicBool,
) -> Result<FetchOutcome, CalendarError> {
    let url = validate_url(url)?;
    let etag = etag.map(str::to_owned);
    let last_modified = last_modified.map(str::to_owned);
    unless_stopped(stop, move || {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(FETCH_TIMEOUT))
            .https_only(true)
            .http_status_as_error(false)
            .build()
            .new_agent();
        let mut request = agent.get(&url);
        if let Some(value) = etag.as_deref() {
            request = request.header("If-None-Match", value);
        }
        if let Some(value) = last_modified.as_deref() {
            request = request.header("If-Modified-Since", value);
        }
        let response = request.call().map_err(map_ureq_error)?;
        let status = response.status().as_u16();
        if status == 304 {
            return Ok(FetchOutcome::NotModified);
        }
        if !(200..=299).contains(&status) {
            let message = match status {
                401 | 403 => format!("the server refused the link (HTTP {status})"),
                404 => "the link was not found (HTTP 404)".into(),
                _ => format!("the server returned HTTP {status}"),
            };
            return Err(CalendarError::Network(message));
        }
        let next_etag = header_string(&response, "etag");
        let next_last_modified = header_string(&response, "last-modified");
        let body = response
            .into_body()
            .with_config()
            .limit(MAX_BYTES as u64)
            .read_to_string()
            .map_err(map_ureq_error)?;
        Ok(FetchOutcome::Updated {
            body,
            etag: next_etag,
            last_modified: next_last_modified,
        })
    })
}

fn header_string(response: &ureq::http::Response<ureq::Body>, name: &str) -> Option<String> {
    response
        .headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
}

/// Converts a `ureq` error into a message that never reveals the calendar URL.
#[expect(clippy::needless_pass_by_value, reason = "matches Result::map_err")]
fn map_ureq_error(error: ureq::Error) -> CalendarError {
    match error {
        ureq::Error::BodyExceedsLimit(_) => CalendarError::TooLarge,
        ureq::Error::Timeout(_) => CalendarError::Network("request timed out".into()),
        ureq::Error::HostNotFound => CalendarError::Network("could not find the server".into()),
        ureq::Error::ConnectionFailed => {
            CalendarError::Network("could not connect to the server".into())
        }
        ureq::Error::Tls(_) => CalendarError::Network("secure connection (TLS) failed".into()),
        ureq::Error::TooManyRedirects => CalendarError::Network("too many redirects".into()),
        ureq::Error::RequireHttpsOnly(_) => {
            CalendarError::Network("server redirected to a non-HTTPS link".into())
        }
        _ => CalendarError::Network("network request failed".into()),
    }
}

fn unless_stopped<T: Send + 'static>(
    stop: &AtomicBool,
    work: impl FnOnce() -> Result<T, CalendarError> + Send + 'static,
) -> Result<T, CalendarError> {
    let (done, result) = mpsc::channel();
    thread::Builder::new()
        .name("calendar-fetch".into())
        .spawn(move || {
            let _ = done.send(work());
        })
        .map_err(|error| CalendarError::Network(format!("could not start a thread: {error}")))?;
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err(CalendarError::Cancelled);
        }
        match result.recv_timeout(Duration::from_millis(100)) {
            Ok(outcome) => return outcome,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(CalendarError::Network(
                    "the request stopped unexpectedly".into(),
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(year: i32, month: u32, day: u32, hour: u32, min: u32) -> SystemTime {
        Utc.with_ymd_and_hms(year, month, day, hour, min, 0)
            .single()
            .unwrap()
            .into()
    }

    #[test]
    fn debug_redacts_subscription_url() {
        let secret = "https://calendar.example.com/private/super-secret-token.ics";
        let source = CalendarSource::Url(secret.into());
        let formatted = format!("{source:?}");
        assert!(!formatted.contains("super-secret-token"));
        assert!(!formatted.contains("example.com"));
        assert_eq!(formatted, "Url([redacted])");
    }

    #[test]
    fn validate_url_requires_https_and_host() {
        assert_eq!(
            validate_url("  HTTPS://example.com/a/b.ics?x=1 ").unwrap(),
            "https://example.com/a/b.ics?x=1"
        );
        assert!(validate_url("").is_err());
        assert!(validate_url("http://example.com/a.ics").is_err());
        assert!(validate_url("https://").is_err());
        assert!(validate_url("https://user:pass@example.com/a.ics").is_err());
        assert!(validate_url("https://example.com/has space.ics").is_err());
        assert_eq!(
            url_host("https://calendar.google.com:443/calendar/ical/secret/basic.ics").as_deref(),
            Some("calendar.google.com")
        );
    }

    #[test]
    fn matches_single_event_and_skips_all_day_and_cancelled() {
        let ics = "\
BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
PRODID:-//Test//Test//EN\r\n\
BEGIN:VEVENT\r\n\
UID:all-day@example.com\r\n\
DTSTART;VALUE=DATE:20261123\r\n\
DTEND;VALUE=DATE:20261124\r\n\
SUMMARY:Out of office\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:cancelled@example.com\r\n\
DTSTART:20261123T140000Z\r\n\
DTEND:20261123T143000Z\r\n\
STATUS:CANCELLED\r\n\
SUMMARY:Cancelled sync\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:real@example.com\r\n\
DTSTART:20261123T140000Z\r\n\
DTEND:20261123T143000Z\r\n\
SUMMARY:Weekly Standup\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";

        let matched = match_ics(ics, utc(2026, 11, 23, 14, 2), utc(2026, 11, 23, 14, 28)).unwrap();
        assert_eq!(matched.as_deref(), Some("Weekly Standup"));
    }

    #[test]
    fn expands_recurring_event_with_timezone_and_exdate_and_override() {
        let ics = "\
BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
PRODID:-//Test//Test//EN\r\n\
BEGIN:VEVENT\r\n\
UID:standup@example.com\r\n\
DTSTART;TZID=America/New_York:20261102T090000\r\n\
DURATION:PT30M\r\n\
RRULE:FREQ=WEEKLY;COUNT=5\r\n\
EXDATE;TZID=America/New_York:20261109T090000\r\n\
SUMMARY:Team Standup\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:standup@example.com\r\n\
RECURRENCE-ID;TZID=America/New_York:20261116T090000\r\n\
DTSTART;TZID=America/New_York:20261116T100000\r\n\
DURATION:PT30M\r\n\
SUMMARY:Moved Standup\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";

        // 2026-11-02 is after US DST ends (EST = UTC-5), so 09:00 EST = 14:00 UTC.
        assert_eq!(
            match_ics(ics, utc(2026, 11, 2, 14, 0), utc(2026, 11, 2, 14, 25))
                .unwrap()
                .as_deref(),
            Some("Team Standup")
        );
        // 2026-11-09 is excluded by EXDATE.
        assert_eq!(
            match_ics(ics, utc(2026, 11, 9, 14, 0), utc(2026, 11, 9, 14, 25)).unwrap(),
            None
        );
        // 2026-11-16 was moved from 09:00 EST to 10:00 EST (15:00 UTC).
        assert_eq!(
            match_ics(ics, utc(2026, 11, 16, 14, 0), utc(2026, 11, 16, 14, 25)).unwrap(),
            None
        );
        assert_eq!(
            match_ics(ics, utc(2026, 11, 16, 15, 0), utc(2026, 11, 16, 15, 25))
                .unwrap()
                .as_deref(),
            Some("Moved Standup")
        );
        // 2026-11-23 is back at 09:00 EST (14:00 UTC).
        assert_eq!(
            match_ics(ics, utc(2026, 11, 23, 14, 0), utc(2026, 11, 23, 14, 25))
                .unwrap()
                .as_deref(),
            Some("Team Standup")
        );
    }

    #[test]
    fn ambiguous_overlap_returns_none_and_clear_winner_wins() {
        let events = vec![
            CalendarEvent {
                id: "a".into(),
                title: "Event A".into(),
                start: utc(2026, 11, 23, 14, 0),
                end: utc(2026, 11, 23, 14, 30),
                attendees: vec![],
            },
            CalendarEvent {
                id: "b".into(),
                title: "Event B".into(),
                start: utc(2026, 11, 23, 14, 0),
                end: utc(2026, 11, 23, 14, 30),
                attendees: vec![],
            },
        ];
        assert_eq!(
            best_match(&events, utc(2026, 11, 23, 14, 0), utc(2026, 11, 23, 14, 30)),
            None
        );

        let back_to_back = vec![
            CalendarEvent {
                id: "earlier".into(),
                title: "Earlier".into(),
                start: utc(2026, 11, 23, 13, 30),
                end: utc(2026, 11, 23, 14, 0),
                attendees: vec![],
            },
            CalendarEvent {
                id: "actual".into(),
                title: "Actual".into(),
                start: utc(2026, 11, 23, 14, 0),
                end: utc(2026, 11, 23, 14, 30),
                attendees: vec![],
            },
        ];
        // Joined 2 minutes early; Actual has 28 min overlap vs 2 min.
        assert_eq!(
            best_match(
                &back_to_back,
                utc(2026, 11, 23, 13, 58),
                utc(2026, 11, 23, 14, 28)
            )
            .as_deref(),
            Some("Actual")
        );
    }

    #[test]
    fn windows_and_prefixed_tzids_and_dst_fallback() {
        let ics = "\
BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
PRODID:-//Test//Test//EN\r\n\
BEGIN:VEVENT\r\n\
UID:win-single@example.com\r\n\
DTSTART;TZID=\"Eastern Standard Time\":20261123T090000\r\n\
DTEND;TZID=\"Eastern Standard Time\":20261123T093000\r\n\
SUMMARY:Outlook Single\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:win-rec@example.com\r\n\
DTSTART;TZID=Pacific Standard Time:20261116T100000\r\n\
DURATION:PT30M\r\n\
RRULE:FREQ=WEEKLY;COUNT=2\r\n\
SUMMARY:Outlook Weekly\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:moz@example.com\r\n\
DTSTART;TZID=/mozilla.org/20050126_1/America/New_York:20261123T110000\r\n\
DURATION:PT30M\r\n\
SUMMARY:Mozilla Prefixed\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:dst@example.com\r\n\
DTSTART;TZID=America/New_York:20261101T013000\r\n\
DURATION:PT30M\r\n\
SUMMARY:DST Fallback\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";

        // 09:00 EST = 14:00 UTC
        assert_eq!(
            match_ics(ics, utc(2026, 11, 23, 14, 0), utc(2026, 11, 23, 14, 30))
                .unwrap()
                .as_deref(),
            Some("Outlook Single")
        );
        // Second occurrence: 2026-11-23 10:00 PST = 18:00 UTC
        assert_eq!(
            match_ics(ics, utc(2026, 11, 23, 18, 0), utc(2026, 11, 23, 18, 30))
                .unwrap()
                .as_deref(),
            Some("Outlook Weekly")
        );
        // 11:00 EST = 16:00 UTC
        assert_eq!(
            match_ics(ics, utc(2026, 11, 23, 16, 0), utc(2026, 11, 23, 16, 30))
                .unwrap()
                .as_deref(),
            Some("Mozilla Prefixed")
        );
        // 2026-11-01 01:30 America/New_York is ambiguous; `.earliest()` picks EDT (UTC-4) = 05:30 UTC.
        assert_eq!(
            match_ics(ics, utc(2026, 11, 1, 5, 30), utc(2026, 11, 1, 6, 0))
                .unwrap()
                .as_deref(),
            Some("DST Fallback")
        );
    }

    #[test]
    fn huge_durations_do_not_panic() {
        assert_eq!(parse_ical_duration("PT9223372036854775807S"), None);
        assert_eq!(parse_ical_duration("P999999999999D"), None);
        // Fits in `chrono::Duration`, but overflows `DateTime<Utc>` addition.
        assert!(parse_ical_duration("P99999999999D").is_some());
        let ics = "\
BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
PRODID:-//Test//Test//EN\r\n\
BEGIN:VEVENT\r\n\
UID:huge@example.com\r\n\
DTSTART:20261123T140000Z\r\n\
DURATION:PT9223372036854775807S\r\n\
SUMMARY:Huge Duration\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:overflow@example.com\r\n\
DTSTART:20261123T140000Z\r\n\
DURATION:P99999999999D\r\n\
SUMMARY:Overflow Duration\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";
        assert_eq!(
            match_ics(ics, utc(2026, 11, 23, 14, 0), utc(2026, 11, 23, 15, 0)).unwrap(),
            None
        );
    }

    #[test]
    fn pathological_rrule_stops_within_budget_and_cancellation() {
        let ics = "\
BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
PRODID:-//Test//Test//EN\r\n\
BEGIN:VEVENT\r\n\
UID:secondly@example.com\r\n\
DTSTART:19900101T000000Z\r\n\
DURATION:PT1M\r\n\
RRULE:FREQ=SECONDLY\r\n\
SUMMARY:Too Frequent\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";
        let calendar = parse_calendar(ics).unwrap();
        let stop = AtomicBool::new(false);
        let started = Instant::now();
        let events = expand_events(
            &calendar,
            utc(2026, 11, 23, 14, 0),
            utc(2026, 11, 23, 15, 0),
            &stop,
        )
        .unwrap();
        assert!(events.is_empty());
        assert!(started.elapsed() < Duration::from_secs(5));

        let cancelled = AtomicBool::new(true);
        let err = expand_events(
            &calendar,
            utc(2026, 11, 23, 14, 0),
            utc(2026, 11, 23, 15, 0),
            &cancelled,
        )
        .unwrap_err();
        assert_eq!(err, CalendarError::Cancelled);
    }

    #[test]
    fn parse_error_never_leaks_source_text() {
        let secret = "https://example.com/private/do-not-leak-token.ics";
        let bad = format!("<html><body>Error fetching {secret}</body></html>");
        let err = parse_calendar(&bad).unwrap_err();
        assert_eq!(err, CalendarError::Parse);
        assert!(!err.to_string().contains("do-not-leak"));
        assert!(!format!("{err:?}").contains("do-not-leak"));
    }

    fn event(id: &str, start: SystemTime, end: SystemTime) -> CalendarEvent {
        CalendarEvent {
            id: id.into(),
            title: "Same title".into(),
            start,
            end,
            attendees: vec![],
        }
    }

    #[test]
    fn a_recording_start_joins_only_a_sole_event() {
        let one = vec![event(
            "a",
            utc(2026, 11, 23, 14, 0),
            utc(2026, 11, 23, 14, 30),
        )];
        let id = |e: Option<&CalendarEvent>| e.map(|e| e.id.clone());
        // Five minutes early still counts; six does not.
        assert_eq!(
            id(sole_event_at(&one, utc(2026, 11, 23, 13, 55))),
            Some("a".into())
        );
        assert_eq!(id(sole_event_at(&one, utc(2026, 11, 23, 13, 54))), None);
        assert_eq!(
            id(sole_event_at(&one, utc(2026, 11, 23, 14, 29))),
            Some("a".into())
        );
        assert_eq!(id(sole_event_at(&one, utc(2026, 11, 23, 14, 30))), None);
        // Two occurrences on at once, even with one title: no guess.
        let two = vec![
            one[0].clone(),
            event("b", utc(2026, 11, 23, 14, 0), utc(2026, 11, 23, 15, 0)),
        ];
        assert_eq!(id(sole_event_at(&two, utc(2026, 11, 23, 14, 10))), None);
    }

    #[test]
    fn a_finished_recording_joins_the_sole_event_covering_half_of_it() {
        let events = vec![
            event("early", utc(2026, 11, 23, 13, 30), utc(2026, 11, 23, 14, 0)),
            event("main", utc(2026, 11, 23, 14, 0), utc(2026, 11, 23, 14, 30)),
        ];
        let found = sole_event_over(
            &events,
            utc(2026, 11, 23, 13, 58),
            utc(2026, 11, 23, 14, 30),
        );
        assert_eq!(found.map(|e| e.id.as_str()), Some("main"));
        // Half in each: no guess.
        let found = sole_event_over(
            &events,
            utc(2026, 11, 23, 13, 45),
            utc(2026, 11, 23, 14, 15),
        );
        assert_eq!(found, None);
    }

    #[test]
    fn an_occurrence_is_found_by_its_id_with_its_attendees() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cal.ics");
        let ics = "\
BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
PRODID:-//Test//Test//EN\r\n\
BEGIN:VEVENT\r\n\
UID:weekly@example.com\r\n\
DTSTART:20261123T140000Z\r\n\
DTEND:20261123T143000Z\r\n\
RRULE:FREQ=WEEKLY;COUNT=3\r\n\
SUMMARY:Planning\r\n\
ORGANIZER;CN=Ada Lovelace:mailto:ada@example.com\r\n\
ATTENDEE;CN=\"Bob, Jr.\":mailto:bob@example.com\r\n\
ATTENDEE:mailto:nameless@example.com\r\n\
ATTENDEE;CN=ada lovelace:mailto:ada@example.com\r\n\
ATTENDEE;CN=carol@example.com:mailto:carol@example.com\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
DTSTART:20261130T140000Z\r\n\
DTEND:20261130T143000Z\r\n\
SUMMARY:No uid: here\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";
        fs::write(&path, ics).unwrap();
        let stop = AtomicBool::new(false);
        let mut cache = CalendarCache::new(CalendarSource::File(path));
        let second = utc(2026, 11, 30, 14, 0);
        let ms = DateTime::<Utc>::from(second).timestamp_millis();

        let id = format!("weekly@example.com@{ms}");
        let found = cache
            .find_event(&Find::Id(id.clone()), &stop)
            .unwrap()
            .unwrap();
        assert_eq!(found.id, id);
        assert_eq!(found.start, second);
        assert_eq!(
            found.attendees,
            vec!["Ada Lovelace".to_owned(), "Bob, Jr.".to_owned()]
        );

        let bare = format!("ev@{ms}:No uid: here");
        assert_eq!(
            cache
                .find_event(&Find::Id(bare.clone()), &stop)
                .unwrap()
                .unwrap()
                .id,
            bare
        );
        assert_eq!(
            cache
                .find_event(&Find::Id("weekly@example.com@1".into()), &stop)
                .unwrap(),
            None
        );
        // Both events are on at once, so a start then matches neither.
        assert_eq!(cache.find_event(&Find::At(second), &stop).unwrap(), None);
        let first = cache
            .find_event(&Find::At(utc(2026, 11, 23, 13, 57)), &stop)
            .unwrap();
        assert_eq!(first.map(|e| e.start), Some(utc(2026, 11, 23, 14, 0)));
    }

    #[test]
    fn cache_falls_back_to_stale_on_delete_and_clears_on_source_change() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cal.ics");
        let ics = "\
BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
PRODID:-//Test//Test//EN\r\n\
BEGIN:VEVENT\r\n\
UID:one@example.com\r\n\
DTSTART:20261123T140000Z\r\n\
DTEND:20261123T143000Z\r\n\
SUMMARY:Cached Meeting\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";
        fs::write(&path, ics).unwrap();
        let stop = AtomicBool::new(false);
        let mut cache = CalendarCache::new(CalendarSource::File(path.clone()));

        let listing = cache
            .list_events(utc(2026, 11, 23, 0, 0), utc(2026, 11, 24, 0, 0), &stop)
            .unwrap();
        assert_eq!(listing.events.len(), 1);
        assert_eq!(listing.error, None);
        assert_eq!(cache.take_update(), Some(CalendarUpdate::Refreshed(1)));

        // Delete file: both list_events and match_meeting fall back to stale cache.
        fs::remove_file(&path).unwrap();
        let stale = cache
            .list_events(utc(2026, 11, 23, 0, 0), utc(2026, 11, 24, 0, 0), &stop)
            .unwrap();
        assert_eq!(stale.events.len(), 1);
        assert!(stale.error.is_some());
        assert!(matches!(
            cache.take_update(),
            Some(CalendarUpdate::Failed(_))
        ));

        let matched = cache
            .match_meeting(utc(2026, 11, 23, 14, 0), utc(2026, 11, 23, 14, 30), &stop)
            .unwrap();
        assert_eq!(matched.as_deref(), Some("Cached Meeting"));
        // Backoff avoided a second refresh attempt.
        assert_eq!(cache.take_update(), None);

        // Changing source drops the cached feed.
        cache.set_source(CalendarSource::Off);
        let empty = cache
            .list_events(utc(2026, 11, 23, 0, 0), utc(2026, 11, 24, 0, 0), &stop)
            .unwrap();
        assert!(empty.events.is_empty());
    }

    #[test]
    fn cancelled_recurrence_override_and_tie_threshold() {
        let ics = "\
BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
PRODID:-//Test//Test//EN\r\n\
BEGIN:VEVENT\r\n\
UID:series@example.com\r\n\
DTSTART:20261102T100000Z\r\n\
DURATION:PT30M\r\n\
RRULE:FREQ=WEEKLY;COUNT=2\r\n\
SUMMARY:Weekly Sync\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:series@example.com\r\n\
RECURRENCE-ID:20261109T100000Z\r\n\
DTSTART:20261109T100000Z\r\n\
DURATION:PT30M\r\n\
STATUS:CANCELLED\r\n\
SUMMARY:Weekly Sync\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";
        assert_eq!(
            match_ics(ics, utc(2026, 11, 9, 10, 0), utc(2026, 11, 9, 10, 30)).unwrap(),
            None
        );

        // Exactly 80% (80 min vs 100 min) -> ambiguous (None).
        let base = utc(2026, 11, 23, 10, 0);
        let tie = vec![
            CalendarEvent {
                id: "a".into(),
                title: "A".into(),
                start: base,
                end: base + Duration::from_mins(100),
                attendees: vec![],
            },
            CalendarEvent {
                id: "b".into(),
                title: "B".into(),
                start: base,
                end: base + Duration::from_mins(80),
                attendees: vec![],
            },
        ];
        assert_eq!(
            best_match(&tie, base, base + Duration::from_mins(100)),
            None
        );

        // 79% (79 min vs 100 min) -> clear winner.
        let clear = vec![
            tie[0].clone(),
            CalendarEvent {
                id: "b".into(),
                title: "B".into(),
                start: base,
                end: base + Duration::from_mins(79),
                attendees: vec![],
            },
        ];
        assert_eq!(
            best_match(&clear, base, base + Duration::from_mins(100)).as_deref(),
            Some("A")
        );

        // Duplicate identical titles -> winner returned even on 100% tie.
        let dup = vec![
            tie[0].clone(),
            CalendarEvent {
                id: "a2".into(),
                title: "A".into(),
                start: base,
                end: base + Duration::from_mins(100),
                attendees: vec![],
            },
        ];
        assert_eq!(
            best_match(&dup, base, base + Duration::from_mins(100)).as_deref(),
            Some("A")
        );
    }
}
