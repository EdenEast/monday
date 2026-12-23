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
//! - An installed copy updates itself from GitHub Releases ([`updates`]).
//!
//! Closing the window hides it by default, or destroys its `WebView` when
//! `release_window_memory` is enabled so tray-only mode drops the browser
//! helper processes (#21). Quit from the tray ends the app and waits for the
//! engine.
//!
//! On Android there is no tray, no global shortcut, no dictation and no
//! second instance. A foreground service ([`recorder`]) keeps a recording
//! alive instead.

mod chime;
mod commands;
mod dictation;
mod examples;
mod hotkeys;
mod library;
mod logging;
mod look;
mod modes;
#[cfg(desktop)]
mod overlay;
mod paste;
mod player;
#[cfg(mobile)]
mod recorder;
mod settings;
mod settings_bundle;
mod share;
mod shell;
#[cfg(desktop)]
mod single_instance;
mod state;
mod themes;
#[cfg(desktop)]
mod tray;
mod updates;
mod views;

use std::error::Error;
use std::path::PathBuf;
#[cfg(desktop)]
use std::sync::{Mutex, PoisonError};

use monday_core::data_dir::DataDir;
use tauri::webview::WebviewWindowBuilder;
use tauri::{App, AppHandle, DragDropEvent, Emitter, Manager, RunEvent, WebviewUrl, WindowEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

use shell::Shell;
use state::WelcomeLaunch;

fn welcome_launch_from_env() -> WelcomeLaunch {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--welcome-preview") {
        return WelcomeLaunch::Preview;
    }
    if args.iter().any(|arg| arg == "--welcome") {
        return WelcomeLaunch::Force;
    }
    match std::env::var("MONDAY_WELCOME")
        .ok()
        .as_deref()
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("preview") => WelcomeLaunch::Preview,
        Some("1" | "true" | "yes" | "on") => WelcomeLaunch::Force,
        _ => WelcomeLaunch::Auto,
    }
}

#[expect(clippy::too_many_lines, reason = "one list of every command")]
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    logging::init();
    #[cfg(target_os = "linux")]
    {
        // GTK 3 uses the program name as the Wayland app id. Match the
        // desktop entry before GTK creates any windows (ARCHITECTURE D3).
        use hotkeys::desktop_entry::{APP_ID, ensure_host_desktop_entry};
        gtk::glib::set_prgname(Some(APP_ID));
        if let Err(error) = ensure_host_desktop_entry(APP_ID) {
            log::warn!("could not prepare desktop entry for window identity: {error}");
        }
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
                    Some("mark") => shell.mark_moment(),
                    Some("dictate") => shell.toggle_dictation(),
                    Some("command") => shell.toggle_command(),
                    Some("change-mode") => shell.change_mode(),
                    Some("cancel") => shell.cancel_dictation(),
                    Some("paste-last") => shell.paste_last(),
                    Some("reset-appearance") => shell.reset_appearance(),
                    Some("--welcome") => shell.open_welcome(WelcomeLaunch::Force),
                    Some("--welcome-preview") => shell.open_welcome(WelcomeLaunch::Preview),
                    _ => shell.show_window(),
                }
            }
        }));
    }
    #[cfg(desktop)]
    {
        builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
    }
    #[cfg(mobile)]
    {
        builder = builder.plugin(recorder::init()).plugin(share::init());
    }
    let app = builder
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            commands::overview,
            commands::detail,
            commands::search,
            commands::people,
            commands::person,
            commands::select,
            commands::start_recording,
            commands::start_recording_for_event,
            commands::stop_recording,
            commands::dismiss_reminder,
            commands::pause_recording,
            commands::resume_recording,
            commands::mark_moment,
            commands::add_moment,
            commands::delete_moment,
            commands::process_meeting,
            commands::redo,
            commands::write_notes,
            commands::template_text,
            commands::save_template,
            commands::delete_template,
            commands::rename_meeting,
            commands::save_my_notes,
            commands::my_notes_typed,
            commands::tag_meeting,
            commands::untag_meeting,
            commands::rename_speaker,
            commands::rename_speakers,
            commands::merge_speakers,
            commands::edit_segment,
            commands::move_segment,
            commands::delete_meeting,
            commands::download_models,
            commands::cancel_model_download,
            commands::delete_models,
            commands::choose_import,
            commands::cancel_import,
            commands::retry_import,
            commands::dismiss_import,
            commands::render,
            commands::recap,
            commands::save_meeting,
            commands::share_meeting,
            commands::seek,
            commands::play_example,
            commands::back_to_meeting,
            commands::pause_playback,
            commands::resume_playback,
            commands::stop_playback,
            commands::dismiss_problems,
            commands::start_mic_test,
            commands::stop_mic_test,
            commands::play_mic_test,
            commands::devices,
            commands::ollama_models,
            commands::harnesses,
            commands::sign_in,
            commands::change_setting,
            commands::export_settings,
            commands::pick_settings_import,
            commands::apply_settings_import,
            commands::cancel_settings_import,
            commands::dismiss_welcome,
            commands::choose_export_folder,
            commands::choose_calendar_file,
            commands::refresh_calendar,
            commands::prep_obsidian_note,
            commands::send_to_obsidian,
            commands::obsidian_templates,
            commands::calendar_events,
            commands::capture_shortcut,
            commands::record_shortcut,
            commands::configure_shortcuts,
            commands::start_dictation,
            commands::finish_dictation,
            commands::cancel_dictation,
            commands::clear_dictations,
            commands::pick_mode,
            commands::list_modes,
            commands::write_again,
            commands::open_apps,
            commands::word_rules,
            commands::save_word_rule,
            commands::remove_word_rule,
            commands::find_heard,
            commands::refix_meeting,
            commands::overlay,
            commands::user_css,
            commands::copy_theme,
            commands::open_css_folder,
            commands::check_for_updates,
            commands::install_update,
            commands::dismiss_update,
            commands::open_releases,
            commands::confirm_close,
            commands::window_ready,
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
                if window.label() == overlay::LABEL {
                    return;
                }
                if window.label() == "main"
                    && let Some(shell) = window.try_state::<Shell>()
                {
                    if shell.take_allow_main_close() {
                        return;
                    }
                    if shell.release_window_memory() {
                        api.prevent_close();
                        shell.begin_window_close(window);
                        return;
                    }
                }
                api.prevent_close();
                if let Err(error) = window.hide() {
                    log::error!("could not hide the window: {error}");
                }
            }
            #[cfg(desktop)]
            WindowEvent::Moved(_) | WindowEvent::Resized(_) => {
                if window.label() == "main"
                    && window.is_visible().unwrap_or(false)
                    && let Some(shell) = window.try_state::<Shell>()
                {
                    shell.remember_window_geometry(window);
                }
            }
            #[cfg(desktop)]
            WindowEvent::Destroyed => {
                if window.label() == overlay::LABEL {
                    overlay::on_destroyed();
                } else if window.label() == "main"
                    && let Some(shell) = window.try_state::<Shell>()
                {
                    shell.on_main_window_destroyed();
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
            // A restart after an update starts the new Monday next, and it
            // needs the lock.
            #[cfg(desktop)]
            if let Some(held) = app.try_state::<Held>() {
                held.0.lock().unwrap_or_else(PoisonError::into_inner).take();
            }
        }
        // A click on Monday in the Dock, or opening it again in the Finder.
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => {
            if let Some(shell) = app.try_state::<Shell>() {
                shell.show_window();
            }
        }
        _ => {}
    });
}

/// Held in Tauri's state until the app exits.
#[cfg(desktop)]
struct Held(Mutex<Option<single_instance::InstanceLock>>);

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
        app.manage(Held(Mutex::new(Some(lock))));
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
    let window_config = app
        .config()
        .app
        .windows
        .first()
        .ok_or("no window is configured")?
        .clone();
    let mut window = window_config.clone();
    // The page keeps the appearance, and resets it before it first shows.
    if std::env::args().nth(1).as_deref() == Some("reset-appearance") {
        window.url = WebviewUrl::App("index.html?reset-appearance".into());
    }
    let shell = Shell::start(
        app.handle(),
        &DataDir::new(root),
        welcome_launch_from_env(),
        window_config,
    )?;
    app.manage(shell);
    #[cfg(target_os = "linux")]
    app.state::<Shell>().start_portal_hotkeys();
    WebviewWindowBuilder::from_config(app.handle(), &window)?.build()?;
    app.state::<Shell>().first_run();
    #[cfg(desktop)]
    updates::start(app.handle());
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
