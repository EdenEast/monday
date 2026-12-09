//! Dictation as the UI drives it: what the dictate key does, and what
//! the overlay says. The engine turns speech into text; the shell pastes it.
//!
//! Hold the key to talk and let go to paste. A short tap instead leaves the
//! microphone open, hands-free, until the key is pressed again. Where Monday
//! cannot see the key go up (Wayland), `monday dictate` only toggles.
//! Escape, the overlay's ✕ and `monday cancel` stop and paste nothing.
//!
//! The last few dictations are kept, as text in memory only, so one whose
//! paste failed can still be copied, or pasted again with Paste last.

use std::collections::VecDeque;
use std::time::{Duration, Instant, SystemTime};

use monday_core::Command;
use monday_core::dictation::{DictationError, DictationEvent};
use serde::Serialize;
use ts_rs::TS;

/// A press shorter than this is a tap, which talks hands-free.
pub const TAP: Duration = Duration::from_millis(300);

/// How long a finished pill stays.
const DONE_FOR: Duration = Duration::from_secs(5);
/// How long a pill stays that says the text was not pasted. The text is on
/// the clipboard, so the user has time to read where it went.
const NOT_PASTED_FOR: Duration = Duration::from_secs(10);
/// How long the pill stays after a cancel.
const CANCELLED_FOR: Duration = Duration::from_secs(2);

/// How many dictations are kept.
pub const RECENT: usize = 10;

/// How the microphone closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    /// The key is held down since then; letting go pastes.
    Held(Instant),
    /// Pressing the key again pastes.
    HandsFree,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Listening {
        hold: Hold,
        /// The speech model is loading; speech is kept meanwhile.
        loading: bool,
    },
    Transcribing,
    /// The text is on its way into the app.
    Pasting,
    /// Cancelled here, and waiting for the engine to end that dictation.
    /// Every start ends in one `Done`, `Cancelled` or `Failed`; until it
    /// comes, the key does nothing, so it cannot end a newer dictation.
    Cancelling,
}

/// What the overlay shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "../../src/bindings.ts")]
pub enum Pill {
    #[serde(rename_all = "camelCase")]
    Listening {
        hands_free: bool,
        loading: bool,
    },
    Transcribing,
    /// S1-mini is tidying the text.
    Cleaning,
    Pasted {
        words: u32,
    },
    /// Left on the clipboard, as the settings ask.
    Copied,
    /// Windows kept Monday from pasting into an app run as administrator.
    /// The text is on the clipboard.
    Blocked,
    /// No typing tool is installed (Wayland). The text is on the clipboard.
    NoPasteTool,
    /// The keys could not be sent: the desktop refused them. The text is on
    /// the clipboard.
    NotPasted,
    /// Keys were still held, which would have turned the paste into
    /// another shortcut. The text is on the clipboard.
    KeysHeld,
    /// The clipboard could not be used, so nothing was pasted.
    NoClipboard,
    /// The microphone heard no speech.
    Silence,
    NoMic,
    /// Transcription failed. Nothing was kept.
    Failed,
    Cancelled,
    ModelsMissing,
    MeetingRecording,
}

impl Pill {
    /// Shown even with the overlay off: they say where the text went, or
    /// why there is none.
    pub fn is_problem(self) -> bool {
        !matches!(
            self,
            Self::Listening { .. }
                | Self::Transcribing
                | Self::Cleaning
                | Self::Pasted { .. }
                | Self::Copied
                | Self::Cancelled
        )
    }

    /// How long it stays. `None` stays until the dictation moves on.
    pub fn lasts(self) -> Option<Duration> {
        match self {
            Self::Listening { .. } | Self::Transcribing | Self::Cleaning => None,
            Self::Cancelled => Some(CANCELLED_FOR),
            Self::Blocked | Self::NoPasteTool | Self::NotPasted | Self::KeysHeld => {
                Some(NOT_PASTED_FOR)
            }
            Self::Pasted { .. }
            | Self::Copied
            | Self::Silence
            | Self::NoMic
            | Self::Failed
            | Self::ModelsMissing
            | Self::MeetingRecording
            | Self::NoClipboard => Some(DONE_FOR),
        }
    }
}

/// How pasting went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/bindings.ts")]
pub enum Pasted {
    /// The paste keys were sent. Whether the app took them, Monday cannot
    /// tell.
    Sent,
    Copied,
    /// Windows refused to send keys to an elevated app.
    #[cfg_attr(
        not(any(windows, test)),
        expect(dead_code, reason = "only Windows checks elevated apps")
    )]
    Blocked,
    /// No typing tool to press the keys (Wayland).
    #[cfg_attr(windows, expect(dead_code, reason = "Windows presses keys itself"))]
    NoTool,
    Refused,
    /// Keys were still held; the text was left on the clipboard.
    #[cfg_attr(
        not(windows),
        expect(dead_code, reason = "only Windows waits for keys")
    )]
    KeysHeld,
    NoClipboard,
}

/// A dictation's text, kept to copy or paste again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/bindings.ts")]
pub struct Dictated {
    pub id: u32,
    /// When the text was ready, since 1970, UTC.
    #[ts(type = "number")]
    pub at: u64,
    pub text: String,
    /// How its last paste went. `null` while it is being pasted.
    pub pasted: Option<Pasted>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dictation {
    pub phase: Phase,
    /// `None` hides the overlay.
    pub pill: Option<Pill>,
    /// Grows with every pill, so a timer hides only the one it was set for.
    pub pill_seq: u32,
    /// The words of the text being pasted, for the pill after.
    words: u32,
    /// Newest first, at most [`RECENT`]. The one being pasted is first.
    pub recent: VecDeque<Dictated>,
    next_id: u32,
}

impl Default for Dictation {
    fn default() -> Self {
        Self {
            phase: Phase::Idle,
            pill: None,
            pill_seq: 0,
            words: 0,
            recent: VecDeque::new(),
            next_id: 1,
        }
    }
}

impl Dictation {
    /// The microphone is open, or the text is on its way.
    pub fn is_active(&self) -> bool {
        !matches!(self.phase, Phase::Idle | Phase::Cancelling)
    }

    /// Escape would cancel it.
    pub fn can_cancel(&self) -> bool {
        matches!(self.phase, Phase::Listening { .. } | Phase::Transcribing)
    }

    /// The dictate key went down.
    pub fn press(&mut self, now: Instant) -> Option<Command> {
        match self.phase {
            Phase::Idle => Some(self.start(Hold::Held(now))),
            Phase::Listening {
                hold: Hold::HandsFree,
                ..
            } => Some(self.stop()),
            // A held key cannot go down again; the text is already coming.
            Phase::Listening {
                hold: Hold::Held(_),
                ..
            }
            | Phase::Transcribing
            | Phase::Pasting
            | Phase::Cancelling => None,
        }
    }

    /// The dictate key came up. A tap talks hands-free.
    pub fn release(&mut self, now: Instant) -> Option<Command> {
        let Phase::Listening {
            hold: Hold::Held(since),
            loading,
        } = self.phase
        else {
            return None;
        };
        if now.saturating_duration_since(since) < TAP {
            self.listen(Hold::HandsFree, loading);
            None
        } else {
            Some(self.stop())
        }
    }

    /// Starts or finishes a hands-free dictation, as `monday dictate` does.
    pub fn toggle(&mut self) -> Option<Command> {
        match self.phase {
            Phase::Idle => Some(self.start(Hold::HandsFree)),
            Phase::Listening { .. } => Some(self.stop()),
            Phase::Transcribing | Phase::Pasting | Phase::Cancelling => None,
        }
    }

    /// Stops and pastes nothing. Too late once pasting has begun.
    pub fn cancel(&mut self) -> Option<Command> {
        match self.phase {
            Phase::Listening { .. } | Phase::Transcribing => {
                self.phase = Phase::Cancelling;
                self.show(Some(Pill::Cancelled));
                Some(Command::CancelDictation)
            }
            Phase::Idle | Phase::Pasting | Phase::Cancelling => None,
        }
    }

    fn start(&mut self, hold: Hold) -> Command {
        self.listen(hold, false);
        Command::StartDictation
    }

    fn stop(&mut self) -> Command {
        self.phase = Phase::Transcribing;
        self.show(Some(Pill::Transcribing));
        Command::StopDictation
    }

    fn listen(&mut self, hold: Hold, loading: bool) {
        self.phase = Phase::Listening { hold, loading };
        self.show(Some(Pill::Listening {
            hands_free: hold == Hold::HandsFree,
            loading,
        }));
    }

    /// Follows the engine. Returns the text to paste, once there is some.
    pub fn apply(&mut self, event: &DictationEvent) -> Option<String> {
        match event {
            DictationEvent::Listening { loading } => {
                if let Phase::Listening { hold, .. } = self.phase {
                    self.listen(hold, *loading);
                }
            }
            DictationEvent::Transcribing => {
                if matches!(self.phase, Phase::Listening { .. }) {
                    self.phase = Phase::Transcribing;
                    self.show(Some(Pill::Transcribing));
                }
            }
            DictationEvent::Cleaning => {
                if self.phase == Phase::Transcribing {
                    self.show(Some(Pill::Cleaning));
                }
            }
            DictationEvent::Level(_) => {}
            // The end of a dictation cancelled here. Its text is dropped.
            DictationEvent::Done { .. } | DictationEvent::Cancelled | DictationEvent::Failed(_)
                if self.phase == Phase::Cancelling =>
            {
                self.phase = Phase::Idle;
            }
            // No dictation is waiting for an end.
            DictationEvent::Done { .. } | DictationEvent::Cancelled | DictationEvent::Failed(_)
                if !self.can_cancel() => {}
            DictationEvent::Done { text } => {
                let text = text.trim();
                if text.is_empty() {
                    self.end(Pill::Silence);
                } else {
                    self.keep(text.to_owned());
                    return Some(self.pasting());
                }
            }
            // The engine cancelled it: a recording started.
            DictationEvent::Cancelled => self.end(Pill::Cancelled),
            DictationEvent::Failed(error) => self.end(match error {
                DictationError::MeetingRecording => Pill::MeetingRecording,
                DictationError::ModelsMissing => Pill::ModelsMissing,
                DictationError::NoMic(_) => Pill::NoMic,
                DictationError::Transcription(_) => Pill::Failed,
            }),
        }
        None
    }

    /// Pastes the newest dictation again. Returns its text, unless there
    /// is none or a dictation is under way.
    pub fn paste_last(&mut self) -> Option<String> {
        if self.phase != Phase::Idle || self.recent.is_empty() {
            return None;
        }
        if let Some(last) = self.recent.front_mut() {
            last.pasted = None;
        }
        Some(self.pasting())
    }

    /// The newest dictation's text.
    pub fn last(&self) -> Option<&str> {
        self.recent.front().map(|last| last.text.as_str())
    }

    /// Forgets every dictation, except one being pasted.
    pub fn clear(&mut self) {
        let keep = usize::from(self.phase == Phase::Pasting);
        self.recent.truncate(keep);
    }

    fn keep(&mut self, text: String) {
        let at = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |since| {
                u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
            });
        self.recent.push_front(Dictated {
            id: self.next_id,
            at,
            text,
            pasted: None,
        });
        self.recent.truncate(RECENT);
        self.next_id += 1;
    }

    /// Starts pasting the newest dictation, and returns its text.
    fn pasting(&mut self) -> String {
        let text = self.last().unwrap_or_default().to_owned();
        self.phase = Phase::Pasting;
        self.words = u32::try_from(text.split_whitespace().count()).unwrap_or(u32::MAX);
        text
    }

    /// The text was pasted, or why not.
    pub fn pasted(&mut self, outcome: Pasted) {
        if self.phase == Phase::Pasting
            && let Some(last) = self.recent.front_mut()
        {
            last.pasted = Some(outcome);
        }
        self.end(match outcome {
            Pasted::Sent => Pill::Pasted { words: self.words },
            Pasted::Copied => Pill::Copied,
            Pasted::Blocked => Pill::Blocked,
            Pasted::NoTool => Pill::NoPasteTool,
            Pasted::Refused => Pill::NotPasted,
            Pasted::KeysHeld => Pill::KeysHeld,
            Pasted::NoClipboard => Pill::NoClipboard,
        });
    }

    /// Hides the pill numbered `seq`, if it is still the one shown.
    pub fn expire(&mut self, seq: u32) {
        if self.pill_seq == seq {
            self.show(None);
        }
    }

    fn end(&mut self, pill: Pill) {
        self.phase = Phase::Idle;
        self.show(Some(pill));
    }

    fn show(&mut self, pill: Option<Pill>) {
        if self.pill != pill {
            self.pill = pill;
            self.pill_seq += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn later(ms: u64) -> Instant {
        Instant::now() + Duration::from_millis(ms)
    }

    #[test]
    fn holding_the_key_talks_until_it_is_let_go() {
        let mut d = Dictation::default();
        let now = Instant::now();
        assert_eq!(d.press(now), Some(Command::StartDictation));
        assert_eq!(
            d.pill,
            Some(Pill::Listening {
                hands_free: false,
                loading: false
            })
        );
        assert_eq!(d.release(now + TAP * 3), Some(Command::StopDictation));
        assert_eq!(d.phase, Phase::Transcribing);
        assert_eq!(
            d.apply(&DictationEvent::Done {
                text: " Book the flights to Lisbon. ".into()
            }),
            Some("Book the flights to Lisbon.".into())
        );
        assert_eq!(d.phase, Phase::Pasting);
        // Another press waits for the paste.
        assert_eq!(d.press(later(0)), None);
        d.pasted(Pasted::Sent);
        assert_eq!(d.pill, Some(Pill::Pasted { words: 5 }));
        assert!(!d.is_active());
    }

    #[test]
    fn a_tap_or_toggle_talks_hands_free_until_stopped() {
        let mut d = Dictation::default();
        let now = Instant::now();
        d.press(now);
        assert_eq!(d.release(now + TAP / 2), None);
        assert_eq!(
            d.pill,
            Some(Pill::Listening {
                hands_free: true,
                loading: false
            })
        );
        // The model finishing its load keeps it hands-free.
        d.apply(&DictationEvent::Listening { loading: false });
        assert!(matches!(
            d.phase,
            Phase::Listening {
                hold: Hold::HandsFree,
                ..
            }
        ));
        assert_eq!(d.release(later(5_000)), None);
        assert_eq!(d.press(later(9_000)), Some(Command::StopDictation));

        let mut t = Dictation::default();
        assert_eq!(t.toggle(), Some(Command::StartDictation));
        assert!(matches!(
            t.pill,
            Some(Pill::Listening {
                hands_free: true,
                ..
            })
        ));
        assert_eq!(t.toggle(), Some(Command::StopDictation));
        assert_eq!(t.toggle(), None);
    }

    #[test]
    fn a_cancel_drops_late_text_and_leaves_the_next_dictation_alone() {
        let mut d = Dictation::default();
        d.press(Instant::now());
        assert_eq!(d.cancel(), Some(Command::CancelDictation));
        assert_eq!(d.pill, Some(Pill::Cancelled));
        // Until the engine ends that dictation, the key waits.
        assert_eq!(d.cancel(), None);
        assert_eq!(d.press(later(100)), None);
        assert_eq!(d.toggle(), None);
        assert!(!d.can_cancel());
        assert_eq!(
            d.apply(&DictationEvent::Done {
                text: "too late".into()
            }),
            None
        );
        assert_eq!(d.phase, Phase::Idle);
        assert_eq!(d.pill, Some(Pill::Cancelled));
        assert!(d.recent.is_empty());
        assert_eq!(d.toggle(), Some(Command::StartDictation));

        // Cancelling and restarting lets the next dictation run until cancelled.
        let mut next = Dictation::default();
        next.toggle();
        next.cancel();
        next.apply(&DictationEvent::Cancelled);
        assert_eq!(next.toggle(), Some(Command::StartDictation));
        next.apply(&DictationEvent::Listening { loading: false });
        assert!(next.can_cancel());
        next.apply(&DictationEvent::Cancelled);
        assert_eq!(next.phase, Phase::Idle);
        assert_eq!(next.pill, Some(Pill::Cancelled));

        // Stray end events while idle change nothing.
        let mut idle = Dictation::default();
        idle.apply(&DictationEvent::Cancelled);
        idle.apply(&DictationEvent::Failed(DictationError::NoMic(
            "gone".into(),
        )));
        assert_eq!(idle.pill, None);
    }

    #[test]
    fn nothing_heard_and_failures_paste_nothing() {
        let mut d = Dictation::default();
        d.toggle();
        assert_eq!(d.apply(&DictationEvent::Done { text: "  ".into() }), None);
        assert_eq!(d.pill, Some(Pill::Silence));
        d.toggle();
        d.apply(&DictationEvent::Failed(DictationError::MeetingRecording));
        assert_eq!(d.pill, Some(Pill::MeetingRecording));
        assert!(!d.is_active());
        assert!(Pill::MeetingRecording.is_problem());
        assert!(!Pill::Pasted { words: 1 }.is_problem());
    }

    #[test]
    fn recent_dictations_keep_the_newest_and_how_each_paste_went() {
        let mut d = Dictation::default();
        assert_eq!(d.paste_last(), None);
        for n in 0..=RECENT {
            d.toggle();
            d.toggle();
            d.apply(&DictationEvent::Done {
                text: format!("note {n}"),
            });
            assert_eq!(d.recent[0].pasted, None);
            d.pasted(if n == RECENT {
                Pasted::Blocked
            } else {
                Pasted::Sent
            });
        }
        assert_eq!(d.recent.len(), RECENT);
        assert_eq!(d.last(), Some(format!("note {RECENT}").as_str()));
        assert_eq!(d.recent[0].pasted, Some(Pasted::Blocked));
        assert_eq!(d.recent[1].pasted, Some(Pasted::Sent));
        assert_eq!(d.recent[RECENT - 1].text, "note 1");
        // Nothing heard keeps nothing.
        d.toggle();
        d.apply(&DictationEvent::Done { text: " ".into() });
        assert_eq!(d.recent.len(), RECENT);
    }

    #[test]
    fn paste_last_pastes_the_newest_again() {
        let mut d = Dictation::default();
        d.toggle();
        d.toggle();
        d.apply(&DictationEvent::Done {
            text: "kubectl rollout restart".into(),
        });
        d.pasted(Pasted::Blocked);
        assert_eq!(d.paste_last(), Some("kubectl rollout restart".into()));
        assert_eq!(d.phase, Phase::Pasting);
        assert_eq!(d.paste_last(), None);
        // A cancel cannot stop a paste.
        assert_eq!(d.cancel(), None);
        d.pasted(Pasted::Sent);
        assert_eq!(d.recent[0].pasted, Some(Pasted::Sent));
        assert_eq!(d.pill, Some(Pill::Pasted { words: 3 }));
        // Not while dictating.
        d.toggle();
        assert_eq!(d.paste_last(), None);
        d.cancel();
        d.clear();
        assert!(d.recent.is_empty());
        assert_eq!(d.paste_last(), None);
    }

    #[test]
    fn a_timer_hides_only_its_own_pill() {
        let mut d = Dictation::default();
        d.toggle();
        d.apply(&DictationEvent::Done { text: "hi".into() });
        d.pasted(Pasted::Blocked);
        let blocked = d.pill_seq;
        assert_eq!(Pill::Blocked.lasts(), Some(NOT_PASTED_FOR));
        d.toggle();
        d.expire(blocked);
        assert!(matches!(d.pill, Some(Pill::Listening { .. })));
        let listening = d.pill_seq;
        d.cancel();
        d.expire(listening);
        assert_eq!(d.pill, Some(Pill::Cancelled));
        d.expire(d.pill_seq);
        assert_eq!(d.pill, None);
    }
}
