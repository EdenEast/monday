import { Input, InputClear, InputGroup } from "@ui-sdk/react/input";
import { Listbox, ListboxItem } from "@ui-sdk/react/listbox";
import { ArrowDownRight, ChevronLeft, ChevronRight, FileText, LibraryBig, Mic, Search, Sparkles, X } from "lucide-react";
import { useState } from "react";
import { libraryLabel, openBestMatch, searchLabel } from "./agent";
import type { Hit, MeetingItem, Overview } from "./bindings";
import { clock, day, stateLabel } from "./text";

/** A meeting in the list, with its matching lines in time order. */
export type Result = { meeting: MeetingItem; hits: readonly Hit[] };

type Props = {
  overview: Overview;
  query: string;
  setQuery: (query: string) => void;
  results: readonly Result[];
  /** The query `results` are for. It trails `query` while a search runs. */
  resultsFor: string;
  open: (meeting: number) => void;
  openLive: () => void;
  /** Back to the list, at phone width. */
  browse: () => void;
};

export function Library({ overview, query, setQuery, results, resultsFor, open, openLive, browse }: Props) {
  const live = overview.recording?.meeting;
  const isLive = live !== undefined && overview.shown === live;
  const list = results.filter(({ meeting }) => meeting.id !== live);
  return (
    <aside className="library" aria-label="Meetings">
      <div className="library-title"><LibraryBig size={17} /><h2>Meetings</h2></div>
      <div className="search-row">
        <button type="button" className="secondary icon-button back-link" aria-label="All meetings" title="All meetings" onClick={browse}><ChevronLeft size={16} /></button>
        <InputGroup className="search">
          <Search size={16} aria-hidden="true" />
          <Input aria-label={searchLabel} placeholder="Search meetings or transcripts" value={query} onValueChange={setQuery} />
          {query && <InputClear aria-label="Clear search" className="clear"><X size={15} /></InputClear>}
        </InputGroup>
      </div>
      <div className="list-heading"><span>{query.trim() ? "Search results" : "Recent meetings"}</span><span>{list.length}</span></div>
      {live !== undefined && (
        <button className="live-link" aria-current={isLive ? "true" : undefined} onClick={openLive}>
          <Mic size={16} /> Live recording <ChevronRight size={15} />
        </button>
      )}
      <Listbox className="meeting-list" aria-label={libraryLabel} data-results-for={resultsFor}
        value={isLive || overview.shown === null ? null : String(overview.shown)}
        onValueChange={(value) => { if (value) open(Number(value)); }} activation="manual">
        {list.map(({ meeting, hits }) => {
          const state = stateLabel(meeting, overview.processing);
          return (
            <ListboxItem key={meeting.id} value={String(meeting.id)} label={meeting.title} className="meeting">
              <span className="meeting-icon"><FileText size={17} /></span>
              <span className="meeting-label"><strong>{meeting.title}</strong>
                <small>{day(meeting.startedAt)}
                  {meeting.length !== null && <> <span>·</span> {clock(meeting.length)}</>}
                  {state && <> <span>·</span> <em data-state={meeting.state.kind}>{state}</em></>}
                </small>
                {hits[0] && <span className="snippet"><Snippet text={hits[0].snippet} /></span>}
                {hits.length > 1 && <small>{hits.length} matching lines</small>}
              </span>
              <ChevronRight className="meeting-arrow" size={16} />
            </ListboxItem>
          );
        })}
      </Listbox>
      {!list.length && <p className="no-results">{query.trim() ? "No meetings match your search."
        : live !== undefined ? "Your recording will appear here when it stops." : `No meetings yet. Start a recording${overview.settings.mobile ? "" : " or import a file"}.`}</p>}
      <BestMatch query={query.trim()} />
    </aside>
  );
}

/** The store wraps each match in `[` and `]`. */
function Snippet({ text }: { text: string }) {
  return text.split(/\[([^\]]*)\]/).map((part, n) => (n % 2 ? <mark key={n}>{part}</mark> : part));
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
      <div className="agent-heading"><Sparkles size={15} /> Find by quote</div>
      <p aria-live="polite">{outcome?.query === query ? outcome.text
        : query ? "Open the best match through UI SDK’s bridge, on this device."
        : "Search for something that was said, then open the best match."}</p>
      <button type="button" className="demo-button" onClick={run} disabled={busy || !query}>
        {busy ? "Opening…" : "Open best match"} <ArrowDownRight size={14} />
      </button>
    </div>
  );
}
