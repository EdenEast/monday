//! The shell: owns the engine, tray, hotkeys and the optional window.

use std::error::Error;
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
use crate::tray::{MenuAction, Tray};
use crate::window::{Status, StatusView};

pub struct Shell {
    /// `None` once shut down.
    running: Option<Running>,
    status: Option<Entity<Status>>,
    window: Option<WindowHandle<StatusView>>,
    /// `None` if another app owns the hotkey. Dropping it unregisters.
    hotkeys: Option<Hotkeys>,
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

impl Shell {
    pub fn new(tx: UnboundedSender<Input>) -> Result<Self, Box<dyn Error>> {
        let root = DataDir::default_root().ok_or("no per-user data folder")?;
        let (engine, events) = Engine::start(Config::new(DataDir::new(root)))?;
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
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            if event.state == HotKeyState::Pressed {
                let _ = tx.unbounded_send(Input::Hotkey(event.id));
            }
        }));

        Ok(Self {
            running: Some(Running {
                engine,
                bridge,
                tray,
            }),
            status: None,
            window: None,
            hotkeys,
        })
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

    fn status(&mut self, cx: &mut App) -> Entity<Status> {
        self.status
            .get_or_insert_with(|| cx.new(|_| Status::default()))
            .clone()
    }

    fn toggle_recording(&mut self, cx: &mut App) {
        let command = if self.status(cx).read(cx).recording.is_some() {
            Command::StopRecording
        } else {
            Command::StartRecording
        };
        if let Some(running) = &self.running
            && running.engine.send(command).is_err()
        {
            log!("error: engine thread has stopped");
        }
    }

    fn on_engine_event(&mut self, event: &Event, cx: &mut App) {
        let status = self.status(cx);
        status.update(cx, |status, cx| {
            status.apply(event);
            cx.notify();
        });
        if let Some(running) = &self.running {
            running
                .tray
                .set_recording(status.read(cx).recording.is_some());
        }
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

        let status = self.status(cx);
        let bounds = Bounds::centered(None, size(px(360.), px(200.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..Default::default()
        };
        match cx.open_window(options, |_, cx| cx.new(|cx| StatusView::new(status, cx))) {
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
