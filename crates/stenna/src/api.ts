// The Rust side, typed. Command names and arguments match
// src-tauri/src/commands.rs; the data types are generated from views.rs.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  CalendarListing, CssFolder, Detail, Devices, ExportFormat, Found, HarnessView, HeardPreview, HeldKeys, LanguageModel, MicReading, Overview, Pack, People,
  PersonMeetingView, Redo, Runner, SettingChange, SettingsExportOptions, SettingsImportOptions, SettingsImportPreview, SettingsImportResult,
  ShortcutName, SpeechModel, TemplateText, UserCss, WordKind, WordRule,
} from "./bindings";

export const api = {
  overview: () => invoke<Overview>("overview"),
  detail: (meeting: number) => invoke<Detail | null>("detail", { meeting }),
  /** `query` may hold filters such as `tag:` and `from:`. `tag` keeps meetings with that tag too. */
  search: (query: string, tag: string | null) => invoke<Found>("search", { query, tag }),
  /** Shows a meeting, or closes the current one when `null` so none is selected. */
  select: (meeting: number | null) => invoke<void>("select", { meeting }),

  startRecording: () => invoke<void>("start_recording"),
  /** Starts recording with a pre-filled title and optional calendar event id (#33). */
  startRecordingForEvent: (title: string, eventId: string | null) =>
    invoke<void>("start_recording_for_event", { title, eventId }),
  stopRecording: () => invoke<void>("stop_recording"),
  dismissReminder: () => invoke<void>("dismiss_reminder"),
  pauseRecording: () => invoke<void>("pause_recording"),
  resumeRecording: () => invoke<void>("resume_recording"),
  markMoment: () => invoke<void>("mark_moment"),
  /** Marks a moment at `at` ms on a meeting's clock (#108). */
  addMoment: (meeting: number, at: number) => invoke<void>("add_moment", { meeting, at }),
  deleteMoment: (id: number) => invoke<void>("delete_moment", { id }),

  /** Finalises an interrupted meeting or retries a failed one. */
  processMeeting: (meeting: number) => invoke<void>("process_meeting", { meeting }),
  /**
   * Transcribes a ready meeting again, keeping its speakers, or detects its speakers again, keeping the words:
   * all of it, or from one line id to another. `speech` transcribes with that model instead of the meetings' one.
   */
  redo: (meeting: number, redo: Redo, lines: [number, number] | null, speech: SpeechModel | null = null) =>
    invoke<void>("redo", { meeting, redo, lines, speech }),
  writeNotes: (meeting: number, language: LanguageModel, template: string) =>
    invoke<void>("write_notes", { meeting, language, template }),
  /** `null` gives the start of a new template. */
  templateText: (template: string | null) => invoke<TemplateText>("template_text", { template }),
  /** `null` adds a template. The saved template's id. */
  saveTemplate: (template: string | null, name: string, prompt: string) =>
    invoke<string>("save_template", { template, name, prompt }),
  deleteTemplate: (template: string) => invoke<void>("delete_template", { template }),
  renameMeeting: (meeting: number, title: string) => invoke<void>("rename_meeting", { meeting, title }),
  /** Saves what the person typed about a meeting. Resolves once it is stored. */
  saveMyNotes: (meeting: number, text: string) => invoke<void>("save_my_notes", { meeting, text }),
  /** The person left their notes after typing, so the meeting's Obsidian note can follow. */
  myNotesTyped: (meeting: number) => invoke<void>("my_notes_typed", { meeting }),
  tagMeeting: (meeting: number, tag: string) => invoke<void>("tag_meeting", { meeting, tag }),
  untagMeeting: (meeting: number, tag: string) => invoke<void>("untag_meeting", { meeting, tag }),
  renameSpeaker: (speaker: number, name: string) => invoke<void>("rename_speaker", { speaker, name }),
  /** Names several speakers in one change. A blank name goes back to "Speaker N". */
  renameSpeakers: (names: readonly (readonly [number, string])[]) => invoke<void>("rename_speakers", { names }),
  /** Everyone named when labelling speakers. */
  people: () => invoke<People>("people"),
  /** Every meeting where a speaker was labelled `name`, ignoring capitals and extra spaces, newest first. */
  person: (name: string) => invoke<PersonMeetingView[]>("person", { name }),
  mergeSpeakers: (from: number, into: number) => invoke<void>("merge_speakers", { from, into }),
  /** Corrects a line's text by hand. Blank text is refused. */
  editSegment: (segment: number, text: string) => invoke<void>("edit_segment", { segment, text }),
  moveSegment: (segment: number, speaker: number) => invoke<void>("move_segment", { segment, speaker }),
  deleteMeeting: (meeting: number) => invoke<void>("delete_meeting", { meeting }),
  render: (meeting: number, format: ExportFormat) => invoke<string>("render", { meeting, format }),
  /** The notes as plain text, without the transcript. Fails when there are no notes. */
  recap: (meeting: number) => invoke<string>("recap", { meeting }),
  /** The path saved to, or `null` if the dialog was closed. */
  saveMeeting: (meeting: number) => invoke<string | null>("save_meeting", { meeting }),
  /** Phones only: opens the share sheet with the notes and transcript, and the recordings if `audio`. */
  shareMeeting: (meeting: number, audio: boolean) => invoke<void>("share_meeting", { meeting, audio }),
  /** Plays the meeting normally, leaving any speaker example mode. */
  seek: (meeting: number, at: number, playing: boolean) => invoke<void>("seek", { meeting, at, playing }),
  /** Bounds and source are resolved from stored speech. `at` scrubs within the example. */
  playExample: (meeting: number, segment: number, at: number | null = null, playing = true) => invoke<void>("play_example", { meeting, segment, at, playing }),
  backToMeeting: () => invoke<void>("back_to_meeting"),
  pausePlayback: () => invoke<void>("pause_playback"),
  resumePlayback: () => invoke<void>("resume_playback"),
  /** Leaves the meeting being listened to. */
  stopPlayback: () => invoke<void>("stop_playback"),

  /** Downloads what this speech or cleanup model still needs. One download runs at a time. */
  downloadModels: (pack: Pack) => invoke<void>("download_models", { pack }),
  cancelModelDownload: () => invoke<void>("cancel_model_download"),
  /** Not the speech model in use, nor one a dictation mode uses; ask the user first. */
  deleteModels: (pack: Pack) => invoke<void>("delete_models", { pack }),
  chooseImport: () => invoke<void>("choose_import"),
  cancelImport: () => invoke<void>("cancel_import"),
  retryImport: () => invoke<void>("retry_import"),
  dismissImport: () => invoke<void>("dismiss_import"),
  dismissProblems: () => invoke<void>("dismiss_problems"),
  /** Starts a hands-free dictation. Its text is typed where the cursor is. Desktop only. */
  startDictation: () => invoke<void>("start_dictation"),
  /** Stops listening and types what was said. */
  finishDictation: () => invoke<void>("finish_dictation"),
  /** Stops a dictation or command and types nothing. */
  cancelDictation: () => invoke<void>("cancel_dictation"),
  /** Forgets the recent dictations. */
  clearDictations: () => invoke<void>("clear_dictations"),
  /** Uses another mode for the dictation under way. */
  pickMode: (mode: number) => invoke<void>("pick_mode", { mode }),
  /** Opens the overlay's list of modes, or closes it. */
  listModes: () => invoke<void>("list_modes"),
  /** Writes a recent dictation again in another mode, and copies it. The outcome arrives in the overview. */
  writeAgain: (dictation: number, mode: number) => invoke<void>("write_again", { dictation, mode }),
  /** The commands that can write for a mode, and their models. Takes a few seconds. */
  harnesses: () => invoke<HarnessView[]>("harnesses"),
  /** Opens a command's own sign-in, and does not wait for it. */
  signIn: (runner: Runner) => invoke<void>("sign_in", { runner }),
  /** Applications with open windows, to suggest for modes and per-app paste overrides. */
  openApps: () => invoke<string[]>("open_apps"),

  wordRules: () => invoke<WordRule[]>("word_rules"),
  /** `null` adds a rule. `fixPast` writes past meetings again with the whole list. */
  saveWordRule: (rule: number | null, kind: WordKind, heard: string[], write: string, fixPast: boolean) =>
    invoke<void>("save_word_rule", { rule, kind, heard, write, fixPast }),
  /** Past meetings go back to what the model wrote. */
  removeWordRule: (rule: number) => invoke<void>("remove_word_rule", { rule }),
  /** Where the phrases appear in past meetings, as the model wrote them. */
  findHeard: (heard: string[]) => invoke<HeardPreview>("find_heard", { heard }),
  /** Writes a meeting's lines again with the current word list. */
  refixMeeting: (meeting: number) => invoke<void>("refix_meeting", { meeting }),

  devices: () => invoke<Devices>("devices"),
  /**
   * Opens the chosen microphone and sends `mic-test` readings. `id` must
   * rise with each start. Resolves to the microphone's name.
   */
  startMicTest: (id: number) => invoke<string>("start_mic_test", { id }),
  /** Stops the test numbered `id`; a newer one keeps running. */
  stopMicTest: (id: number) => invoke<void>("stop_mic_test", { id }),
  /** Stops test `id` and plays the last few seconds it heard. */
  playMicTest: (id: number) => invoke<void>("play_mic_test", { id }),
  ollamaModels: () => invoke<string[]>("ollama_models"),
  changeSetting: (change: SettingChange) => invoke<void>("change_setting", { change }),
  /** Exports selected settings, dictation modes, and/or word list to a JSON file. Returns the saved file name, or `null` if cancelled. */
  exportSettings: (options: SettingsExportOptions) => invoke<string | null>("export_settings", { options }),
  /** Opens a file dialog to choose a settings export file and returns a preview without exposing the path. */
  pickSettingsImport: () => invoke<SettingsImportPreview | null>("pick_settings_import"),
  /** Applies the chosen sections from a previously picked settings export file. */
  applySettingsImport: (options: SettingsImportOptions) => invoke<SettingsImportResult>("apply_settings_import", { options }),
  /** Discards a staged settings export file when the user cancels. */
  cancelSettingsImport: (token: number) => invoke<void>("cancel_settings_import", { token }),
  dismissWelcome: () => invoke<void>("dismiss_welcome"),
  chooseExportFolder: () => invoke<void>("choose_export_folder"),
  chooseCalendarFile: () => invoke<void>("choose_calendar_file"),
  refreshCalendar: () => invoke<number>("refresh_calendar"),
  /** Makes the event's Obsidian note, or opens it. The outcome arrives as an overview. */
  prepObsidianNote: (eventId: string) => invoke<void>("prep_obsidian_note", { eventId }),
  /** Writes the meeting into its Obsidian note and opens it. */
  sendToObsidian: (meeting: number) => invoke<void>("send_to_obsidian", { meeting }),
  /** The Obsidian vault's templates, for Settings. */
  obsidianTemplates: () => invoke<string[]>("obsidian_templates"),
  /** Lists expanded calendar events overlapping `startMs..endMs` (UTC ms). */
  calendarEvents: (startMs: number, endMs: number) =>
    invoke<CalendarListing>("calendar_events", { startMs, endMs }),
  captureShortcut: (which: ShortcutName | null) => invoke<void>("capture_shortcut", { which }),
  recordShortcut: (which: ShortcutName, held: HeldKeys, code: string) =>
    invoke<void>("record_shortcut", { which, held, code }),
  configureShortcuts: () => invoke<void>("configure_shortcuts"),
  /** The person's own themes and snippets, as their files are now. */
  userCss: () => invoke<UserCss>("user_css"),
  /** Copies a theme into the person's themes folder. The new theme's name. */
  copyTheme: (from: string, css: string) => invoke<string>("copy_theme", { from, css }),
  openCssFolder: (folder: CssFolder) => invoke<void>("open_css_folder", { folder }),
  /** Checks for a newer Stenna now. The outcome shows in the overview. Desktop only. */
  checkForUpdates: () => invoke<void>("check_for_updates"),
  /** Downloads the update found, then installs it and restarts once Stenna is idle. */
  installUpdate: () => invoke<void>("install_update"),
  /** "Later": hides the update banner until another version turns up. */
  dismissUpdate: () => invoke<void>("dismiss_update"),
  /** Opens the releases page in the browser, to download Stenna by hand. */
  openReleases: () => invoke<void>("open_releases"),
  /** Tells Rust that pending notes are flushed and the window can be destroyed. */
  confirmClose: (seq: number) => invoke<void>("confirm_close", { seq }),
  /** Tells Rust that the main window's event listeners are registered. */
  windowReady: () => invoke<void>("window_ready"),
};

type Events = {
  overview: Overview;
  /** Where the player has got to, many times a second. */
  playhead: number;
  /** Files are being dragged over the window. */
  drag: boolean;
  "open-settings": null;
  /** From the tray, for when the person's CSS hides what they need. */
  "reset-appearance": null;
  /** What the microphone test heard, many times a second while it runs. */
  "mic-test": MicReading;
  /** Rust asks the window to flush pending notes before destroying it. */
  "flush-before-close": number;
};

/** Calls `handler` on every event until the returned function runs. */
export function on<Name extends keyof Events>(name: Name, handler: (payload: Events[Name]) => void) {
  const listening = listen<Events[Name]>(name, ({ payload }) => handler(payload));
  return { ready: listening, stop: () => void listening.then((unlisten) => unlisten()) };
}
