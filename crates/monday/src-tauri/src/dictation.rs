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
//! The same answer names the app, which picks the dictation's mode
//! ([`crate::modes`]). Until it comes the mode is unknown; a dictation that
//! stops first uses Everyday. The user can pick another mode while talking,
//! from a list the overlay shows.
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
use monday_core::dictation::{DictationError, DictationEvent, WriteAgainEvent, Writer, Writing};
use monday_core::notes::Provider;
use monday_core::rewrite::RewriteEvent;
use serde::Serialize;
#[cfg(test)]
use ts_rs::TS;

use crate::modes::{DictationMode, Kept, Modes, Using};
use crate::paste::{Destination, Front, Selected, Target};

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

/// Who text is sent to, for the overlay and the modes to say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub enum Recipient {
    /// Monday, or Ollama on this machine: the text stays on the device.
    ThisDevice,
    /// Ollama on another computer.
    AnotherComputer,
    Anthropic,
    OpenAi,
    Google,
}

impl Recipient {
    pub fn of(provider: &Provider) -> Self {
        match provider {
            Provider::Ollama { .. } if provider.stays_on_device() => Self::ThisDevice,
            Provider::Ollama { .. } => Self::AnotherComputer,
            Provider::Claude { .. } => Self::Anthropic,
            Provider::Codex { .. } => Self::OpenAi,
            Provider::Gemini { .. } => Self::Google,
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
    /// The mode's language model is writing the text.
    Writing,
    /// A model is rewriting the selection.
    #[serde(rename_all = "camelCase")]
    Rewriting {
        to: Recipient,
    },
    #[serde(rename_all = "camelCase")]
    Pasted {
        words: u32,
        /// The mode's language model did not write it, so these are the
        /// words as heard.
        as_heard: bool,
    },
    /// Left on the clipboard, as the settings ask.
    Copied,
    /// Windows kept Monday from pasting into an app run as administrator.
    /// The text is on the clipboard.
    Blocked,
    /// macOS does not let Monday press keys yet. The text is on the clipboard.
    NotAllowed,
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
                | Self::Writing
                | Self::Rewriting { .. }
                | Self::Pasted {
                    as_heard: false,
                    ..
                }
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
            | Self::Writing
            | Self::Rewriting { .. } => None,
            Self::Cancelled => Some(CANCELLED_FOR),
            Self::Marked { .. } => Some(MARKED_FOR),
            Self::Blocked
            | Self::NotAllowed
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
    /// macOS drops Monday's key presses until the user allows them.
    #[cfg_attr(
        not(target_os = "macos"),
        expect(dead_code, reason = "only macOS asks the user")
    )]
    NotAllowed,
    /// No typing tool to press the keys (Wayland).
    #[cfg_attr(
        all(any(windows, target_os = "macos"), not(test)),
        expect(dead_code, reason = "Windows and macOS press keys themselves")
    )]
    NoTool,
    Refused,
    /// Keys were still held; the text was left on the clipboard.
    #[cfg_attr(
        not(any(windows, target_os = "macos")),
        expect(dead_code, reason = "only Windows and macOS wait for keys")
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
    /// Puts the new text of recent dictation `id` on the clipboard, and
    /// pastes nothing.
    Copy {
        text: String,
        id: u32,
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
    writer: Writer,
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
    /// The words before its mode wrote them, to write again in another.
    /// `null` for a rewrite of selected text.
    pub heard: Option<String>,
    /// The mode that wrote it, by id, and the app it was said in.
    pub mode: Option<u32>,
    pub app: Option<String>,
    /// Why the mode's language model did not write it, when `text` is as
    /// heard instead.
    pub unwritten: Option<String>,
    /// How its last paste went. `null` while it is being pasted.
    pub pasted: Option<Pasted>,
    /// The last time it was written again in another mode, if it was.
    pub again: Option<Again>,
}

/// How writing a dictation again is going.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub enum Again {
    /// In mode `mode`.
    Writing { mode: u32 },
    /// Done: the new text replaced the old, and is on the clipboard.
    Copied,
    /// The new text replaced the old, but the clipboard did not take it.
    NotCopied,
    /// The old text is unchanged.
    Failed { why: String },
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
    /// Whether they are as heard because their mode could not write them.
    as_heard: bool,
    /// Newest first, at most [`RECENT`]. The one being pasted is first.
    pub recent: VecDeque<Dictated>,
    next_id: u32,
    /// The command-mode run under way, if this is one.
    command: Option<CommandRun>,
    /// Where the dictation under way started, if this is one.
    origin: Option<Origin>,
    /// The mode of the dictation under way, or of the last one, whose pill
    /// may still show. `None` until the desktop says which app it is in, and
    /// for a command.
    pub using: Option<Using>,
    /// The modes picked earlier that their apps keep.
    pub kept: Kept,
    next_run: u32,
}

impl Default for Dictation {
    fn default() -> Self {
        Self {
            phase: Phase::Idle,
            pill: None,
            pill_seq: 0,
            words: 0,
            as_heard: false,
            recent: VecDeque::new(),
            next_id: 1,
            command: None,
            origin: None,
            using: None,
            kept: Kept::default(),
            next_run: 1,
        }
    }
}

impl Dictated {
    fn new(text: String) -> Self {
        let at = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |since| {
                u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
            });
        Self {
            id: 0,
            at,
            text,
            heard: None,
            mode: None,
            app: None,
            unwritten: None,
            pasted: None,
            again: None,
        }
    }

    fn is_being_written(&self) -> bool {
        matches!(self.again, Some(Again::Writing { .. }))
    }
}

impl Dictation {
    /// The microphone is open, or the text is on its way.
    pub fn is_active(&self) -> bool {
        !matches!(self.phase, Phase::Idle | Phase::Cancelling)
    }

    /// A recent dictation is being written again in another mode.
    pub fn is_writing_again(&self) -> bool {
        self.recent.iter().any(Dictated::is_being_written)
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
    pub fn press_command(&mut self, now: Instant, writer: Option<Writer>) -> Option<Command> {
        match self.phase {
            Phase::Idle => self.start_command(Hold::Held(now), writer),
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
    pub fn toggle_command(&mut self, writer: Option<Writer>) -> Option<Command> {
        match self.phase {
            Phase::Idle => self.start_command(Hold::HandsFree, writer),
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
        self.using = None;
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

    /// The desktop said what was in front as dictation `run` started, or
    /// would not. Its app picks the mode, unless the user already has.
    /// Returns whether the mode is now settled.
    pub fn started_in(&mut self, run: u32, front: Front, modes: &Modes) -> bool {
        if self.origin != Some(Origin::Asking(run)) {
            return false;
        }
        self.origin = Some(Origin::Known(front.window));
        if !self.takes_mode() {
            return false;
        }
        match &mut self.using {
            Some(using) if using.picked => using.app = front.app,
            using => {
                let listed = using.as_ref().is_some_and(|using| using.listed);
                *using = Some(Using {
                    listed,
                    ..Using::start(modes, &self.kept, front.app)
                });
            }
        }
        self.pill_seq += 1;
        true
    }

    /// Listening to a dictation, so its mode can still change.
    pub fn takes_mode(&self) -> bool {
        matches!(self.phase, Phase::Listening { .. }) && self.command.is_none()
    }

    /// The list of modes is open. It goes with the listening, however that
    /// ends, since a mode cannot be picked after it.
    pub fn lists_modes(&self) -> bool {
        self.takes_mode() && self.using.as_ref().is_some_and(|using| using.listed)
    }

    /// The mode of this dictation. Everyday, if the desktop has not said
    /// which app it is in yet.
    pub fn mode<'a>(&mut self, modes: &'a Modes) -> &'a DictationMode {
        modes.get(self.using(modes).mode)
    }

    fn using(&mut self, modes: &Modes) -> &mut Using {
        self.using
            .get_or_insert_with(|| Using::start(modes, &self.kept, None))
    }

    /// The change-mode key: opens the list of modes, then moves down it.
    /// Returns whether the mode changed.
    pub fn change_mode(&mut self, modes: &Modes) -> bool {
        if !self.takes_mode() {
            return false;
        }
        let using = self.using(modes);
        if !using.listed {
            return self.list_modes(modes);
        }
        using.mode = modes.after(using.mode);
        using.picked = true;
        self.pill_seq += 1;
        true
    }

    /// Opens the list of modes, or closes it. Never changes the mode.
    pub fn list_modes(&mut self, modes: &Modes) -> bool {
        if self.takes_mode() {
            let using = self.using(modes);
            using.listed = !using.listed;
            self.pill_seq += 1;
        }
        false
    }

    /// Uses mode `id` and closes the list. Returns whether it could.
    pub fn pick_mode(&mut self, id: u32, modes: &Modes) -> bool {
        if !self.takes_mode() {
            return false;
        }
        let using = self.using(modes);
        using.mode = modes.get(id).id;
        using.picked = true;
        using.listed = false;
        self.pill_seq += 1;
        true
    }

    /// Keeps a mode picked for this dictation for later ones in its app, if
    /// the settings ask for that.
    fn keep_mode(&mut self, modes: &Modes) {
        if modes.keep_picked
            && let Some(using) = &self.using
            && using.picked
            && let Some(app) = &using.app
        {
            self.kept.set(modes, app, using.mode);
        }
    }

    fn start_command(&mut self, hold: Hold, writer: Option<Writer>) -> Option<Command> {
        let Some(writer) = writer else {
            self.end(Pill::NoCommandProvider);
            return None;
        };
        self.origin = None;
        self.using = None;
        self.command = Some(CommandRun {
            id: self.next_run,
            writer,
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
            writer: run.writer.clone(),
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
                self.keep(Dictated::new(rewritten.text.clone()));
                Some(Next::Paste {
                    text: self.pasting(false),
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
        self.transcribe();
        Command::StopDictation
    }

    fn transcribe(&mut self) {
        self.phase = Phase::Transcribing;
        self.show(Some(Pill::Transcribing));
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
    pub fn apply(&mut self, event: &DictationEvent, modes: &Modes) -> Option<Next> {
        match event {
            DictationEvent::Listening { loading } => {
                if let Phase::Listening { hold, .. } = self.phase {
                    self.listen(hold, *loading);
                }
            }
            DictationEvent::Transcribing => {
                if matches!(self.phase, Phase::Listening { .. }) {
                    self.transcribe();
                }
            }
            DictationEvent::Writing => {
                if self.phase == Phase::Transcribing {
                    self.show(Some(Pill::Writing));
                }
            }
            DictationEvent::Level(_) => {}
            // The end of a dictation cancelled here. Its text is dropped.
            DictationEvent::Done(_) | DictationEvent::Cancelled | DictationEvent::Failed(_)
                if self.phase == Phase::Cancelling =>
            {
                if !self.command.as_ref().is_some_and(|run| run.rewriting) {
                    self.phase = Phase::Idle;
                    self.command = None;
                }
            }
            // No dictation is waiting for an end.
            DictationEvent::Done(_) | DictationEvent::Cancelled | DictationEvent::Failed(_)
                if !matches!(self.phase, Phase::Listening { .. } | Phase::Transcribing) => {}
            DictationEvent::Done(dictated) => {
                let text = dictated.text.trim();
                if text.is_empty() {
                    self.end(Pill::Silence);
                } else if let Some(run) = &mut self.command {
                    run.instruction = Some(text.to_owned());
                    let to = match &run.writer {
                        Writer::Provider { provider, .. } => Recipient::of(provider),
                        Writer::Device(_) => Recipient::ThisDevice,
                    };
                    self.phase = Phase::Rewriting;
                    self.show(Some(Pill::Rewriting { to }));
                    return self.rewrite().map(Next::Send);
                } else {
                    // Still unknown if the desktop has not answered yet.
                    let window = match self.origin.take() {
                        Some(Origin::Known(window)) => window,
                        Some(Origin::Asking(_)) | None => None,
                    };
                    self.keep_mode(modes);
                    let using = self.using.as_ref();
                    self.keep(Dictated {
                        heard: Some(dictated.heard.clone()),
                        mode: using.map(|using| using.mode),
                        app: using.and_then(|using| using.app.clone()),
                        unwritten: dictated.unwritten.clone(),
                        ..Dictated::new(text.to_owned())
                    });
                    return Some(Next::Paste {
                        text: self.pasting(dictated.unwritten.is_some()),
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
        self.using = None;
        Some(self.pasting(false))
    }

    /// The newest dictation's text.
    pub fn last(&self) -> Option<&str> {
        self.recent.front().map(|last| last.text.as_str())
    }

    /// Forgets every dictation, except one being pasted or written again.
    pub fn clear(&mut self) {
        let mut pasting = self.phase == Phase::Pasting;
        self.recent
            .retain(|dictated| std::mem::take(&mut pasting) || dictated.is_being_written());
    }

    /// Writes recent dictation `id` again in `mode`, as `writing` says. One
    /// at a time, and not while the user dictates.
    pub fn write_again(&mut self, id: u32, mode: u32, writing: Option<Writing>) -> Option<Command> {
        if self.phase != Phase::Idle || self.is_writing_again() {
            return None;
        }
        let dictated = self.recent.iter_mut().find(|dictated| dictated.id == id)?;
        let heard = dictated.heard.clone()?;
        dictated.again = Some(Again::Writing { mode });
        Some(Command::WriteAgain { heard, writing })
    }

    /// Follows [`Self::write_again`]. Returns the new text to copy. It is
    /// never pasted: the first text is already in the app.
    pub fn apply_again(&mut self, event: &WriteAgainEvent) -> Option<Next> {
        let (dictated, mode) =
            self.recent
                .iter_mut()
                .find_map(|dictated| match dictated.again {
                    Some(Again::Writing { mode }) => Some((dictated, mode)),
                    _ => None,
                })?;
        match event {
            // Filler tidies to nothing, which must not replace the text.
            WriteAgainEvent::Done(text) if text.trim().is_empty() => {
                let why = "nothing is left of it in that mode".into();
                dictated.again = Some(Again::Failed { why });
                None
            }
            WriteAgainEvent::Done(text) => {
                let text = text.trim().to_owned();
                dictated.text.clone_from(&text);
                dictated.mode = Some(mode);
                dictated.unwritten = None;
                // Says nothing until the clipboard has it.
                dictated.again = None;
                Some(Next::Copy {
                    text,
                    id: dictated.id,
                })
            }
            WriteAgainEvent::Cancelled => {
                dictated.again = None;
                None
            }
            WriteAgainEvent::Failed(why) => {
                dictated.again = Some(Again::Failed { why: why.clone() });
                None
            }
        }
    }

    /// Says whether the new text of dictation `id` reached the clipboard,
    /// unless it is already being written yet again.
    pub fn copied_again(&mut self, id: u32, copied: bool) {
        if let Some(dictated) = self.recent.iter_mut().find(|dictated| dictated.id == id)
            && !dictated.is_being_written()
        {
            dictated.again = Some(if copied {
                Again::Copied
            } else {
                Again::NotCopied
            });
        }
    }

    fn keep(&mut self, dictated: Dictated) {
        self.recent.push_front(Dictated {
            id: self.next_id,
            ..dictated
        });
        self.recent.truncate(RECENT);
        self.next_id += 1;
    }

    /// Starts pasting the newest dictation, and returns its text.
    fn pasting(&mut self, as_heard: bool) -> String {
        let text = self.last().unwrap_or_default().to_owned();
        self.as_heard = as_heard;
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
            Pasted::Sent => Pill::Pasted {
                words: self.words,
                as_heard: self.as_heard,
            },
            Pasted::Copied => Pill::Copied,
            Pasted::Blocked => Pill::Blocked,
            Pasted::NotAllowed => Pill::NotAllowed,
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
    use monday_core::rewrite::{RewriteError, Rewritten};

    use monday_core::dictation::Dictated as Said;

    use super::*;
    use crate::modes::{EVERYDAY, Why};

    fn done(text: &str) -> DictationEvent {
        DictationEvent::Done(Said {
            text: text.into(),
            heard: text.into(),
            unwritten: None,
        })
    }

    fn front(app: Option<&str>) -> Front {
        Front {
            window: Some(Target::fake()),
            app: app.map(str::to_owned),
        }
    }

    /// Chat, which Slack uses, and Email.
    fn modes() -> Modes {
        let mut modes = Modes::default();
        for (id, name) in [(1, "Chat"), (2, "Email")] {
            modes
                .save(DictationMode {
                    id,
                    name: name.into(),
                    ..DictationMode::default()
                })
                .unwrap();
        }
        modes.give_app("Slack.exe", 1);
        modes
    }

    /// Dictates into `app`, with `pick` while listening.
    fn dictate(d: &mut Dictation, modes: &Modes, app: &str, pick: impl Fn(&mut Dictation)) -> u32 {
        d.toggle();
        let run = d.origin_wanted().unwrap();
        assert!(d.started_in(run, front(Some(app)), modes));
        pick(d);
        d.toggle();
        d.apply(&done("Hello."), modes);
        d.pasted(Pasted::Sent);
        d.recent[0].mode.unwrap()
    }

    #[test]
    fn the_app_picks_the_mode_and_the_key_moves_down_the_list() {
        let modes = modes();
        let mut d = Dictation::default();
        assert!(!d.change_mode(&modes), "nothing is listening");
        d.toggle();
        let run = d.origin_wanted().unwrap();
        // Already open when the desktop answers: the app still picks.
        assert!(!d.change_mode(&modes), "opens the list");
        assert!(d.started_in(run, front(Some("slack.exe")), &modes));
        let using = d.using.clone().unwrap();
        assert!(using.listed);
        assert_eq!((using.mode, using.why(&modes, &d.kept)), (1, Why::App));

        let seq = d.pill_seq;
        assert!(d.change_mode(&modes));
        assert!(d.pill_seq > seq, "the overlay hears of it");
        assert_eq!(d.mode(&modes).name, "Email");
        assert!(d.change_mode(&modes));
        assert_eq!(d.mode(&modes).id, EVERYDAY);
        assert!(d.pick_mode(2, &modes));
        assert!(!d.using.as_ref().unwrap().listed);

        d.toggle();
        assert!(!d.change_mode(&modes), "too late");
        d.apply(&done("Hello."), &modes);
        assert_eq!(d.recent[0].mode, Some(2));
        assert_eq!(d.recent[0].app.as_deref(), Some("slack.exe"));

        // A command has no mode.
        d.pasted(Pasted::Sent);
        d.toggle_command(Some(claude()));
        assert!(!d.change_mode(&modes));
        assert_eq!(d.using, None);
    }

    #[test]
    fn the_list_closes_however_listening_ends() {
        let modes = modes();
        let ends: [fn(&mut Dictation, &Modes); 4] = [
            |d, _| {
                d.cancel();
            },
            |d, _| {
                d.toggle();
            },
            |d, modes| {
                d.apply(&done(""), modes);
            },
            |d, modes| {
                let error = DictationError::NoMic("gone".into());
                d.apply(&DictationEvent::Failed(error), modes);
            },
        ];
        for end in ends {
            let mut d = Dictation::default();
            d.toggle();
            d.change_mode(&modes);
            assert!(d.lists_modes());
            end(&mut d, &modes);
            assert!(!d.lists_modes());
        }
    }

    #[test]
    fn writing_again_never_leaves_nothing() {
        let modes = modes();
        let mut d = Dictation::default();
        dictate(&mut d, &modes, "Slack.exe", |_| {});
        let id = d.recent[0].id;
        d.write_again(id, 2, None).unwrap();
        assert_eq!(d.apply_again(&WriteAgainEvent::Done(" ".into())), None);
        assert_eq!(d.recent[0].text, "Hello.");
        assert!(matches!(d.recent[0].again, Some(Again::Failed { .. })));
    }

    #[test]
    fn a_mode_picked_before_the_desktop_answers_stays() {
        let modes = modes();
        let mut d = Dictation::default();
        d.toggle();
        let run = d.origin_wanted().unwrap();
        d.pick_mode(2, &modes);
        d.started_in(run, front(Some("Slack.exe")), &modes);
        assert_eq!(d.mode(&modes).name, "Email");
        // A desktop that never answers leaves Everyday.
        let mut silent = Dictation::default();
        silent.toggle();
        assert_eq!(silent.mode(&modes).id, EVERYDAY);
    }

    #[test]
    fn a_picked_mode_is_used_once_unless_the_app_keeps_it() {
        let mut modes = modes();
        let mut d = Dictation::default();
        let email = |modes: &Modes| {
            let modes = modes.clone();
            move |d: &mut Dictation| assert!(d.pick_mode(2, &modes))
        };
        assert_eq!(dictate(&mut d, &modes, "Slack.exe", email(&modes)), 2);
        assert_eq!(dictate(&mut d, &modes, "Slack.exe", |_| {}), 1);

        modes.keep_picked = true;
        assert_eq!(dictate(&mut d, &modes, "Slack.exe", email(&modes)), 2);
        assert_eq!(dictate(&mut d, &modes, "Slack.exe", |_| {}), 2);
        assert_eq!(dictate(&mut d, &modes, "Notepad.exe", |_| {}), EVERYDAY);

        // One that was cancelled is not kept.
        d.toggle();
        let run = d.origin_wanted().unwrap();
        d.started_in(run, front(Some("Notepad.exe")), &modes);
        d.pick_mode(1, &modes);
        d.cancel();
        d.apply(&DictationEvent::Cancelled, &modes);
        assert_eq!(dictate(&mut d, &modes, "Notepad.exe", |_| {}), EVERYDAY);
    }

    #[test]
    fn words_a_model_could_not_write_are_pasted_and_the_pill_says_so() {
        let modes = modes();
        let mut d = Dictation::default();
        d.toggle();
        d.toggle();
        let unwritten = DictationEvent::Done(Said {
            text: "um hello".into(),
            heard: "um hello".into(),
            unwritten: Some("Claude took too long".into()),
        });
        assert!(matches!(
            d.apply(&unwritten, &modes),
            Some(Next::Paste { text, .. }) if text == "um hello"
        ));
        d.pasted(Pasted::Sent);
        let pill = d.pill.unwrap();
        assert_eq!(
            pill,
            Pill::Pasted {
                words: 2,
                as_heard: true
            }
        );
        assert!(pill.always_shows());
        assert_eq!(
            d.recent[0].unwritten.as_deref(),
            Some("Claude took too long")
        );
    }

    #[test]
    fn a_recent_dictation_is_written_again_and_only_copied() {
        let modes = modes();
        let mut d = Dictation::default();
        dictate(&mut d, &modes, "Slack.exe", |_| {});
        let id = d.recent[0].id;
        let before = d.recent[0].clone();
        assert_eq!(
            d.write_again(id, 2, None),
            Some(Command::WriteAgain {
                heard: "Hello.".into(),
                writing: None
            })
        );
        assert_eq!(d.write_again(id, 1, None), None, "one at a time");
        d.clear();
        assert_eq!(d.recent.len(), 1, "it is still being written");
        // A failure leaves the dictation as it was.
        assert_eq!(
            d.apply_again(&WriteAgainEvent::Failed("no answer".into())),
            None
        );
        assert_eq!(
            d.recent[0],
            Dictated {
                again: Some(Again::Failed {
                    why: "no answer".into()
                }),
                ..before
            }
        );
        d.write_again(id, 2, None).unwrap();
        assert_eq!(
            d.apply_again(&WriteAgainEvent::Done("Hello,\n\nSam".into())),
            Some(Next::Copy {
                text: "Hello,\n\nSam".into(),
                id
            })
        );
        assert_eq!(d.recent[0].mode, Some(2));
        assert_eq!(d.recent[0].again, None, "the clipboard has not answered");
        d.copied_again(id, false);
        assert_eq!(d.recent[0].again, Some(Again::NotCopied));
        d.copied_again(id, true);
        assert_eq!(d.recent[0].again, Some(Again::Copied));
        // What was heard stays, so it can be written yet again.
        assert!(d.write_again(id, 1, None).is_some());
        assert!(d.is_writing_again());
        d.copied_again(id, true);
        assert_eq!(
            d.recent[0].again,
            Some(Again::Writing { mode: 1 }),
            "a late answer is about the text before"
        );
        d.apply_again(&WriteAgainEvent::Cancelled);
        assert_eq!(d.recent[0].again, None);
        d.toggle();
        assert_eq!(d.write_again(id, 1, None), None, "the user is dictating");
    }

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
            d.apply(&done(" Book the flights to Lisbon. "), &Modes::default()),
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
        assert_eq!(
            d.pill,
            Some(Pill::Pasted {
                words: 5,
                as_heard: false
            })
        );
        assert!(!d.is_active());
    }

    #[test]
    fn a_dictation_is_pasted_only_into_the_window_it_started_in() {
        let mut d = Dictation::default();
        assert_eq!(d.origin_wanted(), None);
        d.toggle();
        let run = d.origin_wanted().unwrap();
        d.started_in(run, front(None), &Modes::default());
        assert_eq!(d.origin_wanted(), None, "asked once");
        d.toggle();
        assert_eq!(
            d.apply(&done("Hello."), &Modes::default()),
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
        d.started_in(run, front(None), &Modes::default());
        d.toggle();
        // The desktop has not answered yet: the window is unknown.
        assert_eq!(
            d.apply(&done("Again."), &Modes::default()),
            Some(Next::Paste {
                text: "Again.".into(),
                into: Destination::Window(None),
                dictated: true,
            })
        );

        // A command asks for its selection's window instead.
        d.pasted(Pasted::UnknownWindow);
        d.toggle_command(Some(claude()));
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
        d.apply(
            &DictationEvent::Listening { loading: false },
            &Modes::default(),
        );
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
        assert_eq!(d.apply(&done("too late"), &Modes::default()), None);
        assert_eq!(d.phase, Phase::Idle);
        assert_eq!(d.pill, Some(Pill::Cancelled));
        assert!(d.recent.is_empty());
        assert_eq!(d.toggle(), Some(Command::StartDictation));

        // Cancelling and restarting lets the next dictation run until cancelled.
        let mut next = Dictation::default();
        next.toggle();
        next.cancel();
        next.apply(&DictationEvent::Cancelled, &Modes::default());
        assert_eq!(next.toggle(), Some(Command::StartDictation));
        next.apply(
            &DictationEvent::Listening { loading: false },
            &Modes::default(),
        );
        assert!(next.can_cancel());
        next.apply(&DictationEvent::Cancelled, &Modes::default());
        assert_eq!(next.phase, Phase::Idle);
        assert_eq!(next.pill, Some(Pill::Cancelled));

        // Stray end events while idle change nothing.
        let mut idle = Dictation::default();
        idle.apply(&DictationEvent::Cancelled, &Modes::default());
        idle.apply(
            &DictationEvent::Failed(DictationError::NoMic("gone".into())),
            &Modes::default(),
        );
        assert_eq!(idle.pill, None);
    }

    #[test]
    fn nothing_heard_and_failures_paste_nothing() {
        let mut d = Dictation::default();
        d.toggle();
        assert_eq!(d.apply(&done("  "), &Modes::default()), None);
        assert_eq!(d.pill, Some(Pill::Silence));
        d.toggle();
        d.apply(
            &DictationEvent::Failed(DictationError::MeetingRecording),
            &Modes::default(),
        );
        assert_eq!(d.pill, Some(Pill::MeetingRecording));
        assert!(!d.is_active());
        assert!(Pill::MeetingRecording.is_problem());
        assert!(
            !Pill::Pasted {
                words: 1,
                as_heard: false
            }
            .is_problem()
        );
    }

    #[test]
    fn recent_dictations_keep_the_newest_and_how_each_paste_went() {
        let mut d = Dictation::default();
        assert_eq!(d.paste_last(), None);
        for n in 0..=RECENT {
            d.toggle();
            d.toggle();
            d.apply(&done(&format!("note {n}")), &Modes::default());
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
        d.apply(&done(" "), &Modes::default());
        assert_eq!(d.recent.len(), RECENT);
    }

    #[test]
    fn paste_last_pastes_the_newest_again() {
        let mut d = Dictation::default();
        d.toggle();
        d.toggle();
        d.apply(&done("kubectl rollout restart"), &Modes::default());
        d.pasted(Pasted::Blocked);
        assert_eq!(d.paste_last(), Some("kubectl rollout restart".into()));
        assert_eq!(d.phase, Phase::Pasting);
        assert_eq!(d.paste_last(), None);
        // A cancel cannot stop a paste.
        assert_eq!(d.cancel(), None);
        d.pasted(Pasted::Sent);
        assert_eq!(d.recent[0].pasted, Some(Pasted::Sent));
        assert_eq!(
            d.pill,
            Some(Pill::Pasted {
                words: 3,
                as_heard: false
            })
        );
        // Not while dictating.
        d.toggle();
        assert_eq!(d.paste_last(), None);
        d.cancel();
        d.clear();
        assert!(d.recent.is_empty());
        assert_eq!(d.paste_last(), None);
    }

    fn claude() -> Writer {
        Writer::Provider {
            provider: Provider::Claude { model: None },
            thinking: None,
        }
    }

    fn rewritten(text: &str) -> RewriteEvent {
        RewriteEvent::Done(Rewritten {
            text: text.into(),
            author: "Claude".into(),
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
        assert_eq!(d.apply(&done(" make it shorter "), &Modes::default()), None);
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
                writer: claude(),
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
            early.apply(&done("translate to French"), &Modes::default()),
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
        d.apply(&DictationEvent::Cancelled, &Modes::default());
        assert_eq!(d.phase, Phase::Idle);
        assert_eq!(d.pill, Some(Pill::NoSelection));

        // A selection read for an earlier run is ignored.
        d.toggle_command(Some(claude()));
        assert_eq!(d.selected(run, Selected::Text("old".into()), None), None);
        let again = d.selection_wanted().unwrap();
        assert_ne!(again, run);
        d.toggle_command(Some(claude()));
        d.apply(&done("shorter"), &Modes::default());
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
            d.apply(&done("shorter"), &Modes::default());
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
        d.apply(&done("hi"), &Modes::default());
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
