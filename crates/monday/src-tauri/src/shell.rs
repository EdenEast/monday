//! The shell: owns the engine, the UI state, the tray, the shortcuts and
//! the dictation overlay. On Android the recording notification stands in
//! for the tray, and there is no dictation.
//!
//! The engine and the UI state have separate locks, and neither is taken
//! while holding the other. Sending a command can wait for the engine, the
//! engine can wait for the bridge thread to take an event, and the bridge
//! thread needs the UI state. The player's lock comes before the UI state's:
//! never take it while holding that one.

use std::cell::RefCell;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::chime::Chime;
use crate::dictation::{Dictation, Next, Pasted};
#[cfg(target_os = "linux")]
use crate::hotkeys::PortalState;
#[cfg(target_os = "linux")]
use crate::hotkeys::portal::{self, PortalAction, PortalHandle, PortalSink};
use crate::hotkeys::{Hotkeys, Shortcuts, ShortcutsMode};
use crate::library::Library;
use crate::look::Look;
use crate::modes::Modes;
#[cfg(desktop)]
use crate::overlay::{self, Place};
use crate::paste::{self, Destination, Front, Paste};
use crate::settings::{
    self, NotesChoice, PasteWith, PerShortcut, Settings, SettingsChange, Shortcut,
};
use crate::settings_bundle::{ImportStrategy, ImportedModes, SettingsBundle};
use crate::state::{AppState, Playhead, Start, WelcomeLaunch};
use global_hotkey::{GlobalHotKeyEvent, HotKeyState};
use monday_core::audio::mix::Mix;
use monday_core::audio::playback;
use monday_core::capture::mic_test::MicTest;
use monday_core::capture::replay::{Pace, ReplaySource};
use monday_core::data_dir::DataDir;
use monday_core::dictation::{DictationEvent, WriteAgainEvent};
use monday_core::obsidian::ObsidianEvent;
use monday_core::rewrite::RewriteEvent;

use monday_core::meeting::{MeetingId, MeetingState};
use monday_core::models::{self, Pack};
use monday_core::notes::{TemplateId, templates};
use monday_core::{Command, Config, Engine, Event};
use tauri::utils::config::WindowConfig;
#[cfg(desktop)]
use tauri::webview::WebviewWindowBuilder;
use tauri::{AppHandle, Emitter, Manager};
#[cfg(desktop)]
use tauri::{PhysicalPosition, WebviewUrl, Window};

use crate::player::Player;
#[cfg(mobile)]
use crate::recorder::Recorder;
#[cfg(desktop)]
use crate::tray::Tray;
use crate::views::{self, OverlayView, Overview};

thread_local! {
    /// Used on the main thread only: Windows delivers shortcuts to the
    /// thread that registered them. `None` if Monday cannot register any.
    static HOTKEYS: RefCell<Option<Hotkeys>> = const { RefCell::new(None) };
}

/// Audio played before the point asked for, so a line's first word is whole.
const PLAY_MARGIN: Duration = Duration::from_millis(250);
/// How often the window is told where the player is.
const PLAY_POLL: Duration = Duration::from_millis(100);

pub struct Shell {
    app: AppHandle,
    /// `None` once shut down.
    engine: Mutex<Option<Engine>>,
    /// Applies engine events. Ends when the engine does.
    bridge: Mutex<Option<JoinHandle<()>>>,
    ui: Mutex<Ui>,
    /// Held while a dictation changes and the engine is told, so the engine
    /// hears of changes in the order they were made. Taken before `ui` and
    /// `engine`, and never by the bridge thread, which must not wait for a
    /// sender.
    dictating: Mutex<()>,
    player: Mutex<Player<playback::Playback>>,
    /// The microphone test in settings, while it runs, and the number the
    /// window gave the latest start, so an older request never touches a
    /// newer test.
    mic_test: Mutex<(u32, Option<MicTest>)>,
    #[cfg(desktop)]
    tray: Tray,
    #[cfg(target_os = "linux")]
    portal: Mutex<Option<PortalHandle>>,
    data_dir: DataDir,
    settings_path: PathBuf,
    /// Audio comes from files, so no device may be used (see [`replay`]).
    replaying: bool,
    /// Set once quitting starts, so no chime plays as the app closes.
    quitting: AtomicBool,
    /// Incremented on every download cancellation so a queued handoff never
    /// starts a pack after a cancel was already requested.
    download_cancel_seq: AtomicU64,
    /// Parsed settings export waiting for the user to confirm what to import.
    /// Keyed by a monotonic token so the window never names a file path.
    pending_import: Mutex<Option<PendingImport>>,
    next_import_token: AtomicU64,
    /// Template for recreating the `"main"` window after it closes to the tray.
    #[cfg(desktop)]
    window_config: WindowConfig,
    /// Generation counter for closing and destroying the `"main"` window after
    /// the page flushes pending notes; reopening bumps it to cancel a pending close.
    #[cfg(desktop)]
    close_seq: AtomicU64,
    /// Set right before calling `window.close()` after flushing notes so
    /// `CloseRequested` lets Tauri tear down the `WebView` cleanly.
    #[cfg(desktop)]
    allow_main_close: AtomicBool,
}

#[cfg(desktop)]
#[derive(Debug, Clone, Copy, Default)]
struct WindowGeometry {
    size: Option<(f64, f64)>,
    position: Option<PhysicalPosition<i32>>,
    maximized: bool,
}

#[cfg(desktop)]
#[derive(Debug, Default)]
struct MainWindowState {
    last_geometry: Option<WindowGeometry>,
    ready: bool,
    pending_open_settings: bool,
    pending_reset_appearance: bool,
    pending_close: Option<u64>,
}

#[cfg(desktop)]
#[derive(Debug, Clone, Copy)]
enum OpenAction {
    Show,
    OpenSettings,
    ResetAppearance,
}

struct PendingImport {
    token: u64,
    bundle: SettingsBundle,
    applying: bool,
}

struct Ui {
    state: AppState,
    /// Counts changes to stored meetings, so the window knows when to read
    /// the open one again.
    revision: u32,
    /// Counts overviews, so the window can ignore one that arrives late.
    seq: u32,
    /// What the tray shows now: the look, the tooltip, and whether there is
    /// a dictation to copy.
    shown: Option<(Look, String, bool)>,
    /// The dictation pill the overlay was last told about.
    pill_seq: u32,
    /// Keys taken from other apps while dictating.
    held: HeldKeys,
    /// Desktop `"main"` window geometry and lifecycle handshake state.
    #[cfg(desktop)]
    main_window: MainWindowState,
}

/// Keys that Monday takes from other apps only while a dictation uses them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct HeldKeys {
    /// Cancels it.
    escape: bool,
    /// The change-mode shortcut.
    change_mode: bool,
}

/// `MONDAY_REPLAY_MIC` and `MONDAY_REPLAY_SYSTEM` replay two WAV files in
/// place of the devices, so the app can run without recording anything.
fn replay() -> Option<ReplaySource> {
    Some(ReplaySource {
        mic: std::env::var_os("MONDAY_REPLAY_MIC")?.into(),
        system: std::env::var_os("MONDAY_REPLAY_SYSTEM")?.into(),
        pace: Pace::RealTime,
    })
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic elsewhere leaves plain data behind, which is still usable.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shell {
    /// Must run on the main thread, which owns the tray and the shortcuts.
    #[cfg_attr(mobile, expect(unused_variables, reason = "desktop only"))]
    pub fn start(
        app: &AppHandle,
        data_dir: &DataDir,
        welcome_launch: WelcomeLaunch,
        window_config: WindowConfig,
    ) -> Result<Self, Box<dyn Error>> {
        log::info!("data folder: {}", data_dir.root().display());
        if let Err(error) = models::move_old_folders(&data_dir.models()) {
            log::warn!("could not move old model folders: {error}");
        }
        let settings_path = settings::path(data_dir.root());
        let (mut settings, settings_problem) = Settings::load(&settings_path);
        let links_path = settings::calendar_links_path(data_dir.root());
        let (calendar_links, links_problem) = settings::CalendarLinks::load(&links_path);
        let templates = templates::list(data_dir);
        let chosen = settings.notes_template();
        if !templates.iter().any(|template| template.id == chosen) {
            log::warn!("the note template {chosen} is gone; using the general one");
            settings.notes_template = TemplateId::default().to_string();
        }
        let replay = replay();
        let replaying = replay.is_some();
        let config = Config::new(data_dir.clone())
            .with_compute(settings.compute())
            .with_notes(settings.notes_setup())
            .with_calendar(settings.calendar_source(&calendar_links))
            .with_obsidian(settings.obsidian_setup())
            .with_keep_speech_model(settings.keep_speech_model())
            .with_speech(settings.speech_model())
            .with_record_dictation_in_meeting(settings.record_dictation_in_meeting);
        let config = match replay {
            Some(files) => {
                log::info!("replaying files instead of recording: {files:?}");
                config.with_capture(files)
            }
            None => config.with_capture(settings.devices()),
        };
        let (engine, events) = Engine::start(config)?;
        let library = Library::open(data_dir)?;
        let installed: Vec<Pack> = Pack::available()
            .filter(|pack| engine.missing_models(*pack).is_empty())
            .collect();
        // Existing installs with meetings, downloaded models, or an existing
        // unreadable/damaged settings file skip the first-run wizard so Skip
        // cannot overwrite the file with fallback defaults.
        if !settings.setup_completed
            && (settings_problem.is_some() || !installed.is_empty() || !library.meetings.is_empty())
        {
            settings.setup_completed = true;
        }
        let mut state = AppState::new(installed, library, settings, templates);
        state.welcome_launch = welcome_launch;
        state.calendar.links = calendar_links;
        if let Some(problem) = settings_problem {
            state.problem(problem);
        }
        if let Some(problem) = links_problem {
            state.calendar.url_error = Some(problem);
        }
        state.hotkey_errors = start_hotkeys(app, &state.settings);
        let bridge_app = app.clone();
        let bridge = thread::Builder::new()
            .name("engine-bridge".into())
            .spawn(move || {
                for event in events {
                    // Setup manages the shell right after it starts.
                    while bridge_app.try_state::<Self>().is_none() {
                        thread::sleep(Duration::from_millis(5));
                    }
                    bridge_app.state::<Self>().on_engine_event(&event);
                }
            })?;
        let shell = Self {
            app: app.clone(),
            engine: Mutex::new(Some(engine)),
            bridge: Mutex::new(Some(bridge)),
            ui: Mutex::new(Ui {
                state,
                revision: 0,
                seq: 0,
                shown: None,
                pill_seq: 0,
                held: HeldKeys::default(),
                #[cfg(desktop)]
                main_window: MainWindowState::default(),
            }),
            player: Mutex::new(Player::new()),
            mic_test: Mutex::new((0, None)),
            #[cfg(desktop)]
            tray: Tray::new(app)?,
            #[cfg(target_os = "linux")]
            portal: Mutex::new(None),
            dictating: Mutex::new(()),
            data_dir: data_dir.clone(),
            settings_path,
            replaying,
            quitting: AtomicBool::new(false),
            download_cancel_seq: AtomicU64::new(0),
            pending_import: Mutex::new(None),
            next_import_token: AtomicU64::new(1),
            #[cfg(desktop)]
            window_config,
            #[cfg(desktop)]
            close_seq: AtomicU64::new(0),
            #[cfg(desktop)]
            allow_main_close: AtomicBool::new(false),
        };
        Ok(shell)
    }

    /// First run: without the speech model in use, start its download
    /// (D9). While the setup guide is open, wait so the user can pick their
    /// preferred model first.
    pub fn first_run(&self) {
        let missing = self.read(|state| {
            (!state.show_welcome() && !state.models_ready()).then(|| state.settings.speech_model())
        });
        if let Some(speech) = missing {
            log::info!("{speech} missing: downloading");
            self.download_models(speech.into());
        }
    }

    /// Downloads a model pack, or queues it behind an active download.
    pub fn download_models(&self, pack: Pack) {
        if let Some(next) = self.change(|state| state.request_download(pack)) {
            self.send_now(Command::DownloadModels(next));
        }
    }

    /// Opens the welcome setup guide in the requested mode and shows the window.
    #[cfg(desktop)]
    pub fn open_welcome(&self, mode: WelcomeLaunch) {
        self.change(|state| {
            state.welcome_launch = mode;
            state.welcome_dismissed = false;
        });
        self.show_window();
    }

    /// Goes back to Monday's own look and shows the window. It is asked for
    /// outside the page, so it works when the user's CSS hides the controls.
    #[cfg(desktop)]
    pub fn reset_appearance(&self) {
        self.show_desktop_window(OpenAction::ResetAppearance);
    }

    /// Clears a forced or preview welcome launch without modifying `settings.json`.
    pub fn dismiss_welcome(&self) {
        self.change(|state| {
            state.welcome_launch = WelcomeLaunch::Auto;
            state.welcome_dismissed = true;
        });
    }

    /// Cancels the active model download and clears any queued follow-up packs.
    pub fn cancel_model_download(&self) {
        // Clear the queue before bumping the cancel sequence so any concurrent
        // `ModelsReady` handoff either sees an empty queue or sees a bumped seq.
        self.change(AppState::clear_download_queue);
        self.download_cancel_seq.fetch_add(1, Ordering::AcqRel);
        self.send_now(Command::CancelDownload);
    }

    /// Queues a command. Its outcome arrives as an engine event.
    pub fn send(&self, command: Command) {
        if command == Command::StartRecording {
            self.start_recording_inner(None, None);
        } else {
            self.send_now(command);
        }
    }

    /// Starts recording with an initial title and optional calendar event id (#33).
    pub fn start_recording_for_event(&self, title: String, event_id: Option<String>) {
        self.start_recording_inner(Some(title), event_id);
    }

    /// Queues a calendar source change directly on the calendar thread.
    fn use_calendar(&self, source: monday_core::calendar::CalendarSource) {
        let guard = locked(&self.engine);
        if let Some(engine) = guard.as_ref() {
            engine.use_calendar(source);
        }
    }

    /// Forces a calendar reload (bypassing backoff) and waits for the result.
    pub fn refresh_calendar(&self) -> Result<usize, String> {
        let rx = {
            let guard = locked(&self.engine);
            let Some(engine) = guard.as_ref() else {
                return Err("the engine is not running".into());
            };
            engine.refresh_calendar()
        };
        rx.recv_timeout(Duration::from_secs(12))
            .map_err(|_| "calendar refresh timed out".to_owned())?
            .map_err(|error| error.to_string())
    }

    /// Fetches expanded calendar events for `start..end` without holding the
    /// engine mutex during the network or file wait.
    pub fn calendar_events(
        &self,
        start: std::time::SystemTime,
        end: std::time::SystemTime,
    ) -> Result<views::CalendarListing, String> {
        let pending = {
            let guard = locked(&self.engine);
            let Some(engine) = guard.as_ref() else {
                return Err("the engine is not running".into());
            };
            engine.request_calendar_events(start, end)
        };
        let listing = pending
            .recv_timeout(Duration::from_secs(12))
            .map_err(|_| "calendar request timed out".to_owned())?
            .map_err(|error| error.to_string())?;
        let ids: Vec<String> = listing.events.iter().map(|e| e.id.clone()).collect();
        let (meetings, notes) = self.read(|state| {
            let store = state.library.store();
            Ok::<_, String>((
                store.meetings_for_events(&ids).map_err(|e| e.to_string())?,
                store.notes_for_events(&ids).map_err(|e| e.to_string())?,
            ))
        })?;
        Ok(views::CalendarListing::from_core(listing, &meetings, notes))
    }

    /// The templates of the Obsidian vault, for Settings. Waits off the UI
    /// lock: Obsidian may take a moment to answer.
    pub fn obsidian_templates(&self) -> Result<Vec<String>, String> {
        let rx = {
            let guard = locked(&self.engine);
            let Some(engine) = guard.as_ref() else {
                return Err("the engine is not running".into());
            };
            engine.obsidian_templates()
        };
        rx.recv_timeout(Duration::from_secs(40))
            .map_err(|_| "Obsidian did not answer in time".to_owned())?
            .map_err(|error| error.to_string())
    }

    /// Starts a recording, after the start chime if it is on (#18). The
    /// chime ends before capture starts, so neither track records it. On
    /// Android, a Bluetooth mic is turned on first, which takes a moment,
    /// so that start also runs on its own thread.
    fn start_recording_inner(&self, title: Option<String>, event_id: Option<String>) {
        let sound = !self.replaying;
        let Some(start) = self.change(|state| {
            let start = state.begin_start(sound)?;
            state.calendar.pending_event = event_id;
            Some(start)
        }) else {
            return;
        };
        let chime = start == Start::AfterChime;
        if !chime && cfg!(desktop) {
            return self.start_capture(title);
        }
        let output = self.read(|state| state.settings.output.clone());
        let app = self.app.clone();
        let title_fallback = title.clone();
        let spawned = thread::Builder::new().name("start".into()).spawn(move || {
            if chime && let Err(error) = Chime::Start.play(output.as_deref()) {
                log::warn!("could not play the start chime: {error}");
            }
            app.state::<Self>().start_capture(title);
        });
        if let Err(error) = spawned {
            log::warn!("could not start the recording's thread: {error}");
            self.start_capture(title_fallback);
        }
    }

    fn start_capture(&self, title: Option<String>) {
        // A meeting playing would be recorded as the computer's audio.
        self.stop_playback();
        self.stop_mic_test(None);
        #[cfg(mobile)]
        if !self.replaying {
            let mic = self.read(|state| state.settings.mic.clone());
            self.app.state::<Recorder>().use_mic(mic.as_deref());
        }
        // Started from the calendar: the meeting is stored with its event,
        // so it joins the event's Obsidian note and shows on the schedule.
        let event = self.read(|state| state.calendar.pending_event.clone());
        let command = match (title, event) {
            (Some(title), Some(event)) if !title.trim().is_empty() => {
                Command::StartRecordingForEvent { title, event }
            }
            (Some(title), _) if !title.trim().is_empty() => Command::StartRecordingTitled(title),
            _ => Command::StartRecording,
        };
        self.send_now(command);
    }

    /// Plays a chime once capture has stopped. Not while quitting, or while
    /// files replace the devices.
    fn play_chime(&self, chime: Chime) {
        // Not the engine's lock: the bridge thread, which calls this, must
        // never wait for a sender.
        if self.replaying || self.quitting.load(Ordering::SeqCst) {
            return;
        }
        let output = self.read(|state| state.settings.output.clone());
        let spawned = thread::Builder::new().name("chime".into()).spawn(move || {
            if let Err(error) = chime.play(output.as_deref()) {
                log::warn!("could not play the {chime:?} chime: {error}");
            }
        });
        if let Err(error) = spawned {
            log::warn!("could not play the {chime:?} chime: {error}");
        }
    }

    /// Closes the consent reminder for the rest of this recording.
    pub fn dismiss_reminder(&self) {
        self.change(AppState::dismiss_reminder);
    }

    fn send_now(&self, command: Command) {
        if let Some(engine) = locked(&self.engine).as_ref()
            && engine.send(command).is_err()
        {
            log::error!("the engine thread has stopped");
        }
    }

    pub fn read<T>(&self, f: impl FnOnce(&AppState) -> T) -> T {
        f(&locked(&self.ui).state)
    }

    /// The folder that holds everything of the user's.
    pub fn data_root(&self) -> &Path {
        self.data_dir.root()
    }

    pub fn overview(&self) -> Overview {
        locked(&self.ui).overview()
    }

    /// Changes the UI state, then shows it in the window and the tray.
    /// Never waits for the main thread, so any thread may call it.
    pub fn change<T>(&self, f: impl FnOnce(&mut AppState) -> T) -> T {
        self.change_meetings(|state| (f(state), false))
    }

    /// As [`Shell::change`]; `f` also says whether stored meetings changed.
    pub fn change_meetings<T>(&self, f: impl FnOnce(&mut AppState) -> (T, bool)) -> T {
        self.change_before_emit(f, |_| {})
    }

    fn change_before_emit<T>(
        &self,
        f: impl FnOnce(&mut AppState) -> (T, bool),
        before_emit: impl FnOnce(&T),
    ) -> T {
        let mut ui = locked(&self.ui);
        let (result, stored) = f(&mut ui.state);
        ui.revision += u32::from(stored);
        let main_open = self.app.get_webview_window("main").is_some();
        let overview = main_open.then(|| ui.overview());
        let tray = (
            ui.state.look(),
            ui.state.summary(),
            ui.state.dictation.last().is_some(),
        );
        let tray_changed = ui.shown.as_ref() != Some(&tray);
        if tray_changed {
            ui.shown = Some(tray.clone());
        }
        let dictation = &ui.state.dictation;
        let pill_seq = dictation.pill_seq;
        let pill = (pill_seq != ui.pill_seq).then(|| OverlayView::new(&ui.state));
        let overlay_on = ui.state.settings.dictation_overlay;
        let own = ui.state.shortcuts_mode == ShortcutsMode::Own;
        let held = HeldKeys {
            escape: own && dictation.can_cancel(),
            change_mode: own && dictation.takes_mode(),
        };
        let held_changed = held != ui.held;
        ui.pill_seq = pill_seq;
        ui.held = held;
        drop(ui);
        before_emit(&result);
        if let Some(view) = pill {
            self.show_pill(pill_seq, view, overlay_on);
        }
        if held_changed {
            self.on_main_thread(move |_| {
                HOTKEYS.with_borrow_mut(|hotkeys| {
                    if let Some(hotkeys) = hotkeys {
                        hotkeys.hold_escape(held.escape);
                        hotkeys.hold_change_mode(held.change_mode);
                    }
                });
            });
        }
        if let Some(overview) = overview
            && let Err(error) = self.app.emit_to("main", "overview", overview)
        {
            log::error!("could not update the window: {error}");
        }
        if tray_changed {
            #[cfg(desktop)]
            {
                let (look, summary, can_copy) = tray;
                self.on_main_thread(move |shell| shell.tray.show(look, &summary, can_copy));
            }
            #[cfg(mobile)]
            {
                let (look, summary, _) = tray;
                self.app.state::<Recorder>().show(look, summary);
            }
        }
        result
    }

    #[expect(clippy::too_many_lines, reason = "one reaction after another")]
    fn on_engine_event(&self, event: &Event) {
        // Transcripts and dictations stay out of the log.
        match event {
            // Many a second, for the overlay only.
            Event::Dictation(DictationEvent::Level(level)) => {
                #[cfg(desktop)]
                if self.app.get_webview_window(overlay::LABEL).is_some()
                    && let Err(error) = self.app.emit_to(overlay::LABEL, "level", level)
                {
                    log::error!("could not update the dictation overlay: {error}");
                }
                return;
            }
            Event::Segment(_) => log::info!("engine: Segment"),
            Event::Dictation(DictationEvent::Done(dictated)) => log::info!(
                "engine: dictation done, {} words{}",
                dictated.text.split_whitespace().count(),
                dictated
                    .unwritten
                    .as_ref()
                    .map_or_else(String::new, |why| format!(", as heard: {why}"))
            ),
            Event::WriteAgain(WriteAgainEvent::Done(_)) => {
                log::info!("engine: a dictation was written again");
            }
            Event::Rewrite(RewriteEvent::Done(rewritten)) => {
                log::info!("engine: rewrite done by {}", rewritten.author);
            }
            _ => log::info!("engine: {event:?}"),
        }
        // These change the open meeting's details without changing the list.
        let detail_changed = matches!(
            event,
            Event::Segment(_)
                | Event::RecordingPaused { .. }
                | Event::RecordingResumed { .. }
                | Event::MomentMarked { .. }
                | Event::NotesReady { .. }
                // A meeting's note status, or an event's note, changed.
                | Event::Obsidian(
                    ObsidianEvent::LinkChanged { .. } | ObsidianEvent::NoteOpened { .. }
                )
        );
        let cancel_seq = self.download_cancel_seq.load(Ordering::Acquire);
        let mut reaction = self.change_meetings(|state| {
            let reaction = state.apply(event);
            // Notes written later, or a transcript done again, replace the
            // export.
            if let Event::MeetingReady { meeting }
            | Event::NotesReady { meeting }
            | Event::Redone { meeting, .. } = event
            {
                state.export_ready(*meeting);
            }
            let stored = detail_changed || reaction.reload;
            (reaction, stored)
        });
        // Another meeting may have come on screen, which leaves nothing to
        // stop this one with.
        let hidden = self.read(|state| {
            state
                .playhead
                .is_some_and(|playhead| state.shown() != Some(playhead.meeting))
        });
        if hidden {
            self.stop_playback();
        }
        // A start that failed leaves the look as it was, so the notification
        // never hears of it; the Bluetooth mic it turned on is released here.
        #[cfg(mobile)]
        if matches!(event, Event::Error(_))
            && self.read(|state| !state.is_recording() && !state.starting)
        {
            self.app.state::<Recorder>().release_mic();
        }
        if reaction.show_window {
            self.show_window();
        }
        if let Some(chime) = reaction.chime {
            self.play_chime(chime);
        }
        if let Some(speech) = reaction.activate_speech {
            self.change_setting(SettingsChange::ActivatePendingSpeech(speech));
        }
        if let Some(next) = reaction.next_download {
            let sent = {
                let guard = locked(&self.engine);
                if self.download_cancel_seq.load(Ordering::Acquire) != cancel_seq {
                    false
                } else if let Some(engine) = guard.as_ref() {
                    if engine.send(Command::DownloadModels(next)).is_err() {
                        log::error!("the engine thread has stopped");
                    }
                    true
                } else {
                    false
                }
            };
            if !sent {
                self.change(|state| {
                    if state.models.download.is_some_and(|(p, _)| p == next) {
                        state.models.download = None;
                    }
                });
            }
        }
        match reaction.dictation.take() {
            Some(Next::Paste {
                text,
                into,
                dictated,
            }) => self.paste(text, into, dictated),
            Some(Next::Copy { text, id }) => {
                let app = self.app.clone();
                Self::copy(text, move |copied| {
                    app.state::<Self>()
                        .change(|state| state.dictation.copied_again(id, copied));
                });
            }
            Some(Next::Send(command)) => self.send_now(command),
            None => {}
        }
    }

    pub fn toggle_recording(&self) {
        self.send(self.read(AppState::toggle_recording));
    }

    /// Pauses or resumes. Without a recording there is nothing to pause.
    pub fn toggle_pause(&self) {
        if let Some(command) = self.read(AppState::toggle_pause) {
            self.send(command);
        }
    }

    /// Marks the current moment in the active recording (#108). Without a
    /// recording there is nothing to mark.
    pub fn mark_moment(&self) {
        if let Some(command) = self.read(AppState::mark_moment) {
            self.send(command);
        }
    }

    /// A shortcut's keys went down (`pressed`) or came up.
    /// `at` is when the key moved, not when the main thread got to it, so
    /// a tap stays a tap while the main thread is busy.
    fn on_hotkey(&self, which: Shortcut, pressed: bool, at: Instant) {
        // While the settings wait for new keys, the old ones must not act.
        let (capturing, paste_on_release) = self.read(|state| {
            (
                state.capturing_shortcut.is_some(),
                state.shortcuts_mode == ShortcutsMode::Portal,
            )
        });
        if capturing {
            return;
        }
        match (which, pressed) {
            (Shortcut::Record, true) => self.toggle_recording(),
            (Shortcut::Pause, true) => self.toggle_pause(),
            (Shortcut::Mark, true) => self.mark_moment(),
            (Shortcut::Dictate, true) => self.dictate(|d| d.press(at)),
            (Shortcut::Dictate, false) => self.dictate(|d| d.release(at)),
            (Shortcut::Command, true) => {
                let writer = self.read(|state| state.settings.command_writer());
                self.dictate(|d| d.press_command(at, writer));
            }
            // The keys are up, so the selection can be copied.
            (Shortcut::Command, false) => {
                self.dictate(|d| d.release(at));
                self.read_selection();
            }
            // Under the Wayland portal, `paste.rs` cannot poll physical key
            // state, so trigger Paste Last on release after modifiers clear.
            (Shortcut::PasteLast, pressed) if pressed != paste_on_release => self.paste_last(),
            (Shortcut::ChangeMode, true) => self.change_mode(),
            (
                Shortcut::Record
                | Shortcut::Pause
                | Shortcut::Mark
                | Shortcut::PasteLast
                | Shortcut::ChangeMode,
                _,
            ) => {}
        }
    }

    /// Starts a hands-free dictation from Monday's window. Its text goes
    /// where the cursor is, as with the key.
    #[cfg(desktop)]
    pub fn start_dictation(&self) {
        self.dictate(Dictation::begin);
    }

    /// Stops listening and writes what was said.
    #[cfg(desktop)]
    pub fn finish_dictation(&self) {
        self.dictate(Dictation::finish);
    }

    /// Starts or finishes a hands-free dictation, as `monday dictate` does.
    pub fn toggle_dictation(&self) {
        self.dictate(Dictation::toggle);
    }

    /// Starts or finishes a hands-free command, as `monday command` does.
    pub fn toggle_command(&self) {
        let writer = self.read(|state| state.settings.command_writer());
        self.dictate(|d| d.toggle_command(writer));
        self.read_selection();
    }

    /// Stops a dictation or command and pastes nothing.
    pub fn cancel_dictation(&self) {
        self.dictate(Dictation::cancel);
    }

    /// Opens the list of modes while dictating, then moves down it, as
    /// `monday change-mode` does.
    pub fn change_mode(&self) {
        self.choose_mode(Dictation::change_mode);
    }

    /// Changes the mode of the dictation under way with `f`, which says
    /// whether it did.
    pub fn choose_mode(&self, f: impl FnOnce(&mut Dictation, &Modes) -> bool) {
        let _in_order = locked(&self.dictating);
        if let Some(command) = self.change(|state| state.choose_mode(f)) {
            self.send_now(command);
        }
    }

    /// Pastes the last dictation again, where the user is typing now.
    pub fn paste_last(&self) {
        if let Some(text) = self.change(|state| state.dictation.paste_last()) {
            self.paste(text, Destination::Focused, true);
        }
    }

    /// Copies the selection for the command under way, on a thread of its
    /// own, if it has not been read yet.
    fn read_selection(&self) {
        let Some(run) = self.change(|state| state.dictation.selection_wanted()) else {
            return;
        };
        let (with, overrides) =
            self.read(|state| (state.settings.paste_with, state.settings.paste_apps.clone()));
        let app = self.app.clone();
        let spawned = thread::Builder::new()
            .name("selection".into())
            .spawn(move || {
                let (selected, window) = paste::read_selection(with, &overrides);
                log::info!(
                    "command: selection {}, window {}",
                    match &selected {
                        paste::Selected::Text(text) =>
                            format!("of {} characters", text.chars().count()),
                        other => format!("{other:?}"),
                    },
                    if window.is_some() { "known" } else { "unknown" }
                );
                app.state::<Self>()
                    .dictate(|d| d.selected(run, selected, window));
            });
        if let Err(error) = spawned {
            log::error!("could not read the selection: {error}");
            self.dictate(|d| {
                d.selected(run, paste::Selected::Unreadable(Pasted::NoClipboard), None)
            });
        }
    }

    /// Copies the last dictation, for the tray. Clicking the tray moves
    /// focus away from the app the user was in, so it does not paste.
    pub fn copy_last(&self) {
        if let Some(text) = self.read(|state| state.dictation.last().map(str::to_owned)) {
            Self::copy(text, |_| {});
        }
    }

    /// Puts a dictation on the clipboard, on a thread of its own, which
    /// then tells `done` whether it worked.
    fn copy(text: String, done: impl FnOnce(bool) + Send + 'static) {
        let request = Paste {
            text,
            with: PasteWith::CopyOnly,
            overrides: Vec::new(),
            space: false,
            enter: false,
            into: Destination::Focused,
        };
        let spawned = thread::Builder::new().name("copy".into()).spawn(move || {
            let outcome = paste::paste(&request);
            log::info!("copy a dictation: {outcome:?}");
            done(outcome == Pasted::Copied);
        });
        if let Err(error) = spawned {
            log::error!("could not copy a dictation: {error}");
        }
    }

    /// Forgets the recent dictations.
    pub fn clear_dictations(&self) {
        self.change(|state| state.dictation.clear());
    }

    /// What the dictation overlay shows now, for its page as it loads.
    pub fn overlay_view(&self) -> Option<OverlayView> {
        self.read(OverlayView::new)
    }

    /// Opens the desktop's native shortcut configuration dialog on Wayland
    /// desktops that provide the XDG `GlobalShortcuts` portal.
    pub fn configure_shortcuts(&self) -> Result<(), String> {
        #[cfg(target_os = "linux")]
        {
            let handle = locked(&self.portal).clone().ok_or_else(|| {
                "Your desktop does not provide the XDG GlobalShortcuts portal.".to_owned()
            })?;
            handle.configure()
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = self;
            Err("Desktop shortcut configuration is only available on Linux.".to_owned())
        }
    }

    /// Starts the XDG `GlobalShortcuts` portal listener after `Shell` is
    /// managed by Tauri so callbacks can access it directly without polling.
    #[cfg(target_os = "linux")]
    pub fn start_portal_hotkeys(&self) {
        let settings = self.read(|state| state.settings.clone());
        let sink = Arc::new(ShellPortalSink {
            app: self.app.clone(),
        });
        portal::start(&settings, sink);
    }

    #[cfg(target_os = "linux")]
    fn attach_portal(&self, handle: PortalHandle, portal_state: PortalState) {
        *locked(&self.portal) = Some(handle);
        self.change(|state| state.apply_portal_state(portal_state));
    }

    #[cfg(target_os = "linux")]
    fn detach_portal(&self) {
        *locked(&self.portal) = None;
        self.cancel_dictation();
        self.change(AppState::clear_portal_state);
    }

    fn dictate(&self, f: impl FnOnce(&mut Dictation) -> Option<Command>) {
        let in_order = locked(&self.dictating);
        let mut started = false;
        for command in self.change(|state| state.dictate(f)) {
            let dictation = command == Command::StartDictation;
            started |= dictation;
            // The chime plays as the microphone opens, except while a meeting
            // records so it does not play into the meeting's system audio.
            let opens_mic = dictation || command == Command::StartInstruction;
            if opens_mic && self.read(|state| state.settings.chimes && !state.is_recording()) {
                self.play_chime(Chime::Start);
            }
            self.send_now(command);
        }
        drop(in_order);
        // After the start, which the mode it finds must follow.
        if started {
            self.note_origin();
        }
    }

    /// Asks the desktop, on a thread of its own, which window the dictation
    /// starting now is in, so its text goes nowhere else, and which app that
    /// is, which picks its mode.
    fn note_origin(&self) {
        let Some(run) = self.read(|state| state.dictation.origin_wanted()) else {
            return;
        };
        let app = self.app.clone();
        let spawned = thread::Builder::new().name("origin".into()).spawn(move || {
            let front = paste::front();
            log::info!(
                "dictation: window {}, app {:?}",
                if front.window.is_some() {
                    "known"
                } else {
                    "unknown"
                },
                front.app
            );
            app.state::<Self>()
                .choose_mode(|dictation, modes| dictation.started_in(run, front, modes));
        });
        if let Err(error) = spawned {
            log::error!("could not ask which window is in front: {error}");
            self.choose_mode(|dictation, modes| dictation.started_in(run, Front::default(), modes));
        }
    }

    /// Pastes text on its own thread, which waits for the keys to come up
    /// and the app to read the clipboard. Only `dictated` text gets the
    /// space and Enter the settings ask for: a rewrite replaces the
    /// selection exactly.
    fn paste(&self, text: String, into: Destination, dictated: bool) {
        let request = self.read(|state| Paste {
            text,
            with: state.settings.paste_with,
            overrides: state.settings.paste_apps.clone(),
            space: dictated && state.settings.paste_space,
            enter: dictated && state.settings.paste_enter,
            into,
        });
        let app = self.app.clone();
        let spawned = thread::Builder::new().name("paste".into()).spawn(move || {
            let outcome = paste::paste(&request);
            log::info!("dictation: {outcome:?}");
            app.state::<Self>()
                .change(|state| state.dictation.pasted(outcome));
        });
        if let Err(error) = spawned {
            log::error!("could not paste: {error}");
            self.change(|state| state.dictation.pasted(Pasted::NoClipboard));
        }
    }

    /// Tells the overlay about a new pill and shows or hides it. With the
    /// overlay turned off, only problems show. A pill that lasts is hidden
    /// once its time is up, unless another has replaced it.
    #[cfg_attr(
        mobile,
        expect(unused_variables, clippy::unused_self, reason = "desktop only")
    )]
    fn show_pill(&self, seq: u32, view: Option<OverlayView>, overlay_on: bool) {
        #[cfg(desktop)]
        {
            let lasts = view.as_ref().and_then(|view| view.pill.lasts());
            let shown = view.filter(|view| overlay_on || view.always_shows());
            let place = shown.as_ref().map(|view| Place {
                at: view.at,
                tall: view.choices.is_some(),
            });
            if let Some(view) = shown
                && self.app.get_webview_window(overlay::LABEL).is_some()
                && let Err(error) = self.app.emit_to(overlay::LABEL, "pill", view)
            {
                log::error!("could not update the dictation overlay: {error}");
            }
            self.on_main_thread(move |shell| overlay::show(&shell.app, place));
            if let Some(lasts) = lasts {
                let app = self.app.clone();
                let spawned = thread::Builder::new()
                    .name("pill-timer".into())
                    .spawn(move || {
                        thread::sleep(lasts);
                        app.state::<Self>()
                            .change(|state| state.dictation.expire(seq));
                    });
                if let Err(error) = spawned {
                    log::error!("could not time the dictation overlay: {error}");
                }
            }
        }
    }

    /// Whether closing the main window destroys its `WebView` to free memory.
    #[cfg(desktop)]
    pub fn release_window_memory(&self) -> bool {
        locked(&self.ui).state.settings.release_window_memory
    }

    /// Brings the window forward, recreating it if it was closed to the tray.
    /// On Android the app is its window, which the user opens.
    #[cfg_attr(mobile, expect(clippy::unused_self, reason = "desktop only"))]
    pub fn show_window(&self) {
        #[cfg(desktop)]
        self.show_desktop_window(OpenAction::Show);
    }

    /// Brings the window forward and opens Settings.
    #[cfg(desktop)]
    pub fn open_settings(&self) {
        self.show_desktop_window(OpenAction::OpenSettings);
    }

    /// Records the `"main"` window's normal bounds and maximized state before
    /// it closes to the tray so reopening restores where the user left it.
    #[cfg(desktop)]
    pub fn remember_window_geometry(&self, window: &Window) {
        if window.is_minimized().unwrap_or(false) {
            return;
        }
        let maximized = window.is_maximized().unwrap_or(false);
        let mut ui = locked(&self.ui);
        let mut geometry = ui.main_window.last_geometry.unwrap_or_default();
        geometry.maximized = maximized;
        if !maximized {
            if let (Ok(scale), Ok(size)) = (window.scale_factor(), window.inner_size()) {
                let logical = size.to_logical::<f64>(scale);
                if logical.width > 0.0 && logical.height > 0.0 {
                    geometry.size = Some((logical.width, logical.height));
                }
            }
            if let Ok(pos) = window.outer_position() {
                // Wayland reports (0, 0) when window coordinates are unavailable.
                #[cfg(target_os = "linux")]
                let usable = pos.x != 0 || pos.y != 0;
                #[cfg(not(target_os = "linux"))]
                let usable = true;
                if usable {
                    geometry.position = Some(pos);
                }
            }
        }
        ui.main_window.last_geometry = Some(geometry);
    }

    /// Hides `"main"` immediately and asks the page to flush any pending notes
    /// before tearing down the window. If the page has not finished mounting
    /// yet, the flush is queued until `window_ready`; if a note write fails or
    /// unsaved Settings edits are open, the window stays hidden rather than
    /// risking data loss.
    #[cfg(desktop)]
    pub fn begin_window_close(&self, window: &Window) {
        self.remember_window_geometry(window);
        if let Err(error) = window.hide() {
            log::error!("could not hide the window: {error}");
        }
        let seq = self.close_seq.fetch_add(1, Ordering::AcqRel) + 1;
        let ready = {
            let mut ui = locked(&self.ui);
            if ui.main_window.ready {
                true
            } else {
                ui.main_window.pending_close = Some(seq);
                false
            }
        };
        if ready && let Err(error) = self.app.emit_to("main", "flush-before-close", seq) {
            log::warn!("could not flush notes before closing window: {error}");
        }
    }

    /// Marks `"main"` ready to receive window-level events and delivers any
    /// actions or pending close flush queued while it was loading.
    #[cfg(desktop)]
    pub fn on_main_window_ready(&self) {
        let (open_settings, reset_appearance, pending_close) = {
            let mut ui = locked(&self.ui);
            ui.main_window.ready = true;
            (
                std::mem::take(&mut ui.main_window.pending_open_settings),
                std::mem::take(&mut ui.main_window.pending_reset_appearance),
                ui.main_window.pending_close.take(),
            )
        };
        if open_settings {
            self.emit_open_action(OpenAction::OpenSettings);
        }
        if reset_appearance {
            self.emit_open_action(OpenAction::ResetAppearance);
        }
        if let Some(seq) = pending_close
            && self.close_seq.load(Ordering::Acquire) == seq
            && let Err(error) = self.app.emit_to("main", "flush-before-close", seq)
        {
            log::warn!("could not flush notes before closing window: {error}");
        }
    }

    /// Cleans up main-window state when `"main"` is destroyed.
    #[cfg(desktop)]
    pub fn on_main_window_destroyed(&self) {
        self.reset_mic_test();
        let mut ui = locked(&self.ui);
        let last_geometry = ui.main_window.last_geometry;
        ui.main_window = MainWindowState {
            last_geometry,
            ..MainWindowState::default()
        };
    }

    #[cfg(desktop)]
    fn emit_open_action(&self, action: OpenAction) {
        match action {
            OpenAction::Show => {}
            OpenAction::OpenSettings => {
                if let Err(error) = self.app.emit_to("main", "open-settings", ()) {
                    log::error!("could not open the settings: {error}");
                }
            }
            OpenAction::ResetAppearance => {
                if let Err(error) = self.app.emit_to("main", "reset-appearance", ()) {
                    log::error!("could not reset the appearance: {error}");
                }
            }
        }
    }

    /// Returns `true` once when a flushed close is ready to let Tauri tear
    /// down `"main"` cleanly without `prevent_close()`.
    #[cfg(desktop)]
    pub fn take_allow_main_close(&self) -> bool {
        self.allow_main_close.swap(false, Ordering::AcqRel)
    }

    /// Destroys the `"main"` window if no newer reopen or close superseded `seq`.
    #[cfg(desktop)]
    pub fn finish_window_close(&self, seq: Option<u64>) {
        self.on_main_thread(move |shell| {
            let current = shell.close_seq.load(Ordering::Acquire);
            if let Some(expected) = seq
                && current != expected
            {
                return;
            }
            if let Some(window) = shell.app.get_webview_window("main")
                && !window.is_visible().unwrap_or(false)
            {
                shell.allow_main_close.store(true, Ordering::Release);
                if let Err(error) = window.close() {
                    shell.allow_main_close.store(false, Ordering::Release);
                    log::error!("could not close the window: {error}");
                }
            }
        });
    }

    #[cfg(desktop)]
    fn show_desktop_window(&self, action: OpenAction) {
        // Cancel any in-flight flush-before-close teardown.
        self.close_seq.fetch_add(1, Ordering::AcqRel);
        self.allow_main_close.store(false, Ordering::Release);
        self.on_main_thread(move |shell| {
            if let Some(window) = shell.app.get_webview_window("main") {
                let shown = window
                    .show()
                    .and_then(|()| window.unminimize())
                    .and_then(|()| window.set_focus());
                if let Err(error) = shown {
                    log::error!("could not show the window: {error}");
                }
                if matches!(action, OpenAction::Show) {
                    locked(&shell.ui).main_window.pending_close = None;
                } else {
                    let ready = {
                        let mut ui = locked(&shell.ui);
                        ui.main_window.pending_close = None;
                        if ui.main_window.ready {
                            true
                        } else {
                            match action {
                                OpenAction::Show => {}
                                OpenAction::OpenSettings => {
                                    ui.main_window.pending_open_settings = true;
                                }
                                OpenAction::ResetAppearance => {
                                    ui.main_window.pending_reset_appearance = true;
                                }
                            }
                            false
                        }
                    };
                    if ready {
                        shell.emit_open_action(action);
                    }
                }
                return;
            }
            let started = Instant::now();
            let mut config = shell.window_config.clone();
            let geometry = {
                let mut ui = locked(&shell.ui);
                let last_geometry = ui.main_window.last_geometry;
                ui.main_window = MainWindowState {
                    last_geometry,
                    ..MainWindowState::default()
                };
                last_geometry
            };
            if let Some((width, height)) = geometry.and_then(|g| g.size) {
                config.width = width;
                config.height = height;
            }
            match action {
                OpenAction::Show => {}
                OpenAction::OpenSettings => {
                    config.url = WebviewUrl::App("index.html?settings=1".into());
                }
                OpenAction::ResetAppearance => {
                    config.url = WebviewUrl::App("index.html?reset-appearance".into());
                }
            }
            match WebviewWindowBuilder::from_config(&shell.app, &config)
                .and_then(WebviewWindowBuilder::build)
            {
                Ok(window) => {
                    if let Some(pos) = geometry.and_then(|g| g.position) {
                        let _ = window.set_position(pos);
                    }
                    if geometry.is_some_and(|g| g.maximized) {
                        let _ = window.maximize();
                    }
                    let _ = window.set_focus();
                    log::info!(
                        "reopened main window in {:.0} ms",
                        started.elapsed().as_secs_f64() * 1000.0
                    );
                }
                Err(error) => log::error!("could not reopen the window: {error}"),
            }
        });
    }

    /// Imports a file dropped on the window. Only one file is imported at a
    /// time, so of several the first is taken and the user told.
    pub fn import_dropped(&self, paths: &[PathBuf]) {
        let files: Vec<&PathBuf> = paths.iter().filter(|p| p.is_file()).collect();
        let note = match files.as_slice() {
            [] => Some("Drop an audio file to import it; folders cannot be imported.".to_owned()),
            [_] => None,
            [first, ..] => Some(format!(
                "Monday imports one file at a time; importing {}.",
                first.file_name().unwrap_or_default().to_string_lossy()
            )),
        };
        if let Some(note) = note {
            self.change(|state| state.problem(note));
        }
        if let Some(&file) = files.first() {
            self.send(Command::ImportFile(file.clone()));
        }
    }

    /// Applies and saves one preference, on the main thread, where the
    /// shortcuts are. The outcome shows in the next overview.
    pub fn change_setting(&self, change: SettingsChange) {
        self.on_main_thread(move |shell| {
            let speed_changed = matches!(change, SettingsChange::PlaybackSpeed(_));
            let commands = HOTKEYS.with_borrow_mut(|hotkeys| {
                let (commands, _) = shell.change_before_emit(
                    |state| {
                        let before_seq = state.calendar.source_seq;
                        let shortcuts = hotkeys.as_mut().map(|h| h as &mut dyn Shortcuts);
                        let commands =
                            state.apply_settings(change, shortcuts, &shell.settings_path);
                        let next_calendar = (state.calendar.source_seq != before_seq)
                            .then(|| state.settings.calendar_source(&state.calendar.links));
                        ((commands, next_calendar), false)
                    },
                    |(_, next_calendar)| {
                        // Queue the new calendar source before emitting `overview`
                        // so the frontend's refetch always hits the new source.
                        if let Some(source) = next_calendar {
                            shell.use_calendar(source.clone());
                        }
                    },
                );
                commands
            });
            for command in commands {
                // Files stay the source of audio while replaying.
                if shell.replaying && matches!(command, Command::UseDevices(_)) {
                    continue;
                }
                #[cfg(mobile)]
                if let Command::UseDevices(devices) = &command
                    && shell.read(AppState::is_recording)
                {
                    shell.switch_mic(devices.mic.clone(), command);
                    continue;
                }
                shell.send(command);
            }
            // A stream keeps its speed, so carry on with a new one.
            if speed_changed && shell.read(|state| state.playhead.is_some_and(|p| p.playing)) {
                shell.resume_playback();
            }
        });
    }

    /// Stages a parsed settings bundle and returns a token for the window to
    /// reference when confirming or cancelling the import.
    pub fn stage_settings_import(&self, bundle: SettingsBundle) -> u64 {
        let token = self.next_import_token.fetch_add(1, Ordering::AcqRel);
        *locked(&self.pending_import) = Some(PendingImport {
            token,
            bundle,
            applying: false,
        });
        token
    }

    /// Discards a staged settings import if its token matches.
    pub fn cancel_settings_import(&self, token: u64) {
        let mut pending = locked(&self.pending_import);
        if pending.as_ref().is_some_and(|entry| entry.token == token) {
            *pending = None;
        }
    }

    fn release_settings_import(&self, token: u64) {
        let mut pending = locked(&self.pending_import);
        if let Some(entry) = pending.as_mut()
            && entry.token == token
        {
            entry.applying = false;
        }
    }

    /// Applies the selected sections of a staged settings import bundle.
    pub fn import_settings_bundle(
        &self,
        options: views::SettingsImportOptions,
    ) -> Result<views::SettingsImportResult, String> {
        let bundle = {
            let mut pending = locked(&self.pending_import);
            match pending.as_mut() {
                Some(entry) if entry.token == options.token => {
                    if entry.applying {
                        return Err("That import is already in progress.".into());
                    }
                    entry.applying = true;
                    entry.bundle.clone()
                }
                _ => {
                    return Err(
                        "That import file is no longer loaded. Choose the file again.".into(),
                    );
                }
            }
        };

        let result = self.run_settings_import(bundle, &options);
        if result.is_ok() {
            self.cancel_settings_import(options.token);
        } else {
            self.release_settings_import(options.token);
        }
        result
    }

    fn run_settings_import(
        &self,
        bundle: SettingsBundle,
        options: &views::SettingsImportOptions,
    ) -> Result<views::SettingsImportResult, String> {
        let imported_settings = if options.include_settings {
            bundle.parse_settings()?
        } else {
            None
        };
        let imported_modes = options
            .include_modes
            .then(|| bundle.modes.clone())
            .flatten();
        let imported_words = options
            .include_word_list
            .then(|| bundle.word_list.clone())
            .flatten();

        let settings_imported = imported_settings.is_some();
        let appearance = options
            .include_settings
            .then_some(bundle.appearance)
            .flatten();
        let reading = options.include_settings.then_some(bundle.reading).flatten();

        if !settings_imported
            && appearance.is_none()
            && reading.is_none()
            && imported_modes.is_none()
            && imported_words.is_none()
        {
            return Err("Choose at least one section to import.".into());
        }

        // Validate word-list replace up front before touching settings or modes.
        let prepared_words = if let Some(entries) = imported_words {
            let replace = options.word_list_strategy == ImportStrategy::Replace;
            let new_rules: Vec<monday_core::word_list::NewRule> = entries
                .iter()
                .map(monday_core::word_list::NewRule::from)
                .collect();
            if replace && !new_rules.is_empty() && !new_rules.iter().any(|rule| rule.tidy().is_ok())
            {
                return Err("No valid word rules were found in the import.".into());
            }
            Some((new_rules, replace))
        } else {
            None
        };

        // Apply settings and modes first (saves settings.json before mutating
        // memory) so a disk error never replaces the word list or rewrites
        // past transcripts.
        let modes_outcome = if imported_settings.is_some() || imported_modes.is_some() {
            self.apply_imported_settings_on_main_thread(
                imported_settings,
                imported_modes,
                options.modes_strategy,
            )?
        } else {
            ImportedModes::default()
        };

        let (word_rules_added, word_rules_skipped, word_rules_replaced) =
            if let Some((new_rules, replace)) = prepared_words {
                let imported = self.change_meetings(|state| {
                    let store = state.library.store();
                    let imported = match store.import_word_rules(&new_rules, replace) {
                        Ok(imported) => imported,
                        Err(error) => return (Err(error.to_string()), false),
                    };
                    if options.fix_past_meetings
                        && let Err(error) = store.refix(None)
                    {
                        state.problem(format!(
                            "Word list imported, but past meetings could not be updated: {error}"
                        ));
                    }
                    (Ok(imported), true)
                })?;
                (
                    u32::try_from(imported.added).unwrap_or(u32::MAX),
                    u32::try_from(imported.skipped).unwrap_or(u32::MAX),
                    replace,
                )
            } else {
                (0, 0, false)
            };

        Ok(views::SettingsImportResult {
            settings_imported: settings_imported || appearance.is_some() || reading.is_some(),
            appearance,
            reading,
            modes_added: u32::try_from(modes_outcome.added).unwrap_or(u32::MAX),
            modes_skipped: u32::try_from(modes_outcome.skipped).unwrap_or(u32::MAX),
            modes_replaced: modes_outcome.replaced,
            word_rules_added,
            word_rules_skipped,
            word_rules_replaced,
        })
    }

    fn apply_imported_settings_on_main_thread(
        &self,
        imported_settings: Option<Settings>,
        imported_modes: Option<Modes>,
        modes_strategy: ImportStrategy,
    ) -> Result<ImportedModes, String> {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let cancelled = Arc::new(AtomicBool::new(false));
        let cancelled_on_main = Arc::clone(&cancelled);
        self.on_main_thread(move |shell| {
            if cancelled_on_main.load(Ordering::Acquire) {
                return;
            }
            let speed_before = shell.read(|state| state.settings.playback_speed);
            let applied = HOTKEYS.with_borrow_mut(|hotkeys| {
                let (result, _) = shell.change_before_emit(
                    |state| {
                        let before_seq = state.calendar.source_seq;
                        let shortcuts = hotkeys.as_mut().map(|h| h as &mut dyn Shortcuts);
                        let applied = state.apply_imported_settings(
                            imported_settings,
                            imported_modes.as_ref().map(|m| (m, modes_strategy)),
                            shortcuts,
                            &shell.settings_path,
                        );
                        let next_calendar = (applied.is_ok()
                            && state.calendar.source_seq != before_seq)
                            .then(|| state.settings.calendar_source(&state.calendar.links));
                        ((applied, next_calendar), false)
                    },
                    |(_, next_calendar)| {
                        if let Some(source) = next_calendar {
                            shell.use_calendar(source.clone());
                        }
                    },
                );
                result
            });
            match applied {
                Ok((commands, outcome)) => {
                    for command in commands {
                        if shell.replaying && matches!(command, Command::UseDevices(_)) {
                            continue;
                        }
                        #[cfg(mobile)]
                        if let Command::UseDevices(devices) = &command
                            && shell.read(AppState::is_recording)
                        {
                            shell.switch_mic(devices.mic.clone(), command);
                            continue;
                        }
                        shell.send(command);
                    }
                    let speed_after = shell.read(|state| state.settings.playback_speed);
                    if speed_after != speed_before
                        && shell.read(|state| state.playhead.is_some_and(|p| p.playing))
                    {
                        shell.resume_playback();
                    }
                    let _ = tx.send(Ok(outcome));
                }
                Err(error) => {
                    let _ = tx.send(Err(error));
                }
            }
        });
        if let Ok(result) = rx.recv_timeout(Duration::from_secs(10)) {
            result
        } else {
            cancelled.store(true, Ordering::Release);
            Err("Timed out applying imported settings.".to_owned())
        }
    }

    /// Moves a recording to another mic on Android: the new mic's
    /// Bluetooth link goes on (or the old one off) before the engine opens
    /// it. That waits for the headset, so not on the main thread.
    #[cfg(mobile)]
    fn switch_mic(&self, mic: Option<String>, command: Command) {
        let app = self.app.clone();
        let spawned = thread::Builder::new()
            .name("switch-mic".into())
            .spawn(move || {
                app.state::<Recorder>().use_mic(mic.as_deref());
                app.state::<Self>().send(command);
            });
        if let Err(error) = spawned {
            log::warn!("could not start the mic switch's thread: {error}");
        }
    }

    pub fn data_dir(&self) -> &DataDir {
        &self.data_dir
    }

    /// Lists the templates again after one was saved or deleted.
    pub fn reload_templates(&self) {
        let templates = templates::list(&self.data_dir);
        self.change(|state| state.templates = templates);
    }

    pub fn write_notes(&self, meeting: MeetingId, choice: NotesChoice, template: TemplateId) {
        // Keep provider changes and requests in order on the main thread.
        self.on_main_thread(move |shell| {
            let provider = shell.change(|state| {
                if state.writing_notes.contains(&meeting) {
                    return None;
                }
                let Some(provider) = state.settings.provider(choice) else {
                    state.problem(
                        "Choose a notes provider first (or configure Ollama in Providers).".into(),
                    );
                    return None;
                };
                if !state.library.meetings.iter().any(|item| {
                    item.id == meeting && matches!(item.state, MeetingState::Ready { .. })
                }) {
                    state.problem(
                        "Meeting notes can be written once the transcript is ready.".into(),
                    );
                    return None;
                }
                state.start_writing_notes(meeting);
                Some(provider)
            });
            if let Some(provider) = provider {
                shell.send(Command::WriteNotes {
                    meeting,
                    template,
                    provider,
                });
            }
        });
    }

    pub fn is_replaying(&self) -> bool {
        self.replaying
    }

    /// Puts the player at a point in the meeting on screen, playing or paused.
    /// Anything already playing stops. A failure is shown as a problem.
    /// Another meeting is ignored: it was left while this was on its way.
    pub fn seek(&self, meeting: MeetingId, at: Duration, playing: bool) {
        self.start_playback(
            &mut locked(&self.player),
            Playhead {
                meeting,
                at,
                playing,
                example: None,
            },
        );
    }

    pub fn play_example(
        &self,
        meeting: MeetingId,
        segment: monday_core::meeting::SegmentId,
        at: Option<Duration>,
        playing: bool,
    ) -> Result<(), String> {
        let mut player = locked(&self.player);
        let playhead = self.read(|state| state.example_player(meeting, segment, at, playing))?;
        self.start_playback(&mut player, playhead);
        Ok(())
    }

    pub fn back_to_meeting(&self) {
        let mut player = locked(&self.player);
        if self.read(|state| state.playhead.is_some_and(|p| p.example.is_some())) {
            player.stop();
            self.change(|state| state.playhead = state.playhead.and_then(Playhead::after_example));
        }
    }

    /// Plays on from where the player is.
    pub fn resume_playback(&self) {
        let mut player = locked(&self.player);
        if let Some(playhead) = self.read(|state| state.playhead) {
            self.start_playback(
                &mut player,
                Playhead {
                    playing: true,
                    ..playhead
                },
            );
        }
    }

    /// Closes the device and keeps the place.
    pub fn pause_playback(&self) {
        let mut player = locked(&self.player);
        player.stop();
        self.change(|state| {
            if let Some(playhead) = &mut state.playhead {
                playhead.playing = false;
            }
        });
    }

    pub fn stop_playback(&self) {
        let mut player = locked(&self.player);
        player.stop();
        if self.read(|state| state.playhead.is_some()) {
            self.change(|state| state.playhead = None);
        }
    }

    /// Opens the chosen microphone and sends the window a `mic-test`
    /// reading many times a second until [`Self::stop_mic_test`]. `id` is
    /// the window's number for this start, rising with each one; a start
    /// older than the latest is refused. Returns the device's name.
    pub fn start_mic_test(&self, id: u32) -> Result<String, String> {
        if self.replaying {
            return Err("Monday is replaying audio files, so no microphone is open.".into());
        }
        let devices = self.read(|state| state.settings.devices());
        let mut test = locked(&self.mic_test);
        if id < test.0 {
            return Err("a newer microphone test has started".into());
        }
        test.0 = id;
        // Closes the old test first, in case it holds the device.
        test.1 = None;
        // A Bluetooth mic hears nothing until its link is on.
        #[cfg(mobile)]
        self.app.state::<Recorder>().use_mic(devices.mic.as_deref());
        let name = monday_core::capture::cpal::input_name(devices.mic.as_deref())
            .map_err(|e| e.to_string())?
            .ok_or_else(|| match &devices.mic {
                Some(name) => format!("The microphone \"{name}\" is not connected."),
                None => "There is no microphone.".to_owned(),
            })?;
        let app = self.app.clone();
        let started = MicTest::start(&devices, move |reading| {
            if let Err(error) = app.emit("mic-test", views::MicReading::from(reading)) {
                log::warn!("sending a mic reading: {error}");
            }
        })
        .map_err(|e| e.to_string())?;
        log::info!("mic test on {name}");
        test.1 = Some(started);
        Ok(name)
    }

    /// Stops any active microphone test and resets its request counter when
    /// the main window is destroyed so a reopened page can start from id 1.
    #[cfg(desktop)]
    pub fn reset_mic_test(&self) {
        *locked(&self.mic_test) = (0, None);
    }

    /// Stops test `id`, or any test when `None`. A newer test keeps running.
    /// The window's own stop (`Some`) also releases a Bluetooth mic's link;
    /// a recording that stops the test (`None`) keeps the link on.
    pub fn stop_mic_test(&self, id: Option<u32>) {
        let mut test = locked(&self.mic_test);
        if id.is_none_or(|id| id == test.0) {
            test.1 = None;
            #[cfg(mobile)]
            if id.is_some() {
                self.release_test_mic();
            }
        }
    }

    /// Releases the Bluetooth link a mic test turned on, unless a recording
    /// is using the mic.
    #[cfg(mobile)]
    fn release_test_mic(&self) {
        if self.read(|state| !state.is_recording() && !state.starting) {
            self.app.state::<Recorder>().release_mic();
        }
    }

    /// Plays the last seconds of the mic test on the chosen output, so the
    /// user hears what Monday hears. Stops test `id` first, since playing
    /// while testing would feed the speakers back into the mic.
    pub fn play_mic_test(&self, id: u32) -> Result<(), String> {
        let clip = {
            let mut test = locked(&self.mic_test);
            if id != test.0 {
                return Err("a newer microphone test has started".into());
            }
            test.1.take().map(|test| test.clip())
        };
        // The clip plays in full quality once the headset's link is off.
        #[cfg(mobile)]
        self.release_test_mic();
        let clip = clip
            .filter(|clip| !clip.samples.is_empty())
            .ok_or("Nothing has been heard yet.")?;
        // Also clears a meeting's playhead, which the clip replaces.
        self.stop_playback();
        let output = self.read(|state| state.settings.output.clone());
        let mut player = locked(&self.player);
        let request = player.begin();
        player.start(request, || {
            playback::play(&clip.samples, clip.sample_rate_hz, 1, output.as_deref())
                .map_err(|e| e.to_string())
        })?;
        // Closes the output once the clip ends, unless something replaced it.
        let app = self.app.clone();
        let closing = thread::Builder::new()
            .name("mic-test-playback".into())
            .spawn(move || {
                loop {
                    thread::sleep(PLAY_POLL);
                    let shell = app.state::<Self>();
                    let mut player = locked(&shell.player);
                    if !player.is_latest(request) {
                        return;
                    }
                    if player.stream().is_none_or(playback::Playback::is_finished) {
                        player.finish(request);
                        return;
                    }
                }
            });
        if let Err(error) = closing {
            log::warn!("watching the mic test playback: {error}");
        }
        Ok(())
    }

    /// Reads and plays the meeting on its own thread.
    fn start_playback(&self, player: &mut Player<playback::Playback>, playhead: Playhead) {
        let placed = self.change(|state| state.place_player(playhead));
        if !placed {
            return;
        }
        let request = player.begin();
        if !playhead.playing {
            return;
        }
        let app = self.app.clone();
        let spawned = thread::Builder::new()
            .name("playback".into())
            .spawn(move || {
                app.state::<Self>().run_playback(request, playhead);
            });
        if let Err(error) = spawned {
            self.end_playback(player, request, Some(error.to_string()));
        }
    }

    /// Plays a request until it finishes or another replaces it.
    fn run_playback(&self, request: u64, playhead: Playhead) {
        let at = playhead.at;
        // Clips start at the chosen voice, without another speaker's lead-in.
        let from = if playhead.example.is_some() {
            at
        } else {
            at.saturating_sub(PLAY_MARGIN)
        };
        let started = self
            .load_meeting(playhead, from)
            .and_then(|(mix, speed, output)| {
                locked(&self.player).start(request, || {
                    playback::play_mix(mix, speed, output.as_deref()).map_err(|e| e.to_string())
                })
            });
        if let Err(error) = started {
            return self.end_playback(&mut locked(&self.player), request, Some(error));
        }
        loop {
            let mut player = locked(&self.player);
            if !player.is_latest(request) {
                return;
            }
            let Some(stream) = player.stream().filter(|stream| !stream.is_finished()) else {
                return self.end_playback(&mut player, request, None);
            };
            // The lead-in belongs to what was asked for.
            let moved = at.max(from + stream.played());
            self.move_playhead(
                playhead
                    .example
                    .map_or(moved, |e| moved.min(e.clip.span.end())),
            );
            drop(player);
            thread::sleep(PLAY_POLL);
        }
    }

    /// Tells the window only where the player is: this happens many times a
    /// second. Call it with the player locked, so a move never arrives after
    /// the seek or the stop that outdates it.
    fn move_playhead(&self, at: Duration) {
        if let Some(playhead) = &mut locked(&self.ui).state.playhead {
            playhead.at = at;
        }
        if self.app.get_webview_window("main").is_some()
            && let Err(error) = self.app.emit_to("main", "playhead", views::ms(at))
        {
            log::error!("could not update the window: {error}");
        }
    }

    /// Closes the device and leaves the meeting, unless another request has
    /// taken over.
    fn end_playback(
        &self,
        player: &mut Player<playback::Playback>,
        request: u64,
        error: Option<String>,
    ) {
        if player.finish(request) {
            self.change(|state| {
                state.playhead = state.playhead.and_then(Playhead::after_example);
                if let Some(error) = error {
                    state.problem(format!("could not play: {error}"));
                }
            });
        }
    }

    /// Opens a meeting's tracks, and says how fast and on which output to
    /// play them.
    fn load_meeting(
        &self,
        playhead: Playhead,
        from: Duration,
    ) -> Result<(Mix, f64, Option<String>), String> {
        if self.replaying {
            return Err("nothing plays while files replace the audio devices".into());
        }
        let (tracks, speed, output) = self.read(|state| {
            let tracks = state
                .library
                .store()
                .tracks(playhead.meeting)
                .map_err(|e| e.to_string())?;
            let speed = if playhead.example.is_some() {
                1.0
            } else {
                state.settings.playback_speed()
            };
            Ok::<_, String>((tracks, speed, state.settings.output.clone()))
        })?;
        if tracks.is_empty() {
            return Err("this meeting has no audio".into());
        }
        let mix = if let Some(example) = playhead.example {
            example.clip.open(&tracks, from)
        } else {
            let paths: Vec<_> = tracks.iter().map(|track| &track.audio_path).collect();
            Mix::open(&paths, from)
        }
        .map_err(|e| e.to_string())?;
        Ok((mix, speed, output))
    }

    /// Whether [`Self::shutdown`] has stopped the engine.
    pub fn is_shut_down(&self) -> bool {
        locked(&self.engine).is_none()
    }

    /// Stops and joins the engine, on the main thread. A recording is
    /// stopped and its queued speech transcribed first. Idempotent.
    pub fn shutdown(&self) {
        self.quitting.store(true, Ordering::SeqCst);
        self.stop_playback();
        let Some(engine) = locked(&self.engine).take() else {
            return;
        };
        HOTKEYS.take();
        #[cfg(target_os = "linux")]
        if let Some(portal) = locked(&self.portal).take() {
            portal.close();
        }
        log::info!("quitting: stopping engine thread");
        if engine.shutdown().is_err() {
            log::error!("the engine thread panicked");
        }
        if let Some(bridge) = locked(&self.bridge).take() {
            let _ = bridge.join();
        }
        log::info!("engine thread joined");
    }

    /// Queues `f` on the main thread. Never waits for it.
    fn on_main_thread(&self, f: impl FnOnce(&Self) + Send + 'static) {
        let app = self.app.clone();
        let queued = self.app.run_on_main_thread(move || {
            if let Some(shell) = app.try_state::<Self>() {
                f(&shell);
            }
        });
        if let Err(error) = queued {
            log::error!("the main thread is gone: {error}");
        }
    }
}

impl Ui {
    fn overview(&mut self) -> Overview {
        self.seq += 1;
        Overview::new(&self.state, self.seq, self.revision)
    }
}

/// Registers the shortcuts where Monday owns them. Returns why any of them
/// is not registered.
fn start_hotkeys(app: &AppHandle, settings: &Settings) -> PerShortcut<Option<String>> {
    if !settings::OWN_SHORTCUT {
        return PerShortcut::default();
    }
    let (hotkeys, errors) = Hotkeys::start(settings);
    HOTKEYS.set(hotkeys);
    let app = app.clone();
    GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
        // A key coming up is reported from a thread of its own, but the
        // shortcuts belong to the main thread.
        let at = Instant::now();
        let handler = app.clone();
        let queued = app.run_on_main_thread(move || {
            let pressed = event.state == HotKeyState::Pressed;
            let (which, escape) = HOTKEYS.with_borrow(|hotkeys| {
                hotkeys.as_ref().map_or((None, false), |hotkeys| {
                    (hotkeys.which(event.id), hotkeys.is_escape(event.id))
                })
            });
            let Some(shell) = handler.try_state::<Shell>() else {
                return;
            };
            if escape && pressed {
                shell.cancel_dictation();
            } else if let Some(which) = which {
                shell.on_hotkey(which, pressed, at);
            }
        });
        if let Err(error) = queued {
            log::error!("the main thread is gone: {error}");
        }
    }));
    errors
}

#[cfg(target_os = "linux")]
struct ShellPortalSink {
    app: AppHandle,
}

#[cfg(target_os = "linux")]
impl PortalSink for ShellPortalSink {
    fn on_connected(&self, handle: PortalHandle, portal_state: PortalState) {
        if let Some(shell) = self.app.try_state::<Shell>() {
            shell.attach_portal(handle, portal_state);
        }
    }

    fn on_state(&self, portal_state: PortalState) {
        if let Some(shell) = self.app.try_state::<Shell>() {
            shell.change(|state| state.apply_portal_state(portal_state));
        }
    }

    fn on_action(&self, action: PortalAction, pressed: bool, at: Instant) {
        let app = self.app.clone();
        let queued = self.app.run_on_main_thread(move || {
            let Some(shell) = app.try_state::<Shell>() else {
                return;
            };
            match action {
                PortalAction::Shortcut(which) => shell.on_hotkey(which, pressed, at),
                PortalAction::CancelDictation if pressed => shell.cancel_dictation(),
                PortalAction::CancelDictation => {}
            }
        });
        if let Err(error) = queued {
            log::error!("the main thread is gone: {error}");
        }
    }

    fn on_disconnected(&self) {
        let app = self.app.clone();
        let queued = self.app.run_on_main_thread(move || {
            if let Some(shell) = app.try_state::<Shell>() {
                shell.detach_portal();
            }
        });
        if let Err(error) = queued {
            log::error!("the main thread is gone: {error}");
        }
    }
}
