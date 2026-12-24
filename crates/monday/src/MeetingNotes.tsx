import { Check, Copy, Pause, Play } from "lucide-react";
import { useEffect, useRef, useState, type CSSProperties } from "react";
import { api } from "./api";
import type { Detail, Hit, MeetingNotes as WrittenNotes, NotesChoice, Overview, Speaker, Term } from "./bindings";
import { GEMINI_KEEPS_COPY, providerName, providerReady, providerRecipient } from "./notes";
import type { SettingsTab } from "./SettingsDialog";
import { Confirm } from "./Confirm";
import { TemplateSelect } from "./Templates";
import { clock, displayName, Highlight, Snippet, speakerNameColor } from "./text";
import type { Line } from "./TranscriptLine";

/** The notes Monday wrote from the transcript, or how to have them written. */
export function MeetingNotes({
  overview, detail, lineById, terms, currentId, playing, canWriteNotes, writing, error, openSource, openSettings, run,
}: {
  overview: Overview;
  detail: Detail;
  lineById: ReadonlyMap<number, Line>;
  /** What the search looks for, marked in the notes. */
  terms: readonly Term[];
  /** The line being listened to, and whether it plays. */
  currentId: number | undefined;
  playing: boolean;
  canWriteNotes: boolean;
  writing: boolean;
  error: string | undefined;
  openSource: (segment: number) => void;
  openSettings: (tab?: SettingsTab) => void;
  run: (request: Promise<unknown>) => void;
}) {
  const { meeting, notes } = detail;
  const settings = overview.settings.notes;
  const mobile = overview.settings.mobile;
  const [pickedTemplate, setPickedTemplate] = useState<string>();
  const [pickedProvider, setPickedProvider] = useState<NotesChoice>();
  const [rewriting, setRewriting] = useState(false);
  const listed = (id: string | null | undefined) => settings.templates.find((t) => t.id === id);
  const writtenWith = listed(notes?.template);
  const template = (listed(pickedTemplate) ?? writtenWith)?.id ?? settings.template;
  const providerChoices: NotesChoice[] = mobile ? ["ollama"] : ["ollama", "claude", "codex", "gemini"];
  const choice: NotesChoice = pickedProvider !== undefined && providerChoices.includes(pickedProvider)
    ? pickedProvider
    : settings.choice;
  const ready = providerReady(choice, settings);
  const anyReady = providerChoices.some((candidate) => providerReady(candidate, settings));
  const recipient = ready ? providerRecipient(choice, settings) : null;
  const notesAction = recipient !== null ? `Send to ${providerName(choice)}` : notes ? "Rewrite notes" : "Write notes";
  const writeNotes = () => run(api.writeNotes(meeting.id, choice, template));

  return (
    <section className="written" aria-label="Meeting notes">
      {notes ? (
        <NotesContent notes={notes} speakers={detail.speakers} terms={terms} lineById={lineById} currentId={currentId} playing={playing} openSource={openSource} />
      ) : !writing && (
        <p className="notes-empty">
          {meeting.state.kind === "processing"
            ? "Notes are written after speakers are found."
            : canWriteNotes && !ready
              ? "Monday can turn this transcript into a summary, decisions and action items."
              : "No meeting notes yet."}
        </p>
      )}

      <div className="notes-tools">
        <div className="notes-tools-row">
          {notes && (
            <span className="notes-src">
              Written by {notes.author}
              {writtenWith !== undefined && ` · ${writtenWith.name}`}
              {notes.edited ? " · edited" : ""}
            </span>
          )}
          {notes && <CopyRecap meeting={meeting.id} run={run} />}
          {writing ? (
            <span className="notes-src" role="status">Writing notes…</span>
          ) : canWriteNotes && (
            anyReady ? (
              <>
                <select
                  className="notes-select"
                  aria-label="Notes provider"
                  value={choice}
                  onChange={({ currentTarget }) => setPickedProvider(currentTarget.value as NotesChoice)}
                >
                  {choice === "off" && <option value="off" disabled>Choose provider…</option>}
                  <option value="ollama" disabled={!providerReady("ollama", settings)}>
                    {settings.ollamaModel ? `Ollama (${settings.ollamaModel})` : "Ollama (not set up)"}
                  </option>
                  {!mobile && <option value="claude">Claude</option>}
                  {!mobile && <option value="codex">Codex</option>}
                  {!mobile && <option value="gemini">Gemini</option>}
                </select>
                <TemplateSelect className="notes-select" label="Notes template" settings={settings} value={template} choose={setPickedTemplate} />
                <button type="button" className="btn ghost sm" disabled={!ready} onClick={() => notes?.edited ? setRewriting(true) : writeNotes()}>
                  {notesAction}
                </button>
              </>
            ) : (
              <button type="button" className="btn ghost sm" onClick={() => openSettings("providers")}>Set up providers…</button>
            )
          )}
        </div>
        {canWriteNotes && ready && recipient !== null && (
          <p>
            Sends this transcript to {recipient}. Audio and your own notes are never sent.
            {choice === "gemini" && ` ${GEMINI_KEEPS_COPY}`}
          </p>
        )}
        {error !== undefined && <p className="notes-error" role="alert">Could not write notes. {error}</p>}
      </div>

      <Confirm open={rewriting} setOpen={setRewriting} title="Replace your edited notes?" action="Replace notes"
        disabled={writing || !ready} confirm={writeNotes}>
        Writing new notes replaces your edits. “My notes” stay as they are.
        {recipient !== null && ` This sends the transcript to ${recipient}. Audio is never sent.`}
        {recipient !== null && choice === "gemini" && ` ${GEMINI_KEEPS_COPY}`}
      </Confirm>
    </section>
  );
}

/** Copies the notes as plain text, without the transcript, and says so for two seconds. */
function CopyRecap({ meeting, run }: { meeting: number; run: (request: Promise<unknown>) => void }) {
  const [copied, setCopied] = useState(false);
  const timer = useRef<number>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const copy = async () => {
    await navigator.clipboard.writeText(await api.recap(meeting));
    setCopied(true);
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setCopied(false), 2000);
  };
  return (
    <button type="button" className="btn ghost sm recap-copy" title="Copy the notes without the transcript"
      onClick={() => run(copy())}>
      {copied ? <Check size={14} aria-hidden="true" /> : <Copy size={14} aria-hidden="true" />}
      {copied ? "Copied" : "Copy recap"}
    </button>
  );
}

export function Matches({ hits, speakers, lineById, active, otherMatchCount, openSource }: {
  hits: readonly Hit[];
  speakers: readonly Speaker[];
  lineById: ReadonlyMap<number, Line>;
  active: number | undefined;
  otherMatchCount: number;
  openSource: (segment: number) => void;
}) {
  return (
    <>
      <div className="hits">
        {hits.map((hit) => {
          const line = lineById.get(hit.segment);
          const nameColor = line ? speakerNameColor(line.voice, speakers) : undefined;
          return (
            <button key={hit.segment} type="button" className={active === hit.segment ? "hit on" : "hit"}
              onClick={() => openSource(hit.segment)}>
              <span className="note-source">
                <Play size={9} fill="currentColor" aria-hidden="true" /> {clock(hit.at)}
              </span>
              <span>
                <b className="hit-speaker" style={nameColor ? { "--speaker-name": nameColor } as CSSProperties : undefined}>
                  {displayName(line?.name ?? "Speaker")}
                </b>
                <Snippet text={hit.snippet} />
              </span>
            </button>
          );
        })}
      </div>
      {otherMatchCount > 0 && (
        <div className="notes-src notes-also">
          Also in {otherMatchCount} other {otherMatchCount === 1 ? "meeting" : "meetings"}. Pick one in the list to see its matches.
        </div>
      )}
    </>
  );
}

function NotesContent({ notes, speakers, terms, lineById, currentId, playing, openSource }: {
  notes: WrittenNotes;
  speakers: readonly Speaker[];
  terms: readonly Term[];
  lineById: ReadonlyMap<number, Line>;
  currentId: number | undefined;
  playing: boolean;
  openSource: (segment: number) => void;
}) {
  return (
    <div className="notes-content">
      {notes.sections.map(({ kind, heading, items }) => {
        const isSummary = kind === "summary";
        const plainSummary = isSummary && items.length === 1 && items[0].sources.length === 0;
        return (
          <section key={kind}>
            {!plainSummary && <h2>{heading}</h2>}
            {plainSummary ? (
              <p className="summary-lead"><Highlight text={items[0].text} terms={terms} /></p>
            ) : (
              <ul>
                {items.map(({ text, sources }, index) => {
                  const cited = sources.map((id) => lineById.get(id)).filter((line): line is Line => line !== undefined)
                    .sort((a, b) => a.at - b.at);
                  return (
                    <li key={index}>
                      <span><Highlight text={text} terms={terms} /></span>
                      {cited.length > 0 && (
                        <span className="note-meta">
                          {cited.map(({ id, at, name, voice }) => {
                            const isCurrent = id === currentId;
                            const nameColor = speakerNameColor(voice, speakers);
                            return (
                              <span key={id} className="note-cite">
                                <button type="button" className={isCurrent ? "note-source on" : "note-source"}
                                  aria-label={`Show transcript at ${clock(at)}, ${displayName(name)}`}
                                  title={`${displayName(name)} · ${clock(at)}`}
                                  onClick={() => openSource(id)}>
                                  {isCurrent && playing && <Pause size={9} strokeWidth={3} aria-hidden="true" />}
                                  <span
                                    className="note-source-name"
                                    style={nameColor ? { "--speaker-name": nameColor } as CSSProperties : undefined}
                                  >
                                    @{displayName(name).split(" ")[0]}
                                  </span>
                                  <span className="note-source-time">{clock(at)}</span>
                                </button>
                              </span>
                            );
                          })}
                        </span>
                      )}
                    </li>
                  );
                })}
              </ul>
            )}
          </section>
        );
      })}
    </div>
  );
}
