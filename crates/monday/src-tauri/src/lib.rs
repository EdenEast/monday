//! Monday, the app: a transcript-first Tauri window over monday-core.
//! Desktop and Android share this crate (ARCHITECTURE D6).
//!
//! One process, as in ARCHITECTURE D3:
//! - [`shell::Shell`] owns the engine and the UI state from [`state`].
//! - A bridge thread applies each engine event to that state and pushes the
//!   new [`views::Overview`] to the window.
//! - The window only renders. It asks for changes through [`commands`].
//! - The tray and global shortcuts live on the main thread, whose message
//!   loop Tauri runs.
//! - Dictation turns speech into text for other apps: the engine
//!   makes the text, [`paste`] puts it where the user types, and a second
//!   window, the [`overlay`], says what is happening.
//!
//! Closing the window destroys its `WebView` so tray-only mode drops the
//! browser helper processes; clicking the tray recreates it on demand (#86).
//! Quit from the tray ends the app and waits for the engine.
//!
//! On Android there is no tray, no global shortcut, no dictation and no
//! second instance. A foreground service ([`recorder`]) keeps a recording
//! alive instead.

mod chime;
mod commands;
mod dictation;
mod hotkeys;
mod library;
mod logging;
mod look;
#[cfg(desktop)]
mod overlay;
mod paste;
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

use monday_core::data_dir::DataDir;
use tauri::webview::WebviewWindowBuilder;
use tauri::{App, AppHandle, DragDropEvent, Emitter, Manager, RunEvent, WindowEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

use shell::Shell;

#[expect(clippy::too_many_lines, reason = "one list of every command")]
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    logging::init();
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
                    Some("dictate") => shell.toggle_dictation(),
                    Some("command") => shell.toggle_command(),

                    Some("cancel") => shell.cancel_dictation(),
                    Some("paste-last") => shell.paste_last(),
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
            commands::dismiss_reminder,
            commands::pause_recording,
            commands::resume_recording,
            commands::process_meeting,
            commands::write_notes,
            commands::template_text,
            commands::save_template,
            commands::delete_template,
            commands::rename_meeting,
            commands::tag_meeting,
            commands::untag_meeting,
            commands::rename_speaker,
            commands::merge_speakers,
            commands::move_segment,
            commands::delete_meeting,
            commands::download_models,
            commands::cancel_model_download,
            commands::delete_models,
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
            commands::configure_shortcuts,
            commands::cancel_dictation,
            commands::clear_dictations,
            commands::open_apps,
            commands::word_rules,
            commands::save_word_rule,
            commands::remove_word_rule,
            commands::find_heard,
            commands::refix_meeting,
            commands::overlay,
        ])
        .setup(move |app| {
            if let Err(error) = start(app, test_folder) {
                fail(app.handle(), &error.to_string());
            }
            Ok(())
        })
        .on_window_event(|window, event| match event {
            #[cfg(desktop)]
            WindowEvent::CloseRequested { .. } => {
                if window.label() == "main"
                    && let Some(shell) = window.try_state::<Shell>()
                {
                    shell.remember_window_geometry(window);
                }
            }
            #[cfg(desktop)]
            WindowEvent::Destroyed => {
                if window.label() == overlay::LABEL {
                    overlay::on_destroyed();
                }
                reclaim_after_window_destroyed(window.label());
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
    #[cfg(desktop)]
    logging::set_app_handle(app.handle().clone());
    // Two engines on one folder would interrupt each other's recordings, so
    // each app instance takes the same lock. A test folder has its own.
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
    // Attached after the single-instance lock, so a second process never races
    // on log rotation.
    match logging::attach(&root.join("logs")) {
        Ok(path) => log::info!("logging to {}", path.display()),
        Err(error) => log::warn!("could not open log file: {error}"),
    }
    let window = app
        .config()
        .app
        .windows
        .first()
        .ok_or("no window is configured")?
        .clone();
    let shell = Shell::start(app.handle(), &DataDir::new(root), window.clone())?;
    app.manage(shell);
    #[cfg(target_os = "linux")]
    app.state::<Shell>().start_portal_hotkeys();
    WebviewWindowBuilder::from_config(app.handle(), &window)?.build()?;
    app.state::<Shell>().first_run();
    log::info!("ready");
    Ok(())
}

/// Returns freed heap pages to the OS after a `WebView` window is destroyed,
/// including a short follow-up pass once the GUI toolkit finishes tearing down
/// widgets on the next event-loop tick (#86).
#[cfg(desktop)]
fn reclaim_after_window_destroyed(label: &str) {
    monday_core::memory::reclaim();
    if let Some(mem) = monday_core::memory::ProcessMemory::snapshot() {
        log::info!("memory ({label} window destroyed): {mem}");
    }
    let label = label.to_owned();
    let _ = std::thread::Builder::new()
        .name("memory-reclaim".into())
        .spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(250));
            monday_core::memory::reclaim();
            if let Some(mem) = monday_core::memory::ProcessMemory::snapshot() {
                log::debug!("memory ({label} window reclaimed): {mem}");
            }
        });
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
    let body = match logging::log_path() {
        Some(path) => format!("{error}\n\nLog file: {}", path.display()),
        None => error.to_string(),
    };
    let exit = app.clone();
    app.dialog()
        .message(body)
        .title("Monday could not start")
        .kind(MessageDialogKind::Error)
        .show(move |_| exit.exit(1));
}
