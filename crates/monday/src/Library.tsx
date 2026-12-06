import { Input, InputClear, InputGroup } from "@ui-sdk/react/input";
import { Listbox, ListboxGroup, ListboxGroupLabel, ListboxItem } from "@ui-sdk/react/listbox";
import { ArrowDownRight, AudioLines, Download, Pause, Search, Settings as SettingsIcon, Sparkles, X } from "lucide-react";
import { useState, type RefObject } from "react";
import { libraryLabel, openBestMatch, searchLabel } from "./agent";
import type { Hit, MeetingItem, Overview } from "./bindings";
import { LiveTimer, SidebarDock } from "./Recording";
import { dateGroup, durationLabel, listWhen, relativeDay, Snippet, stateLabel, type DateBucket } from "./text";

/** A meeting in the list, with its matching lines in time order. */
export type Result = { meeting: MeetingItem; hits: readonly Hit[] };

type Props = {
  overview: Overview;
  query: string;
  setQuery: (query: string) => void;
  searchRef: RefObject<HTMLInputElement | null>;
  results: readonly Result[];
  /** The query `results` are for. It trails `query` while a search runs. */
  resultsFor: string;
  open: (meeting: number) => void;
  openLive: () => void;
  openSettings: () => void;
  importFile: () => void;
  cancelImport: () => void;
  run: (request: Promise<unknown>) => void;
  started: () => void;
  /** The main column shows its own recording controls. */
  dockRedundant: boolean;
};

const bucketOrder: readonly DateBucket[] = ["Today", "Yesterday", "Previous 7 days", "Earlier"];

/** The search shortcut as this platform writes it. */
const searchKeys = /Mac|iPhone|iPad/.test(navigator.platform) ? "⌘ K" : "Ctrl K";

export function Library({
  overview, query, setQuery, searchRef, results, resultsFor,
  open, openLive, openSettings,
  importFile, cancelImport, run, started, dockRedundant,
}: Props) {
  const live = overview.recording?.meeting;
  const isLive = live !== undefined && overview.shown === live;
  const liveMeeting = live !== undefined ? overview.meetings.find((m) => m.id === live) : undefined;
  const list = results.filter(({ meeting }) => meeting.id !== live);
  /** The meeting selected in the list. */
  const chosen = isLive ? null : overview.shown;
  const trimmed = query.trim();

  // Group meetings by date bucket when not searching.
  const grouped = new Map<DateBucket, Result[]>();
  if (!trimmed) {
    for (const entry of list) {
      const bucket = dateGroup(entry.meeting.startedAt);
      const arr = grouped.get(bucket);
      if (arr) arr.push(entry);
      else grouped.set(bucket, [entry]);
    }
  }

  return (
    <aside className="library" aria-label="Meetings">
      <div className="brand">
        <span className="brand-name">
          <span className="mark"><AudioLines size={15} strokeWidth={2.2} aria-hidden="true" /></span>
          Monday
        </span>
        <span className="sp" />
        {overview.import ? (
          <button type="button" className="btn ghost import-btn" onClick={cancelImport} title="Cancel import">
            <X size={15} aria-hidden="true" /> Cancel
          </button>
        ) : !overview.settings.mobile && (
          <button type="button" className="btn ghost import-btn" disabled={overview.models.kind !== "ready"}
            onClick={importFile} title="Import an audio file">
            <Download size={15} aria-hidden="true" /> Import
          </button>
        )}
        <button type="button" className="icon-btn" aria-label="Settings" title="Settings" onClick={openSettings}>
          <SettingsIcon size={16} aria-hidden="true" />
        </button>
      </div>

      {overview.import && (
        <div className="import-status" role="status">
          <span>{overview.import.status}</span>
        </div>
      )}

      <div className="search-row">
        <InputGroup className="search">
          <Search size={15} aria-hidden="true" />
          <Input ref={searchRef} aria-label={searchLabel} placeholder="Search meetings" value={query} onValueChange={setQuery} />
          {query
            ? <InputClear aria-label="Clear search" className="clear"><X size={14} /></InputClear>
            : !overview.settings.mobile && <span className="kbd" aria-hidden="true">{searchKeys}</span>}
        </InputGroup>
      </div>

      <div className="library-scroll">
        {live !== undefined && overview.recording && (
          <>
            <div className="group">Now</div>
            <button type="button" className="live-link" aria-current={isLive ? "true" : undefined} onClick={openLive}>
              <div className="t">
                {overview.recording.paused
                  ? <Pause size={13} strokeWidth={2.4} aria-hidden="true" />
                  : <span className="dot" aria-hidden="true" />}
                <span>{liveMeeting?.title ?? "Untitled meeting"}</span>
              </div>
              <div className="m">
                <span>{overview.recording.paused ? "Paused" : "Recording"}</span>
                <span>·</span>
                <LiveTimer recording={overview.recording} />
              </div>
            </button>
          </>
        )}

        {trimmed && (
          <div className="group">
            {list.length === 0
              ? `No matches for “${trimmed}”`
              : `${list.length} ${list.length === 1 ? "meeting mentions" : "meetings mention"} “${trimmed}”`}
          </div>
        )}

        <Listbox className="meeting-list" aria-label={libraryLabel} data-results-for={resultsFor}
          value={chosen === null ? null : String(chosen)}
          onValueChange={(value) => { if (value) open(Number(value)); }} activation="manual">
          {trimmed
            ? list.map((entry) => <MeetingRow key={entry.meeting.id} entry={entry} overview={overview} searching
                selected={chosen === entry.meeting.id} open={open} />)
            : bucketOrder.map((bucket) => {
                const items = grouped.get(bucket);
                return items?.length ? (
                  <ListboxGroup key={bucket}>
                    <ListboxGroupLabel className="group">{bucket}</ListboxGroupLabel>
                    {items.map((entry) => <MeetingRow key={entry.meeting.id} entry={entry} overview={overview} searching={false}
                      selected={chosen === entry.meeting.id} open={open} />)}
                  </ListboxGroup>
                ) : null;
              })}
        </Listbox>

        {!list.length && (
          <p className="no-results">
            {trimmed
              ? "No meetings match your search."
              : live !== undefined
                ? "Your recording will appear here when it stops."
                : `No meetings yet. Start a recording${overview.settings.mobile ? "" : " or import an audio file"}.`}
          </p>
        )}

        {trimmed && <BestMatch query={trimmed} />}
      </div>

      <SidebarDock overview={overview} run={run} started={started} redundant={dockRedundant} />
    </aside>
  );
}

/**
 * The listbox reports only a change of selection. Pressing the meeting already
 * chosen opens it too, so at phone width it comes back from the list.
 */
function MeetingRow({ entry: { meeting, hits }, overview, searching, selected, open }: {
  entry: Result; overview: Overview; searching: boolean; selected: boolean; open: (meeting: number) => void;
}) {
  const state = stateLabel(meeting, overview.processing);
  return (
    <ListboxItem value={String(meeting.id)} label={meeting.title} className="meeting"
      onClick={() => { if (selected) open(meeting.id); }}
      onKeyDown={({ key }) => { if (selected && (key === "Enter" || key === " ")) open(meeting.id); }}>
      <div className="t"><span>{meeting.title}</span></div>
      <div className="m">
        {/* Without date headings a search result names its day. */}
        <span>{searching ? relativeDay(meeting.startedAt) : listWhen(meeting.startedAt)}</span>
        {searching && hits.length > 0
          ? <><span>·</span><span>{hits.length} {hits.length === 1 ? "match" : "matches"}</span></>
          : meeting.length !== null && <><span>·</span><span>{durationLabel(meeting.length)}</span></>}
        {state && <><span>·</span><em data-state={meeting.state.kind}>{state}</em></>}
      </div>
      {hits[0] && <div className="snippet"><Snippet text={hits[0].snippet} /></div>}
    </ListboxItem>
  );
}

/** Opens the first result through UI SDK's bridge. */
function BestMatch({ query }: { query: string }) {
  const [outcome, setOutcome] = useState<{ query: string; text: string }>();
  const [busy, setBusy] = useState(false);

  async function run() {
    setBusy(true);
    try {
      setOutcome({ query, text: `Opened ${await openBestMatch(query)}.` });
    } catch (error) {
      setOutcome({ query, text: error instanceof Error ? error.message : String(error) });
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="agent-card">
      <div className="agent-heading"><Sparkles size={14} aria-hidden="true" /> Find by quote</div>
      <p aria-live="polite">
        {outcome?.query === query ? outcome.text : "Jump straight to the strongest match on this device."}
      </p>
      <button type="button" className="demo-button" onClick={run} disabled={busy || !query}>
        {busy ? "Opening…" : "Open best match"} <ArrowDownRight size={14} aria-hidden="true" />
      </button>
    </div>
  );
}
