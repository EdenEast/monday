import { Download, Keyboard, Mic, Monitor } from "lucide-react";
import { useRef, useState, type ReactNode } from "react";
import type { Overview } from "./bindings";
import { isImportRunning } from "./Import";
import { MeetingModels } from "./ModelPair";
import { loadDraft, saveDraft } from "./myNotes";
import { NoteBox, SourceModeToggle, useSourceMode, type NoteBoxHandle } from "./NoteEditor";
import { SwipeHint, useShell } from "./shell";
import { percent, shortKeys, speechModel } from "./text";

/** The shortcut's keys to show, if it works. */
export function shownKeys(settings: Overview["settings"], which: "record" | "dictate") {
  const { keys, error } = settings[which];
  return settings.shortcuts !== "external" && keys !== "" && error === null ? shortKeys(keys) : null;
}

/**
 * The next meeting, before it is recorded: its title, notes to bring, and what
 * will be recorded. The draft stays on this device and moves into the meeting
 * when a recording starts.
 */
export function Prepare({ overview, run, start, openLive, importFile, openRecordingSettings, openDictation, calendar }: {
  overview: Overview;
  run: (request: Promise<unknown>) => void;
  start: (title: string) => void;
  openLive: () => void;
  importFile: () => void;
  openRecordingSettings: () => void;
  /** Opens Dictation. Only the desktop app dictates. */
  openDictation: (() => void) | undefined;
  /** What is left of today, when a calendar is connected. */
  calendar: ReactNode;
}) {
  const { covered } = useShell();
  const { models, settings, recording } = overview;
  const { ready } = models;
  const [first] = useState(loadDraft);
  const draft = useRef(first);
  const notes = useRef<NoteBoxHandle>(null);
  const [sourceMode, toggleSourceMode] = useSourceMode();
  const downloading = models.download?.pack === models.inUse ? models.download : null;
  const recordKeys = shownKeys(settings, "record");
  const dictateKeys = shownKeys(settings, "dictate");
  return (
    <main className="main-col" inert={covered}>
      <div className="note-scroll">
        <SwipeHint text="Swipe right for meetings." />
        <div className="note-doc prepare">
          <h1 className="sr-only">New meeting</h1>
          <input className="title" aria-label="Title of the next meeting" placeholder="New meeting" defaultValue={first.title}
            onInput={({ currentTarget }) => {
              draft.current = { ...draft.current, title: currentTarget.value };
              saveDraft(draft.current);
            }} />
          <p className="mh-sub">
            {recording ? "Another meeting is recording. Stop it to start this one." : "Nothing is recorded until you start."}
          </p>

          <div className="prepare-acts">
            {recording ? (
              <button type="button" className="btn primary big" onClick={openLive}>Open recording</button>
            ) : (
              <button type="button" className="btn primary big" disabled={!ready || overview.starting}
                onClick={() => start(draft.current.title.trim())}>
                <span className="rdot" aria-hidden="true" /> Start recording
              </button>
            )}
            {!settings.mobile && (
              <button type="button" className="btn big" disabled={!ready || isImportRunning(overview.import)} onClick={importFile}>
                <Download size={16} aria-hidden="true" /> Import audio
              </button>
            )}
            {recordKeys && !recording && <span className="prepare-keys"><kbd>{recordKeys}</kbd> from anywhere</span>}
          </div>

          <section className="meeting-models" aria-labelledby="meeting-models">
            <h2 id="meeting-models">Models for new meetings</h2>
            <MeetingModels overview={overview} run={run} />
          </section>

          <section className="my-notes">
            <div className="my-notes-head">
              <h2>My notes</h2>
              <SourceModeToggle sourceMode={sourceMode} toggle={toggleSourceMode} />
            </div>
            <NoteBox box={notes} label="Notes for the next meeting" initial={first.notes}
              sourceMode={sourceMode}
              placeholder="Agenda, questions, or anything to bring. These move into the meeting when you start recording."
              onText={(text) => {
                draft.current = { ...draft.current, notes: text };
                saveDraft(draft.current);
              }} />
          </section>

          {calendar}

          <div className="checks">
            <button type="button" className="check" onClick={openRecordingSettings} title="Choose microphone">
              <Mic size={16} aria-hidden="true" />
              <span><strong>Microphone</strong><small>{settings.mic ?? "Default microphone"}</small></span>
              <em className={ready ? "ok" : undefined}>
                {ready
                  ? "Ready"
                  : downloading
                    ? percent(downloading.done / Math.max(1, downloading.total))
                    : `${speechModel(models).name} needed`}
              </em>
            </button>
            {!settings.mobile && (
              <button type="button" className="check" onClick={openRecordingSettings} title="Choose computer audio">
                <Monitor size={16} aria-hidden="true" />
                <span><strong>Computer audio</strong><small>{settings.output ?? "Default output"}</small></span>
              </button>
            )}
            {openDictation && (
              <button type="button" className="check" onClick={openDictation}>
                <Keyboard size={16} aria-hidden="true" />
                <span>
                  <strong>Dictate into any app</strong>
                  <small>{dictateKeys ? <>Hold <kbd>{dictateKeys}</kbd> and talk</> : "Set a shortcut in Settings"}</small>
                </span>
              </button>
            )}
          </div>
        </div>
      </div>
    </main>
  );
}
