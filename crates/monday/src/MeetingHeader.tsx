import { Menu, MenuContent, MenuItem, MenuSeparator, MenuTrigger } from "@ui-sdk/react/menu";
import { ArrowDown, Check, Copy, Ellipsis } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from "react";
import { api } from "./api";
import type { Detail, ExportFormat, Overview, Redo, SpeechModel } from "./bindings";
import { Confirm } from "./Confirm";
import { ModelPair } from "./ModelPair";
import { storeNotes } from "./myNotes";
import { fit } from "./NoteEditor";
import { TagEditor } from "./Tags";
import { clock, durationLabel, meetingDateTime, speechName, time } from "./text";
import type { Line } from "./TranscriptLine";

type Props = {
  overview: Overview;
  detail: Detail;
  lines: readonly Line[];
  isLive: boolean;
  openSpeakers: () => void;
  close: () => void;
  /** What is being asked about doing again, which the transcript panel can ask too. */
  asking: Redo | undefined;
  ask: (redo: Redo | undefined) => void;
  run: (request: Promise<unknown>) => void;
  say: (message: string) => void;
};

/** The top of a meeting's note: its title, when it was, who spoke, its tags and quiet actions. */
export function MeetingHeader({
  overview, detail, lines, isLive, openSpeakers, close, asking, ask,
  run, say,
}: Props) {
  const { meeting, speakers } = detail;
  const { models } = overview;
  const busy = overview.redoing.some((r) => r.meeting === meeting.id);
  const deletable = meeting.state.kind !== "recording" && meeting.state.kind !== "processing" && !busy;
  const canRedo = meeting.state.kind === "ready" && !busy && overview.models.ready;
  // Picked for this meeting only, starting from the meetings' own.
  const [voice, setVoice] = useState<SpeechModel>(models.inUse);
  const voiceReady = models.speech.some(({ id, installed }) => id === voice && installed);
  const longNotes = detail.notes?.sections.some(({ items }) => items.length > 3 || items.some(({ text }) => text.length > 280)) ?? false;
  const setAsking = ask;
  // Each time it is asked, from here or from the transcript.
  useEffect(() => {
    if (asking === "transcript") setVoice(models.inUse);
  }, [asking]);
  const canExport = lines.some((l) => !l.dictation) || detail.myNotes.trim() !== "";
  const obsidian = overview.settings.obsidian.on && !overview.settings.mobile;
  const note = detail.obsidian;
  const title = useRef<HTMLTextAreaElement>(null);
  const [deleting, setDeleting] = useState(false);
  const [copied, setCopied] = useState(false);
  const copiedTimer = useRef<number>(undefined);
  useEffect(() => () => window.clearTimeout(copiedTimer.current), []);

  // What was just typed belongs in what leaves Monday, so it is stored first.
  async function copy(format: ExportFormat) {
    await storeNotes(meeting.id);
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
    await storeNotes(meeting.id);
    const path = await api.saveMeeting(meeting.id);
    if (path !== null) say(`Saved to ${path}.`);
  }

  const hasMe = lines.some((l) => l.voice.kind === "me" && !l.dictation);
  // Until the speakers are found, the transcript only tells you from others.
  const settled = !isLive && meeting.state.kind !== "processing";

  // Build ordered participant list: You (if present) followed by remote speakers in first-spoken order.
  const participants: { key: string; name: string }[] = [];
  if (settled) {
    if (hasMe) participants.push({ key: "me", name: "You" });
    for (const s of speakers) {
      participants.push({ key: `sp-${s.id}`, name: s.name });
    }
  }
  const visibleParticipants = participants.slice(0, 6);
  const extraParticipants = participants.length - visibleParticipants.length;

  return (
    <header className="head">
      <div className="title-row">
        {/* The heading for screen readers. People see and edit the box. */}
        <h1 className="sr-only">{meeting.title}</h1>
        <TitleBox key={meeting.id} box={title} given={detail.givenTitle ?? ""} placeholder={meeting.title}
          save={(text) => run(api.renameMeeting(meeting.id, text))} />
        <div className="mh-actions">
          {!isLive && canExport && (
            <button type="button" className="btn ghost copy-button" onClick={() => run(copy("text"))}>
              {copied ? <Check size={15} aria-hidden="true" /> : <Copy size={15} aria-hidden="true" />}
              {copied ? "Copied" : "Copy"}
            </button>
          )}
          {!isLive && (
            <MeetingMoreMenu
              canExport={canExport}
              canRedo={canRedo}
              deletable={deletable}
              mobile={overview.settings.mobile}
              onCopy={(fmt) => run(copy(fmt))}
              onSave={() => run(save())}
              onShare={(audio) => run(storeNotes(meeting.id).then(() => api.shareMeeting(meeting.id, audio)))}
              obsidian={obsidian}
              onObsidian={() => run(storeNotes(meeting.id).then(() => api.sendToObsidian(meeting.id)))}
              // Once the menu has given focus back to its button.
              onRename={() => requestAnimationFrame(() => title.current?.focus())}
              onRedo={(kind) => setAsking(kind)}
              onClose={close}
              onDelete={() => setDeleting(true)}
            />
          )}
        </div>
      </div>

      <div className="mh-meta">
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

          {participants.length > 0 && (
            <span className="mh-people" aria-label="Participants" data-no-swipe="">
              <span className="mh-sep">· </span>
              {speakers.length > 0 ? (
                <button type="button" className="mh-people-btn" onClick={openSpeakers} title="View and name speakers">
                  {visibleParticipants.map((p, idx) => (
                    <span key={p.key}>
                      {idx > 0 && <span className="mh-sep">, </span>}
                      <span className="mh-person">{p.name}</span>
                    </span>
                  ))}
                  {extraParticipants > 0 && <span className="mh-sep"> +{extraParticipants} more</span>}
                </button>
              ) : (
                <span className="mh-people-static">
                  {visibleParticipants.map((p, idx) => (
                    <span key={p.key}>
                      {idx > 0 && <span className="mh-sep">, </span>}
                      <span className="mh-person">{p.name}</span>
                    </span>
                  ))}
                </span>
              )}
            </span>
          )}

          {!isLive && <TagEditor meeting={meeting} tags={overview.tags} run={run} />}

          {note && (
            <span className="mh-src" title={`${note.vault}: ${note.path}`}>
              · {note.kind === "sent" ? "In Obsidian" : `Waiting for Obsidian: ${note.reason}`}
            </span>
          )}
        </div>
      </div>

      {longNotes && !isLive && (
        <button type="button" className="btn ghost sm jump-notes" onClick={({ currentTarget }) => {
          const notes = currentTarget.closest("article")?.querySelector<HTMLElement>(".my-notes");
          notes?.scrollIntoView({ block: "start" });
          notes?.focus({ preventScroll: true });
        }}>
          Jump to My notes <ArrowDown size={14} aria-hidden="true" />
        </button>
      )}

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
        title={`Transcribe “${meeting.title}” again?`} action="Transcribe again" disabled={!canRedo || !voiceReady}
        confirm={() => run(api.redo(meeting.id, "transcript", null, voice))}>
        {detail.speechModel !== null && <p>Current transcript · {speechName(models, detail.speechModel)}</p>}
        <p>Audio is transcribed on this device.</p>
        <ModelPair models={models} run={run} voice={{ value: voice, choose: setVoice }} />
        <p>
          Replaces the entire transcript, with lines you edited by hand. This can’t be undone. Speaker names and My notes
          stay as they are.
        </p>
        {detail.notes && (
          <p>The summary won’t change. Rewrite it afterwards to match the new transcript and restore its links.</p>
        )}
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

/** The title, edited in place. It is saved on leaving the box or with Enter. Escape puts the old one back. */
function TitleBox({ box, given, placeholder, save }: {
  box: RefObject<HTMLTextAreaElement | null>;
  /** The title the person gave, if any. */
  given: string;
  placeholder: string;
  save: (title: string) => void;
}) {
  useLayoutEffect(() => {
    const title = box.current;
    if (title && title !== document.activeElement && title.value !== given) title.value = given;
    if (title) fit(title);
  }, [box, given]);
  return (
    <textarea ref={box} className="title" aria-label="Meeting title" rows={1} defaultValue={given} placeholder={placeholder}
      onInput={({ currentTarget }) => fit(currentTarget)}
      onBlur={({ currentTarget }) => {
        const text = currentTarget.value.replace(/\s+/g, " ").trim();
        currentTarget.value = text;
        fit(currentTarget);
        if (text !== given) save(text);
      }}
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing) return;
        if (event.key === "Escape") event.currentTarget.value = given;
        else if (event.key !== "Enter") return;
        event.preventDefault();
        event.currentTarget.blur();
      }} />
  );
}
