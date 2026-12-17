import { Tabs, TabsList, TabsTab } from "@ui-sdk/react/tabs";
import { Check, Copy, PanelRight, Pause, Play, Sparkles } from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { api } from "./api";
import type { Detail, Hit, MeetingNotes, Overview, Term } from "./bindings";
import { notesConfigured, providerName } from "./notes";
import type { SettingsTab } from "./SettingsDialog";
import { Confirm } from "./Confirm";
import { TemplateSelect } from "./Templates";
import { clock, displayName, Highlight, Snippet, speakerColor } from "./text";
import type { Line } from "./TranscriptLine";

type SideTab = "matches" | "notes";

/** The width of the handle between the transcript and the dock. */
export const dividerWidth = 8;

type ContentProps = {
  overview: Overview;
  detail: Detail;
  lineById: ReadonlyMap<number, Line>;
  query: string;
  /** What the search looks for, marked in the notes. */
  terms: readonly Term[];
  /** This meeting's matching lines, in time order. */
  hits: readonly Hit[];
  hasSearchHits: boolean;
  /** How many notes match the search. */
  noteMatches: number;
  otherMatchCount: number;
  active: number | undefined;
  /** The line being listened to, and whether it plays. */
  currentId: number | undefined;
  playing: boolean;
  canWriteNotes: boolean;
  writing: boolean;
  error: string | undefined;
  openSource: (segment: number) => void;
  openSettings: (tab?: SettingsTab) => void;
  run: (request: Promise<unknown>) => void;
};

type DockProps = ContentProps & {
  open: boolean;
  width: number;
  min: number;
  max: number;
  resize: (width: number) => void;
  close: () => void;
};

/** The meeting's notes, or its search matches, docked beside the transcript on wide screens. */
export function NotesDock({ open, width, min, max, resize, close, ...content }: DockProps) {
  return (
    <NotesSurface {...content} close={close}>
      {(panel) => (
        <div className="notes-dock" hidden={!open} style={{ width: width + dividerWidth }}
          onKeyDown={(event) => {
            // A dialog that handled Escape has closed itself, and the dock stays.
            if (event.key === "Escape" && !event.defaultPrevented) {
              event.stopPropagation();
              close();
            }
          }}>
          <NotesResizeHandle width={width} min={min} max={max} resize={resize} />
          {panel}
        </div>
      )}
    </NotesSurface>
  );
}

/** The same notes and matches shown as a full-width tab on narrow screens or inside the unified right panel. */
export function NotesTabPanel(props: ContentProps & { hideHeader?: boolean }) {
  return <NotesSurface {...props}>{(panel) => panel}</NotesSurface>;
}

function NotesSurface({
  overview, detail, lineById, query, terms, hits, hasSearchHits, noteMatches, otherMatchCount, active, currentId, playing,
  canWriteNotes, writing, error, openSource, openSettings, run, close, hideHeader, children,
}: ContentProps & {
  close?: () => void;
  hideHeader?: boolean;
  children: (panel: ReactNode) => ReactNode;
}) {
  const { meeting, notes } = detail;
  const settings = overview.settings.notes;
  const [rightTab, setRightTab] = useState<SideTab>(() => (hasSearchHits ? "matches" : "notes"));
  // A new search shows its matches.
  useEffect(() => setRightTab(hasSearchHits ? "matches" : "notes"), [hasSearchHits, query]);

  const [pickedTemplate, setPickedTemplate] = useState<string>();
  const [rewriting, setRewriting] = useState(false);
  const listed = (id: string | null | undefined) => settings.templates.find((t) => t.id === id);
  const writtenWith = listed(notes?.template);
  const template = (listed(pickedTemplate) ?? writtenWith)?.id ?? settings.template;
  const configured = notesConfigured(settings);
  const showSetup = !notes && !writing && canWriteNotes && !configured;
  const recipient = settings.recipient;
  const notesAction = recipient !== null ? `Send to ${providerName(settings.choice)}` : notes ? "Rewrite notes" : "Write notes";
  const writeNotes = () => run(api.writeNotes(meeting.id, settings.choice, template));
  const templatePicker = (
    <TemplateSelect className="notes-select" label="Notes template" settings={settings} value={template} choose={setPickedTemplate} />
  );
  const docked = close !== undefined;
  const closeButton = close && (
    <button type="button" className="icon-btn" aria-label="Close meeting notes" title="Hide notes" onClick={close}>
      <PanelRight size={16} aria-hidden="true" />
    </button>
  );
  const showMatches = !hideHeader && hasSearchHits && rightTab === "matches";
  const showHead = !hideHeader && docked && !hasSearchHits;
  const inlineTemplatePicker = !showHead;

  const panel = (
    <aside id={hideHeader ? undefined : "meeting-notes"} className={docked ? "notes-panel" : "notes-panel notes-tab-view"}
      {...(showHead
        ? { "aria-labelledby": "meeting-notes-title" }
        : { "aria-label": hasSearchHits ? "Matches and meeting notes" : "Meeting notes" })}>
      <div className="notes-body">
        {!hideHeader && hasSearchHits ? (
          <Tabs className="ptabs-row" value={rightTab} onValueChange={(value) => { if (value) setRightTab(value); }}>
            <TabsList className="ptabs" aria-label="Side panel view">
              <TabsTab value="matches">Matches <b>{hits.length}</b></TabsTab>
              <TabsTab value="notes">Notes {noteMatches > 0 && <b>{noteMatches}</b>}</TabsTab>
            </TabsList>
            {closeButton}
          </Tabs>
        ) : showHead && (
          <div className="notes-head">
            <h2 id="meeting-notes-title">Notes</h2>
            <span className="sp" />
            {canWriteNotes && configured && templatePicker}
            {closeButton}
          </div>
        )}

        {showMatches ? (
          <Matches hits={hits} lineById={lineById} active={active} otherMatchCount={otherMatchCount} openSource={openSource} />
        ) : (
          <>
            {notes && (
              <div className="notes-src">
                <Sparkles size={13} aria-hidden="true" />
                <span>
                  Written by {notes.author}
                  {writtenWith !== undefined && ` · ${writtenWith.name}`}
                  {notes.edited ? " · edited" : ""}
                </span>
                <CopyRecap meeting={meeting.id} run={run} />
              </div>
            )}

            {showSetup && (
              <div className="notes-intro">
                <h3>Meeting notes</h3>
                <p>Choose how to turn this transcript into a summary, decisions and action items.</p>
              </div>
            )}
            <div className="notes-tools">
              {writing ? (
                <p role="status">Writing notes…</p>
              ) : canWriteNotes && (
                configured ? (
                  <>
                    <div className="notes-tools-row">
                      {inlineTemplatePicker && templatePicker}
                      <button type="button" className="btn" onClick={() => notes?.edited ? setRewriting(true) : writeNotes()}>
                        {notesAction}
                      </button>
                    </div>
                    {recipient !== null && <p>Sends this transcript to {recipient}. Audio is never sent.</p>}
                  </>
                ) : (
                  <div className="notes-tools-row">
                    <button type="button" className="btn" onClick={() => openSettings("notes")}>Set up notes…</button>
                  </div>
                )
              )}
              {error !== undefined && <p className="notes-error" role="alert">Could not write notes. {error}</p>}
            </div>

            {notes ? (
              <NotesContent notes={notes} speakers={detail.speakers} terms={terms} lineById={lineById} currentId={currentId} playing={playing} openSource={openSource} />
            ) : !writing && !showSetup && (
              <p className="notes-src notes-empty">
                {meeting.state.kind === "processing"
                  ? "Notes are written after speakers are found."
                  : "No meeting notes yet."}
              </p>
            )}
          </>
        )}
      </div>
    </aside>
  );

  return (
    <>
      {children(panel)}

      {/* Outside the dock, so its Escape does not also reach the dock's. */}
      <Confirm open={rewriting} setOpen={setRewriting} title="Replace your edited notes?" action="Replace notes"
        disabled={writing || !configured} confirm={writeNotes}>
        Writing new notes replaces your edits.
        {recipient !== null && ` This sends the transcript to ${recipient}. Audio is never sent.`}
      </Confirm>
    </>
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

export function Matches({ hits, lineById, active, otherMatchCount, openSource }: {
  hits: readonly Hit[];
  lineById: ReadonlyMap<number, Line>;
  active: number | undefined;
  otherMatchCount: number;
  openSource: (segment: number) => void;
}) {
  return (
    <>
      <div className="hits">
        {hits.map((hit) => (
          <button key={hit.segment} type="button" className={active === hit.segment ? "hit on" : "hit"}
            onClick={() => openSource(hit.segment)}>
            <span className="note-source">
              <Play size={9} fill="currentColor" aria-hidden="true" /> {clock(hit.at)}
            </span>
            <span>
              <b>{displayName(lineById.get(hit.segment)?.name ?? "Speaker")}</b>
              <Snippet text={hit.snippet} />
            </span>
          </button>
        ))}
      </div>
      {otherMatchCount > 0 && (
        <div className="notes-src notes-also">
          Also in {otherMatchCount} other {otherMatchCount === 1 ? "meeting" : "meetings"}. Pick one in the list to see its matches.
        </div>
      )}
    </>
  );
}

export function NotesResizeHandle({ width, min, max, resize }: {
  width: number; min: number; max: number; resize: (width: number) => void;
}) {
  const drag = useRef<{ x: number; width: number }>(null);
  return (
    <div className="notes-resizer" role="separator" aria-orientation="vertical" aria-label="Resize meeting notes"
      aria-controls="meeting-notes" aria-valuemin={min} aria-valuemax={max} aria-valuenow={width}
      aria-valuetext={`${width} pixels`} tabIndex={0} style={{ width: dividerWidth }}
      onPointerDown={(event) => {
        if (!event.isPrimary || event.button !== 0) return;
        event.preventDefault();
        event.currentTarget.focus();
        event.currentTarget.setPointerCapture(event.pointerId);
        drag.current = { x: event.clientX, width };
      }}
      onPointerMove={(event) => {
        if (drag.current && event.currentTarget.hasPointerCapture(event.pointerId)) {
          resize(drag.current.width + drag.current.x - event.clientX);
        }
      }}
      onLostPointerCapture={() => { drag.current = null; }}
      onKeyDown={(event) => {
        const next = event.key === "ArrowLeft" ? width + 20
          : event.key === "ArrowRight" ? width - 20
          : event.key === "Home" ? min
          : event.key === "End" ? max : undefined;
        if (next === undefined) return;
        event.preventDefault();
        resize(next);
      }} />
  );
}

function NotesContent({ notes, speakers, terms, lineById, currentId, playing, openSource }: {
  notes: MeetingNotes;
  speakers: Detail["speakers"];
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
        return (
          <section key={kind}>
            <h3>
              {heading}
              {!isSummary && items.length > 0 && <span className="n">{items.length}</span>}
            </h3>
            {isSummary && items.length === 1 && items[0].sources.length === 0 ? (
              <p><Highlight text={items[0].text} terms={terms} /></p>
            ) : (
              <ul>
                {items.map(({ text, sources }, index) => {
                  const cited = sources.map((id) => lineById.get(id)).filter((line): line is Line => line !== undefined)
                    .sort((a, b) => a.at - b.at);
                  return (
                    <li key={index} className={kind === "action" ? "todo" : undefined}>
                      <div>
                        <span><Highlight text={text} terms={terms} /></span>
                        <div className="note-meta">
                          {cited.length === 0 ? (
                            <span>No transcript reference</span>
                          ) : (
                            cited.map(({ id, at, name, voice }) => {
                              const isCurrent = id === currentId;
                              return (
                                <span key={id} className="note-cite">
                                  <button type="button" className={isCurrent ? "note-source on" : "note-source"}
                                    aria-label={`Show transcript at ${clock(at)}, ${displayName(name)}`}
                                    onClick={() => openSource(id)}>
                                    {isCurrent && playing
                                      ? <Pause size={9} strokeWidth={3} aria-hidden="true" />
                                      : <Play size={9} fill="currentColor" aria-hidden="true" />}
                                    {clock(at)}
                                  </button>
                                  <span className="note-owner" style={{ color: speakerColor(voice, speakers) }}>
                                    {displayName(name)}
                                  </span>
                                </span>
                              );
                            })
                          )}
                        </div>
                      </div>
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
