import { EditorState, StateEffect, StateField, type Range } from "@codemirror/state";
import { Decoration, EditorView, WidgetType } from "@codemirror/view";
import { useLayoutEffect, useMemo, useRef } from "react";
import type { MeetingNotes, Speaker, Term } from "./bindings";
import { livePreviewExtension, markdownLanguage } from "./livePreview";
import { clock, displayName, speakerNameColor, termPattern } from "./text";
import type { Line } from "./TranscriptLine";

/**
 * A line of the summary that is an item: the column its text starts at, after
 * the list mark, and the transcript lines it cites.
 */
type Item = { line: number; textFrom: number; sources: readonly number[] };

/** Backslash-escapes what Markdown would read as formatting, as the Rust export does. */
function escapeMarkdown(text: string): string {
  return text.replace(/[\\`*_[\]<>#|~]/g, "\\$&");
}

/**
 * The summary as Markdown, one section after another: a `###` heading, then
 * its items as a list, tasks as `- [ ]`. The first section's heading is left
 * out when it is "Summary", which the panel's own heading already says, and a
 * lone summary item without sources reads as a paragraph. Headings come from
 * templates, so they are escaped; items are Markdown already.
 */
export function summaryMarkdown(notes: MeetingNotes): { doc: string; items: Item[] } {
  const lines: string[] = [];
  const items: Item[] = [];
  notes.sections.forEach(({ heading, tasks, items: sectionItems }, index) => {
    if (index > 0) lines.push("");
    const isSummary = index === 0 && heading === "Summary";
    if (!isSummary) lines.push(`### ${escapeMarkdown(heading)}`);
    const lead = isSummary && !tasks && sectionItems.length === 1 && sectionItems[0].sources.length === 0;
    for (const { text, sources } of sectionItems) {
      const mark = lead ? "" : tasks ? "- [ ] " : "- ";
      lines.push(`${mark}${text}`);
      items.push({ line: lines.length, textFrom: mark.length, sources });
    }
  });
  return { doc: lines.join("\n"), items };
}

type Cite = { id: number; at: number; name: string; color: string | undefined };

/** What the summary shows beyond its text: each item's sources, the line being heard, and search terms. */
type Extras = {
  cites: { line: number; cites: Cite[] }[];
  /** Where each item's text is, since search marks only item text. */
  texts: { line: number; from: number }[];
  current: number | undefined;
  playing: boolean;
  pattern: RegExp | undefined;
  open: (segment: number) => void;
};

const setExtras = StateEffect.define<Extras>();
const extrasField = StateField.define<Extras | null>({
  create: () => null,
  update: (value, tr) => tr.effects.reduce((v, e) => (e.is(setExtras) ? e.value : v), value),
});

const svg = "http://www.w3.org/2000/svg";

/** Lucide's Pause, drawn here since a widget is not React. */
function pauseIcon(): SVGElement {
  const icon = document.createElementNS(svg, "svg");
  for (const [name, value] of [["width", "9"], ["height", "9"], ["viewBox", "0 0 24 24"], ["fill", "none"],
    ["stroke", "currentColor"], ["stroke-width", "3"], ["stroke-linecap", "round"], ["stroke-linejoin", "round"],
    ["aria-hidden", "true"]]) icon.setAttribute(name, value);
  for (const x of ["14", "5"]) {
    const bar = document.createElementNS(svg, "rect");
    for (const [name, value] of [["x", x], ["y", "3"], ["width", "5"], ["height", "18"], ["rx", "1"]]) bar.setAttribute(name, value);
    icon.append(bar);
  }
  return icon;
}

/** The buttons after an item that open the transcript at each line it cites. */
class CitesWidget extends WidgetType {
  constructor(readonly cites: readonly Cite[], readonly current: number | undefined, readonly playing: boolean,
    readonly open: (segment: number) => void) {
    super();
  }

  private key() {
    return JSON.stringify([this.cites, this.cites.some((c) => c.id === this.current) && this.current, this.playing]);
  }

  eq(other: CitesWidget) {
    return this.key() === other.key();
  }

  toDOM() {
    const meta = document.createElement("span");
    meta.className = "note-meta";
    for (const { id, at, name, color } of this.cites) {
      const cite = document.createElement("span");
      cite.className = "note-cite";
      const button = document.createElement("button");
      button.type = "button";
      const isCurrent = id === this.current;
      button.className = isCurrent ? "note-source on" : "note-source";
      button.setAttribute("aria-label", `Show transcript at ${clock(at)}, ${displayName(name)}`);
      button.title = `${displayName(name)} · ${clock(at)}`;
      button.addEventListener("click", () => this.open(id));
      if (isCurrent && this.playing) button.append(pauseIcon());
      const who = document.createElement("span");
      who.className = "note-source-name";
      if (color) who.style.setProperty("--speaker-name", color);
      who.textContent = `@${displayName(name).split(" ")[0]}`;
      const when = document.createElement("span");
      when.className = "note-source-time";
      when.textContent = clock(at);
      button.append(who, when);
      cite.append(button);
      meta.append(cite);
    }
    return meta;
  }

  ignoreEvent() {
    return true;
  }
}

const termMark = Decoration.mark({ tagName: "mark" });

const extraDecorations = EditorView.decorations.compute([extrasField], (state) => {
  const extras = state.field(extrasField);
  if (!extras) return Decoration.none;
  const ranges: Range<Decoration>[] = [];
  for (const { line, cites } of extras.cites) {
    const widget = new CitesWidget(cites, extras.current, extras.playing, extras.open);
    ranges.push(Decoration.widget({ widget, side: 1 }).range(state.doc.line(line).to));
  }
  // Search matches within one item, as the notes search does, so a phrase
  // never spans a heading, a list mark or two items.
  if (extras.pattern) {
    for (const text of extras.texts) {
      const line = state.doc.line(text.line);
      const from = line.from + text.from;
      for (const match of state.doc.sliceString(from, line.to).matchAll(extras.pattern)) {
        if (match[0]) ranges.push(termMark.range(from + match.index, from + match.index + match[0].length));
      }
    }
  }
  return Decoration.set(ranges, true);
});

/**
 * The summary Stenna wrote, shown read-only in the same Markdown live preview
 * as My notes, with links to the transcript lines each item is based on.
 */
export function SummaryView({ notes, speakers, terms, lineById, currentId, playing, openSource }: {
  notes: MeetingNotes;
  speakers: readonly Speaker[];
  terms: readonly Term[];
  lineById: ReadonlyMap<number, Line>;
  currentId: number | undefined;
  playing: boolean;
  openSource: (segment: number) => void;
}) {
  const host = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  const open = useRef(openSource);
  open.current = openSource;
  const { doc, items } = useMemo(() => summaryMarkdown(notes), [notes]);

  const extras = useMemo<Extras>(() => ({
    cites: items.flatMap(({ line, sources }) => {
      const cites = sources.map((id) => lineById.get(id)).filter((l): l is Line => l !== undefined)
        .sort((a, b) => a.at - b.at)
        .map(({ id, at, name, voice }) => ({ id, at, name, color: speakerNameColor(voice, speakers) }));
      return cites.length ? [{ line, cites }] : [];
    }),
    texts: items.map(({ line, textFrom }) => ({ line, from: textFrom })),
    current: currentId,
    playing,
    pattern: termPattern(terms),
    open: (segment) => open.current(segment),
  }), [items, lineById, speakers, currentId, playing, terms]);

  useLayoutEffect(() => {
    if (!host.current) return;
    const created = new EditorView({
      parent: host.current,
      state: EditorState.create({
        doc,
        extensions: [
          EditorState.readOnly.of(true),
          EditorView.editable.of(false),
          markdownLanguage,
          livePreviewExtension,
          EditorView.lineWrapping,
          extrasField,
          extraDecorations,
          EditorView.contentAttributes.of({ "aria-label": "Summary" }),
        ],
      }),
    });
    view.current = created;
    return () => {
      created.destroy();
      view.current = null;
    };
  }, [doc]);

  useLayoutEffect(() => {
    view.current?.dispatch({ effects: setExtras.of(extras) });
  }, [doc, extras]);

  return <div ref={host} className="note-box summary-view" />;
}
