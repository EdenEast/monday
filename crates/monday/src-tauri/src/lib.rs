//! Monday, the app: a transcript-first Tauri window over the same engine,
//! storage and settings as `monday-native`. The desktop and Android apps
//! are this one crate (ARCHITECTURE D6).
//!
//! One process, as in ARCHITECTURE D3:
//! - [`shell::Shell`] owns the engine and the UI state from [`state`].
//! - A bridge thread applies each engine event to that state and pushes the
//!   new [`views::Overview`] to the window.
//! - The window only renders. It asks for changes through [`commands`].
//! - The tray and global shortcuts live on the main thread, whose message
//!   loop Tauri runs.
//!
//! Closing the window hides it, so a recording keeps going. Quit from the
//! tray ends the app and waits for the engine.
//!
//! On Android there is no tray, no global shortcut and no second instance.
//! A foreground service ([`recorder`]) keeps a recording alive instead.

mod commands;
mod hotkeys;
mod library;
mod look;
mod player;
#[cfg(mobile)]
mod recorder;
mod settings;
mod shell;
#[cfg(desktop)]
mod single_instance;
mod state;
#[cfg(desktop)]
mod tray;
mod views;

use std::error::Error;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Instant;

use monday_core::data_dir::DataDir;
use tauri::webview::WebviewWindowBuilder;
use tauri::{App, AppHandle, DragDropEvent, Emitter, Manager, RunEvent, WindowEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

use shell::Shell;

/// Sends log records to stderr, with milliseconds since start. `MONDAY_LOG`
/// sets the level; the default is info. Other crates log only warnings and
/// errors.
struct Logger;

static START: OnceLock<Instant> = OnceLock::new();

impl log::Log for Logger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::max_level()
            && (metadata.target().starts_with("monday") || metadata.level() <= log::Level::Warn)
    }

    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            eprintln!(
                "[{:>7}ms] {} {}: {}",
                START.get_or_init(Instant::now).elapsed().as_millis(),
                record.level(),
                record.target(),
                record.args()
            );
        }
    }

    fn flush(&self) {}
}

#[expect(clippy::too_many_lines, reason = "one list of every command")]
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    START.get_or_init(Instant::now);
    if log::set_logger(&Logger).is_ok() {
        let level = std::env::var("MONDAY_LOG")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(log::LevelFilter::Info);
        log::set_max_level(level);
    }
    // A test folder is separate from the user's app, so its launch must not
    // be handed over to a running one.
    let test_folder = std::env::var_os("MONDAY_DATA_DIR").map(PathBuf::from);
    let mut builder = tauri::Builder::default();
    #[cfg(desktop)]
    if test_folder.is_none() {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, _| {
            if let Some(shell) = app.try_state::<Shell>() {
                match args.get(1).map(String::as_str) {
                    Some("toggle") => shell.toggle_recording(),
                    Some("pause") => shell.toggle_pause(),
                    _ => shell.show_window(),
                }
            }
        }));
    }
    #[cfg(mobile)]
    {
        builder = builder.plugin(recorder::init());
    }
    let app = builder
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            commands::overview,
            commands::detail,
            commands::search,
            commands::select,
            commands::start_recording,
            commands::stop_recording,
            commands::pause_recording,
            commands::resume_recording,
            commands::process_meeting,
            commands::write_notes,
            commands::template_text,
            commands::save_template,
            commands::delete_template,
            commands::rename_meeting,
            commands::rename_speaker,
            commands::merge_speakers,
            commands::move_segment,
            commands::delete_meeting,
            commands::download_models,
            commands::choose_import,
            commands::cancel_import,
            commands::render,
            commands::save_meeting,
            commands::seek,
            commands::pause_playback,
            commands::resume_playback,
            commands::stop_playback,
            commands::dismiss_problems,
            commands::devices,
            commands::ollama_models,
            commands::gpu_problem,
            commands::change_setting,
            commands::choose_export_folder,
            commands::capture_shortcut,
            commands::record_shortcut,
        ])
        .setup(move |app| {
            if let Err(error) = start(app, test_folder) {
                fail(app.handle(), &error.to_string());
            }
            Ok(())
        })
        .on_window_event(|window, event| match event {
            #[cfg(desktop)]
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                if let Err(error) = window.hide() {
                    log::error!("could not hide the window: {error}");
                }
            }
            WindowEvent::DragDrop(drag) => {
                match drag {
                    DragDropEvent::Enter { .. } => drop(window.emit("drag", true)),
                    DragDropEvent::Leave | DragDropEvent::Drop { .. } => {
                        drop(window.emit("drag", false));
                    }
                    _ => {}
                }
                if let DragDropEvent::Drop { paths, .. } = drag
                    && let Some(shell) = window.try_state::<Shell>()
                {
                    shell.import_dropped(paths);
                }
            }
            _ => {}
        })
        .build(tauri::generate_context!())
        .expect("the Tauri configuration is valid");
    app.run(|app, event| match event {
        // Tauri asks to exit when no window is left. The app lives in the
        // tray; quitting passes an exit code.
        RunEvent::ExitRequested {
            code: None, api, ..
        } => api.prevent_exit(),
        RunEvent::Exit => {
            if let Some(shell) = app.try_state::<Shell>() {
                shell.shutdown();
            }
        }
        _ => {}
    });
}

/// Held in Tauri's state until the process exits.
#[cfg(desktop)]
struct Held(#[expect(dead_code, reason = "held, not read")] single_instance::InstanceLock);

fn start(app: &mut App, test_folder: Option<PathBuf>) -> Result<(), Box<dyn Error>> {
    // Two engines on one folder would interrupt each other's recordings, so
    // this takes the lock `monday-native` takes. A test folder has its own.
    #[cfg(desktop)]
    {
        let lock = match &test_folder {
            Some(folder) => single_instance::acquire_in(folder)?,
            None => single_instance::acquire()?,
        }
        .ok_or(
            "Monday is already running with these meetings. Quit it from its tray icon, then \
             start this app again.",
        )?;
        app.manage(Held(lock));
    }
    let root = match test_folder {
        Some(folder) => folder,
        None => data_root(app)?,
    };
    let window = app
        .config()
        .app
        .windows
        .first()
        .ok_or("no window is configured")?
        .clone();
    let shell = Shell::start(app.handle(), &DataDir::new(root))?;
    app.manage(shell);
    WebviewWindowBuilder::from_config(app.handle(), &window)?.build()?;
    app.state::<Shell>().first_run();
    log::info!("ready");
    Ok(())
}

/// The per-user folder for meetings, models and settings.
#[cfg(desktop)]
fn data_root(_: &App) -> Result<PathBuf, Box<dyn Error>> {
    Ok(DataDir::default_root().ok_or("no per-user data folder")?)
}

/// Android has no XDG folders: the app's own private folder holds it all.
#[cfg(mobile)]
fn data_root(app: &App) -> Result<PathBuf, Box<dyn Error>> {
    Ok(app.path().app_data_dir()?)
}

/// Says why the app could not start, then exits.
fn fail(app: &AppHandle, error: &str) {
    log::error!("could not start: {error}");
    let exit = app.clone();
    app.dialog()
        .message(error)
        .title("Monday could not start")
        .kind(MessageDialogKind::Error)
        .show(move |_| exit.exit(1));
}
