import { ChevronLeft, Search, X } from "lucide-react";
import { useEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { api } from "./api";
import type { People, PersonItem, PersonLine, PersonMeetingView, SimilarName } from "./bindings";
import { clock, dateGroup, day, durationLabel, relativeDay, time } from "./text";

/**
 * People: pick a name and see every meeting where a speaker was labelled with
 * it, newest first, with what they said. Labels match on text only (D7):
 * the same after ignoring capitals and extra spaces.
 */

/** A label as labels are compared, as the core's `people::key` writes it. */
export function personKey(name: string) {
  return name.trim().split(/\s+/).join(" ").toLowerCase();
}

/** The person with this label, if anyone has it. */
export function findPerson(people: People | undefined, name: string): PersonItem | undefined {
  const key = personKey(name);
  return people?.everyone.find((person) => personKey(person.name) === key);
}

const firstName = (name: string) => name.trim().split(/\s+/)[0] ?? name;
const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

/** Lines an open meeting shows first, then how many more each time. */
const firstLines = 3;
const moreLines = 10;

// "Not the same person" is remembered for the pair, so the box never returns for it.
const apartKey = "monday.people.apart";
const pairKey = ({ from, into }: SimilarName) => [personKey(from), personKey(into)].sort().join("\n");

function loadApart(): ReadonlySet<string> {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(apartKey) ?? "[]");
    return new Set(Array.isArray(saved) ? saved.filter((item): item is string => typeof item === "string") : []);
  } catch {
    return new Set();
  }
}

/** Whether the window is narrower than the width that fits the actions panel beside the meetings. */
function useNarrow() {
  const query = "(max-width: 1099px)";
  const [narrow, setNarrow] = useState(() => window.matchMedia(query).matches);
  useEffect(() => {
    const media = window.matchMedia(query);
    const sync = () => setNarrow(media.matches);
    media.addEventListener("change", sync);
    return () => media.removeEventListener("change", sync);
  }, []);
  return narrow;
}

/** The words of a search, each matching the start of a word, ignoring capitals. */
function searchWords(query: string) {
  return query.toLowerCase().split(/[^\p{L}\p{N}]+/u).filter(Boolean);
}

function matches(text: string, words: readonly string[]) {
  const said = text.toLowerCase().split(/[^\p{L}\p{N}]+/u);
  return words.every((word) => said.some((w) => w.startsWith(word)));
}

/** `text` with the start of each word that a search word begins marked. */
function Marked({ text, words }: { text: string; words: readonly string[] }) {
  if (words.length === 0) return <>{text}</>;
  const parts: ReactNode[] = [];
  const re = /[\p{L}\p{N}]+/gu;
  let last = 0;
  for (const match of text.matchAll(re)) {
    const word = match[0].toLowerCase();
    const hit = words.filter((w) => word.startsWith(w)).sort((a, b) => b.length - a.length)[0];
    if (!hit) continue;
    const at = match.index;
    parts.push(text.slice(last, at), <mark key={at}>{text.slice(at, at + hit.length)}</mark>);
    last = at + hit.length;
  }
  parts.push(text.slice(last));
  return <>{parts}</>;
}

const monthOnly = new Intl.DateTimeFormat(undefined, { month: "long" });
const monthYear = new Intl.DateTimeFormat(undefined, { month: "long", year: "numeric" });
/** "December", or "December 2025" when it is not this year. */
function month(ms: number) {
  const date = new Date(ms);
  return (date.getFullYear() === new Date().getFullYear() ? monthOnly : monthYear).format(date);
}

/** "today", "yesterday", or the date. */
function lastDay(ms: number) {
  const bucket = dateGroup(ms);
  return bucket === "Today" ? "today" : bucket === "Yesterday" ? "yesterday" : day(ms);
}

/** "Today, 10:00" or "Tuesday, 15:00". */
const when = (ms: number) => `${relativeDay(ms)}, ${time(ms)}`;

/** A rename that can be undone: each speaker's label as it was. */
type Renamed = { from: string; into: string; meetings: number; undo: readonly (readonly [number, string])[] };

type Props = {
  people: People | undefined;
  /** The person chosen, by label. */
  chosen: string | null;
  choose: (name: string | null) => void;
  /** Opens a meeting in Meetings, at a line if given. */
  openMeeting: (meeting: number, segment?: number) => void;
  /** Opens Meetings, kept to meetings with speakers to name. */
  findSpeakersToName: () => void;
  /** Starts a recording, when there are no meetings yet. */
  record: (() => void) | undefined;
  revision: number;
  run: (request: Promise<unknown>) => void;
};

export function PeopleArea({ people, chosen, choose, openMeeting, findSpeakersToName, record, revision, run }: Props) {
  const [filter, setFilter] = useState("");
  // At narrow widths the list and a person take turns on screen.
  const [browsing, setBrowsing] = useState(chosen === null);
  // The last rename, which can be undone until the user leaves its page.
  const [renamed, setRenamed] = useState<Renamed>();
  const [apart, setApart] = useState(loadApart);
  const list = people?.everyone ?? [];
  const person = (chosen !== null ? findPerson(people, chosen) : undefined) ?? list[0];
  const shownList = filter.trim()
    ? list.filter(({ name }) => matches(name, searchWords(filter)))
    : list;
  const similarTo = useMemo(() => {
    const map = new Map<string, string>();
    for (const similar of people?.similar ?? []) {
      if (!apart.has(pairKey(similar))) map.set(personKey(similar.from), similar.into);
    }
    return map;
  }, [people, apart]);

  if (!people) return null;

  const footer = people.unnamed > 0 && (
    <div className="people-foot">
      {plural(people.unnamed, "speaker")} still to name, in {plural(people.unnamedMeetings.length, "meeting")}.{" "}
      <button type="button" className="link-btn" onClick={findSpeakersToName}>Find speakers to name</button>
    </div>
  );

  return (
    <div className="app people" data-view={browsing || !person ? "list" : "main"}>
      <aside className="library" aria-label="People">
        <div className="brand"><h2 className="brand-name">People</h2></div>
        {list.length > 0 && (
          <div className="search-row">
            <label className="search">
              <Search size={15} aria-hidden="true" />
              <input aria-label="Find a person" placeholder="Find a person" value={filter}
                onChange={(event) => setFilter(event.currentTarget.value)} />
              {filter && (
                <button type="button" className="clear" aria-label="Clear" onClick={() => setFilter("")}>
                  <X size={14} />
                </button>
              )}
            </label>
          </div>
        )}
        <div className="library-scroll">
          {list.length > 0 && <div className="group">{plural(shownList.length, "person", "people")}</div>}
          <nav className="people-list" aria-label="People">
            {shownList.map((item) => {
              const similar = similarTo.get(personKey(item.name));
              return (
                <button key={item.name} type="button" className="person-row"
                  aria-current={item === person ? "page" : undefined}
                  onClick={() => {
                    if (item !== person) setRenamed(undefined);
                    choose(item.name);
                    setBrowsing(false);
                  }}>
                  <span className="t">{item.name}</span>
                  <span className="m">
                    {plural(item.meetings, "meeting")} · {similar ? `similar to ${similar}` : `last ${lastDay(item.last)}`}
                  </span>
                </button>
              );
            })}
          </nav>
          {list.length > 0 && shownList.length === 0 && <p className="no-results">No one is called that.</p>}
        </div>
        {footer}
      </aside>

      <div className="main-col">
        {person ? (
          <PersonPage key={personKey(person.name)} person={person} people={people} choose={choose}
            renamed={renamed} setRenamed={setRenamed} apart={apart} setApart={setApart}
            back={() => setBrowsing(true)} openMeeting={openMeeting} revision={revision} run={run} />
        ) : (
          <main className="welcome-pane">
            <div className="people-empty">
              <h1>No people yet</h1>
              <p>Name a speaker in a meeting and they appear here, with every meeting where that name was used.</p>
              {people.unnamed > 0
                ? <button type="button" className="btn primary" onClick={findSpeakersToName}>Find speakers to name</button>
                : record && <button type="button" className="btn primary" onClick={record}>Record a meeting</button>}
            </div>
          </main>
        )}
      </div>
    </div>
  );
}

function PersonPage({ person, people, choose, renamed, setRenamed, apart, setApart, back, openMeeting, revision, run }: {
  person: PersonItem;
  people: People;
  choose: (name: string | null) => void;
  renamed: Renamed | undefined;
  setRenamed: (renamed: Renamed | undefined) => void;
  /** Pairs the user said are not the same person. */
  apart: ReadonlySet<string>;
  setApart: (apart: ReadonlySet<string>) => void;
  back: () => void;
  openMeeting: (meeting: number, segment?: number) => void;
  revision: number;
  run: (request: Promise<unknown>) => void;
}) {
  const name = person.name;
  const first = firstName(name);
  const [meetings, setMeetings] = useState<PersonMeetingView[]>();
  const [query, setQuery] = useState("");
  const [before, setBefore] = useState(false);
  // How many lines each open meeting shows. The newest starts open.
  const [open, setOpen] = useState<ReadonlyMap<number, number>>(new Map());
  const narrow = useNarrow();
  const [actionsOpen, setActionsOpen] = useState(false);

  useEffect(() => {
    let current = true;
    run(api.person(name).then((found) => { if (current) setMeetings(found); }));
    return () => { current = false; };
  }, [name, revision, run]);

  // The newest meeting opens the first time; one meeting alone shows more.
  const opened = useRef(false);
  useEffect(() => {
    if (opened.current || !meetings?.length) return;
    opened.current = true;
    setOpen(new Map([[meetings[0].meeting.id, meetings.length === 1 ? moreLines : firstLines]]));
  }, [meetings]);

  const key = personKey(name);
  const similar = people.similar.find((s) =>
    !apart.has(pairKey(s)) && (personKey(s.from) === key || personKey(s.into) === key));

  function rename({ from, into }: SimilarName) {
    const variant = findPerson(people, from);
    if (!variant) return;
    run(api.renameSpeakers(variant.speakers.map(({ id }) => [id, into] as const)));
    setRenamed({ from, into, meetings: variant.meetings, undo: variant.speakers.map(({ id, name }) => [id, name] as const) });
    // From the variant's page, go to the kept person, and Undo comes along.
    if (personKey(from) === key) choose(into);
  }

  function keepApart(similar: SimilarName) {
    const next = new Set(apart).add(pairKey(similar));
    setApart(next);
    try {
      localStorage.setItem(apartKey, JSON.stringify([...next]));
    } catch {
      // Remembering is a convenience; the box goes away for now either way.
    }
  }

  const words = searchWords(query);
  const searching = words.length > 0;
  const shown = (meetings ?? [])
    .map((found) => ({ found, lines: searching ? found.lines.filter((line) => matches(line.text, words)) : found.lines }))
    .filter(({ lines }) => !searching || lines.length > 0);
  const lineCount = shown.reduce((n, { lines }) => n + lines.length, 0);
  const actions = (meetings ?? []).flatMap((found) => found.actions.map((action) => ({ ...action, meeting: found.meeting })));
  const total = meetings?.length ?? person.meetings;
  const newest = meetings?.[0]?.meeting.startedAt;
  const oldest = meetings?.[meetings.length - 1]?.meeting.startedAt;
  const span = total > 1 && newest !== undefined && oldest !== undefined ? ` · ${day(oldest)} to ${lastDay(newest)}` : "";
  const showPanel = actions.length > 0 && (!narrow || actionsOpen);

  // Months, newest first. One meeting needs no heading.
  const months: { month: string; rows: typeof shown }[] = [];
  for (const row of shown) {
    const label = month(row.found.meeting.startedAt);
    const last = months[months.length - 1];
    if (last?.month === label) last.rows.push(row);
    else months.push({ month: label, rows: [row] });
  }

  return (
    <div className="person-page">
      <main className="person-main">
        <div className="mh person-head">
          <div className="mh-left">
            <button type="button" className="link-btn people-back" onClick={back}>
              <ChevronLeft size={16} aria-hidden="true" /> People
            </button>
            <h1 className="title">{name}</h1>
            <div className="mh-sub"><span>{plural(total, "meeting")} labelled {name}{span}</span></div>
          </div>
        </div>
        <div className="person-tools">
          <label className="search">
            <Search size={15} aria-hidden="true" />
            <input aria-label={`Search what ${first} said`} placeholder={`Search what ${first} said`} value={query}
              onChange={(event) => setQuery(event.currentTarget.value)}
              onKeyDown={(event) => { if (event.key === "Escape" && query) { event.preventDefault(); setQuery(""); } }} />
            {query && (
              <button type="button" className="clear" aria-label="Clear search" onClick={() => setQuery("")}>
                <X size={14} />
              </button>
            )}
          </label>
          {searching && lineCount > 0 && (
            <span className="person-stat">{plural(lineCount, "line")} in {plural(shown.length, "meeting")}</span>
          )}
          <button type="button" className="btn before-toggle" aria-pressed={before} onClick={() => setBefore((on) => !on)}>
            {before ? "Hide what came before" : "Show what came before"}
          </button>
          {narrow && actions.length > 0 && (
            <ActionsButton count={actions.length} open={actionsOpen} setOpen={setActionsOpen} />
          )}
        </div>

        {renamed && (
          <div className="person-done" role="status">
            <span>Renamed “{renamed.from}” to {renamed.into}{renamed.meetings > 1 ? ` in ${renamed.meetings} meetings` : ""}.</span>
            <button type="button" className="link-btn" onClick={() => {
              run(api.renameSpeakers(renamed.undo));
              setRenamed(undefined);
            }}>Undo</button>
          </div>
        )}

        <div className="person-scroll">
          {similar && !searching && (
            <SimilarBox similar={similar} people={people} here={key} rename={rename} keepApart={keepApart} />
          )}

          {searching && shown.length === 0 ? (
            <div className="person-none">
              <h2>No lines match “{query.trim()}”</h2>
              <p>Check the spelling, or try fewer words.</p>
              <button type="button" className="btn" onClick={() => setQuery("")}>Clear search</button>
            </div>
          ) : months.map(({ month, rows }) => (
            <section key={month}>
              {total > 1 && <h2 className="person-month">{month}</h2>}
              {rows.map(({ found, lines }) => {
                const id = found.meeting.id;
                const showing = searching ? lines.length : open.get(id);
                const setShowing = (count: number | undefined) => setOpen((prev) => {
                  const next = new Map(prev);
                  if (count === undefined) next.delete(id);
                  else next.set(id, count);
                  return next;
                });
                return (
                  <MeetingRow key={id} found={found} lines={lines} showing={showing} setShowing={setShowing}
                    searching={searching} words={words} before={before} openMeeting={openMeeting} />
                );
              })}
            </section>
          ))}
        </div>
      </main>

      {showPanel && (
        <ActionsPanel first={first} actions={actions} overlay={narrow} close={() => setActionsOpen(false)}
          openMeeting={openMeeting} />
      )}
    </div>
  );
}

function SimilarBox({ similar, people, here, rename, keepApart }: {
  similar: SimilarName;
  people: People;
  /** The key of the person whose page this is. */
  here: string;
  rename: (similar: SimilarName) => void;
  keepApart: (similar: SimilarName) => void;
}) {
  const from = findPerson(people, similar.from);
  const into = findPerson(people, similar.into);
  if (!from || !into) return null;
  const onVariant = personKey(similar.from) === here;
  const changes = from.meetings > 1 ? ` in ${from.meetings} meetings` : "";
  return (
    <div className="person-similar">
      <div>
        <strong>Similar name: {onVariant ? into.name : `“${from.name}”`}</strong>
        <p>
          {onVariant
            ? `${into.name} is in ${plural(into.meetings, "meeting")}. Is this the same person?`
            : `Used in ${plural(from.meetings, "meeting")}, last ${lastDay(from.last)}. Is this ${into.name}?`}
        </p>
      </div>
      <button type="button" className="btn" onClick={() => rename(similar)}>
        {onVariant ? `Rename this to ${into.name}` : `Rename to ${into.name}`}{changes}
      </button>
      <button type="button" className="link-btn" onClick={() => keepApart(similar)}>Not the same person</button>
    </div>
  );
}

function MeetingRow({ found, lines, showing, setShowing, searching, words, before, openMeeting }: {
  found: PersonMeetingView;
  /** Their lines to show: all of them, or those a search matches. */
  lines: readonly PersonLine[];
  /** How many lines are shown, or `undefined` while closed. */
  showing: number | undefined;
  setShowing: (count: number | undefined) => void;
  searching: boolean;
  words: readonly string[];
  before: boolean;
  openMeeting: (meeting: number, segment?: number) => void;
}) {
  const { meeting, talk } = found;
  const all = found.lines.length;
  const isOpen = showing !== undefined;
  const visible = isOpen ? lines.slice(0, showing) : [];
  const left = lines.length - visible.length;
  const bodyId = `person-meeting-${meeting.id}`;
  const heading = (
    <span>
      <strong>{meeting.title}</strong>
      <span className="m">{when(meeting.startedAt)} · spoke {durationLabel(talk)} · {plural(all, "line")}</span>
    </span>
  );
  return (
    <div className="person-meeting">
      {searching ? (
        // A search opens every meeting it matches, so the row does not close.
        <div className="person-meeting-head">{heading}</div>
      ) : (
        <button type="button" className="person-meeting-head" aria-expanded={isOpen} aria-controls={bodyId}
          onClick={() => setShowing(isOpen ? undefined : firstLines)}>
          {heading}
          <span className="go">{isOpen ? "Hide lines" : "Show lines"}</span>
        </button>
      )}
      {isOpen && (
        <div className="person-meeting-body" id={bodyId}>
          {visible.map((line) => (
            <div key={line.id} className="person-pair">
              {before && line.before && (
                <article className="line person-line before" style={{ "--c": "var(--ln)" } as CSSProperties}>
                  <div className="line-meta"><span className="line-tm">{clock(line.before.at)}</span></div>
                  <div className="line-body">
                    <div className="line-txt"><span className="person-who">{line.before.name}</span>{line.before.text}</div>
                  </div>
                </article>
              )}
              <article className="line person-line" style={{ "--c": "var(--sp1)" } as CSSProperties}>
                <div className="line-meta">
                  <button type="button" className="line-tm play" aria-label={`Open the meeting at ${clock(line.at)}`}
                    onClick={() => openMeeting(meeting.id, line.id)}>
                    {clock(line.at)}
                  </button>
                </div>
                <div className="line-body">
                  <div className="line-txt">
                    {line.text.split(/\n\n+/).map((para, n) => <p key={n}><Marked text={para} words={words} /></p>)}
                  </div>
                </div>
              </article>
            </div>
          ))}
          <div className="person-meeting-foot">
            {left > 0 ? (
              <button type="button" className="link-btn" onClick={() => setShowing((showing ?? 0) + moreLines)}>
                Show {plural(Math.min(moreLines, left), "more line", "more lines")}
              </button>
            ) : <span />}
            <button type="button" className="link-btn" onClick={() => openMeeting(meeting.id)}>Open meeting</button>
          </div>
        </div>
      )}
    </div>
  );
}

function ActionsButton({ count, open, setOpen }: { count: number; open: boolean; setOpen: (open: boolean) => void }) {
  return (
    <button type="button" className="btn actions-toggle" aria-expanded={open} aria-controls="person-actions"
      onClick={() => setOpen(!open)}>
      {open ? "Hide actions" : `Show actions (${count})`}
    </button>
  );
}

type Action = PersonMeetingView["actions"][number] & { meeting: PersonMeetingView["meeting"] };

/**
 * Actions whose note text names the person. Notes store no owner and no done
 * state, so this lists mentions, read-only, in the note's own words. In a
 * narrow window it opens over the meetings: Hide, Esc or a click outside
 * closes it, and focus goes back to its button.
 */
function ActionsPanel({ first, actions, overlay, close, openMeeting }: {
  first: string;
  actions: readonly Action[];
  overlay: boolean;
  close: () => void;
  openMeeting: (meeting: number, segment?: number) => void;
}) {
  const panel = useRef<HTMLElement>(null);
  // Closing the overlay returns focus to the button that opened it.
  const shut = useRef(close);
  shut.current = () => {
    close();
    document.querySelector<HTMLElement>(".actions-toggle")?.focus();
  };
  useEffect(() => {
    if (!overlay) return;
    panel.current?.querySelector<HTMLElement>(".person-action button")?.focus();
    const onKey = (event: KeyboardEvent) => { if (event.key === "Escape") shut.current(); };
    const onDown = (event: PointerEvent) => {
      const target = event.target as Node;
      if (!panel.current?.contains(target) && !(target instanceof Element && target.closest(".actions-toggle"))) shut.current();
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("pointerdown", onDown);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("pointerdown", onDown);
    };
  }, [overlay]);

  return (
    <aside ref={panel} id="person-actions" className={overlay ? "person-actions overlay" : "person-actions"}
      aria-label={`Actions that mention ${first}`}>
      <div className="nh">
        <h2>Actions that mention {first}</h2>
        {overlay && <button type="button" className="link-btn" onClick={() => shut.current()}>Hide</button>}
      </div>
      <div className="person-action-list">
        {actions.map((action, n) => (
          <div key={n} className="person-action">
            <p>{action.text}</p>
            <div className="m">
              <button type="button" className="link-btn" onClick={() => openMeeting(action.meeting.id)}>
                {action.meeting.title}
              </button>
              {action.at !== null && <> · {clock(action.at)}</>}
            </div>
          </div>
        ))}
      </div>
      <p className="person-actions-src">From meeting notes. A mention may be someone else's task.</p>
    </aside>
  );
}
