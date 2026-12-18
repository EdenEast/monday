import { Menu, MenuContent, MenuItem, MenuSeparator, MenuTrigger } from "@ui-sdk/react/menu";
import { Check, ChevronLeft, Copy, Ellipsis, Mic, Monitor, Pause, Pencil, Play, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { api } from "./api";
import type { Detail, ExportFormat, Overview, Redo } from "./bindings";
import { LiveTimer } from "./Recording";
import { Confirm } from "./Confirm";
import { TagEditor } from "./Tags";
import { clock, durationLabel, meetingDateTime, speakerColorById, speechModel, time } from "./text";
import type { Line } from "./TranscriptLine";

export type MeetingTab = "transcript" | "notes" | "speakers" | "sources";

type Props = {
  overview: Overview;
  detail: Detail;
  lines: readonly Line[];
  isLive: boolean;
  openSpeakers: () => void;
  browse: () => void;
  close: () => void;
  run: (request: Promise<unknown>) => void;
  say: (message: string) => void;
};

/** Ledger meeting header: title, time/participants metadata, and quiet actions. */
export function MeetingHeader({
  overview, detail, lines, isLive, openSpeakers, browse, close,
  run, say,
}: Props) {
  const { meeting, speakers } = detail;
  const busy = overview.redoing.some((r) => r.meeting === meeting.id);
  const deletable = meeting.state.kind !== "recording" && meeting.state.kind !== "processing" && !busy;
  const canRedo = meeting.state.kind === "ready" && !busy && overview.models.ready;
  const [asking, setAsking] = useState<Redo>();
  const canExport = lines.some((l) => !l.dictation);
  const obsidian = overview.settings.obsidian.on && !overview.settings.mobile;
  const note = detail.obsidian;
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

  const recording = isLive ? overview.recording : null;
  const paused = recording?.paused ?? false;
  const hasMe = lines.some((l) => l.voice.kind === "me" && !l.dictation);
  const showSources = isLive || meeting.state.kind === "processing";

  // Build ordered participant list: You (if present) followed by remote speakers in first-spoken order.
  const participants: { key: string; name: string; color: string }[] = [];
  if (!showSources) {
    if (hasMe) participants.push({ key: "me", name: "You", color: "var(--sp0)" });
    for (const s of speakers) {
      participants.push({ key: `sp-${s.id}`, name: s.name, color: speakerColorById(s.id, speakers) });
    }
  }
  const visibleParticipants = participants.slice(0, 6);
  const extraParticipants = participants.length - visibleParticipants.length;

  return (
    <header className="head">
      {/* Phone-only top navigation bar */}
      <div className={recording ? (paused ? "ptop paused" : "ptop rec") : "ptop"}>
        <button type="button" className="ptop-back" aria-label="All meetings" onClick={browse}>
          <ChevronLeft size={16} aria-hidden="true" /> Meetings
        </button>
        <span className="sp" />
        {recording ? (
          <span className={paused ? "status-badge paused" : "status-badge"}>
            {paused
              ? <><Pause size={11} strokeWidth={2.5} aria-hidden="true" /> Paused · <LiveTimer recording={recording} /></>
              : <><span className="dot" aria-hidden="true" /> Recording · <LiveTimer recording={recording} /></>}
          </span>
        ) : (
          <MeetingMoreMenu
            canExport={canExport}
            canRedo={canRedo}
            deletable={deletable}
            mobile={overview.settings.mobile}
            onCopy={(fmt) => run(copy(fmt))}
            onSave={() => run(save())}
            onShare={(audio) => run(api.shareMeeting(meeting.id, audio))}
            obsidian={obsidian}
            onObsidian={() => run(api.sendToObsidian(meeting.id))}
            onRename={() => setRenaming(true)}
            onRedo={(kind) => setAsking(kind)}
            onClose={close}
            onDelete={() => setDeleting(true)}
          />
        )}
      </div>

      <div className="mh">
        <div className="mh-left">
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

          <div className="mh-sub">
            <span>
              {isLive
                ? `Started at ${time(meeting.startedAt)}`
                : (
                  <>
                    {meetingDateTime(meeting.startedAt)}
                    {meeting.length !== null && ` · ${durationLabel(meeting.length)}`}
                    {detail.paused > 0 && ` (${clock(detail.paused)} paused)`}
                  </>
                )}
            </span>

            {note && (
              <span className="mh-src" title={`${note.vault}: ${note.path}`}>
                {note.kind === "sent" ? "In Obsidian" : `Waiting for Obsidian: ${note.reason}`}
              </span>
            )}

            {showSources && (
              <>
                {(isLive || hasMe) && (
                  <span className="mh-src">
                    <Mic size={14} aria-hidden="true" /> You · mic
                  </span>
                )}
                {!overview.settings.mobile && (
                  <span className="mh-src">
                    <Monitor size={14} aria-hidden="true" /> Others · computer audio
                  </span>
                )}
              </>
            )}
          </div>

          {participants.length > 0 && (
            <div className="mh-people" aria-label="Participants">
              {speakers.length > 0 ? (
                <button type="button" className="mh-people-btn" onClick={openSpeakers} title="View and name speakers">
                  {visibleParticipants.map((p, idx) => (
                    <span key={p.key}>
                      {idx > 0 && <span className="mh-sep">, </span>}
                      <span className="mh-person" style={{ color: p.color }}>{p.name}</span>
                    </span>
                  ))}
                  {extraParticipants > 0 && <span className="mh-sep"> +{extraParticipants} more</span>}
                </button>
              ) : (
                <span className="mh-people-static">
                  {visibleParticipants.map((p, idx) => (
                    <span key={p.key}>
                      {idx > 0 && <span className="mh-sep">, </span>}
                      <span className="mh-person" style={{ color: p.color }}>{p.name}</span>
                    </span>
                  ))}
                </span>
              )}
            </div>
          )}

          {!isLive && <TagEditor meeting={meeting} tags={overview.tags} run={run} />}
        </div>

        <div className="mh-actions">
          {recording ? (
            <>
              <button type="button" className={paused ? "btn primary" : "btn"}
                onClick={() => run(paused ? api.resumeRecording() : api.pauseRecording())}>
                {paused
                  ? <><Play size={14} fill="currentColor" aria-hidden="true" /> Resume</>
                  : <><Pause size={14} aria-hidden="true" /> Pause</>}
              </button>
              <button type="button" className="btn" onClick={() => run(api.stopRecording())}>
                <span className="stop-sq" aria-hidden="true" /> Stop
              </button>
            </>
          ) : (
            <>
              {canExport && (
                <button type="button" className="btn ghost copy-button" onClick={() => run(copy("text"))}>
                  {copied ? <Check size={15} aria-hidden="true" /> : <Copy size={15} aria-hidden="true" />}
                  {copied ? "Copied" : "Copy"}
                </button>
              )}
              <MeetingMoreMenu
                canExport={canExport}
                canRedo={canRedo}
                deletable={deletable}
                mobile={overview.settings.mobile}
                onCopy={(fmt) => run(copy(fmt))}
                onSave={() => run(save())}
            onShare={(audio) => run(api.shareMeeting(meeting.id, audio))}
            obsidian={obsidian}
            onObsidian={() => run(api.sendToObsidian(meeting.id))}
                onRename={() => setRenaming(true)}
                onRedo={(kind) => setAsking(kind)}
                onClose={close}
                onDelete={() => setDeleting(true)}
              />
              <button type="button" className="icon-btn" aria-label="Close meeting" title="Close meeting" onClick={close}>
                <X size={16} aria-hidden="true" />
              </button>
            </>
          )}
        </div>
      </div>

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

function MeetingMoreMenu({
  canExport, canRedo, deletable, mobile, obsidian, onCopy, onSave, onShare, onObsidian, onRename, onRedo,
  onClose, onDelete,
}: {
  canExport: boolean;
  /** Obsidian notes are on. */
  obsidian: boolean;
  onObsidian: () => void;
  canRedo: boolean;
  deletable: boolean;
  mobile: boolean;
  onCopy: (format: ExportFormat) => void;
  onSave: () => void;
  /** Phones only: shares the notes and transcript, with the recordings if `audio`. */
  onShare: (audio: boolean) => void;
  onRename: () => void;
  onRedo: (kind: Redo) => void;
  onClose: () => void;
  onDelete: () => void;
}) {
  return (
    <Menu onAction={(value) => {
      if (value === "rename") onRename();
      if (value === "copy-markdown") onCopy("markdown");
      if (value === "copy-text") onCopy("text");
      if (value === "save") onSave();
      if (value === "obsidian") onObsidian();
      if (value === "share") onShare(false);
      if (value === "share-audio") onShare(true);
      if (value === "retranscribe") onRedo("transcript");
      if (value === "speakers") onRedo("speakers");
      if (value === "close") onClose();
      if (value === "delete") onDelete();
    }}>
      <MenuTrigger className="icon-btn" aria-label="Meeting actions" title="More actions">
        <Ellipsis size={16} aria-hidden="true" />
      </MenuTrigger>
      <MenuContent className="menu">
        <MenuItem value="rename">Rename meeting</MenuItem>
        <MenuItem value="close">Close meeting</MenuItem>
        {canExport && (
          <>
            <MenuSeparator />
            <MenuItem value="copy-markdown">Copy as Markdown</MenuItem>
            <MenuItem value="copy-text">Copy plain text</MenuItem>
            {mobile ? (
              <>
                <MenuItem value="share">Share notes and transcript…</MenuItem>
                <MenuItem value="share-audio">Share with recordings…</MenuItem>
              </>
            ) : <MenuItem value="save">Save as…</MenuItem>}
          </>
        )}
        {obsidian && <MenuItem value="obsidian">Send to Obsidian</MenuItem>}
        <MenuSeparator />
        <MenuItem value="retranscribe" disabled={!canRedo}>Transcribe again…</MenuItem>
        <MenuItem value="speakers" disabled={!canRedo}>Detect speakers again…</MenuItem>
        <MenuSeparator />
        <MenuItem value="delete" disabled={!deletable} destructive>Delete meeting…</MenuItem>
      </MenuContent>
    </Menu>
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
