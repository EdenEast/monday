//! The shell: owns the engine, tray, hotkeys, settings, app state and the
//! optional windows.

use std::error::Error;
use std::path::PathBuf;
use std::thread::{self, JoinHandle};

use futures::channel::mpsc::UnboundedSender;
use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use gpui::{
    App, AppContext, Bounds, Context, Entity, TitlebarOptions, WindowBounds, WindowHandle,
    WindowOptions,
};
use gpui::{px, size};
use monday_core::data_dir::DataDir;
use monday_core::{Command, Compute, Config, Engine, Event};
use tray_icon::menu::MenuEvent;
use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};

use crate::Input;
use crate::library::Library;
use crate::settings::{self, Settings, SettingsChange};
use crate::settings_window::SettingsView;
use crate::state::{AppState, ModelState};
use crate::tray::{Look, MenuAction, Tray};
use crate::window::MainView;

pub struct Shell {
    /// `None` once shut down.
    running: Option<Running>,
    state: Entity<AppState>,
    window: Option<WindowHandle<MainView>>,
    settings_window: Option<WindowHandle<SettingsView>>,
    /// `None` if the hotkey manager could not start, or on Linux, where the
    /// compositor owns the shortcut (`settings::OWN_SHORTCUT`). Dropping it
    /// unregisters.
    hotkeys: Option<Hotkeys>,
    settings_path: PathBuf,
    inputs: UnboundedSender<Input>,
}

/// What `shutdown` tears down, in order.
struct Running {
    engine: Engine,
    /// Forwards engine events into the input channel.
    bridge: JoinHandle<()>,
    /// Dropped on shutdown so the icon leaves the notification area at once.
    tray: Tray,
}

struct Hotkeys {
    manager: GlobalHotKeyManager,
    /// The registered recording shortcut, if any.
    toggle: Option<HotKey>,
}

/// Names Monday's windows on Wayland. GPUI needs it to ask the compositor
/// to focus a window, and a `.desktop` file for Monday must use it.
const APP_ID: &str = "monday-desktop";

/// `MONDAY_DATA_DIR`, for tests and development, or the per-user default.
fn data_dir() -> Result<DataDir, Box<dyn Error>> {
    let root = std::env::var_os("MONDAY_DATA_DIR")
        .map(PathBuf::from)
        .or_else(DataDir::default_root)
        .ok_or("no per-user data folder")?;
    Ok(DataDir::new(root))
}

impl Shell {
    pub fn new(tx: UnboundedSender<Input>, cx: &mut App) -> Result<Self, Box<dyn Error>> {
        let data_dir = data_dir()?;
        log!("data folder: {}", data_dir.root().display());
        let settings_path = settings::path(data_dir.root());
        let (settings, settings_problem) = Settings::load(&settings_path);
        let config = Config::new(data_dir.clone())
            .with_capture(settings.devices())
            .with_compute(settings.compute());
        let (engine, events) = Engine::start(config)?;
        let library = Library::open(&data_dir)?;
        let models_ready = engine.missing_models().is_empty();
        let bridge_tx = tx.clone();
        let bridge = thread::Builder::new()
            .name("engine-bridge".into())
            .spawn(move || {
                // Ends when the engine thread exits and closes the channel.
                for event in events {
                    let _ = bridge_tx.unbounded_send(Input::Engine(event));
                }
            })?;

        let tray = Tray::new()?;
        let (hotkeys, hotkey_error) = if settings::OWN_SHORTCUT {
            match GlobalHotKeyManager::new() {
                Ok(manager) => {
                    let mut hotkeys = Hotkeys {
                        manager,
                        toggle: None,
                    };
                    let error = hotkeys.set(&settings.hotkey).err();
                    (Some(hotkeys), error)
                }
                Err(error) => (None, Some(error.to_string())),
            }
        } else {
            (None, None)
        };
        if let Some(error) = &hotkey_error {
            log!("error: {} unavailable: {error}", settings.hotkey);
        }

        let menu_tx = tx.clone();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            let _ = menu_tx.unbounded_send(Input::Menu(event.id));
        }));
        let tray_tx = tx.clone();
        TrayIconEvent::set_event_handler(Some(move |event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let _ = tray_tx.unbounded_send(Input::TrayLeftClick);
            }
        }));
        let hotkey_tx = tx.clone();
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            if event.state == HotKeyState::Pressed {
                let _ = hotkey_tx.unbounded_send(Input::Hotkey(event.id));
            }
        }));

        crate::theme::apply(settings.theme, cx);
        let state = cx.new(|_| {
            let mut state = AppState::new(models_ready, library, settings);
            state.hotkey_error = hotkey_error;
            if let Some(problem) = settings_problem {
                state.problem(problem);
            }
            state
        });
        let shell = Self {
            running: Some(Running {
                engine,
                bridge,
                tray,
            }),
            state,
            window: None,
            settings_window: None,
            hotkeys,
            settings_path,
            inputs: tx,
        };
        shell.show_tray(cx);
        Ok(shell)
    }

    /// First run: without models, start the download (D9) and show the
    /// window so its progress is visible.
    pub fn first_run(&mut self, cx: &mut App) {
        if self.state.read(cx).models != ModelState::Ready {
            log!("models missing: downloading");
            self.command(Command::DownloadModels);
            self.open_window(cx);
        }
    }

    pub fn handle(&mut self, input: Input, cx: &mut Context<Self>) {
        let Some(running) = &self.running else {
            return;
        };
        match input {
            Input::Menu(id) => match running.tray.action(&id) {
                Some(MenuAction::Open) => self.open_window(cx),
                Some(MenuAction::Toggle) => self.toggle_recording(cx),
                Some(MenuAction::Settings) => self.open_settings(cx),
                Some(MenuAction::Quit) => cx.quit(),
                None => {}
            },
            Input::Hotkey(id) => {
                let ours = self
                    .hotkeys
                    .as_ref()
                    .and_then(|keys| keys.toggle)
                    .is_some_and(|key| key.id() == id);
                // While the settings window records a new shortcut, the
                // old one must not start a recording.
                if ours && !self.state.read(cx).capturing_shortcut {
                    self.toggle_recording(cx);
                }
            }
            Input::TrayLeftClick => self.open_window(cx),
            Input::Command(command) => self.command(command),
            Input::OpenSettings => self.open_settings(cx),
            Input::Settings(settings) => self.apply_settings(settings, cx),
            #[cfg(target_os = "linux")]
            Input::Remote(request) => match request {
                crate::remote::Request::Open => self.open_window(cx),
                crate::remote::Request::Toggle => self.toggle_recording(cx),
            },
            Input::Engine(event) => self.on_engine_event(&event, cx),
        }
    }

    /// Stops and joins the engine, then removes the tray icon. Idempotent.
    pub fn shutdown(&mut self) {
        let Some(Running {
            engine,
            bridge,
            tray,
        }) = self.running.take()
        else {
            return;
        };
        log!("quitting: stopping engine thread");
        if engine.shutdown().is_err() {
            log!("error: engine thread panicked");
        }
        log!("engine thread joined");
        let _ = bridge.join();
        drop(tray);
        self.hotkeys = None;
    }

    fn command(&self, command: Command) {
        if let Some(running) = &self.running
            && running.engine.send(command).is_err()
        {
            log!("error: engine thread has stopped");
        }
    }

    fn toggle_recording(&mut self, cx: &mut App) {
        let command = if self.state.read(cx).is_recording() {
            Command::StopRecording
        } else {
            Command::StartRecording
        };
        self.command(command);
    }

    fn on_engine_event(&mut self, event: &Event, cx: &mut App) {
        if let Event::Error(error) = event {
            log!("engine error: {error}");
        }
        let reaction = self.state.update(cx, |state, cx| {
            let reaction = state.apply(event);
            cx.notify();
            reaction
        });
        self.show_tray(cx);
        if reaction.show_window {
            self.open_window(cx);
        }
    }

    /// Applies new settings at once and saves them. New devices apply from
    /// the next recording; playback reads the output each time it starts.
    ///
    /// A shortcut that cannot be registered (usually because another app
    /// owns it) is refused, and the one that works is kept. If none works
    /// yet, the new choice is saved anyway, so it is tried again at start.
    fn apply_settings(&mut self, change: SettingsChange, cx: &mut App) {
        let state = self.state.read(cx);
        let old = &state.settings;
        let mut new = old.clone();
        let theme_only = matches!(change, SettingsChange::Theme(_));
        match change {
            SettingsChange::Mic(mic) => new.mic = mic,
            SettingsChange::Output(output) => new.output = output,
            SettingsChange::Hotkey(hotkey) => new.hotkey = hotkey,
            SettingsChange::Theme(theme) => new.theme = theme,
            SettingsChange::Compute(compute) => new.gpu = compute == Compute::Gpu,
        }
        let mut hotkey_error = state.hotkey_error.clone();
        let registered = hotkey_error.is_none();
        if !theme_only && (new.hotkey != old.hotkey || !registered) {
            let result = match &mut self.hotkeys {
                Some(hotkeys) => hotkeys.set(&new.hotkey),
                None => Err("global shortcuts are unavailable".to_owned()),
            };
            match result {
                Ok(()) => {
                    log!("recording shortcut is now {}", new.hotkey);
                    hotkey_error = None;
                }
                Err(error) => {
                    log!("error: {} unavailable: {error}", new.hotkey);
                    let kept = if registered {
                        new.hotkey.clone_from(&old.hotkey);
                        format!(" Still using {}.", old.hotkey)
                    } else {
                        String::new()
                    };
                    hotkey_error = Some(format!("{} is unavailable: {error}.{kept}", new.hotkey));
                }
            }
        }
        if new.devices() != old.devices() {
            log!("devices: mic {:?}, output {:?}", new.mic, new.output);
            self.command(Command::UseDevices(new.devices()));
        }
        if new.gpu != old.gpu {
            log!("speech and diarization on the {:?}", new.compute());
            self.command(Command::UseCompute(new.compute()));
        }
        if new.theme != old.theme {
            crate::theme::apply(new.theme, cx);
        }
        let saved = new
            .save(&self.settings_path)
            .map_err(|error| format!("could not save settings: {error}"));
        self.state.update(cx, |state, cx| {
            state.settings = new;
            state.hotkey_error = hotkey_error;
            if let Err(error) = saved {
                state.problem(error);
            }
            cx.notify();
        });
    }

    fn show_tray(&self, cx: &App) {
        let Some(running) = &self.running else {
            return;
        };
        let state = self.state.read(cx);
        let look = if state.is_recording() {
            Look::Recording
        } else if !state.processing.is_empty() || matches!(state.models, ModelState::Downloading(_))
        {
            Look::Busy
        } else {
            Look::Idle
        };
        running.tray.show(look, &state.summary());
    }

    /// Focuses the existing window, or opens one if there is none.
    fn open_window(&mut self, cx: &mut App) {
        if bring_forward(self.window, cx) {
            log!("window already open: focused it");
            return;
        }

        let state = self.state.clone();
        let inputs = self.inputs.clone();
        let bounds = Bounds::centered(None, size(px(1000.), px(680.)), cx);
        let options = WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some("Monday".into()),
                ..Default::default()
            }),
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            app_id: Some(APP_ID.to_owned()),
            window_min_size: Some(size(px(720.), px(480.))),
            ..Default::default()
        };
        match cx.open_window(options, |window, cx| {
            cx.new(|cx| MainView::new(state, inputs, window, cx))
        }) {
            Ok(handle) => {
                cx.activate(true);
                log!("window {:?} opened", handle.window_id());
                self.window = Some(handle);
            }
            Err(error) => log!("error: could not open window: {error}"),
        }
    }

    /// Focuses the settings window, or opens it.
    fn open_settings(&mut self, cx: &mut App) {
        if bring_forward(self.settings_window, cx) {
            log!("settings already open: focused them");
            return;
        }
        let state = self.state.clone();
        let inputs = self.inputs.clone();
        let bounds = Bounds::centered(None, size(px(560.), px(620.)), cx);
        let options = WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some("Monday Settings".into()),
                ..Default::default()
            }),
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            app_id: Some(APP_ID.to_owned()),
            window_min_size: Some(size(px(420.), px(360.))),
            ..Default::default()
        };
        match cx.open_window(options, |window, cx| {
            cx.new(|cx| SettingsView::new(state, inputs, window, cx))
        }) {
            Ok(handle) => {
                cx.activate(true);
                log!("settings window {:?} opened", handle.window_id());
                self.settings_window = Some(handle);
            }
            Err(error) => log!("error: could not open settings: {error}"),
        }
    }
}

/// Activates a window. False if it is not open.
fn bring_forward<V: 'static>(handle: Option<WindowHandle<V>>, cx: &mut App) -> bool {
    handle.is_some_and(|handle| {
        handle
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
    })
}

impl Hotkeys {
    /// Makes `text` the recording shortcut. On failure the old shortcut
    /// stays registered.
    fn set(&mut self, text: &str) -> Result<(), String> {
        let new = settings::parse_hotkey(text)?;
        let old = self.toggle;
        if old == Some(new) {
            return Ok(());
        }
        if let Some(old) = old
            && let Err(error) = self.manager.unregister(old)
        {
            log!("error: could not unregister {old}: {error}");
        }
        match self.manager.register(new) {
            Ok(()) => {
                self.toggle = Some(new);
                Ok(())
            }
            Err(error) => {
                self.toggle = old.filter(|&old| self.manager.register(old).is_ok());
                Err(error.to_string())
            }
        }
    }
}
