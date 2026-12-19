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
//!
//! A dictation is pasted only into the window it started in. As it starts,
//! the shell asks the desktop which window is in front
//! ([`Dictation::origin_wanted`]). If another window is in front when the
//! text is ready, or the desktop would not say, the text is only copied.
//!
//! Command mode (#82) runs through the same phases with its own key: the
//! spoken instruction is heard like a dictation, and meanwhile the shell
//! reads the selected text ([`Dictation::selection_wanted`]). Once both are
//! in, the engine rewrites the selection, and the rewrite is pasted over it
//! only if the same window is still in front. No selection, a cancel or a
//! failure pastes nothing, so the original text is left alone.

use std::collections::VecDeque;
use std::time::{Duration, Instant, SystemTime};

use monday_core::Command;
use monday_core::dictation::{DictationError, DictationEvent};
use monday_core::notes::Provider;
use monday_core::rewrite::RewriteEvent;
use serde::Serialize;
#[cfg(test)]
use ts_rs::TS;

use crate::paste::{Destination, Selected, Target};

/// A press shorter than this is a tap, which talks hands-free.
pub const TAP: Duration = Duration::from_millis(300);

/// How long a finished pill stays.
const DONE_FOR: Duration = Duration::from_secs(5);
/// How long a pill stays that says the text was not pasted. The text is on
/// the clipboard, so the user has time to read where it went.
const NOT_PASTED_FOR: Duration = Duration::from_secs(10);
/// How long the pill stays after a cancel.
const CANCELLED_FOR: Duration = Duration::from_secs(2);
/// How long the pill stays after marking a moment (#108).
const MARKED_FOR: Duration = Duration::from_millis(2500);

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
    /// Command mode: the instruction is heard, and the selection is being
    /// read or rewritten.
    Rewriting,
    /// The text is on its way into the app.
    Pasting,
    /// Cancelled here, and waiting for the engine to end that dictation,
    /// or that rewrite. Every start ends in one `Done`, `Cancelled` or
    /// `Failed`; until it comes, the key does nothing, so it cannot end a
    /// newer dictation.
    Cancelling,
}

/// Who a rewrite is sent to, for the overlay to say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub enum Recipient {
    /// Ollama on this machine: the text stays on the device.
    ThisDevice,
    /// Ollama on another computer.
    AnotherComputer,
    Anthropic,
    OpenAi,
}

impl Recipient {
    pub fn of(provider: &Provider) -> Self {
        match provider {
            Provider::Ollama { .. } if provider.stays_on_device() => Self::ThisDevice,
            Provider::Ollama { .. } => Self::AnotherComputer,
            Provider::Claude { .. } => Self::Anthropic,
            Provider::Codex { .. } => Self::OpenAi,
        }
    }
}

/// What the overlay shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub enum Pill {
    #[serde(rename_all = "camelCase")]
    Listening {
        hands_free: bool,
        loading: bool,
    },
    Transcribing,
    /// The cleanup model is tidying the text.
    Cleaning,
    /// A model is rewriting the selection.
    #[serde(rename_all = "camelCase")]
    Rewriting {
        to: Recipient,
    },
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
    /// Command mode found no selected text. Nothing changed.
    NoSelection,
    /// Command mode could not press the copy keys, for the reason given.
    /// Nothing changed.
    SelectionUnreadable {
        why: Pasted,
    },
    /// Command mode has no provider to rewrite with yet.
    NoCommandProvider,
    /// The rewrite failed or took too long. Nothing changed.
    RewriteFailed,
    /// Another window came in front, so the text was only copied.
    WindowChanged,
    /// The desktop would not say which window the dictation or selection
    /// was in, so the text was only copied.
    UnknownWindow,
    /// The microphone heard no speech.
    Silence,
    NoMic,
    /// Transcription failed. Nothing was kept.
    Failed,
    Cancelled,
    ModelsMissing,
    MeetingRecording,
    /// A moment was marked in the active recording (#108).
    Marked {
        #[cfg_attr(test, ts(type = "number"))]
        at: u64,
    },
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
                | Self::Rewriting { .. }
                | Self::Pasted { .. }
                | Self::Copied
                | Self::Cancelled
                | Self::Marked { .. }
        )
    }

    /// Shown even when the dictation overlay setting is turned off.
    pub fn always_shows(self) -> bool {
        self.is_problem() || matches!(self, Self::Marked { .. })
    }

    /// How long it stays. `None` stays until the dictation moves on.
    pub fn lasts(self) -> Option<Duration> {
        match self {
            Self::Listening { .. }
            | Self::Transcribing
            | Self::Cleaning
            | Self::Rewriting { .. } => None,
            Self::Cancelled => Some(CANCELLED_FOR),
            Self::Marked { .. } => Some(MARKED_FOR),
            Self::Blocked
            | Self::NoPasteTool
            | Self::NotPasted
            | Self::KeysHeld
            | Self::WindowChanged
            | Self::UnknownWindow => Some(NOT_PASTED_FOR),
            Self::Pasted { .. }
            | Self::Copied
            | Self::NoSelection
            | Self::SelectionUnreadable { .. }
            | Self::NoCommandProvider
            | Self::RewriteFailed
            | Self::Silence
            | Self::NoMic
            | Self::Failed
            | Self::ModelsMissing
            | Self::MeetingRecording
            | Self::NoClipboard => Some(DONE_FOR),
        }
    }
}

/// The dictation under way, as Monday's own window shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct LiveDictation {
    pub phase: LivePhase,
    /// Command mode: what is said changes the selected text.
    pub command: bool,
    /// Cancelling still keeps the text out.
    pub can_cancel: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub enum LivePhase {
    /// The microphone is open, so it can be finished.
    Listening,
    /// The text is being written, or is on its way into the app.
    Writing,
}

/// How pasting went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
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
    /// The text was only copied: another window came in front.
    WindowChanged,
    /// The text was only copied: the desktop would not say which window
    /// the dictation or selection was in.
    UnknownWindow,
}

/// What the shell does next for a dictation or command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Next {
    Paste {
        text: String,
        into: Destination,
        /// A dictation, which gets the space and Enter the settings ask
        /// for. A rewrite replaces the selection exactly, so it gets neither.
        dictated: bool,
    },
    Send(Command),
}

/// The window a dictation started in.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Origin {
    /// The shell is asking the desktop, for this run.
    Asking(u32),
    /// The window in front as it started, if the desktop said.
    Known(Option<Target>),
}

/// A command-mode run, from its key press to its paste.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CommandRun {
    /// Tells a late selection from an earlier run apart.
    id: u32,
    provider: Provider,
    /// Asked of the shell already.
    reading: bool,
    /// The selected text, and the window it is in.
    selection: Option<(String, Option<Target>)>,
    instruction: Option<String>,
    /// The engine is rewriting; its end is still to come.
    rewriting: bool,
}

/// A dictation's text, kept to copy or paste again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct Dictated {
    pub id: u32,
    /// When the text was ready, since 1970, UTC.
    #[cfg_attr(test, ts(type = "number"))]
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
    /// The command-mode run under way, if this is one.
    command: Option<CommandRun>,
    /// Where the dictation under way started, if this is one.
    origin: Option<Origin>,
    next_run: u32,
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
            command: None,
            origin: None,
            next_run: 1,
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
        matches!(
            self.phase,
            Phase::Listening { .. } | Phase::Transcribing | Phase::Rewriting
        )
    }

    /// The dictate key went down.
    pub fn press(&mut self, now: Instant) -> Option<Command> {
        match self.phase {
            Phase::Idle => Some(self.start(Hold::Held(now))),
            _ => self.press_again(false),
        }
    }

    /// The command key went down. `provider` rewrites the selection; without
    /// one, the overlay says to choose one.
    pub fn press_command(&mut self, now: Instant, provider: Option<Provider>) -> Option<Command> {
        match self.phase {
            Phase::Idle => self.start_command(Hold::Held(now), provider),
            _ => self.press_again(true),
        }
    }

    /// The key went down during a dictation, or a command when `command`.
    /// Only the key that started it finishes a hands-free one.
    fn press_again(&mut self, command: bool) -> Option<Command> {
        match self.phase {
            Phase::Listening {
                hold: Hold::HandsFree,
                ..
            } if self.command.is_some() == command => Some(self.stop()),
            // A held key cannot go down again; the text is already coming.
            _ => None,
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

    /// The dictation under way, or `None` with nothing left to show.
    pub fn live(&self) -> Option<LiveDictation> {
        let phase = match self.phase {
            Phase::Idle | Phase::Cancelling => return None,
            Phase::Listening { .. } => LivePhase::Listening,
            Phase::Transcribing | Phase::Rewriting | Phase::Pasting => LivePhase::Writing,
        };
        Some(LiveDictation {
            phase,
            command: self.command.is_some(),
            can_cancel: self.can_cancel(),
        })
    }

    /// Starts a hands-free dictation from Monday's window. Unlike the key,
    /// a second press never finishes one.
    pub fn begin(&mut self) -> Option<Command> {
        (self.phase == Phase::Idle).then(|| self.start(Hold::HandsFree))
    }

    /// Stops listening and writes what was said, whichever key or button
    /// started it.
    pub fn finish(&mut self) -> Option<Command> {
        matches!(self.phase, Phase::Listening { .. }).then(|| self.stop())
    }

    /// Starts or finishes a hands-free dictation, as `monday dictate` does.
    pub fn toggle(&mut self) -> Option<Command> {
        match self.phase {
            Phase::Idle => Some(self.start(Hold::HandsFree)),
            Phase::Listening { .. } if self.command.is_none() => Some(self.stop()),
            _ => None,
        }
    }

    /// Starts or finishes a hands-free command, as `monday command` does.
    pub fn toggle_command(&mut self, provider: Option<Provider>) -> Option<Command> {
        match self.phase {
            Phase::Idle => self.start_command(Hold::HandsFree, provider),
            Phase::Listening { .. } if self.command.is_some() => Some(self.stop()),
            _ => None,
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
            Phase::Rewriting if self.command.as_ref().is_some_and(|run| run.rewriting) => {
                self.phase = Phase::Cancelling;
                self.show(Some(Pill::Cancelled));
                Some(Command::CancelRewrite)
            }
            // Only the selection is still coming, and it will be ignored.
            Phase::Rewriting => {
                self.end(Pill::Cancelled);
                None
            }
            Phase::Idle | Phase::Pasting | Phase::Cancelling => None,
        }
    }

    fn start(&mut self, hold: Hold) -> Command {
        self.origin = Some(Origin::Asking(self.next_run));
        self.next_run += 1;
        self.listen(hold, false);
        Command::StartDictation
    }

    /// The run whose start window the shell should ask the desktop for, as
    /// the dictation starts.
    pub fn origin_wanted(&self) -> Option<u32> {
        match self.origin {
            Some(Origin::Asking(run)) => Some(run),
            _ => None,
        }
    }

    /// The desktop said dictation `run` started in `window`, or would not.
    pub fn started_in(&mut self, run: u32, window: Option<Target>) {
        if self.origin == Some(Origin::Asking(run)) {
            self.origin = Some(Origin::Known(window));
        }
    }

    fn start_command(&mut self, hold: Hold, provider: Option<Provider>) -> Option<Command> {
        let Some(provider) = provider else {
            self.end(Pill::NoCommandProvider);
            return None;
        };
        self.origin = None;
        self.command = Some(CommandRun {
            id: self.next_run,
            provider,
            reading: false,
            selection: None,
            instruction: None,
            rewriting: false,
        });
        self.next_run += 1;
        self.listen(hold, false);
        Some(Command::StartInstruction)
    }

    /// The selection should be read now, once the shortcut's keys are up:
    /// returns the run to read it for, once per run.
    pub fn selection_wanted(&mut self) -> Option<u32> {
        if matches!(self.phase, Phase::Idle | Phase::Cancelling | Phase::Pasting) {
            return None;
        }
        let run = self.command.as_mut().filter(|run| !run.reading)?;
        run.reading = true;
        Some(run.id)
    }

    /// The selection of run `run` was read, in `window`.
    pub fn selected(
        &mut self,
        run: u32,
        selected: Selected,
        window: Option<Target>,
    ) -> Option<Command> {
        if !self.can_cancel()
            || self
                .command
                .as_ref()
                .is_none_or(|current| current.id != run)
        {
            return None;
        }
        let pill = match selected {
            Selected::Text(text) => {
                if let Some(run) = &mut self.command {
                    run.selection = Some((text, window));
                }
                return self.rewrite();
            }
            Selected::Nothing => Pill::NoSelection,
            Selected::Unreadable(why) => Pill::SelectionUnreadable { why },
        };
        if self.phase == Phase::Rewriting {
            self.end(pill);
            None
        } else {
            // Still listening: stop that, and say why.
            self.phase = Phase::Cancelling;
            self.show(Some(pill));
            Some(Command::CancelDictation)
        }
    }

    /// Asks for the rewrite once the instruction and the selection are in.
    fn rewrite(&mut self) -> Option<Command> {
        if self.phase != Phase::Rewriting {
            return None;
        }
        let run = self.command.as_mut().filter(|run| !run.rewriting)?;
        let (Some((selection, _)), Some(instruction)) = (&run.selection, &run.instruction) else {
            return None;
        };
        run.rewriting = true;
        Some(Command::Rewrite {
            provider: run.provider.clone(),
            selection: selection.clone(),
            instruction: instruction.clone(),
        })
    }

    /// Follows the engine's rewrite. Returns the rewrite to paste.
    pub fn apply_rewrite(&mut self, event: &RewriteEvent) -> Option<Next> {
        if !self.command.as_ref().is_some_and(|run| run.rewriting) {
            return None;
        }
        // The end of a rewrite cancelled here. Its text is dropped.
        if self.phase == Phase::Cancelling {
            self.phase = Phase::Idle;
            self.command = None;
            return None;
        }
        match event {
            RewriteEvent::Done(rewritten) => {
                let window = self
                    .command
                    .take()
                    .and_then(|run| run.selection)
                    .and_then(|(_, window)| window);
                self.keep(rewritten.text.clone());
                Some(Next::Paste {
                    text: self.pasting(),
                    into: Destination::Window(window),
                    dictated: false,
                })
            }
            RewriteEvent::Cancelled => {
                self.end(Pill::Cancelled);
                None
            }
            RewriteEvent::Failed(_) => {
                self.end(Pill::RewriteFailed);
                None
            }
        }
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

    /// Follows the engine. Returns the text to paste, or for a command
    /// the rewrite to ask for, once there is one.
    pub fn apply(&mut self, event: &DictationEvent) -> Option<Next> {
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
                if !self.command.as_ref().is_some_and(|run| run.rewriting) {
                    self.phase = Phase::Idle;
                    self.command = None;
                }
            }
            // No dictation is waiting for an end.
            DictationEvent::Done { .. } | DictationEvent::Cancelled | DictationEvent::Failed(_)
                if !matches!(self.phase, Phase::Listening { .. } | Phase::Transcribing) => {}
            DictationEvent::Done { text } => {
                let text = text.trim();
                if text.is_empty() {
                    self.end(Pill::Silence);
                } else if let Some(run) = &mut self.command {
                    run.instruction = Some(text.to_owned());
                    let to = Recipient::of(&run.provider);
                    self.phase = Phase::Rewriting;
                    self.show(Some(Pill::Rewriting { to }));
                    return self.rewrite().map(Next::Send);
                } else {
                    // Still unknown if the desktop has not answered yet.
                    let window = match self.origin.take() {
                        Some(Origin::Known(window)) => window,
                        Some(Origin::Asking(_)) | None => None,
                    };
                    self.keep(text.to_owned());
                    return Some(Next::Paste {
                        text: self.pasting(),
                        into: Destination::Window(window),
                        dictated: true,
                    });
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
            Pasted::WindowChanged => Pill::WindowChanged,
            Pasted::UnknownWindow => Pill::UnknownWindow,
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
        self.command = None;
        self.origin = None;
        self.show(Some(pill));
    }

    /// Shows a brief pill when no dictation is active, so an in-progress
    /// dictation pill is never overwritten.
    pub fn notify_idle(&mut self, pill: Pill) {
        if self.phase == Phase::Idle {
            self.pill = Some(pill);
            self.pill_seq += 1;
        }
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
    use monday_core::notes::{Author, ProviderKind};
    use monday_core::rewrite::{RewriteError, Rewritten};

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
            Some(Next::Paste {
                text: "Book the flights to Lisbon.".into(),
                into: Destination::Window(None),
                dictated: true,
            })
        );
        assert_eq!(d.phase, Phase::Pasting);
        // Another press waits for the paste.
        assert_eq!(d.press(later(0)), None);
        d.pasted(Pasted::Sent);
        assert_eq!(d.pill, Some(Pill::Pasted { words: 5 }));
        assert!(!d.is_active());
    }

    #[test]
    fn a_dictation_is_pasted_only_into_the_window_it_started_in() {
        let done = |text: &str| DictationEvent::Done { text: text.into() };
        let mut d = Dictation::default();
        assert_eq!(d.origin_wanted(), None);
        d.toggle();
        let run = d.origin_wanted().unwrap();
        d.started_in(run, Some(Target::fake()));
        assert_eq!(d.origin_wanted(), None, "asked once");
        d.toggle();
        assert_eq!(
            d.apply(&done("Hello.")),
            Some(Next::Paste {
                text: "Hello.".into(),
                into: Destination::Window(Some(Target::fake())),
                dictated: true,
            })
        );
        d.pasted(Pasted::WindowChanged);
        assert_eq!(d.pill, Some(Pill::WindowChanged));
        assert_eq!(d.recent[0].pasted, Some(Pasted::WindowChanged));

        // An answer for an older dictation is ignored.
        d.toggle();
        let newer = d.origin_wanted().unwrap();
        assert_ne!(newer, run);
        d.started_in(run, Some(Target::fake()));
        d.toggle();
        // The desktop has not answered yet: the window is unknown.
        assert_eq!(
            d.apply(&done("Again.")),
            Some(Next::Paste {
                text: "Again.".into(),
                into: Destination::Window(None),
                dictated: true,
            })
        );

        // A command asks for its selection's window instead.
        d.pasted(Pasted::UnknownWindow);
        d.toggle_command(Some(Provider::Claude { model: None }));
        assert_eq!(d.origin_wanted(), None);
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
    fn the_window_starts_and_finishes_without_toggling() {
        let mut d = Dictation::default();
        assert_eq!(d.live(), None);
        assert_eq!(d.finish(), None);
        assert_eq!(d.begin(), Some(Command::StartDictation));
        // Starting again must not finish it.
        assert_eq!(d.begin(), None);
        assert_eq!(
            d.live(),
            Some(LiveDictation {
                phase: LivePhase::Listening,
                command: false,
                can_cancel: true,
            })
        );
        assert_eq!(d.finish(), Some(Command::StopDictation));
        assert_eq!(d.finish(), None);
        assert_eq!(d.live().map(|live| live.phase), Some(LivePhase::Writing));
        assert_eq!(d.cancel(), Some(Command::CancelDictation));
        assert_eq!(d.live(), None);

        // One held with the key can be finished from the window too. Letting
        // go of the key afterwards changes nothing.
        let mut held = Dictation::default();
        held.press(Instant::now());
        assert_eq!(held.finish(), Some(Command::StopDictation));
        assert_eq!(held.release(later(5_000)), None);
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

    fn claude() -> Provider {
        Provider::Claude { model: None }
    }

    fn rewritten(text: &str) -> RewriteEvent {
        RewriteEvent::Done(Rewritten {
            text: text.into(),
            author: Author {
                provider: ProviderKind::Claude,
                model: None,
            },
        })
    }

    #[test]
    fn a_command_rewrites_the_selection_once_both_are_in() {
        let mut d = Dictation::default();
        let now = Instant::now();
        assert_eq!(
            d.press_command(now, Some(claude())),
            Some(Command::StartInstruction)
        );
        assert_eq!(d.release(now + TAP * 3), Some(Command::StopDictation));
        let run = d.selection_wanted().unwrap();
        assert_eq!(d.selection_wanted(), None);
        // The instruction is in first; the rewrite waits for the selection.
        assert_eq!(
            d.apply(&DictationEvent::Done {
                text: " make it shorter ".into()
            }),
            None
        );
        assert_eq!(
            d.pill,
            Some(Pill::Rewriting {
                to: Recipient::Anthropic
            })
        );
        assert!(d.can_cancel());
        assert_eq!(
            d.selected(run, Selected::Text("A long sentence.".into()), None),
            Some(Command::Rewrite {
                provider: Provider::Claude { model: None },
                selection: "A long sentence.".into(),
                instruction: "make it shorter".into(),
            })
        );
        assert_eq!(
            d.apply_rewrite(&rewritten("Short.")),
            Some(Next::Paste {
                text: "Short.".into(),
                into: Destination::Window(None),
                dictated: false,
            })
        );
        assert_eq!(d.phase, Phase::Pasting);
        d.pasted(Pasted::UnknownWindow);
        assert_eq!(d.pill, Some(Pill::UnknownWindow));
        assert_eq!(d.recent[0].text, "Short.");
        assert_eq!(d.recent[0].pasted, Some(Pasted::UnknownWindow));

        // The selection may come first; then the instruction sends it.
        let mut early = Dictation::default();
        early.toggle_command(Some(claude()));
        let run = early.selection_wanted().unwrap();
        assert_eq!(early.selected(run, Selected::Text("Hi".into()), None), None);
        early.toggle_command(Some(claude()));
        assert!(matches!(
            early.apply(&DictationEvent::Done {
                text: "translate to French".into()
            }),
            Some(Next::Send(Command::Rewrite { .. }))
        ));
    }

    #[test]
    fn a_command_without_a_selection_or_provider_changes_nothing() {
        let mut d = Dictation::default();
        assert_eq!(d.press_command(Instant::now(), None), None);
        assert_eq!(d.pill, Some(Pill::NoCommandProvider));
        assert_eq!(d.phase, Phase::Idle);

        assert_eq!(
            d.toggle_command(Some(claude())),
            Some(Command::StartInstruction)
        );
        let run = d.selection_wanted().unwrap();
        assert_eq!(
            d.selected(run, Selected::Nothing, None),
            Some(Command::CancelDictation)
        );
        assert_eq!(d.pill, Some(Pill::NoSelection));
        // The key waits for the engine to end the instruction.
        assert_eq!(d.toggle_command(Some(claude())), None);
        d.apply(&DictationEvent::Cancelled);
        assert_eq!(d.phase, Phase::Idle);
        assert_eq!(d.pill, Some(Pill::NoSelection));

        // A selection read for an earlier run is ignored.
        d.toggle_command(Some(claude()));
        assert_eq!(d.selected(run, Selected::Text("old".into()), None), None);
        let again = d.selection_wanted().unwrap();
        assert_ne!(again, run);
        d.toggle_command(Some(claude()));
        d.apply(&DictationEvent::Done {
            text: "shorter".into(),
        });
        assert_eq!(
            d.selected(again, Selected::Unreadable(Pasted::NoTool), None),
            None
        );
        assert_eq!(
            d.pill,
            Some(Pill::SelectionUnreadable {
                why: Pasted::NoTool
            })
        );
        assert!(d.recent.is_empty());
    }

    #[test]
    fn a_cancelled_or_failed_rewrite_pastes_nothing() {
        let rewriting = || {
            let mut d = Dictation::default();
            d.toggle_command(Some(claude()));
            // The dictate key does not finish a command.
            assert_eq!(d.press(Instant::now()), None);
            assert_eq!(d.toggle(), None);
            let run = d.selection_wanted().unwrap();
            d.selected(run, Selected::Text("Hello.".into()), None);
            d.toggle_command(Some(claude()));
            d.apply(&DictationEvent::Done {
                text: "shorter".into(),
            });
            d
        };
        let mut d = rewriting();
        assert_eq!(d.cancel(), Some(Command::CancelRewrite));
        assert_eq!(d.pill, Some(Pill::Cancelled));
        assert_eq!(d.toggle_command(Some(claude())), None);
        // Its late text is dropped.
        assert_eq!(d.apply_rewrite(&rewritten("Hi.")), None);
        assert_eq!(d.phase, Phase::Idle);
        assert!(d.recent.is_empty());

        let mut failed = rewriting();
        failed.apply_rewrite(&RewriteEvent::Failed(RewriteError::Provider("down".into())));
        assert_eq!(failed.pill, Some(Pill::RewriteFailed));
        assert!(failed.pill.unwrap().is_problem());
        assert!(failed.recent.is_empty());
        // A stray end changes nothing.
        failed.apply_rewrite(&RewriteEvent::Cancelled);
        assert_eq!(failed.pill, Some(Pill::RewriteFailed));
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

    #[test]
    fn marked_moment_pill_shows_when_idle_and_does_not_clobber_dictation() {
        let mut d = Dictation::default();
        assert!(!Pill::Marked { at: 12_000 }.is_problem());
        assert!(Pill::Marked { at: 12_000 }.always_shows());
        assert_eq!(Pill::Marked { at: 12_000 }.lasts(), Some(MARKED_FOR));

        d.notify_idle(Pill::Marked { at: 12_000 });
        assert_eq!(d.pill, Some(Pill::Marked { at: 12_000 }));
        let first_seq = d.pill_seq;
        // Marking the same timestamp twice bumps the sequence to reset the timer.
        d.notify_idle(Pill::Marked { at: 12_000 });
        assert_eq!(d.pill_seq, first_seq + 1);

        // Active dictation keeps its own pill.
        d.toggle();
        assert!(matches!(d.pill, Some(Pill::Listening { .. })));
        d.notify_idle(Pill::Marked { at: 20_000 });
        assert!(matches!(d.pill, Some(Pill::Listening { .. })));
    }
}
