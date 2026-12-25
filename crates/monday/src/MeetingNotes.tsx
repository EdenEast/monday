import { Check, Copy, Pause, Play, RefreshCw } from "lucide-react";
import { useEffect, useRef, useState, type CSSProperties } from "react";
import { api } from "./api";
import type { Detail, Hit, LanguageModel, MeetingNotes as WrittenNotes, Overview, Speaker, Term } from "./bindings";
import { ModelPair } from "./ModelPair";
import { notesReady, notesRecipient, notesRunners } from "./notes";
import { accounts, isAccount, keepsCopyNotice, runnerName } from "./providers";
import type { SettingsTab } from "./SettingsDialog";
import { Confirm } from "./Confirm";
import { TemplateSelect } from "./Templates";
import { clock, displayName, Highlight, recipientName, Snippet, speakerNameColor } from "./text";
import type { Line } from "./TranscriptLine";

/**
 * The summary Monday wrote from the transcript, and how to have it written
 * again. The language model and template are picked for this meeting only,
 * as it is written (#31).
 */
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
  const [asking, setAsking] = useState(false);
  const [language, setLanguage] = useState<LanguageModel | null>(settings.language);
  const [pickedTemplate, setPickedTemplate] = useState<string>();
  const listed = (id: string | null | undefined) => settings.templates.find((t) => t.id === id);
  const writtenWith = listed(notes?.template);
  const template = (listed(pickedTemplate) ?? writtenWith)?.id ?? settings.template;
  const ready = notesReady(language, settings);
  const to = notesRecipient(language, settings);
  const keepsCopy = language !== null && isAccount(language.runsOn) && accounts[language.runsOn].keepsCopy;
  const noServer = language?.runsOn === "ollama" && settings.ollamaUrl === null;
  const action = noServer ? "Set up Ollama…"
    : ready && to !== "thisDevice" ? `Send to ${runnerName(language.runsOn)}`
    : notes ? "Rewrite summary" : "Create summary";

  function ask() {
    setLanguage(settings.language);
    setPickedTemplate(undefined);
    setAsking(true);
  }

  return (
    <section className="written" aria-label="Meeting notes">
      <div className="notes-head">
        <h2>Summary</h2>
        {writing ? (
          <span className="notes-src" role="status">Writing the summary…</span>
        ) : canWriteNotes && (
          <button type="button" className="btn ghost sm" onClick={ask}>
            <RefreshCw size={14} aria-hidden="true" /> {notes ? "Rewrite summary…" : "Create summary…"}
          </button>
        )}
      </div>

      {notes?.outdated && (
        <p className="notes-outdated" role="status">
          The transcript changed after this summary was written. Rewrite the summary to update it and its links to the transcript.
        </p>
      )}
      {notes ? (
        <NotesContent notes={notes} speakers={detail.speakers} terms={terms} lineById={lineById} currentId={currentId} playing={playing} openSource={openSource} />
      ) : !writing && (
        <p className="notes-empty">
          {meeting.state.kind === "processing"
            ? "The summary is written after speakers are found."
            : canWriteNotes
              ? "No summary yet. Monday can write a summary, decisions and action items from the transcript."
              : "No summary yet."}
        </p>
      )}
      {notes && (
        <div className="notes-tools-row">
          <span className="notes-src">
            Written by {notes.author}
            {writtenWith !== undefined && ` · ${writtenWith.name}`}
            {notes.edited ? " · edited" : ""}
          </span>
          <CopyRecap meeting={meeting.id} run={run} />
        </div>
      )}
      {error !== undefined && <p className="notes-error" role="alert">Could not write the summary. {error}</p>}

      <Confirm open={asking} setOpen={setAsking} title={notes ? "Rewrite summary" : "Create summary"} action={action}
        tone="primary" disabled={writing || (!ready && !noServer)}
        confirm={() => {
          // Once this dialog has closed and given focus back.
          if (noServer) requestAnimationFrame(() => openSettings("providers"));
          else if (ready) run(api.writeNotes(meeting.id, language, template));
        }}>
        {notes && (
          <p>Current summary · {notes.author}{writtenWith !== undefined && ` · ${writtenWith.name}`}{notes.edited && " · edited"}</p>
        )}
        <ModelPair models={overview.models} run={run}
          language={{
            value: language,
            follow: true,
            runners: notesRunners(overview.settings.mobile),
            choose: (picked) => { if (picked) setLanguage(picked); },
          }} />
        <label className="notes-template">
          Template
          <TemplateSelect className="notes-select" label="Notes template" settings={settings} value={template} choose={setPickedTemplate} />
        </label>
        {notes && !noServer && (
          <p className="notes-replace">
            Replaces the summary, decisions and action items{notes.edited && ", with your edits"}. This can’t be undone. My notes stay as they are.
          </p>
        )}
        {language === null ? (
          <p>Choose a language model to write the summary.</p>
        ) : noServer ? (
          <p className="notes-warning">Ollama needs a server address. Set it up, or choose another language model.</p>
        ) : to !== "thisDevice" ? (
          <p>
            Sends the transcript and the template’s instructions to {recipientName(to)}. The template may include the
            title, date and speaker names. Audio and My notes stay here.{keepsCopy && ` ${keepsCopyNotice("the transcript")}`}
          </p>
        ) : (
          <p>Ollama runs on this device. Monday can’t tell whether this model sends meeting text elsewhere.</p>
        )}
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
            {/* The summary's own heading is the section's. */}
            {!isSummary && <h3>{heading}</h3>}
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
