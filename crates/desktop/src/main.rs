//! `monday-desktop`: the tray app (ARCHITECTURE D3).
//!
//! One process, one event loop:
//! - GPUI's Windows run loop pumps messages for every window on the main
//!   thread, including the hidden windows `tray-icon` and `global-hotkey`
//!   create. Their callbacks run on the main thread, inside that loop.
//! - Tray and hotkey callbacks only push an [`Input`] into one futures channel.
//!   They never touch `App`: they can fire inside the tray menu's modal loop,
//!   while GPUI is already borrowed.
//! - A bridge thread forwards the engine's events into the same channel.
//! - One GPUI foreground task awaits the channel and handles each input.
//!
//! Quitting always goes through `cx.quit()`. GPUI then runs the `on_app_quit`
//! hook, which stops and joins the engine. GPUI can also quit on its own, for
//! example at logoff, and the same hook runs then.

/// One stderr line per event, with milliseconds since start.
macro_rules! log {
    ($($arg:tt)*) => {
        eprintln!(
            "[{:>7}ms] {}",
            $crate::START.get_or_init(std::time::Instant::now).elapsed().as_millis(),
            format!($($arg)*)
        )
    };
}

mod browse;
mod editor;
mod library;
mod settings;
mod settings_window;
mod shell;
mod single_instance;
mod state;
mod text_field;
mod theme;
mod tray;
mod window;

use std::process::ExitCode;
use std::sync::OnceLock;
use std::time::Instant;

use futures::StreamExt;
use futures::channel::mpsc::unbounded;
use gpui::{App, AppContext, QuitMode};
use monday_core::{Command, Event};
use tray_icon::menu::MenuId;

use shell::Shell;

static START: OnceLock<Instant> = OnceLock::new();

/// Everything that can happen to the shell, from any source.
#[derive(Debug)]
enum Input {
    Menu(MenuId),
    TrayLeftClick,
    Hotkey(u32),
    Engine(Event),
    /// A button in the window.
    Command(Command),
    OpenSettings,
    /// A desktop view changed a preference; the shell applies and saves it.
    Settings(settings::SettingsChange),
}

/// Sends `monday-core`'s `log` records to the same stderr log. `MONDAY_LOG`
/// sets the level; the default is info.
struct Logger;

impl log::Log for Logger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::max_level()
    }

    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            log!("{} {}: {}", record.level(), record.target(), record.args());
        }
    }

    fn flush(&self) {}
}

fn main() -> ExitCode {
    log!("starting, pid {}", std::process::id());
    if log::set_logger(&Logger).is_ok() {
        let level = std::env::var("MONDAY_LOG")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(log::LevelFilter::Info);
        log::set_max_level(level);
    }
    // Held until exit. The OS releases the lock if the process dies.
    let _instance = match single_instance::acquire() {
        Ok(Some(lock)) => lock,
        Ok(None) => {
            log!("another instance is already running; exiting");
            return ExitCode::FAILURE;
        }
        Err(error) => {
            log!("error: single-instance check failed: {error}");
            return ExitCode::FAILURE;
        }
    };

    gpui_platform::application()
        // GPUI's default on Windows and Linux quits when the last window
        // closes. A tray app must outlive its window.
        .with_quit_mode(QuitMode::Explicit)
        .run(run);
    log!("run loop returned; exiting");
    ExitCode::SUCCESS
}

fn run(cx: &mut App) {
    text_field::bind_keys(cx);
    window::bind_keys(cx);
    let (tx, mut rx) = unbounded::<Input>();
    let shell = match Shell::new(tx, cx) {
        Ok(shell) => cx.new(|_| shell),
        Err(error) => {
            log!("error: could not start: {error}");
            cx.quit();
            return;
        }
    };
    log!("ready: tray icon only, no window");
    shell.update(cx, |shell, cx| shell.first_run(cx));

    let quitting = shell.clone();
    cx.on_app_quit(move |cx| {
        quitting.update(cx, |shell, _| shell.shutdown());
        async {}
    })
    .detach();

    cx.on_window_closed(|cx, id| {
        log!(
            "window {id:?} closed; {} window(s) left",
            cx.windows().len()
        );
    })
    .detach();

    cx.spawn(async move |cx| {
        while let Some(input) = rx.next().await {
            log!("input: {input:?}");
            cx.update(|cx| shell.update(cx, |shell, cx| shell.handle(input, cx)));
        }
    })
    .detach();
}
