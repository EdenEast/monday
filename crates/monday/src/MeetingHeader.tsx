import { Menu, MenuContent, MenuItem, MenuSeparator, MenuTrigger } from "@ui-sdk/react/menu";
import { Tabs, TabsList, TabsTab } from "@ui-sdk/react/tabs";
import { Check, ChevronLeft, Clock3, Copy, Ellipsis, Lock, PanelRight, Pause, Pencil, Share } from "lucide-react";
import { useEffect, useRef, useState, type RefObject } from "react";
import { api } from "./api";
import type { Detail, ExportFormat, Overview, Redo } from "./bindings";
import { LiveTimer } from "./Recording";
import { Confirm } from "./Confirm";
import { TagEditor } from "./Tags";
import { clock, durationLabel, initials, meetingDateTime, speakerSummary, speechModel, stateLabel, tone, voiceKey } from "./text";
import type { Line } from "./TranscriptLine";

export type MeetingTab = "transcript" | "notes" | "speakers";

type Props = {
  overview: Overview;
  detail: Detail;
  lines: readonly Line[];
  /** One line from each voice, in the order they first spoke. */
  voices: readonly Line[];
  isLive: boolean;
  tab: MeetingTab;
  setTab: (tab: MeetingTab) => void;
  /** On narrow widths notes move into the tab bar instead of a side dock. */
  showNotesTab: boolean;
  /** How many notes match the search. */
  noteMatches: number;
  /** The notes can open as a dock but are closed, so a button shows them. */
  canShowNotes: boolean;
  notesToggle: RefObject<HTMLButtonElement | null>;
  openNotes: () => void;
  browse: () => void;
  run: (request: Promise<unknown>) => void;
  say: (message: string) => void;
};

/** The meeting's title, facts, actions and section tabs. */
export function MeetingHeader({
  overview, detail, lines, voices, isLive, tab, setTab, showNotesTab, noteMatches, canShowNotes, notesToggle, openNotes, browse,
  run, say,
}: Props) {
  const { meeting, speakers } = detail;
  const state = stateLabel(meeting, overview.processing, overview.redoing);
  const busy = overview.redoing.some((r) => r.meeting === meeting.id);
  const deletable = meeting.state.kind !== "recording" && meeting.state.kind !== "processing" && !busy;
  // Transcribing or detecting speakers again needs a ready meeting and the models.
  const canRedo = meeting.state.kind === "ready" && !busy && overview.models.ready;
  const [asking, setAsking] = useState<Redo>();
  const canExport = lines.length > 0;
  const [renaming, setRenaming] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [copied, setCopied] = useState(false);
  const copiedTimer = useRef<number>(undefined);
  useEffect(() => () => window.clearTimeout(copiedTimer.current), []);

  async function copy(format: ExportFormat) {
    await navigator.clipboard.writeText(await api.render(meeting.id, format));
    if (format === "text") {
      setCopied(true);
      window.clearTimeout(copiedTimer.current);
      copiedTimer.current = window.setTimeout(() => setCopied(false), 2000);
    } else {
      say("Copied as Markdown.");
    }
  }

  async function save() {
    const path = await api.saveMeeting(meeting.id);
    if (path !== null) say(`Saved to ${path}.`);
  }

  return (
    <header className="head">
      <div className="bar">
        <button type="button" className="icon-btn mobile-back" aria-label="All meetings" onClick={browse}>
          <ChevronLeft size={16} aria-hidden="true" />
        </button>

        {isLive && overview.recording ? (
          <>
            {overview.recording.paused ? (
              <>
                <Pause size={14} aria-hidden="true" />
                <span className="paused-lbl">Paused</span>
              </>
            ) : (
              <>
                <span className="dot" aria-hidden="true" />
                <span className="rec-lbl">Recording</span>
              </>
            )}
            <span>· <LiveTimer recording={overview.recording} /> elapsed</span>
            <span className="sp" />
            <span className="ondevice"><Lock size={12} aria-hidden="true" /> Audio stays on this device</span>
          </>
        ) : (
          <>
            <span>{meetingDateTime(meeting.startedAt)}</span>
            <span className="sp" />
            {canExport && (
              <button type="button" className="btn ghost copy-button" onClick={() => run(copy("text"))}>
                {copied ? <Check size={15} aria-hidden="true" /> : <Copy size={15} aria-hidden="true" />}
                {copied ? "Copied" : "Copy"}
              </button>
            )}
            {canExport && (
              <Menu onAction={(value) => {
                if (value === "markdown") run(copy("markdown"));
                if (value === "text") run(copy("text"));
                if (value === "save") run(save());
              }}>
                <MenuTrigger className="btn ghost"><Share size={15} aria-hidden="true" /> Export</MenuTrigger>
                <MenuContent className="menu">
                  <MenuItem value="markdown">Copy as Markdown</MenuItem>
                  <MenuItem value="text">Copy plain text</MenuItem>
                  {!overview.settings.mobile && <MenuItem value="save">Save as…</MenuItem>}
                </MenuContent>
              </Menu>
            )}
            {canShowNotes && (
              <button ref={notesToggle} type="button" className="btn ghost notes-toggle"
                aria-controls="meeting-notes" aria-expanded="false" onClick={openNotes}>
                <PanelRight size={15} aria-hidden="true" /> Show notes
              </button>
            )}
            <Menu onAction={(value) => {
              if (value === "rename") setRenaming(true);
              if (value === "retranscribe") setAsking("transcript");
              if (value === "speakers") setAsking("speakers");
              if (value === "delete") setDeleting(true);
            }}>
              <MenuTrigger className="icon-btn" aria-label="Meeting actions" title="More actions">
                <Ellipsis size={16} aria-hidden="true" />
              </MenuTrigger>
              <MenuContent className="menu">
                <MenuItem value="rename">Rename meeting</MenuItem>
                <MenuSeparator />
                <MenuItem value="retranscribe" disabled={!canRedo}>Transcribe again…</MenuItem>
                <MenuItem value="speakers" disabled={!canRedo}>Detect speakers again…</MenuItem>
                <MenuSeparator />
                <MenuItem value="delete" disabled={!deletable} destructive>Delete meeting…</MenuItem>
              </MenuContent>
            </Menu>
          </>
        )}
      </div>

      <div className="title-row">
        {renaming ? (
          <TitleField title={detail.givenTitle ?? ""} placeholder={meeting.title} close={() => setRenaming(false)}
            save={(text) => run(api.renameMeeting(meeting.id, text))} />
        ) : (
          <>
            <h1 className="title">{meeting.title}</h1>
            <button type="button" className="icon-btn title-edit-btn" aria-label="Rename meeting" title="Rename meeting"
              onClick={() => setRenaming(true)}>
              <Pencil size={15} aria-hidden="true" />
            </button>
          </>
        )}
      </div>

      <div className="facts">
        {voices.length > 0 && (
          <>
            <span className="people" aria-hidden="true">
              {voices.slice(0, 4).map(({ voice, name }) => (
                <span key={voiceKey(voice)} className={`av ${tone(voice, speakers)}`}>{initials(name)}</span>
              ))}
            </span>
            <span>{speakerSummary(voices.map((v) => v.name), isLive)}</span>
          </>
        )}
        {!isLive && meeting.length !== null && (
          <span>
            <Clock3 size={15} aria-hidden="true" />
            {durationLabel(meeting.length)}
            {detail.paused > 0 && ` (${clock(detail.paused)} paused)`}
          </span>
        )}
        {!isLive && <span className="ondevice"><Lock size={12} aria-hidden="true" /> Transcribed on this device</span>}
        {state && !isLive && <span className="state-pill" data-state={meeting.state.kind}>{state}</span>}
      </div>

      <TagEditor meeting={meeting} tags={overview.tags} run={run} />

      {meeting.state.kind === "interrupted" && (
        <p className="callout">
          Monday stopped while this was recording. Finalise it to separate the speakers.
          <button type="button" className="btn" onClick={() => run(api.processMeeting(meeting.id))}>Finalise</button>
        </p>
      )}
      {meeting.state.kind === "failed" && (
        <p className="callout failed">
          {meeting.state.error}
          <button type="button" className="btn" onClick={() => run(api.processMeeting(meeting.id))}>Retry processing</button>
        </p>
      )}

      {isLive ? (
        // A live meeting has only its transcript, so this names it rather than offering a choice.
        <div className="tabs">
          <span className="tab static">Live transcript</span>
        </div>
      ) : (
        <Tabs value={tab} onValueChange={(value) => { if (value) setTab(value); }}>
          <TabsList className="tabs" aria-label="Meeting sections">
            <TabsTab value="transcript" className="tab">
              Transcript <span className="n">{lines.length}</span>
            </TabsTab>
            {showNotesTab && (
              <TabsTab value="notes" className="tab notes-tab">
                Notes {noteMatches > 0 && <span className="n">{noteMatches}</span>}
              </TabsTab>
            )}
            {speakers.length > 0 && (
              <TabsTab value="speakers" className="tab speakers-button">
                Speakers <span className="n">{speakers.length}</span>
              </TabsTab>
            )}
          </TabsList>
        </Tabs>
      )}

      <Confirm open={asking === "transcript"} setOpen={(open) => setAsking(open ? "transcript" : undefined)}
        title={`Transcribe “${meeting.title}” again?`} action="Transcribe again" disabled={!canRedo}
        confirm={() => run(api.redo(meeting.id, "transcript", null))}>
        Monday listens to the recording again with {speechModel(overview.models).name}. Every line is replaced.
        Speaker names are kept. Lines you edited by hand are replaced too. Notes keep their text, but may lose their
        links to lines.
      </Confirm>

      <Confirm open={asking === "speakers"} setOpen={(open) => setAsking(open ? "speakers" : undefined)}
        title={`Detect the speakers in “${meeting.title}” again?`} action="Detect speakers" disabled={!canRedo}
        confirm={() => run(api.redo(meeting.id, "speakers", null))}>
        Monday works out again who spoke when. The words stay the same. A speaker who matches one you named keeps
        the name. Lines you moved to another speaker by hand may move back.
      </Confirm>

      <Confirm open={deleting} setOpen={setDeleting} title={`Delete “${meeting.title}”?`} action="Delete meeting"
        confirm={() => run(api.deleteMeeting(meeting.id))}>
        Its transcript and audio are removed from this device. This cannot be undone.
      </Confirm>
    </header>
  );
}

function TitleField({ title, placeholder, save, close }: {
  title: string; placeholder: string; save: (title: string) => void; close: () => void;
}) {
  const [text, setText] = useState(title);
  return (
    <form className="title-form" onSubmit={(event) => { event.preventDefault(); save(text); close(); }}>
      <input className="title-field" aria-label="Meeting title" autoFocus value={text} placeholder={placeholder}
        onFocus={({ currentTarget }) => currentTarget.select()} onChange={({ currentTarget }) => setText(currentTarget.value)}
        onKeyDown={(event) => { if (event.key === "Escape") { event.preventDefault(); close(); } }} />
      <button className="btn primary" type="submit">Save</button>
      <button className="btn" type="button" onClick={close}>Cancel</button>
    </form>
  );
}
