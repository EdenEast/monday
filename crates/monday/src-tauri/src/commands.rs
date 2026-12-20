//! What the window may ask for. Each command takes ids and plain values;
//! files are chosen in dialogs opened here, so the window never names a path.
//!
//! Commands that change a meeting only queue the change. Its outcome arrives
//! as an engine event, then as a new overview.
//!
//! `(async)` runs a command off the main thread, so a slow read never holds
//! up the window.

use crate::settings::{self, NotesChoice, SettingsChange, Shortcut};
use crate::settings_bundle::{ExportSelection, SettingsBundle};
use std::io::Read as _;
use std::time::Duration;

use monday_core::Command;
use monday_core::meeting::{MeetingId, MomentId, SegmentId, Span, SpeakerId};
use monday_core::notes::harness::{self, Harness};
use monday_core::notes::{DEFAULT_PROMPT, PLACEHOLDERS, TemplateId, templates};
use monday_core::search::Query;
use monday_core::transcript::{Format, Loaded};
use monday_core::word_list::{NewRule, RuleId};
use tauri::{AppHandle, Manager, State, WebviewWindow, Wry};
use tauri_plugin_dialog::{DialogExt, FileDialogBuilder, FilePath};

use crate::dictation::Dictation;
use crate::library::Selection;
use crate::modes::Runner;
use crate::shell::Shell;
use crate::themes::{self, CssFolder, UserCss};
use crate::updates;
use crate::views::{
    Detail, Devices, ExportFormat, Found, HarnessView, HeardPreview, HeldKeys, OverlayView,
    Overview, Pack, People, PersonMeetingView, Placeholder, Redo, SettingChange,
    SettingsExportOptions, SettingsImportOptions, SettingsImportPreview, SettingsImportResult,
    ShortcutName, TemplateText, WordKind, WordRule,
};

/// Lines shown as examples of what a new word rule would change.
const HEARD_EXAMPLES: usize = 4;

/// Lines and notes a search reads at most, each. The window groups them by
/// meeting, so one long meeting must not crowd the others out.
const HITS: usize = 500;

type Answer<T> = Result<T, String>;

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

#[tauri::command(async)]
pub fn overview(shell: State<'_, Shell>) -> Overview {
    shell.overview()
}

/// `null` if the meeting does not exist.
#[tauri::command(async)]
pub fn detail(shell: State<'_, Shell>, meeting: u64) -> Answer<Option<Detail>> {
    shell.read(|state| {
        let detail = state.library.load(MeetingId::new(meeting)).map_err(text)?;
        Ok(detail.as_ref().map(Detail::new))
    })
}

/// Searches with `query`, as `Query::parse` reads it, kept to meetings with
/// `tag` too.
#[tauri::command(async)]
pub fn search(shell: State<'_, Shell>, query: &str, tag: Option<String>) -> Answer<Found> {
    let mut query = Query::parse(query);
    query.tags.extend(tag);
    shell.read(|state| {
        let found = state.library.store().find(&query, HITS).map_err(text)?;
        Ok(Found::new(&query, found))
    })
}

/// Everyone named when labelling speakers.
#[tauri::command(async)]
pub fn people(shell: State<'_, Shell>) -> Answer<People> {
    shell.read(|state| Ok(People::new(state.library.store().people().map_err(text)?)))
}

/// Every meeting where a speaker was labelled `name`, ignoring capitals and
/// extra spaces, newest first.
#[tauri::command(async)]
pub fn person(shell: State<'_, Shell>, name: &str) -> Answer<Vec<PersonMeetingView>> {
    shell.read(|state| {
        let found = state.library.store().person(name).map_err(text)?;
        Ok(found.iter().map(PersonMeetingView::new).collect())
    })
}

/// Shows a meeting, or closes the current one when `null` so none is selected.
#[tauri::command(async)]
pub fn select(shell: State<'_, Shell>, meeting: Option<u64>) {
    // In this order, so nothing starts the meeting being left again.
    shell.change(|state| {
        state.library.selection =
            meeting.map_or(Selection::None, |id| Selection::Meeting(MeetingId::new(id)));
    });
    shell.stop_playback();
}

#[tauri::command(async)]
pub fn start_recording(shell: State<'_, Shell>) {
    shell.send(Command::StartRecording);
}

/// Starts recording with a pre-filled title and optional calendar event id (#33).
#[tauri::command(async)]
pub fn start_recording_for_event(shell: State<'_, Shell>, title: String, event_id: Option<String>) {
    shell.start_recording_for_event(title, event_id);
}

#[tauri::command(async)]
pub fn stop_recording(shell: State<'_, Shell>) {
    shell.send(Command::StopRecording);
}

/// Closes the "let people know" reminder for this recording (#18).
#[tauri::command(async)]
pub fn dismiss_reminder(shell: State<'_, Shell>) {
    shell.dismiss_reminder();
}

#[tauri::command(async)]
pub fn pause_recording(shell: State<'_, Shell>) {
    shell.send(Command::PauseRecording);
}

#[tauri::command(async)]
pub fn resume_recording(shell: State<'_, Shell>) {
    shell.send(Command::ResumeRecording);
}

/// Marks the current moment in the active recording (#108).
#[tauri::command(async)]
pub fn mark_moment(shell: State<'_, Shell>) {
    shell.mark_moment();
}

/// Marks a moment at `at` ms on a meeting's clock (#108), e.g. from a
/// transcript section after recording or import.
#[tauri::command(async)]
pub fn add_moment(shell: State<'_, Shell>, meeting: u64, at: u64) {
    shell.send(Command::AddMoment {
        meeting: MeetingId::new(meeting),
        at: Duration::from_millis(at),
    });
}

/// Removes one marked moment from its meeting (#108).
#[tauri::command(async)]
pub fn delete_moment(shell: State<'_, Shell>, id: u64) {
    shell.send(Command::DeleteMoment(MomentId::new(id)));
}

/// Finalises an interrupted meeting or retries a failed one.
#[tauri::command(async)]
pub fn process_meeting(shell: State<'_, Shell>, meeting: u64) {
    shell.send(Command::ProcessMeeting(MeetingId::new(meeting)));
}

/// Transcribes a ready meeting again with the speech model in use, or finds
/// its speakers again: all of it, or with `lines`, from the first line id to
/// the last, in either order.
#[tauri::command(async)]
pub fn redo(
    shell: State<'_, Shell>,
    meeting: u64,
    redo: Redo,
    lines: Option<(u64, u64)>,
) -> Answer<()> {
    let meeting = MeetingId::new(meeting);
    let part = match lines {
        None => None,
        Some((first, last)) => {
            let transcript = shell.read(|state| state.library.store().transcript(meeting));
            let span = |id: u64| {
                transcript
                    .as_ref()
                    .ok()
                    .and_then(|t| t.iter().find(|s| s.id == SegmentId::new(id)))
                    .map(|s| s.span)
                    .ok_or_else(|| "That line is no longer in the transcript.".to_owned())
            };
            let (first, last) = (span(first)?, span(last)?);
            Some(Span::between(
                first.start.min(last.start),
                first.end().max(last.end()),
            ))
        }
    };
    shell.send(Command::Redo {
        meeting,
        redo: redo.into(),
        part,
    });
    Ok(())
}

#[tauri::command(async)]
pub fn write_notes(
    shell: State<'_, Shell>,
    meeting: u64,
    choice: NotesChoice,
    template: TemplateId,
) {
    shell.write_notes(MeetingId::new(meeting), choice, template);
}

/// A template to edit. `null` gives the start of a new one.
#[tauri::command(async)]
pub fn template_text(
    shell: State<'_, Shell>,
    template: Option<TemplateId>,
) -> Answer<TemplateText> {
    let prompt = match template {
        Some(id) => templates::load_prompt(shell.data_dir(), id).map_err(text)?,
        None => DEFAULT_PROMPT.to_owned(),
    };
    let name = template.and_then(|id| {
        shell.read(|state| {
            let listed = state.templates.iter().find(|listed| listed.id == id)?;
            Some(listed.name.clone())
        })
    });
    Ok(TemplateText {
        name: name.unwrap_or_default(),
        prompt,
        built_in_prompt: match template {
            Some(TemplateId::BuiltIn(built_in)) => Some(built_in.prompt()),
            Some(TemplateId::Own(_)) | None => None,
        },
        placeholders: PLACEHOLDERS
            .map(|(text, meaning)| Placeholder { text, meaning })
            .into(),
    })
}

/// Saves a template and returns it. `null` adds one of the user's own. A
/// built-in template keeps its name.
#[tauri::command(async)]
pub fn save_template(
    shell: State<'_, Shell>,
    template: Option<TemplateId>,
    name: &str,
    prompt: &str,
) -> Answer<TemplateId> {
    let data_dir = shell.data_dir();
    let saved = match template {
        Some(TemplateId::BuiltIn(built_in)) => templates::save_built_in(data_dir, built_in, prompt)
            .map(|()| TemplateId::BuiltIn(built_in)),
        Some(TemplateId::Own(number)) => templates::save_own(data_dir, Some(number), name, prompt),
        None => templates::save_own(data_dir, None, name, prompt),
    }
    .map_err(text)?;
    shell.reload_templates();
    Ok(saved)
}

/// Deletes one of the user's own templates. The window asks first.
#[tauri::command(async)]
pub fn delete_template(shell: State<'_, Shell>, template: TemplateId) -> Answer<()> {
    let TemplateId::Own(number) = template else {
        return Err("A built-in template cannot be deleted.".into());
    };
    templates::delete_own(shell.data_dir(), number).map_err(text)?;
    shell.reload_templates();
    if shell.read(|state| state.settings.notes_template()) == template {
        shell.change_setting(SettingsChange::NotesTemplate(TemplateId::default()));
    }
    Ok(())
}

/// A blank title goes back to "Meeting N".
#[tauri::command(async)]
pub fn rename_meeting(shell: State<'_, Shell>, meeting: u64, title: &str) {
    shell.send(Command::RenameMeeting {
        meeting: MeetingId::new(meeting),
        title: given(title),
    });
}

/// Saves what the person typed about a meeting. Answers once it is stored,
/// so the window knows when it may forget its own copy.
#[tauri::command(async)]
pub fn save_my_notes(shell: State<'_, Shell>, meeting: u64, text: &str) -> Answer<()> {
    shell.change_meetings(|state| {
        let saved = state
            .library
            .store()
            .set_my_notes(MeetingId::new(meeting), text);
        let stored = saved.is_ok();
        (saved.map_err(|error| error.to_string()), stored)
    })
}

/// The person left their own notes after typing. The saves while typing only
/// store; this lets the meeting's Obsidian note follow.
#[tauri::command(async)]
pub fn my_notes_typed(shell: State<'_, Shell>, meeting: u64) {
    shell.send(Command::MyNotesTyped(MeetingId::new(meeting)));
}

#[tauri::command(async)]
pub fn tag_meeting(shell: State<'_, Shell>, meeting: u64, tag: &str) {
    shell.send(Command::TagMeeting {
        meeting: MeetingId::new(meeting),
        tag: tag.to_owned(),
    });
}

#[tauri::command(async)]
pub fn untag_meeting(shell: State<'_, Shell>, meeting: u64, tag: &str) {
    shell.send(Command::UntagMeeting {
        meeting: MeetingId::new(meeting),
        tag: tag.to_owned(),
    });
}

/// A blank name goes back to "Speaker N".
#[tauri::command(async)]
pub fn rename_speaker(shell: State<'_, Shell>, speaker: u64, name: &str) {
    shell.send(Command::RenameSpeaker {
        speaker: SpeakerId::new(speaker),
        name: given(name),
    });
}

/// Names several speakers in one change. A blank name goes back to
/// "Speaker N".
#[tauri::command(async)]
pub fn rename_speakers(shell: State<'_, Shell>, names: Vec<(u64, String)>) {
    shell.send(Command::RenameSpeakers(
        names
            .into_iter()
            .map(|(speaker, name)| (SpeakerId::new(speaker), given(&name)))
            .collect(),
    ));
}

#[tauri::command(async)]
pub fn merge_speakers(shell: State<'_, Shell>, from: u64, into: u64) {
    shell.send(Command::MergeSpeakers {
        from: SpeakerId::new(from),
        into: SpeakerId::new(into),
    });
}

/// Corrects a line's text by hand. Blank text is refused.
#[tauri::command(async)]
pub fn edit_segment(shell: State<'_, Shell>, segment: u64, text: &str) {
    shell.send(Command::EditSegment {
        segment: SegmentId::new(segment),
        text: text.to_owned(),
    });
}

#[tauri::command(async)]
pub fn move_segment(shell: State<'_, Shell>, segment: u64, speaker: u64) {
    shell.send(Command::MoveSegment {
        segment: SegmentId::new(segment),
        speaker: SpeakerId::new(speaker),
    });
}

/// The window asks the user first.
#[tauri::command(async)]
pub fn delete_meeting(shell: State<'_, Shell>, meeting: u64) {
    shell.stop_playback();
    shell.send(Command::DeleteMeeting(MeetingId::new(meeting)));
}

/// Downloads what this pack still needs, queueing behind any active download.
#[tauri::command(async)]
pub fn download_models(shell: State<'_, Shell>, pack: Pack) {
    shell.download_models(pack.into());
}

#[tauri::command(async)]
pub fn cancel_model_download(shell: State<'_, Shell>) {
    shell.cancel_model_download();
}

/// The window asks the user first.
#[tauri::command(async)]
pub fn delete_models(shell: State<'_, Shell>, pack: Pack) {
    if let Some(command) = shell.change(|state| state.delete_models(pack.into())) {
        shell.send(command);
    }
}

/// Asks for an audio file and imports it.
#[tauri::command(async)]
pub fn choose_import(app: AppHandle) {
    let chosen = app.clone();
    file_dialog(&app)
        .set_title("Import an audio file")
        .add_filter(
            "Audio",
            &[
                "wav", "mp3", "m4a", "aac", "mp4", "flac", "ogg", "oga", "opus",
            ],
        )
        .add_filter("All files", &["*"])
        .pick_file(move |file| {
            if let Some(file) = file.and_then(local) {
                chosen.state::<Shell>().send(Command::ImportFile(file));
            }
        });
}

#[tauri::command(async)]
pub fn cancel_import(shell: State<'_, Shell>) {
    shell.change(|state| {
        if let Some(import) = &mut state.import {
            import.cancelling = true;
        }
    });
    shell.send(Command::CancelImport);
}

#[tauri::command(async)]
pub fn dismiss_import(shell: State<'_, Shell>) {
    shell.change(|state| state.import_result = None);
}

/// Retry from the original audio, replacing any unfinished meeting.
#[tauri::command(async)]
pub fn retry_import(shell: State<'_, Shell>) {
    for command in shell.change(crate::state::AppState::retry_import) {
        shell.send(command);
    }
}

/// The meeting as copied, with speaker names and times.
#[tauri::command(async)]
pub fn render(shell: State<'_, Shell>, meeting: u64, format: ExportFormat) -> Answer<String> {
    let loaded = load(&shell, meeting)?;
    Ok(loaded.transcript().render(format.into()))
}

/// The meeting's notes as plain text, without the transcript, as copied.
#[tauri::command(async)]
pub fn recap(shell: State<'_, Shell>, meeting: u64) -> Answer<String> {
    let loaded = load(&shell, meeting)?;
    Ok(loaded
        .transcript()
        .recap()
        .ok_or("this meeting has no notes")?)
}

/// Asks where to save the meeting and writes it: plain text for a `.txt`
/// name, and Markdown otherwise. Returns the path, or `null` if the user
/// closed the dialog.
#[tauri::command(async)]
pub fn save_meeting(
    app: AppHandle,
    shell: State<'_, Shell>,
    meeting: u64,
) -> Answer<Option<String>> {
    let loaded = load(&shell, meeting)?;
    let transcript = loaded.transcript();
    let mut dialog = file_dialog(&app)
        .set_title("Save the transcript")
        .set_file_name(transcript.file_name(Format::Markdown))
        .add_filter("Markdown", &["md"])
        .add_filter("Plain text", &["txt"]);
    let folder = shell.read(|state| state.settings.export_folder.clone());
    if let Some(folder) = folder.or_else(std::env::home_dir) {
        dialog = dialog.set_directory(folder);
    }
    let Some(path) = dialog.blocking_save_file().and_then(local) else {
        return Ok(None);
    };
    std::fs::write(&path, transcript.render(Format::for_path(&path)))
        .map_err(|error| format!("could not save to {}: {error}", path.display()))?;
    Ok(Some(path.display().to_string()))
}

/// Opens Android's share sheet with the meeting as Markdown, notes
/// included, and its recordings too if `audio`. The desktop saves files
/// with [`save_meeting`] instead, and the window offers this only on a
/// phone.
#[tauri::command(async)]
pub fn share_meeting(
    app: AppHandle,
    shell: State<'_, Shell>,
    meeting: u64,
    audio: bool,
) -> Answer<()> {
    #[cfg(mobile)]
    {
        let loaded = load(&shell, meeting)?;
        let tracks = if audio {
            shell.read(|state| {
                state
                    .library
                    .store()
                    .tracks(MeetingId::new(meeting))
                    .map_err(text)
            })?
        } else {
            Vec::new()
        };
        let cache = app.path().app_cache_dir().map_err(text)?;
        app.state::<crate::share::Share>()
            .meeting(&cache, &loaded, &tracks)
    }
    #[cfg(desktop)]
    {
        let _ = (app, shell, meeting, audio);
        Err("Sharing is only on phones. Use Save as… instead.".into())
    }
}

/// Puts the player `at` ms into a meeting, playing or paused. The overview
/// says where it is. This leaves any speaker example mode.
#[tauri::command(async)]
pub fn seek(shell: State<'_, Shell>, meeting: u64, at: u64, playing: bool) {
    shell.seek(MeetingId::new(meeting), Duration::from_millis(at), playing);
}

/// Play or scrub a stored speaker example. Bounds and source come from Rust.
#[tauri::command(async)]
pub fn play_example(
    shell: State<'_, Shell>,
    meeting: u64,
    segment: u64,
    at: Option<u64>,
    playing: bool,
) -> Result<(), String> {
    shell.play_example(
        MeetingId::new(meeting),
        monday_core::meeting::SegmentId::new(segment),
        at.map(Duration::from_millis),
        playing,
    )?;
    Ok(())
}

#[tauri::command(async)]
pub fn back_to_meeting(shell: State<'_, Shell>) {
    shell.back_to_meeting();
}

#[tauri::command(async)]
pub fn pause_playback(shell: State<'_, Shell>) {
    shell.pause_playback();
}

#[tauri::command(async)]
pub fn resume_playback(shell: State<'_, Shell>) {
    shell.resume_playback();
}

#[tauri::command(async)]
pub fn stop_playback(shell: State<'_, Shell>) {
    shell.stop_playback();
}

#[tauri::command(async)]
pub fn dismiss_problems(shell: State<'_, Shell>) {
    shell.change(|state| state.problems.clear());
}

#[tauri::command(async)]
pub fn devices(shell: State<'_, Shell>) -> Answer<Devices> {
    if shell.is_replaying() {
        return Ok(Devices::default());
    }
    let devices = monday_core::capture::cpal::devices().map_err(text)?;
    Ok(devices.into())
}

/// Starts microphone test `id`, a number that rises with each start.
/// Returns the microphone's name.
#[tauri::command(async)]
pub fn start_mic_test(shell: State<'_, Shell>, id: u32) -> Answer<String> {
    shell.start_mic_test(id)
}

/// Stops the test numbered `id`; a newer one keeps running.
#[tauri::command(async)]
pub fn stop_mic_test(shell: State<'_, Shell>, id: u32) {
    shell.stop_mic_test(Some(id));
}

/// Stops test `id` and plays what it heard last.
#[tauri::command(async)]
pub fn play_mic_test(shell: State<'_, Shell>, id: u32) -> Answer<()> {
    shell.play_mic_test(id)
}

#[tauri::command(async)]
pub fn ollama_models(shell: State<'_, Shell>) -> Answer<Vec<String>> {
    let Some(url) = shell.read(|state| state.settings.ollama_url().map(str::to_owned)) else {
        return Err("Enter an Ollama server address first.".into());
    };
    monday_core::notes::ollama::models(&url).map_err(text)
}

/// The commands that can write for a mode: whether each is ready, and its
/// models. Looks at them all at once, which takes a few seconds.
#[tauri::command(async)]
pub fn harnesses() -> Vec<HarnessView> {
    std::thread::scope(|scope| {
        Harness::ALL
            .map(|harness| scope.spawn(move || harness::check(harness)))
            .into_iter()
            .filter_map(|check| check.join().ok())
            .map(HarnessView::from)
            .collect()
    })
}

/// Opens the sign-in of the command behind `runner`. Does not wait for it.
#[tauri::command(async)]
pub fn sign_in(runner: Runner) -> Answer<()> {
    let harness = runner.harness().ok_or("There is nothing to sign in to.")?;
    harness::sign_in(harness)
        .map_err(|error| format!("Could not start {}: {error}", harness.program()))
}

#[tauri::command(async)]
pub fn change_setting(shell: State<'_, Shell>, change: SettingChange) {
    shell.change_setting(change.into());
}

/// Maximum size of a settings import file we will read (16 MiB).
const MAX_SETTINGS_IMPORT_BYTES: u64 = 16 * 1024 * 1024;

/// Exports selected settings, dictation modes, and/or word list to a JSON file.
/// Returns the saved file name, or `null` if the user cancelled the dialog.
#[tauri::command(async)]
pub fn export_settings(
    app: AppHandle,
    shell: State<'_, Shell>,
    options: SettingsExportOptions,
) -> Answer<Option<String>> {
    #[cfg(mobile)]
    {
        let _ = (app, shell, options);
        return Err("Exporting settings is only available on desktop.".into());
    }
    #[cfg(desktop)]
    {
        let selection = ExportSelection {
            settings: options.include_settings,
            modes: options.include_modes,
            word_list: options.include_word_list,
        };
        let (settings, word_rules) = shell.read(|state| {
            let rules = if selection.word_list {
                state.library.store().word_rules().map_err(text)?
            } else {
                Vec::new()
            };
            Ok::<_, String>((state.settings.clone(), rules))
        })?;
        let bundle = SettingsBundle::build(
            &selection,
            &settings,
            options.appearance,
            options.reading,
            &word_rules,
        )?;
        let json = bundle.to_json()?;
        let mut dialog = file_dialog(&app)
            .set_title("Export settings")
            .set_file_name(selection.default_file_name())
            .add_filter("JSON", &["json"]);
        if let Some(dir) = std::env::home_dir() {
            dialog = dialog.set_directory(dir);
        }
        let Some(path) = dialog.blocking_save_file().and_then(local) else {
            return Ok(None);
        };
        write_atomic_export(&path, &json)
            .map_err(|error| format!("Could not save to {}: {error}", path.display()))?;
        let file_name = path.file_name().map_or_else(
            || "monday-settings.json".to_owned(),
            |name| name.to_string_lossy().into_owned(),
        );
        Ok(Some(file_name))
    }
}

/// Opens a file dialog to choose a Monday settings export file, validates it,
/// and returns a preview of its contents without exposing the file path.
#[tauri::command(async)]
pub fn pick_settings_import(
    app: AppHandle,
    shell: State<'_, Shell>,
) -> Answer<Option<SettingsImportPreview>> {
    #[cfg(mobile)]
    {
        let _ = (app, shell);
        return Err("Importing settings is only available on desktop.".into());
    }
    #[cfg(desktop)]
    {
        let mut dialog = file_dialog(&app)
            .set_title("Import settings")
            .add_filter("JSON", &["json"]);
        if let Some(dir) = std::env::home_dir() {
            dialog = dialog.set_directory(dir);
        }
        let Some(path) = dialog.blocking_pick_file().and_then(local) else {
            return Ok(None);
        };
        let file = std::fs::File::open(&path)
            .map_err(|error| format!("Could not read {}: {error}", path.display()))?;
        let mut bytes = Vec::new();
        file.take(MAX_SETTINGS_IMPORT_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| format!("Could not read {}: {error}", path.display()))?;
        if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_SETTINGS_IMPORT_BYTES {
            return Err("That file is too large to be a Monday settings export.".into());
        }
        let contents = String::from_utf8(bytes)
            .map_err(|_| "This file is not valid UTF-8 JSON.".to_owned())?;
        let bundle = SettingsBundle::parse(&contents)?;
        let file_name = path.file_name().map_or_else(
            || "settings.json".to_owned(),
            |name| name.to_string_lossy().into_owned(),
        );
        let has_settings = bundle.settings.is_some();
        let has_appearance = bundle.appearance.is_some();
        let has_reading = bundle.reading.is_some();
        let modes_count = bundle
            .modes_count()
            .map(|count| u32::try_from(count).unwrap_or(u32::MAX));
        let custom_modes_count = bundle
            .custom_modes_count()
            .map(|count| u32::try_from(count).unwrap_or(u32::MAX));
        let word_rules_count = bundle
            .word_rules_count()
            .map(|count| u32::try_from(count).unwrap_or(u32::MAX));
        let token = shell.stage_settings_import(bundle);
        Ok(Some(SettingsImportPreview {
            token,
            file_name,
            has_settings,
            has_appearance,
            has_reading,
            modes_count,
            custom_modes_count,
            word_rules_count,
        }))
    }
}

/// Applies the selected sections of a previously picked settings export file.
#[tauri::command(async)]
pub fn apply_settings_import(
    shell: State<'_, Shell>,
    options: SettingsImportOptions,
) -> Answer<SettingsImportResult> {
    shell.import_settings_bundle(options)
}

/// Discards a previously picked settings export file when the user cancels.
#[tauri::command(async)]
pub fn cancel_settings_import(shell: State<'_, Shell>, token: u64) {
    shell.cancel_settings_import(token);
}

/// Closes a forced or preview welcome launch without writing `settings.json`.
#[tauri::command(async)]
pub fn dismiss_welcome(shell: State<'_, Shell>) {
    shell.dismiss_welcome();
}

/// Asks for the folder ready meetings are saved into. Android has no
/// folder picker; the window does not offer it there.
#[tauri::command(async)]
pub fn choose_export_folder(app: AppHandle) {
    #[cfg(desktop)]
    {
        let chosen = app.clone();
        file_dialog(&app)
            .set_title("Save meetings here")
            .pick_folder(move |folder| {
                if let Some(folder) = folder.and_then(local) {
                    let change = SettingsChange::ExportFolder(Some(folder));
                    chosen.state::<Shell>().change_setting(change);
                }
            });
    }
    #[cfg(mobile)]
    drop(app);
}

/// Asks for a local `.ics` calendar file (#33). Desktop only.
#[tauri::command(async)]
pub fn choose_calendar_file(app: AppHandle) {
    #[cfg(desktop)]
    {
        let chosen = app.clone();
        file_dialog(&app)
            .set_title("Choose a calendar file")
            .add_filter("Calendar", &["ics"])
            .pick_file(move |file| {
                if let Some(file) = file.and_then(local) {
                    let change = SettingsChange::CalendarFile(Some(file));
                    chosen.state::<Shell>().change_setting(change);
                }
            });
    }
    #[cfg(mobile)]
    drop(app);
}

/// Makes the Obsidian note for a calendar event occurrence, or opens the
/// one it has. Returns at once; the outcome is an event.
#[tauri::command(async)]
pub fn prep_obsidian_note(shell: State<'_, Shell>, event_id: String) {
    shell.send(Command::PrepNote(event_id));
}

/// Writes the meeting into its Obsidian note, making the note if needed,
/// and opens it. Returns at once; the outcome is an event.
#[tauri::command(async)]
pub fn send_to_obsidian(shell: State<'_, Shell>, meeting: u64) {
    shell.send(Command::SendToObsidian(MeetingId::new(meeting)));
}

/// The Obsidian vault's templates, for the Settings picker.
#[tauri::command(async)]
pub fn obsidian_templates(shell: State<'_, Shell>) -> Answer<Vec<String>> {
    shell.obsidian_templates()
}

/// Reloads the configured calendar source and waits for the result.
#[tauri::command(async)]
pub fn refresh_calendar(shell: State<'_, Shell>) -> Answer<usize> {
    shell.refresh_calendar()
}

/// Returns expanded calendar events overlapping `start_ms..end_ms` (UTC ms).
#[tauri::command(async)]
pub fn calendar_events(
    shell: State<'_, Shell>,
    start_ms: u64,
    end_ms: u64,
) -> Answer<crate::views::CalendarListing> {
    use std::time::{Duration, UNIX_EPOCH};
    let start = UNIX_EPOCH + Duration::from_millis(start_ms);
    let end = UNIX_EPOCH + Duration::from_millis(end_ms);
    shell.calendar_events(start, end)
}

/// Starts waiting for a shortcut's new keys, or stops. No shortcut acts
/// meanwhile.
#[tauri::command(async)]
pub fn capture_shortcut(shell: State<'_, Shell>, which: Option<ShortcutName>) {
    shell.change(|state| state.capturing_shortcut = which.map(Shortcut::from));
}

/// Takes a key press as a shortcut's new keys. `code` is the browser's
/// name of the key, such as `KeyR`. An error says why it cannot be one, and
/// Monday goes on waiting.
#[tauri::command(async)]
pub fn record_shortcut(
    shell: State<'_, Shell>,
    which: ShortcutName,
    held: HeldKeys,
    code: &str,
) -> Answer<()> {
    let key = code
        .strip_prefix("Key")
        .or_else(|| code.strip_prefix("Digit"))
        .unwrap_or(code);
    let keys = settings::shortcut(held.into(), key)?;
    shell.change(|state| state.capturing_shortcut = None);
    shell.change_setting(SettingsChange::Hotkey(which.into(), keys));
    Ok(())
}

/// Opens the desktop's native global shortcuts configuration dialog on Wayland
/// desktops that implement the XDG `GlobalShortcuts` portal.
#[tauri::command(async)]
pub fn configure_shortcuts(shell: State<'_, Shell>) -> Answer<()> {
    shell.configure_shortcuts()
}

/// The word list, oldest rule first.
#[tauri::command(async)]
pub fn word_rules(shell: State<'_, Shell>) -> Answer<Vec<WordRule>> {
    shell.read(|state| {
        let rules = state.library.store().word_rules().map_err(text)?;
        Ok(rules.iter().map(WordRule::from).collect())
    })
}

/// Adds a rule, or changes `rule`. With `fix_past`, past meetings are
/// written again with the whole list. Shown meetings are read again either
/// way: their lines may now differ from what the list would write.
#[tauri::command(async)]
pub fn save_word_rule(
    shell: State<'_, Shell>,
    rule: Option<u64>,
    kind: WordKind,
    heard: Vec<String>,
    write: String,
    fix_past: bool,
) -> Answer<()> {
    let new = NewRule {
        kind: kind.into(),
        heard,
        write,
    };
    shell.change_meetings(|state| {
        let store = state.library.store();
        let saved = match rule {
            Some(id) => store.change_word_rule(RuleId::new(id), &new),
            None => store.add_word_rule(&new).map(drop),
        };
        if let Err(error) = saved {
            return (Err(text(error)), false);
        }
        let fixed = if fix_past {
            store.refix(None).map(drop)
        } else {
            Ok(())
        };
        (fixed.map_err(text), true)
    })
}

/// Removes a rule. Past meetings go back to what the model wrote there.
#[tauri::command(async)]
pub fn remove_word_rule(shell: State<'_, Shell>, rule: u64) -> Answer<()> {
    shell.change_meetings(|state| {
        let store = state.library.store();
        let removed = store
            .remove_word_rule(RuleId::new(rule))
            .and_then(|()| store.refix(None));
        match removed {
            Ok(_) => (Ok(()), true),
            Err(error) => (Err(text(error)), false),
        }
    })
}

/// Where phrases appear in past meetings, as the model wrote them.
#[tauri::command(async)]
pub fn find_heard(shell: State<'_, Shell>, heard: Vec<String>) -> Answer<HeardPreview> {
    shell.read(|state| {
        let found = state
            .library
            .store()
            .find_heard(&heard, HEARD_EXAMPLES)
            .map_err(text)?;
        Ok(HeardPreview::new(&found, &state.library.meetings))
    })
}

/// Writes a meeting's lines again with the current word list.
#[tauri::command(async)]
pub fn refix_meeting(shell: State<'_, Shell>, meeting: u64) -> Answer<()> {
    shell.change_meetings(|state| {
        match state.library.store().refix(Some(MeetingId::new(meeting))) {
            Ok(changed) => (Ok(()), changed > 0),
            Err(error) => (Err(text(error)), false),
        }
    })
}

/// Starts a hands-free dictation. Android has none.
#[tauri::command(async)]
pub fn start_dictation(shell: State<'_, Shell>) {
    #[cfg(desktop)]
    shell.start_dictation();
    #[cfg(mobile)]
    let _ = shell;
}

/// Stops listening and pastes what was said. Does nothing if no microphone
/// is open for dictation.
#[tauri::command(async)]
pub fn finish_dictation(shell: State<'_, Shell>) {
    #[cfg(desktop)]
    shell.finish_dictation();
    #[cfg(mobile)]
    let _ = shell;
}

/// On macOS a click on the overlay takes the keys from the app the user is
/// typing in, so it gives them back.
fn from_overlay(window: &WebviewWindow) {
    #[cfg(target_os = "macos")]
    crate::overlay::clicked(window);
    #[cfg(not(target_os = "macos"))]
    let _ = window;
}

/// Stops a dictation and pastes nothing: the overlay's ✕, and Cancel in the
/// window.
#[tauri::command(async)]
pub fn cancel_dictation(window: WebviewWindow, shell: State<'_, Shell>) {
    from_overlay(&window);
    shell.cancel_dictation();
}

/// Forgets the recent dictations.
#[tauri::command(async)]
pub fn clear_dictations(shell: State<'_, Shell>) {
    shell.clear_dictations();
}

/// Uses a mode for the dictation under way, from the overlay's list.
#[tauri::command(async)]
pub fn pick_mode(window: WebviewWindow, shell: State<'_, Shell>, mode: u32) {
    from_overlay(&window);
    shell.choose_mode(|dictation, modes| dictation.pick_mode(mode, modes));
}

/// Opens the overlay's list of modes, or closes it.
#[tauri::command(async)]
pub fn list_modes(window: WebviewWindow, shell: State<'_, Shell>) {
    from_overlay(&window);
    shell.choose_mode(Dictation::list_modes);
}

/// Writes a recent dictation again in another mode, and copies it.
#[tauri::command(async)]
pub fn write_again(shell: State<'_, Shell>, dictation: u32, mode: u32) {
    if let Some(command) = shell.change(|state| state.write_again(dictation, mode)) {
        shell.send(command);
    }
}

/// Lists applications with open windows, to suggest for modes and per-app
/// paste overrides.
#[tauri::command(async)]
pub fn open_apps() -> Vec<String> {
    crate::paste::open_apps()
}

/// What the dictation overlay shows now. Later changes come as `pill`
/// events.
#[tauri::command(async)]
pub fn overlay(shell: State<'_, Shell>) -> Option<OverlayView> {
    shell.overlay_view()
}

/// The user's own themes and CSS snippets, read from their folders now.
#[tauri::command(async)]
pub fn user_css(shell: State<'_, Shell>) -> UserCss {
    themes::read(shell.data_root())
}

/// Copies a theme into the user's themes to edit. The new theme's name.
#[tauri::command(async)]
pub fn copy_theme(shell: State<'_, Shell>, from: &str, css: &str) -> Answer<String> {
    themes::copy(shell.data_root(), from, css).map_err(text)
}

/// Shows the themes or snippets folder in the file manager. Desktop only: a
/// phone keeps other apps out of Monday's folder.
#[tauri::command(async)]
pub fn open_css_folder(shell: State<'_, Shell>, folder: CssFolder) -> Answer<()> {
    let path = folder.path(shell.data_root());
    #[cfg(desktop)]
    return themes::open(&path)
        .map_err(|error| format!("Could not open {}: {error}", path.display()));
    #[cfg(mobile)]
    Err(format!("{} cannot be opened here.", path.display()))
}

/// Checks for a newer Monday now (ARCHITECTURE D28). The outcome shows in
/// the overview.
#[tauri::command(async)]
pub fn check_for_updates(app: AppHandle) {
    #[cfg(desktop)]
    updates::check_now(&app);
    #[cfg(mobile)]
    drop(app);
}

/// "Update" downloads the update found. "Restart now" installs it and
/// restarts, if Monday is idle.
#[tauri::command(async)]
pub fn install_update(app: AppHandle) {
    #[cfg(desktop)]
    updates::install(&app);
    #[cfg(mobile)]
    drop(app);
}

/// "Later": hides the update banner until another version turns up.
#[tauri::command(async)]
pub fn dismiss_update(shell: State<'_, Shell>) {
    shell.change(|state| state.update.dismiss());
}

/// Opens the releases page, to download Monday by hand when it cannot
/// update itself.
#[tauri::command(async)]
pub fn open_releases() -> Answer<()> {
    #[cfg(desktop)]
    return updates::open_releases()
        .map_err(|error| format!("Could not open {}: {error}", updates::RELEASES_URL));
    #[cfg(mobile)]
    Err(format!("Download Monday from {}", updates::RELEASES_URL))
}

/// Called by the main window once it has flushed pending notes before closing
/// to the tray (#21).
#[tauri::command(async)]
#[cfg_attr(mobile, expect(unused_variables, reason = "desktop only"))]
pub fn confirm_close(shell: State<'_, Shell>, seq: u64) {
    #[cfg(desktop)]
    shell.finish_window_close(Some(seq));
}

/// Called by the main window once its event listeners are registered (#21).
#[tauri::command(async)]
#[cfg_attr(mobile, expect(unused_variables, reason = "desktop only"))]
pub fn window_ready(shell: State<'_, Shell>) {
    #[cfg(desktop)]
    shell.on_main_window_ready();
}

fn load(shell: &Shell, meeting: u64) -> Answer<Loaded> {
    shell.read(|state| Loaded::load(state.library.store(), MeetingId::new(meeting)).map_err(text))
}

fn given(text: &str) -> Option<String> {
    Some(text.trim().to_owned()).filter(|text| !text.is_empty())
}

/// A file dialog that belongs to the window.
fn file_dialog(app: &AppHandle) -> FileDialogBuilder<Wry> {
    let dialog = app.dialog().file();
    #[cfg(desktop)]
    if let Some(window) = app.get_webview_window("main") {
        return dialog.set_parent(&window);
    }
    dialog
}

/// Desktop dialogs always return local paths. Android's return
/// `content://` addresses, which this skips; the window does not offer
/// those dialogs there.
fn local(path: FilePath) -> Option<std::path::PathBuf> {
    path.into_path().ok()
}

/// Writes `contents` to a uniquely named temporary file beside `path` and
/// renames it into place, never clobbering an existing sibling file.
#[cfg(desktop)]
fn write_atomic_export(path: &std::path::Path, contents: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    let parent = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    let pid = std::process::id();
    for attempt in 0u32..128 {
        let candidate = parent.join(format!(".monday-export-{pid}-{attempt}.tmp"));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(mut file) => {
                let result = file
                    .write_all(contents.as_bytes())
                    .and_then(|()| file.sync_all())
                    .and_then(|()| {
                        drop(file);
                        std::fs::rename(&candidate, path)
                    });
                if result.is_err() {
                    let _ = std::fs::remove_file(&candidate);
                }
                return result;
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "could not allocate a temporary file for export",
    ))
}
