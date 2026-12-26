import { autocompletion, type CompletionContext, type CompletionResult } from "@codemirror/autocomplete";
import { markdown } from "@codemirror/lang-markdown";
import { HighlightStyle, syntaxHighlighting, syntaxTree } from "@codemirror/language";
import { Annotation, Facet, type EditorState, type Range } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, ViewPlugin, type ViewUpdate, WidgetType } from "@codemirror/view";
import { tags } from "@lezer/highlight";
import { GFM, type MarkdownConfig } from "@lezer/markdown";
import type { SyntaxNode } from "@lezer/common";
import { linkClick } from "./text";

const HighlightDelim = { resolve: "Highlight", mark: "HighlightMark" };

/** Obsidian-style `==highlight==` inline syntax for Lezer's Markdown parser. */
const ObsidianHighlight: MarkdownConfig = {
  defineNodes: ["Highlight", "HighlightMark"],
  parseInline: [{
    name: "Highlight",
    parse(cx, next, pos) {
      if (next !== 61 /* '=' */ || cx.char(pos + 1) !== 61 || cx.char(pos + 2) === 61) return -1;
      return cx.addDelimiter(HighlightDelim, pos, pos + 2, true, true);
    },
    after: "Emphasis",
  }],
};

export const markdownLanguage = markdown({
  extensions: [GFM, ObsidianHighlight],
});

/** Subtle syntax highlighting used in Source Mode so raw Markdown stays scannable. */
const sourceHighlightStyle = HighlightStyle.define([
  { tag: tags.heading1, class: "cm-md-h1" },
  { tag: tags.heading2, class: "cm-md-h2" },
  { tag: tags.heading3, class: "cm-md-h3" },
  { tag: tags.heading4, class: "cm-md-h4" },
  { tag: tags.heading5, class: "cm-md-h5" },
  { tag: tags.heading6, class: "cm-md-h6" },
  { tag: tags.strong, class: "cm-md-strong" },
  { tag: tags.emphasis, class: "cm-md-em" },
  { tag: tags.strikethrough, class: "cm-md-strike" },
  { tag: tags.monospace, class: "cm-md-code" },
  { tag: tags.link, class: "cm-md-link" },
  { tag: tags.url, class: "cm-md-url" },
  { tag: tags.processingInstruction, class: "cm-md-mark" },
  { tag: tags.contentSeparator, class: "cm-md-mark" },
  { tag: tags.quote, class: "cm-md-quote-text" },
]);

export const sourceModeExtension = [
  syntaxHighlighting(sourceHighlightStyle),
  EditorView.editorAttributes.of({ class: "cm-source-mode" }),
];

class BulletWidget extends WidgetType {
  toDOM() {
    const span = document.createElement("span");
    span.className = "cm-md-bullet";
    span.setAttribute("aria-hidden", "true");
    span.textContent = "•";
    return span;
  }

  ignoreEvent() {
    return false;
  }
}

export type MentionPerson = {
  name: string;
  detail?: string;
  color?: string;
  open?: () => void;
};

export const mentionPeopleFacet = Facet.define<readonly MentionPerson[], readonly MentionPerson[]>({
  combine: (values) => values.at(-1) ?? [],
});

function escapeRegExp(text: string): string {
  return text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function personCompletionSource(context: CompletionContext): CompletionResult | null {
  const people = context.state.facet(mentionPeopleFacet);
  if (people.length === 0) return null;

  const line = context.state.doc.lineAt(context.pos);
  const before = line.text.slice(0, context.pos - line.from);
  const match = before.match(/(?:^|[\s(\["'-])(@([^\s@]*(?:\s[^\s@]*){0,2}))$/);
  if (!match) return null;

  const from = context.pos - match[1].length;
  return {
    from,
    validFor: /^@[^\s@]*(?:\s[^\s@]*){0,2}$/,
    options: people.map((person) => ({
      label: `@${person.name}`,
      displayLabel: person.name,
      detail: person.detail,
      apply(view, _completion, start, end) {
        const nextChar = view.state.doc.sliceString(end, end + 1);
        const needsSpace = nextChar === "" || !/^[\s.,;:!?)}\]]/.test(nextChar);
        const insert = `@${person.name}${needsSpace ? " " : ""}`;
        view.dispatch({
          changes: { from: start, to: end, insert },
          selection: { anchor: start + insert.length },
        });
      },
    })),
  };
}

export const personMentionCompletion = autocompletion({
  override: [personCompletionSource],
  activateOnTyping: true,
  icons: false,
  closeOnBlur: true,
});

export const checkboxToggle = Annotation.define<boolean>();

class CheckboxWidget extends WidgetType {
  constructor(
    readonly checked: boolean,
    readonly from: number,
    readonly to: number,
  ) {
    super();
  }

  eq(other: CheckboxWidget) {
    return this.checked === other.checked && this.from === other.from && this.to === other.to;
  }

  toDOM(view: EditorView) {
    const input = document.createElement("input");
    input.type = "checkbox";
    input.className = "cm-md-checkbox";
    input.checked = this.checked;
    // A read-only view, such as the summary, shows tasks without ticking them.
    input.disabled = view.state.readOnly;
    input.setAttribute("aria-label", this.checked ? "Mark task incomplete" : "Mark task complete");
    input.addEventListener("mousedown", (event) => {
      // Toggle directly without moving the editor cursor onto the raw `- [ ]` syntax.
      event.preventDefault();
      event.stopPropagation();
    });
    input.addEventListener("click", (event) => {
      event.preventDefault();
      event.stopPropagation();
      if (view.state.readOnly) return;
      const next = this.checked ? "[ ]" : "[x]";
      view.dispatch({
        changes: { from: this.from, to: this.to, insert: next },
        annotations: checkboxToggle.of(true),
      });
    });
    return input;
  }

  ignoreEvent(event: Event) {
    return event.type === "mousedown" || event.type === "click";
  }
}

class HorizontalRuleWidget extends WidgetType {
  toDOM() {
    const hr = document.createElement("hr");
    hr.className = "cm-md-hr";
    return hr;
  }

  ignoreEvent() {
    return false;
  }
}

const hideDeco = Decoration.replace({});
const markDeco = Decoration.mark({ class: "cm-md-mark" });
const strongDeco = Decoration.mark({ class: "cm-md-strong" });
const emDeco = Decoration.mark({ class: "cm-md-em" });
const strikeDeco = Decoration.mark({ class: "cm-md-strike" });
const codeDeco = Decoration.mark({ class: "cm-md-code" });
const highlightDeco = Decoration.mark({ class: "cm-md-highlight" });
const urlDeco = Decoration.mark({ class: "cm-md-url" });
const listMarkDeco = Decoration.mark({ class: "cm-md-list-mark" });
const taskDoneDeco = Decoration.mark({ class: "cm-md-task-done" });
const quoteLineDeco = Decoration.line({ class: "cm-md-quote" });
const codeBlockLineDeco = Decoration.line({ class: "cm-md-codeblock" });
const codeBlockStartDeco = Decoration.line({ class: "cm-md-codeblock cm-md-codeblock-start" });
const codeBlockEndDeco = Decoration.line({ class: "cm-md-codeblock cm-md-codeblock-end" });
const fenceCollapsedDeco = Decoration.line({ class: "cm-md-fence-collapsed" });

const headingLineDecos: Record<string, Decoration> = {
  ATXHeading1: Decoration.line({ class: "cm-md-h1" }),
  ATXHeading2: Decoration.line({ class: "cm-md-h2" }),
  ATXHeading3: Decoration.line({ class: "cm-md-h3" }),
  ATXHeading4: Decoration.line({ class: "cm-md-h4" }),
  ATXHeading5: Decoration.line({ class: "cm-md-h5" }),
  ATXHeading6: Decoration.line({ class: "cm-md-h6" }),
};

/** True when the editor is focused and any selection range overlaps `[from, to]`. */
function selectionOverlaps(state: EditorState, hasFocus: boolean, from: number, to: number): boolean {
  if (!hasFocus) return false;
  for (const range of state.selection.ranges) {
    if (range.from <= to && range.to >= from) return true;
  }
  return false;
}

/** True when the editor is focused and any selection range touches the line(s) covering `[from, to]`. */
function selectionOnLines(state: EditorState, hasFocus: boolean, from: number, to: number): boolean {
  if (!hasFocus) return false;
  const startLine = state.doc.lineAt(from).number;
  const endLine = state.doc.lineAt(to).number;
  for (const range of state.selection.ranges) {
    const rStart = state.doc.lineAt(range.from).number;
    const rEnd = state.doc.lineAt(range.to).number;
    if (rStart <= endLine && rEnd >= startLine) return true;
  }
  return false;
}

function sameLine(state: EditorState, from: number, to: number): boolean {
  return from < to && state.doc.lineAt(from).number === state.doc.lineAt(to).number;
}

function findTaskMarker(listItem: SyntaxNode): SyntaxNode | null {
  const task = listItem.getChild("Task");
  if (!task) return null;
  return task.getChild("TaskMarker");
}

function decorateInlineMarks(
  node: SyntaxNode,
  markName: string,
  contentDeco: Decoration,
  state: EditorState,
  hasFocus: boolean,
  decos: Range<Decoration>[],
) {
  const revealed = selectionOverlaps(state, hasFocus, node.from, node.to);
  const marks: SyntaxNode[] = [];
  for (let child = node.firstChild; child; child = child.nextSibling) {
    if (child.name === markName) marks.push(child);
  }
  if (marks.length === 0) return;

  const contentFrom = marks[0].to;
  const contentTo = marks.length > 1 ? marks[marks.length - 1].from : node.to;
  if (contentFrom < contentTo) {
    decos.push(contentDeco.range(contentFrom, contentTo));
  }

  for (const mark of marks) {
    if (mark.from >= mark.to) continue;
    if (revealed || !sameLine(state, mark.from, mark.to)) {
      decos.push(markDeco.range(mark.from, mark.to));
    } else {
      decos.push(hideDeco.range(mark.from, mark.to));
    }
  }
}

function buildDecorations(view: EditorView): DecorationSet {
  const { state, hasFocus } = view;
  const decos: Range<Decoration>[] = [];
  const excludedForMentions: Array<{ from: number; to: number }> = [];
  const tree = syntaxTree(state);

  for (const { from, to } of view.visibleRanges) {
    tree.iterate({
      from,
      to,
      enter(ref) {
        const { name } = ref;
        const node = ref.node;

        if (name === "InlineCode" || name === "FencedCode" || name === "Link" || name === "Autolink") {
          excludedForMentions.push({ from: node.from, to: node.to });
        }

        const headingDeco = headingLineDecos[name];
        if (headingDeco) {
          const line = state.doc.lineAt(node.from);
          decos.push(headingDeco.range(line.from));
          const onLine = selectionOnLines(state, hasFocus, line.from, line.to);
          const marks: SyntaxNode[] = [];
          for (let child = node.firstChild; child; child = child.nextSibling) {
            if (child.name === "HeaderMark") marks.push(child);
          }
          marks.forEach((headerMark, index) => {
            const isClosing = index > 0;
            const hideFrom = isClosing && state.doc.sliceString(headerMark.from - 1, headerMark.from) === " "
              ? headerMark.from - 1
              : headerMark.from;
            const hideTo = !isClosing && state.doc.sliceString(headerMark.to, headerMark.to + 1) === " "
              ? headerMark.to + 1
              : headerMark.to;
            if (onLine) {
              decos.push(markDeco.range(hideFrom, hideTo));
            } else if (sameLine(state, hideFrom, hideTo)) {
              decos.push(hideDeco.range(hideFrom, hideTo));
            }
          });
          return;
        }

        // `\*` shows as `*`: the backslash is a mark like the others.
        if (name === "Escape") {
          const revealed = selectionOverlaps(state, hasFocus, node.from, node.to);
          decos.push((revealed ? markDeco : hideDeco).range(node.from, node.from + 1));
          return;
        }

        if (name === "StrongEmphasis") {
          decorateInlineMarks(node, "EmphasisMark", strongDeco, state, hasFocus, decos);
          return;
        }

        if (name === "Emphasis") {
          decorateInlineMarks(node, "EmphasisMark", emDeco, state, hasFocus, decos);
          return;
        }

        if (name === "Strikethrough") {
          decorateInlineMarks(node, "StrikethroughMark", strikeDeco, state, hasFocus, decos);
          return;
        }

        if (name === "Highlight") {
          decorateInlineMarks(node, "HighlightMark", highlightDeco, state, hasFocus, decos);
          return;
        }

        if (name === "InlineCode") {
          decorateInlineMarks(node, "CodeMark", codeDeco, state, hasFocus, decos);
          return;
        }

        if (name === "Link") {
          const revealed = selectionOverlaps(state, hasFocus, node.from, node.to);
          const urlNode = node.getChild("URL");
          const url = urlNode ? state.doc.sliceString(urlNode.from, urlNode.to) : "";
          const marks: SyntaxNode[] = [];
          for (let child = node.firstChild; child; child = child.nextSibling) {
            if (child.name === "LinkMark") marks.push(child);
          }
          // Standard inline link: `[` (0), `]` (1), `(` (2), `)` (3)
          if (marks.length >= 2) {
            const openBracket = marks[0];
            const closeBracket = marks[1];
            const labelFrom = openBracket.to;
            const labelTo = closeBracket.from;
            if (labelFrom < labelTo) {
              decos.push(Decoration.mark({
                class: "cm-md-link",
                attributes: url ? { "data-href": url, title: `${url} (${linkClick} to open)` } : undefined,
              }).range(labelFrom, labelTo));
            }
            if (revealed) {
              for (const m of marks) {
                if (m.from < m.to) decos.push(markDeco.range(m.from, m.to));
              }
              if (urlNode && urlNode.from < urlNode.to) {
                decos.push(urlDeco.range(urlNode.from, urlNode.to));
              }
            } else {
              if (sameLine(state, openBracket.from, openBracket.to)) {
                decos.push(hideDeco.range(openBracket.from, openBracket.to));
              }
              if (sameLine(state, closeBracket.from, node.to)) {
                decos.push(hideDeco.range(closeBracket.from, node.to));
              }
            }
          }
          return;
        }

        if (name === "Autolink") {
          const revealed = selectionOverlaps(state, hasFocus, node.from, node.to);
          const urlNode = node.getChild("URL");
          const raw = state.doc.sliceString(node.from, node.to);
          const hasAngles = raw.startsWith("<") && raw.endsWith(">") && raw.length > 2;
          const urlFrom = urlNode ? urlNode.from : (hasAngles ? node.from + 1 : node.from);
          const urlTo = urlNode ? urlNode.to : (hasAngles ? node.to - 1 : node.to);
          const url = state.doc.sliceString(urlFrom, urlTo);
          const href = !/^[a-z][a-z0-9+.-]*:/i.test(url) && url.includes("@") ? `mailto:${url}` : url;
          if (urlFrom < urlTo) {
            decos.push(Decoration.mark({
              class: "cm-md-link",
              attributes: { "data-href": href, title: `${url} (${linkClick} to open)` },
            }).range(urlFrom, urlTo));
          }
          if (hasAngles) {
            if (revealed) {
              decos.push(markDeco.range(node.from, urlFrom));
              decos.push(markDeco.range(urlTo, node.to));
            } else {
              if (sameLine(state, node.from, urlFrom)) decos.push(hideDeco.range(node.from, urlFrom));
              if (sameLine(state, urlTo, node.to)) decos.push(hideDeco.range(urlTo, node.to));
            }
          }
          return;
        }

        if (name === "Blockquote") {
          const startLine = state.doc.lineAt(node.from).number;
          const endLine = state.doc.lineAt(node.to).number;
          for (let n = startLine; n <= endLine; n++) {
            const line = state.doc.line(n);
            decos.push(quoteLineDeco.range(line.from));
          }
          return;
        }

        if (name === "QuoteMark") {
          const line = state.doc.lineAt(node.from);
          const after = node.to;
          const hideTo = state.doc.sliceString(after, after + 1) === " " ? after + 1 : after;
          if (selectionOnLines(state, hasFocus, line.from, line.to)) {
            decos.push(markDeco.range(node.from, hideTo));
          } else if (sameLine(state, node.from, hideTo)) {
            decos.push(hideDeco.range(node.from, hideTo));
          }
          return;
        }

        if (name === "HorizontalRule") {
          const line = state.doc.lineAt(node.from);
          if (selectionOnLines(state, hasFocus, line.from, line.to)) {
            decos.push(markDeco.range(node.from, node.to));
          } else if (sameLine(state, node.from, node.to)) {
            decos.push(Decoration.replace({ widget: new HorizontalRuleWidget() }).range(node.from, node.to));
          }
          return;
        }

        if (name === "ListItem") {
          const listMark = node.getChild("ListMark");
          if (!listMark) return;
          const line = state.doc.lineAt(listMark.from);
          const onLine = selectionOnLines(state, hasFocus, line.from, line.to);
          const taskMarker = findTaskMarker(node);

          if (taskMarker && sameLine(state, listMark.from, taskMarker.to)) {
            const markerText = state.doc.sliceString(taskMarker.from, taskMarker.to);
            const checked = markerText.toLowerCase() === "[x]";
            if (onLine) {
              decos.push(markDeco.range(listMark.from, taskMarker.to));
            } else {
              decos.push(Decoration.replace({
                widget: new CheckboxWidget(checked, taskMarker.from, taskMarker.to),
              }).range(listMark.from, taskMarker.to));
            }
            if (checked) {
              const textFrom = state.doc.sliceString(taskMarker.to, taskMarker.to + 1) === " "
                ? taskMarker.to + 1
                : taskMarker.to;
              if (textFrom < line.to) {
                decos.push(taskDoneDeco.range(textFrom, line.to));
              }
            }
            return;
          }

          const rawMark = state.doc.sliceString(listMark.from, listMark.to);
          if (rawMark === "-" || rawMark === "*" || rawMark === "+") {
            if (onLine) {
              decos.push(markDeco.range(listMark.from, listMark.to));
            } else if (sameLine(state, listMark.from, listMark.to)) {
              decos.push(Decoration.replace({ widget: new BulletWidget() }).range(listMark.from, listMark.to));
            }
          } else {
            decos.push(listMarkDeco.range(listMark.from, listMark.to));
          }
          return;
        }

        if (name === "FencedCode") {
          const startLine = state.doc.lineAt(node.from).number;
          const endLine = state.doc.lineAt(node.to).number;
          const inside = selectionOverlaps(state, hasFocus, node.from, node.to);
          const fenceLines = new Set<number>();
          const fenceNodes: SyntaxNode[] = [];
          for (let child = node.firstChild; child; child = child.nextSibling) {
            if (child.name === "CodeMark" || child.name === "CodeInfo") {
              fenceNodes.push(child);
              if (child.name === "CodeMark") {
                fenceLines.add(state.doc.lineAt(child.from).number);
              }
            }
          }
          const visibleLines: number[] = [];
          for (let n = startLine; n <= endLine; n++) {
            const line = state.doc.line(n);
            const standaloneFence = fenceLines.has(n) && /^\s*(?:`{3,}|~{3,})/.test(line.text);
            if (!inside && standaloneFence && startLine < endLine) {
              decos.push(fenceCollapsedDeco.range(line.from));
            } else {
              visibleLines.push(n);
            }
          }
          const firstVisible = visibleLines[0];
          const lastVisible = visibleLines[visibleLines.length - 1];
          for (const n of visibleLines) {
            const line = state.doc.line(n);
            const deco = n === firstVisible && n === lastVisible
              ? Decoration.line({ class: "cm-md-codeblock cm-md-codeblock-start cm-md-codeblock-end" })
              : n === firstVisible
                ? codeBlockStartDeco
                : n === lastVisible
                  ? codeBlockEndDeco
                  : codeBlockLineDeco;
            decos.push(deco.range(line.from));
          }
          for (const child of fenceNodes) {
            if (child.from >= child.to) continue;
            if (inside || !sameLine(state, child.from, child.to)) {
              decos.push(markDeco.range(child.from, child.to));
            } else {
              decos.push(hideDeco.range(child.from, child.to));
            }
          }
          return;
        }
      },
    });
  }

  const people = state.facet(mentionPeopleFacet);
  if (people.length > 0) {
    const byLowerName = new Map<string, MentionPerson>();
    const names: string[] = [];
    for (const person of [...people].sort((a, b) => b.name.length - a.name.length)) {
      const key = person.name.toLowerCase();
      if (!person.name || byLowerName.has(key)) continue;
      byLowerName.set(key, person);
      names.push(escapeRegExp(person.name));
    }
    if (names.length > 0) {
      const mentionRe = new RegExp(`(^|[\\s(\\[\\"'-])@(${names.join("|")})(?=$|[\\s.,;:!?)\\}\\]]|['"-])`, "gi");
      const inExcluded = (start: number, end: number) =>
        excludedForMentions.some((r) => start < r.to && end > r.from);

      for (const { from, to } of view.visibleRanges) {
        const startLine = state.doc.lineAt(from).number;
        const endLine = state.doc.lineAt(to).number;
        for (let n = startLine; n <= endLine; n++) {
          const line = state.doc.line(n);
          mentionRe.lastIndex = 0;
          for (let m = mentionRe.exec(line.text); m !== null; m = mentionRe.exec(line.text)) {
            const prefixLen = m[1].length;
            const mentionFrom = line.from + m.index + prefixLen;
            const mentionTo = mentionFrom + 1 + m[2].length;
            if (inExcluded(mentionFrom, mentionTo)) continue;
            const person = byLowerName.get(m[2].toLowerCase());
            if (!person) continue;
            if (selectionOverlaps(state, hasFocus, mentionFrom, mentionTo)) {
              decos.push(markDeco.range(mentionFrom, mentionFrom + 1));
            } else {
              const attrs: Record<string, string> = {
                "data-person": person.name,
                title: person.open ? `Open ${person.name} (${linkClick})` : person.name,
              };
              if (person.color) attrs.style = `--speaker-name: ${person.color}`;
              decos.push(Decoration.mark({ class: "cm-md-mention", attributes: attrs }).range(mentionFrom, mentionTo));
            }
          }
        }
      }
    }
  }

  return Decoration.set(decos, true);
}

const livePreviewPlugin = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet;
    constructor(view: EditorView) {
      this.decorations = buildDecorations(view);
    }
    update(update: ViewUpdate) {
      if (
        update.docChanged
        || update.selectionSet
        || update.viewportChanged
        || update.focusChanged
        || syntaxTree(update.startState) !== syntaxTree(update.state)
        || update.startState.facet(mentionPeopleFacet) !== update.state.facet(mentionPeopleFacet)
      ) {
        this.decorations = buildDecorations(update.view);
      }
    }
  },
  {
    decorations: (plugin) => plugin.decorations,
  },
);

const linkClickHandler = EditorView.domEventHandlers({
  mousedown(event, view) {
    if (event.button !== 0 || !(event.ctrlKey || event.metaKey)) return false;
    const target = event.target instanceof HTMLElement ? event.target : null;
    const mentionEl = target?.closest<HTMLElement>("[data-person]");
    if (mentionEl?.dataset.person) {
      const person = view.state.facet(mentionPeopleFacet).find((p) => p.name === mentionEl.dataset.person);
      if (person?.open) {
        event.preventDefault();
        person.open();
        return true;
      }
    }
    const linkEl = target?.closest<HTMLElement>("[data-href]");
    const href = linkEl?.dataset.href;
    if (!href || !/^(?:https?:|mailto:)/i.test(href)) return false;
    event.preventDefault();
    window.open(href, "_blank", "noopener,noreferrer");
    return true;
  },
});

export const livePreviewExtension = [
  livePreviewPlugin,
  linkClickHandler,
  EditorView.editorAttributes.of({ class: "cm-live-preview" }),
];
