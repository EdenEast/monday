//! The shell: owns the engine, tray, hotkeys, app state and the optional
//! window.

use std::error::Error;
use std::path::PathBuf;
use std::thread::{self, JoinHandle};

use futures::channel::mpsc::UnboundedSender;
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use gpui::{App, AppContext, Bounds, Context, Entity, WindowBounds, WindowHandle, WindowOptions};
use gpui::{px, size};
use monday_core::data_dir::DataDir;
use monday_core::{Command, Config, Engine, Event};
use tray_icon::menu::MenuEvent;
use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};

use crate::Input;
use crate::library::Library;
use crate::state::{AppState, ModelState};
use crate::tray::{Look, MenuAction, Tray};
use crate::window::MainView;

pub struct Shell {
    /// `None` once shut down.
    running: Option<Running>,
    state: Entity<AppState>,
    window: Option<WindowHandle<MainView>>,
    /// `None` if another app owns the hotkey. Dropping it unregisters.
    hotkeys: Option<Hotkeys>,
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
    _manager: GlobalHotKeyManager,
    toggle: u32,
}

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
        let (engine, events) = Engine::start(Config::new(data_dir.clone()))?;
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
        let hotkeys = Hotkeys::register()
            .inspect_err(|error| log!("error: Ctrl+Alt+R unavailable: {error}"))
            .ok();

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

        let state = cx.new(|_| AppState::new(models_ready, library));
        let shell = Self {
            running: Some(Running {
                engine,
                bridge,
                tray,
            }),
            state,
            window: None,
            hotkeys,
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
                Some(MenuAction::Quit) => cx.quit(),
                None => {}
            },
            Input::Hotkey(id) => {
                if self.hotkeys.as_ref().is_some_and(|keys| keys.toggle == id) {
                    self.toggle_recording(cx);
                }
            }
            Input::TrayLeftClick => self.open_window(cx),
            Input::Command(command) => self.command(command),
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
        if let Some(handle) = self.window
            && handle
                .update(cx, |_, window, _| window.activate_window())
                .is_ok()
        {
            log!("window already open: focused it");
            return;
        }

        let state = self.state.clone();
        let inputs = self.inputs.clone();
        let bounds = Bounds::centered(None, size(px(900.), px(640.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..Default::default()
        };
        match cx.open_window(options, |_, cx| {
            cx.new(|cx| MainView::new(state, inputs, cx))
        }) {
            Ok(handle) => {
                cx.activate(true);
                log!("window {:?} opened", handle.window_id());
                self.window = Some(handle);
            }
            Err(error) => log!("error: could not open window: {error}"),
        }
    }
}

impl Hotkeys {
    /// Registers Ctrl+Alt+R, which toggles recording.
    fn register() -> Result<Self, global_hotkey::Error> {
        let manager = GlobalHotKeyManager::new()?;
        let toggle = HotKey::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::KeyR);
        manager.register(toggle)?;
        Ok(Self {
            _manager: manager,
            toggle: toggle.id(),
        })
    }
}
