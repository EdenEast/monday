//! The shell: owns the engine, the UI state, the tray and the shortcuts.
//! On Android the recording notification stands in for the tray.
//!
//! The engine and the UI state have separate locks, and neither is taken
//! while holding the other. Sending a command can wait for the engine, the
//! engine can wait for the bridge thread to take an event, and the bridge
//! thread needs the UI state. The player's lock comes before the UI state's:
//! never take it while holding that one.

use std::cell::RefCell;
use std::error::Error;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::chime::Chime;
use crate::hotkeys::{Hotkeys, Shortcuts};
use crate::library::Library;
use crate::look::Look;
use crate::settings::{self, NotesChoice, PerShortcut, Settings, SettingsChange, Shortcut};
use crate::state::{AppState, ModelState, Playhead, Start};
use global_hotkey::{GlobalHotKeyEvent, HotKeyState};
use monday_core::audio::mix::Mix;
use monday_core::audio::playback;
use monday_core::capture::replay::{Pace, ReplaySource};
use monday_core::data_dir::DataDir;
use monday_core::meeting::{MeetingId, MeetingState};
use monday_core::notes::{TemplateId, templates};
use monday_core::{Command, Config, Engine, Event};
use tauri::{AppHandle, Emitter, Manager};

use crate::player::Player;
#[cfg(mobile)]
use crate::recorder::Recorder;
#[cfg(desktop)]
use crate::tray::Tray;
use crate::views::{self, Overview};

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
    player: Mutex<Player<playback::Playback>>,
    #[cfg(desktop)]
    tray: Tray,
    data_dir: DataDir,
    settings_path: PathBuf,
    /// Audio comes from files, so no device may be used (see [`replay`]).
    replaying: bool,
    /// Set once quitting starts, so no chime plays as the app closes.
    quitting: AtomicBool,
}

struct Ui {
    state: AppState,
    /// Counts changes to stored meetings, so the window knows when to read
    /// the open one again.
    revision: u32,
    /// Counts overviews, so the window can ignore one that arrives late.
    seq: u32,
    /// What the tray shows now.
    shown: Option<(Look, String)>,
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
    pub fn start(app: &AppHandle, data_dir: &DataDir) -> Result<Self, Box<dyn Error>> {
        log::info!("data folder: {}", data_dir.root().display());
        let settings_path = settings::path(data_dir.root());
        let (mut settings, settings_problem) = Settings::load(&settings_path);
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
            .with_notes(settings.notes_setup());
        let config = match replay {
            Some(files) => {
                log::info!("replaying files instead of recording: {files:?}");
                config.with_capture(files)
            }
            None => config.with_capture(settings.devices()),
        };
        let (engine, events) = Engine::start(config)?;
        let library = Library::open(data_dir)?;
        let models_ready = engine.missing_models().is_empty();
        let mut state = AppState::new(models_ready, library, settings, templates);
        if let Some(problem) = settings_problem {
            state.problem(problem);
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
            }),
            player: Mutex::new(Player::new()),
            #[cfg(desktop)]
            tray: Tray::new(app)?,
            data_dir: data_dir.clone(),
            settings_path,
            replaying,
            quitting: AtomicBool::new(false),
        };
        Ok(shell)
    }

    /// First run: without models, start the download (D9). The window is
    /// open and shows its progress.
    pub fn first_run(&self) {
        if self.read(|state| state.models != ModelState::Ready) {
            log::info!("models missing: downloading");
            self.send(Command::DownloadModels);
        }
    }

    /// Queues a command. Its outcome arrives as an engine event.
    pub fn send(&self, command: Command) {
        if command == Command::StartRecording {
            self.start_recording();
        } else {
            self.send_now(command);
        }
    }

    /// Starts a recording, after the start chime if it is on (#18). The
    /// chime ends before capture starts, so neither track records it.
    fn start_recording(&self) {
        let sound = !self.replaying;
        let Some(start) = self.change(|state| state.begin_start(sound)) else {
            return;
        };
        if start == Start::Now {
            return self.start_capture();
        }
        let output = self.read(|state| state.settings.output.clone());
        let app = self.app.clone();
        let spawned = thread::Builder::new().name("chime".into()).spawn(move || {
            if let Err(error) = Chime::Start.play(output.as_deref()) {
                log::warn!("could not play the start chime: {error}");
            }
            app.state::<Self>().start_capture();
        });
        if let Err(error) = spawned {
            log::warn!("could not play the start chime: {error}");
            self.start_capture();
        }
    }

    fn start_capture(&self) {
        // A meeting playing would be recorded as the computer's audio.
        self.stop_playback();
        self.send_now(Command::StartRecording);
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

    pub fn overview(&self) -> Overview {
        locked(&self.ui).overview()
    }

    /// Changes the UI state, then shows it in the window and the tray.
    /// Never waits for the main thread, so any thread may call it.
    pub fn change<T>(&self, f: impl FnOnce(&mut AppState) -> T) -> T {
        self.change_meetings(|state| (f(state), false))
    }

    /// As [`Shell::change`]; `f` also says whether stored meetings changed.
    fn change_meetings<T>(&self, f: impl FnOnce(&mut AppState) -> (T, bool)) -> T {
        let mut ui = locked(&self.ui);
        let (result, stored) = f(&mut ui.state);
        ui.revision += u32::from(stored);
        let overview = ui.overview();
        let tray = (ui.state.look(), ui.state.summary());
        let tray_changed = ui.shown.as_ref() != Some(&tray);
        if tray_changed {
            ui.shown = Some(tray.clone());
        }
        drop(ui);
        if let Err(error) = self.app.emit("overview", overview) {
            log::error!("could not update the window: {error}");
        }
        if tray_changed {
            let (look, summary) = tray;
            #[cfg(desktop)]
            self.on_main_thread(move |shell| shell.tray.show(look, &summary));
            #[cfg(mobile)]
            self.app.state::<Recorder>().show(look, summary);
        }
        result
    }

    fn on_engine_event(&self, event: &Event) {
        // Transcripts stay out of the log.
        if matches!(event, Event::Segment(_)) {
            log::info!("engine: Segment");
        } else {
            log::info!("engine: {event:?}");
        }
        // These change the open meeting's details without changing the list.
        let detail_changed = matches!(
            event,
            Event::Segment(_)
                | Event::RecordingPaused { .. }
                | Event::RecordingResumed { .. }
                | Event::NotesReady { .. }
        );
        let reaction = self.change_meetings(|state| {
            let reaction = state.apply(event);
            // Notes written later replace the export without them.
            if let Event::MeetingReady { meeting } | Event::NotesReady { meeting } = event {
                state.export_ready(*meeting);
            }
            (reaction, detail_changed || reaction.reload)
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
        if reaction.show_window {
            self.show_window();
        }
        if let Some(chime) = reaction.chime {
            self.play_chime(chime);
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

    fn on_hotkey(&self, which: Shortcut) {
        // While the settings wait for new keys, the old ones must not act.
        if self.read(|state| state.capturing_shortcut.is_none()) {
            match which {
                Shortcut::Record => self.toggle_recording(),
                Shortcut::Pause => self.toggle_pause(),
            }
        }
    }

    /// Brings the window forward. On Android the app is its window, which
    /// the user opens.
    #[cfg_attr(mobile, expect(clippy::unused_self, reason = "desktop only"))]
    pub fn show_window(&self) {
        #[cfg(desktop)]
        self.show_desktop_window();
    }

    #[cfg(desktop)]
    fn show_desktop_window(&self) {
        let Some(window) = self.app.get_webview_window("main") else {
            return;
        };
        let shown = window
            .show()
            .and_then(|()| window.unminimize())
            .and_then(|()| window.set_focus());
        if let Err(error) = shown {
            log::error!("could not show the window: {error}");
        }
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
                shell.change(|state| {
                    let shortcuts = hotkeys.as_mut().map(|h| h as &mut dyn Shortcuts);
                    state.apply_settings(change, shortcuts, &shell.settings_path)
                })
            });
            for command in commands {
                // Files stay the source of audio while replaying.
                if !(shell.replaying && matches!(command, Command::UseDevices(_))) {
                    shell.send(command);
                }
            }
            // A stream keeps its speed, so carry on with a new one.
            if speed_changed && shell.read(|state| state.playhead.is_some_and(|p| p.playing)) {
                shell.resume_playback();
            }
        });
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
            let queued = shell.change(|state| {
                if state.writing_notes.contains(&meeting) {
                    return false;
                }
                if state.settings.notes != choice || state.settings.notes_setup().provider.is_none()
                {
                    state.problem(
                        "The notes provider changed. Check Settings and try again.".into(),
                    );
                    return false;
                }
                if !state.library.meetings.iter().any(|item| {
                    item.id == meeting && matches!(item.state, MeetingState::Ready { .. })
                }) {
                    state.problem(
                        "Meeting notes can be written once the transcript is ready.".into(),
                    );
                    return false;
                }
                state.start_writing_notes(meeting);
                true
            });
            if queued {
                shell.send(Command::WriteNotes { meeting, template });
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
        self.start_playback(&mut locked(&self.player), meeting, at, playing);
    }

    /// Plays on from where the player is.
    pub fn resume_playback(&self) {
        let mut player = locked(&self.player);
        if let Some(Playhead { meeting, at, .. }) = self.read(|state| state.playhead) {
            self.start_playback(&mut player, meeting, at, true);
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

    /// Reads and plays the meeting on its own thread.
    fn start_playback(
        &self,
        player: &mut Player<playback::Playback>,
        meeting: MeetingId,
        at: Duration,
        playing: bool,
    ) {
        let placed = self.change(|state| {
            state.place_player(Playhead {
                meeting,
                at,
                playing,
            })
        });
        if !placed {
            return;
        }
        let request = player.begin();
        if !playing {
            return;
        }
        let app = self.app.clone();
        let spawned = thread::Builder::new()
            .name("playback".into())
            .spawn(move || {
                app.state::<Self>().run_playback(request, meeting, at);
            });
        if let Err(error) = spawned {
            self.end_playback(player, request, Some(error.to_string()));
        }
    }

    /// Plays a request until it finishes or another replaces it.
    fn run_playback(&self, request: u64, meeting: MeetingId, at: Duration) {
        let from = at.saturating_sub(PLAY_MARGIN);
        let started = self
            .load_meeting(meeting, from)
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
            self.move_playhead(at.max(from + stream.played()));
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
        if let Err(error) = self.app.emit("playhead", views::ms(at)) {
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
                state.playhead = None;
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
        meeting: MeetingId,
        from: Duration,
    ) -> Result<(Mix, f64, Option<String>), String> {
        if self.replaying {
            return Err("nothing plays while files replace the audio devices".into());
        }
        let (tracks, speed, output) = self.read(|state| {
            let tracks = state
                .library
                .store()
                .tracks(meeting)
                .map_err(|e| e.to_string())?;
            let speed = state.settings.playback_speed();
            Ok::<_, String>((tracks, speed, state.settings.output.clone()))
        })?;
        if tracks.is_empty() {
            return Err("this meeting has no audio".into());
        }
        let paths: Vec<_> = tracks.iter().map(|track| &track.audio_path).collect();
        let mix = Mix::open(&paths, from).map_err(|e| e.to_string())?;
        Ok((mix, speed, output))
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
        if event.state != HotKeyState::Pressed {
            return;
        }
        let which = HOTKEYS.with_borrow(|hotkeys| hotkeys.as_ref()?.which(event.id));
        if let (Some(which), Some(shell)) = (which, app.try_state::<Shell>()) {
            shell.on_hotkey(which);
        }
    }));
    errors
}
