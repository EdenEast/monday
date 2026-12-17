import { Input, InputClear, InputGroup } from "@ui-sdk/react/input";
import { Listbox, ListboxGroup, ListboxGroupLabel, ListboxItem } from "@ui-sdk/react/listbox";
import {
  Menu, MenuCheckboxItem, MenuContent, MenuContextTrigger, MenuItem, MenuItemIndicator, MenuSeparator,
} from "@ui-sdk/react/menu";
import { ArrowDownRight, Check, Download, Hash, Pause, Search, Settings as SettingsIcon, Sparkles, X } from "lucide-react";
import appIcon from "../src-tauri/icons/icon.svg";
import { useState, type RefObject } from "react";
import { api } from "./api";
import { Confirm } from "./Confirm";
import { libraryLabel, openBestMatch, searchLabel } from "./agent";
import type { Hit, MeetingItem, Overview } from "./bindings";
import { isImportRunning } from "./Import";
import { LiveTimer, SidebarDock } from "./Recording";
import { hasTag, NewTagDialog } from "./Tags";
import { dateGroup, durationLabel, listWhen, relativeDay, Snippet, stateLabel, time, type DateBucket } from "./text";

/** A meeting in the list, with its matching lines in time order and snippets of its matching notes. */
export type Result = { meeting: MeetingItem; hits: readonly Hit[]; notes: readonly string[] };

type Props = {
  overview: Overview;
  query: string;
  setQuery: (query: string) => void;
  searchRef: RefObject<HTMLInputElement | null>;
  /** The tag the list is kept to, or `null` for every meeting. */
  tag: string | null;
  setTag: (tag: string | null) => void;
  /** The list is kept to meetings with speakers to name. */
  toName: boolean;
  clearToName: () => void;
  results: readonly Result[];
  /** The query `results` are for. It trails `query` while a search runs. */
  resultsFor: string;
  open: (meeting: number) => void;
  openLive: () => void;
  openSettings: () => void;
  importFile: () => void;
  run: (request: Promise<unknown>) => void;
  started: () => void;
  /** The main column shows its own recording controls. */
  dockRedundant: boolean;
  /** A top bar above names the app and holds Settings, so the list is headed "Meetings". */
  topBar: boolean;
};

const bucketOrder: readonly DateBucket[] = ["Today", "Yesterday", "Previous 7 days", "Earlier"];

/** The search shortcut as this platform writes it. */
const searchKeys = /Mac|iPhone|iPad/.test(navigator.platform) ? "⌘ K" : "Ctrl K";

export function Library({
  overview, query, setQuery, searchRef, tag, setTag, toName, clearToName, results, resultsFor,
  open, openLive, openSettings,
  importFile, run, started, dockRedundant, topBar,
}: Props) {
  const live = overview.recording?.meeting;
  const isLive = live !== undefined && overview.shown === live;
  const liveMeeting = live !== undefined ? overview.meetings.find((m) => m.id === live) : undefined;
  const list = results.filter(({ meeting }) => meeting.id !== live);
  /** The meeting selected in the list. */
  const chosen = isLive ? null : overview.shown;
  const trimmed = query.trim();
  // The meeting whose menu is open, the one being given a new tag, and the one being deleted.
  const [menuFor, setMenuFor] = useState<number>();
  const [naming, setNaming] = useState<number>();
  const [deleting, setDeleting] = useState<MeetingItem>();
  const menuMeeting = overview.meetings.find(({ id }) => id === menuFor);
  // As the meeting's own menu: not while it records, processes or is transcribed again.
  const deletable = menuMeeting !== undefined && menuMeeting.state.kind !== "recording"
    && menuMeeting.state.kind !== "processing" && !overview.redoing.some((r) => r.meeting === menuMeeting.id);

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
        {topBar ? <h2 className="brand-name">Meetings</h2> : (
          <span className="brand-name">
            <img className="mark" src={appIcon} alt="" />
            Monday
          </span>
        )}
        <span className="sp" />
        {!overview.settings.mobile && (
          <button type="button" className="btn ghost import-btn" disabled={!overview.models.ready || isImportRunning(overview.import)}
            onClick={importFile} title="Import an audio file">
            <Download size={15} aria-hidden="true" /> Import
          </button>
        )}
        {!topBar && (
          <button type="button" className="icon-btn" aria-label="Settings" title="Settings" onClick={openSettings}>
            <SettingsIcon size={16} aria-hidden="true" />
          </button>
        )}
      </div>

      <div className="search-row">
        <InputGroup className="search">
          <Search size={15} aria-hidden="true" />
          <Input ref={searchRef} aria-label={searchLabel} placeholder="Search meetings" value={query} onValueChange={setQuery}
            title={'Words, "exact phrases", tag:name, speaker:name, from:2026-03 and to:2026-03-31'} />
          {query
            ? <InputClear aria-label="Clear search" className="clear"><X size={14} /></InputClear>
            : !overview.settings.mobile && <span className="kbd" aria-hidden="true">{searchKeys}</span>}
        </InputGroup>
      </div>

      {toName && (
        <div className="tag-filter">
          <button type="button" className="tag-chip" aria-pressed="true" title="Show every meeting" onClick={clearToName}>
            Speakers to name <X size={12} aria-label="Show every meeting" />
          </button>
        </div>
      )}

      {overview.tags.length > 0 && (
        <div className="tag-filter" role="group" aria-label="Show meetings tagged">
          {overview.tags.map(({ name, count }) => {
            const on = tag !== null && name.toLowerCase() === tag.toLowerCase();
            return (
              <button key={name} type="button" className="tag-chip" aria-pressed={on}
                title={on ? "Show every meeting" : `Show meetings tagged ${name}`}
                onClick={() => setTag(on ? null : name)}>
                <Hash size={12} aria-hidden="true" /> {name} <span className="n">{count}</span>
              </button>
            );
          })}
        </div>
      )}

      <div className="library-scroll">
        {live !== undefined && overview.recording && (
          <>
            <div className="group">Now</div>
            <button type="button" className="live-link" aria-current={isLive ? "true" : undefined} onClick={openLive}>
              <div className="t">
                <span className={overview.recording.paused ? "status-badge paused" : "status-badge"}>
                  {overview.recording.paused
                    ? <><Pause size={11} strokeWidth={2.5} aria-hidden="true" /> Paused</>
                    : <><span className="dot" aria-hidden="true" /> Recording</>}
                </span>
              </div>
              <div className="t"><span>{liveMeeting?.title ?? "Untitled meeting"}</span></div>
              <div className="m">
                {liveMeeting && <span>Started at {time(liveMeeting.startedAt)}</span>}
                <span><LiveTimer recording={overview.recording} /> so far</span>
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

        <Menu
          onPayloadChange={(payload) => setMenuFor(typeof payload === "number" ? payload : undefined)}
          onAction={(value) => {
            if (value === "new-tag") setNaming(menuFor);
            if (value === "delete") setDeleting(menuMeeting);
          }}>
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
          <MenuContent className="menu">
            {menuMeeting && overview.tags.map(({ name }) => (
              <MenuCheckboxItem key={name} value={name} checked={hasTag(menuMeeting, name)}
                onCheckedChange={(checked) =>
                  run(checked ? api.tagMeeting(menuMeeting.id, name) : api.untagMeeting(menuMeeting.id, name))}>
                <MenuItemIndicator className="menu-check"><Check size={14} aria-hidden="true" /></MenuItemIndicator>
                {name}
              </MenuCheckboxItem>
            ))}
            {overview.tags.length > 0 && <MenuSeparator />}
            <MenuItem value="new-tag">New tag…</MenuItem>
            <MenuSeparator />
            <MenuItem value="delete" disabled={!deletable} destructive>Delete meeting…</MenuItem>
          </MenuContent>
        </Menu>

        <Confirm open={deleting !== undefined} setOpen={(open) => { if (!open) setDeleting(undefined); }}
          title={`Delete “${deleting?.title ?? ""}”?`} action="Delete meeting"
          confirm={() => { if (deleting) run(api.deleteMeeting(deleting.id)); }}>
          Its transcript and audio are removed from this device. This cannot be undone.
        </Confirm>

        <NewTagDialog meeting={overview.meetings.find(({ id }) => id === naming)} tags={overview.tags}
          close={() => setNaming(undefined)} run={run} />

        {!list.length && (
          <p className="no-results">
            {toName && !trimmed && tag === null
              ? "Every speaker has a name."
              : trimmed || tag !== null
              ? "No meetings match your search."
              : live !== undefined
                ? "Your recording will appear here when it stops."
                : `No meetings yet. Start a recording${overview.settings.mobile ? "" : " or import an audio file"}.`}
          </p>
        )}

        {trimmed && <BestMatch query={trimmed} />}
      </div>

      {!topBar && <SidebarDock overview={overview} run={run} started={started} redundant={dockRedundant} />}
    </aside>
  );
}

/**
 * The listbox reports only a change of selection. Pressing the meeting already
 * chosen opens it too, so at phone width it comes back from the list.
 */
function MeetingRow({ entry: { meeting, hits, notes }, overview, searching, selected, open }: {
  entry: Result; overview: Overview; searching: boolean; selected: boolean; open: (meeting: number) => void;
}) {
  const state = stateLabel(meeting, overview.processing, overview.redoing);
  const matches = hits.length + notes.length;
  const snippet = hits[0]?.snippet ?? notes[0];
  return (
    <ListboxItem value={String(meeting.id)} label={meeting.title} className="meeting"
      onClick={() => { if (selected) open(meeting.id); }}
      onKeyDown={({ key }) => { if (selected && (key === "Enter" || key === " ")) open(meeting.id); }}>
      {/* Right-click or a long press tags or deletes it. */}
      <MenuContextTrigger payload={meeting.id} className="meeting-area">
        <div className="t"><span>{meeting.title}</span></div>
        <div className="m">
          {/* Without date headings a search result names its day. */}
          <span>{searching ? relativeDay(meeting.startedAt) : listWhen(meeting.startedAt)}</span>
          {searching && matches > 0
            ? <span>{matches} {matches === 1 ? "match" : "matches"}</span>
            : meeting.length !== null && <span>{durationLabel(meeting.length)}</span>}
          {state && <em data-state={meeting.state.kind}>{state}</em>}
          {meeting.tags.map((name) => <span key={name}>#{name}</span>)}
        </div>
        {snippet !== undefined && <div className="snippet"><Snippet text={snippet} /></div>}
      </MenuContextTrigger>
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
