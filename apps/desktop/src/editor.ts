import { basicSetup } from "codemirror";
import { syntaxTree } from "@codemirror/language";
import { markdown } from "@codemirror/lang-markdown";
import type { SyntaxNode } from "@lezer/common";
import {
  Compartment,
  EditorState,
  StateEffect,
  type Range,
  type Text,
} from "@codemirror/state";
import {
  Decoration,
  EditorView,
  ViewPlugin,
  type DecorationSet,
  type ViewUpdate,
} from "@codemirror/view";

export interface NoteEditorOptions {
  /** Called when the user clicks a wiki link. */
  onOpenLink: (target: string) => void;
  /** Whether `target` names a note that exists; controls the link style. */
  isResolved: (target: string) => boolean;
  /** Start in live preview rather than raw Markdown. */
  livePreview: boolean;
  spellcheck: boolean;
}

/// `[[Target]]`, `[[Target|label]]`, `[[Target#Heading]]`, `![[embed]]`.
const WIKI_RE = /!?\[\[([^\]\n]+)\]\]/g;
const refreshWikiLinksEffect = StateEffect.define<null>();

/** The note part of a wiki link: no label, no anchor, no `.md`. */
function parseTarget(inner: string): string {
  return inner.split("|")[0].split("#")[0].trim();
}

/** The wiki link spanning `pos`, if the click landed on one. */
function targetAt(doc: Text, pos: number): string | null {
  const line = doc.lineAt(pos);
  const re = new RegExp(WIKI_RE.source, "g");
  let match: RegExpExecArray | null;
  while ((match = re.exec(line.text))) {
    const start = line.from + match.index;
    const end = start + match[0].length;
    if (pos >= start && pos <= end) return parseTarget(match[1]);
  }
  return null;
}

/**
 * Styles wiki links in the visible range. Only the viewport is scanned, so a
 * 20 MB note does not pay for decorations it cannot show.
 */
function buildDecorations(
  view: EditorView,
  isResolved: (target: string) => boolean,
): DecorationSet {
  const ranges: Range<Decoration>[] = [];
  for (const { from, to } of view.visibleRanges) {
    const text = view.state.doc.sliceString(from, to);
    const re = new RegExp(WIKI_RE.source, "g");
    let match: RegExpExecArray | null;
    while ((match = re.exec(text))) {
      const target = parseTarget(match[1]);
      if (!target) continue;
      const resolved = isResolved(target);
      ranges.push(
        Decoration.mark({
          class: resolved ? "cm-wikilink" : "cm-wikilink-missing",
          attributes: {
            title: resolved
              ? `Open “${target}” · ⌥-click to edit`
              : `Create “${target}”`,
          },
        }).range(from + match.index, from + match.index + match[0].length),
      );
    }
  }
  return Decoration.set(ranges, true);
}

function wikiLinks(options: NoteEditorOptions) {
  return ViewPlugin.fromClass(
    class {
      decorations: DecorationSet;

      constructor(view: EditorView) {
        this.decorations = buildDecorations(view, options.isResolved);
      }

      update(update: ViewUpdate) {
        const forced = update.transactions.some((tr) =>
          tr.effects.some((effect) => effect.is(refreshWikiLinksEffect)),
        );
        if (update.docChanged || update.viewportChanged || forced) {
          this.decorations = buildDecorations(update.view, options.isResolved);
        }
      }
    },
    { decorations: (plugin) => plugin.decorations },
  );
}

/**
 * Plain click follows a link; ⌥-click falls through so the caret can be placed
 * inside it. Editing links is the less common action, and the decoration's
 * tooltip says so.
 */
function linkClicks(options: NoteEditorOptions) {
  return EditorView.domEventHandlers({
    mousedown(event, view) {
      if (event.button !== 0 || event.altKey) return false;
      const pos = view.posAtCoords({ x: event.clientX, y: event.clientY });
      if (pos === null) return false;
      const target = targetAt(view.state.doc, pos);
      if (!target) return false;
      event.preventDefault();
      options.onOpenLink(target);
      return true;
    },
  });
}

/// Nodes that are pure syntax and can disappear once the caret leaves the line.
const MARK_NODES = new Set([
  "EmphasisMark",
  "CodeMark",
  "StrikethroughMark",
  "HeaderMark",
  "QuoteMark",
  "LinkMark",
  "URL",
]);

/**
 * Live preview: the cursor's line stays raw Markdown; everywhere else the
 * syntax is hidden and the text is styled. Only visible ranges are parsed, and
 * only single-line inline nodes are touched, so a 20 MB note stays cheap.
 */
function buildLivePreview(view: EditorView): DecorationSet {
  const state = view.state;
  const ranges: Range<Decoration>[] = [];
  const activeLines = new Set<number>();
  for (const selection of state.selection.ranges) {
    const first = state.doc.lineAt(selection.from).number;
    const last = state.doc.lineAt(selection.to).number;
    for (let n = first; n <= last; n++) activeLines.add(n);
  }

  const hide = (from: number, to: number) => {
    if (to > from) ranges.push(Decoration.replace({}).range(from, to));
  };
  const lineClass = (pos: number, cls: string) => {
    const line = state.doc.lineAt(pos);
    ranges.push(Decoration.line({ class: cls }).range(line.from));
  };
  const hideMarkChildren = (node: SyntaxNode) => {
    for (let child = node.firstChild; child; child = child.nextSibling) {
      if (MARK_NODES.has(child.name)) hide(child.from, child.to);
    }
  };
  const singleLineInactive = (from: number, to: number): boolean => {
    const first = state.doc.lineAt(from).number;
    return state.doc.lineAt(to).number === first && !activeLines.has(first);
  };

  const tree = syntaxTree(state);
  for (const { from, to } of view.visibleRanges) {
    tree.iterate({
      from,
      to,
      enter: (node) => {
        const heading = /^ATXHeading([1-6])$/.exec(node.name);
        if (heading) {
          if (!singleLineInactive(node.from, node.to)) return false;
          lineClass(node.from, `cm-lp-h${heading[1]}`);
          const first = node.node.firstChild;
          if (first && first.name === "HeaderMark") {
            let end = first.to;
            if (state.doc.sliceString(end, end + 1) === " ") end += 1;
            hide(first.from, end);
          }
          return false;
        }

        switch (node.name) {
          case "StrongEmphasis":
          case "Emphasis":
          case "Strikethrough":
          case "InlineCode":
          case "Link": {
            if (!singleLineInactive(node.from, node.to)) return false;
            const cls =
              node.name === "StrongEmphasis"
                ? "cm-lp-strong"
                : node.name === "Emphasis"
                  ? "cm-lp-em"
                  : node.name === "Strikethrough"
                    ? "cm-lp-strike"
                    : node.name === "InlineCode"
                      ? "cm-lp-code"
                      : "cm-lp-link";
            ranges.push(Decoration.mark({ class: cls }).range(node.from, node.to));
            hideMarkChildren(node.node);
            return false;
          }
          case "FencedCode":
          case "CodeBlock": {
            const visibleFirst = state.doc.lineAt(from).number;
            const first = Math.max(state.doc.lineAt(node.from).number, visibleFirst);
            const last = Math.min(
              state.doc.lineAt(node.to).number,
              state.doc.lineAt(to).number,
            );
            for (let n = first; n <= last; n++) {
              ranges.push(
                Decoration.line({ class: "cm-lp-codeblock" }).range(
                  state.doc.line(n).from,
                ),
              );
            }
            return false;
          }
          case "Blockquote": {
            const first = state.doc.lineAt(node.from).number;
            const last = state.doc.lineAt(node.to).number;
            let anyActive = false;
            for (let n = first; n <= last; n++) anyActive ||= activeLines.has(n);
            if (anyActive) return false;
            for (let n = first; n <= last; n++) {
              ranges.push(
                Decoration.line({ class: "cm-lp-quote" }).range(
                  state.doc.line(n).from,
                ),
              );
            }
            hideMarkChildren(node.node);
            return false;
          }
          default:
            return undefined;
        }
      },
    });
  }

  // Wiki links are not part of the Markdown syntax tree. Outside the cursor
  // line, show the label (or target) without the brackets.
  const seen = new Set<number>();
  for (const { from, to } of view.visibleRanges) {
    let pos = from;
    while (pos <= to) {
      const line = state.doc.lineAt(pos);
      if (!activeLines.has(line.number)) {
        const re = new RegExp(WIKI_RE.source, "g");
        let match: RegExpExecArray | null;
        while ((match = re.exec(line.text))) {
          const start = line.from + match.index;
          if (seen.has(start)) continue;
          seen.add(start);
          const prefix = match[0].startsWith("!") ? 1 : 0;
          const pipe = match[1].indexOf("|");
          hide(start, start + prefix + 2 + (pipe >= 0 ? pipe + 1 : 0));
          hide(start + match[0].length - 2, start + match[0].length);
        }
      }
      if (line.to + 1 <= pos) break;
      pos = line.to + 1;
    }
  }

  return Decoration.set(ranges, true);
}

function livePreviewPlugin() {
  return ViewPlugin.fromClass(
    class {
      decorations: DecorationSet;

      constructor(view: EditorView) {
        this.decorations = buildLivePreview(view);
      }

      update(update: ViewUpdate) {
        if (update.docChanged || update.viewportChanged || update.selectionSet) {
          this.decorations = buildLivePreview(update.view);
        }
      }
    },
    { decorations: (plugin) => plugin.decorations },
  );
}

const helioTheme = EditorView.theme(
  {
    "&": {
      height: "100%",
      backgroundColor: "transparent",
      color: "var(--fg)",
    },
    ".cm-scroller": {
      fontFamily: "var(--font-text)",
      fontSize: "var(--editor-size, 15.5px)",
      lineHeight: "1.75",
      overflow: "auto",
    },
    ".cm-content": {
      padding: "26px 44px 45vh",
      maxWidth: "var(--editor-width, 860px)",
      margin: "0 auto",
      caretColor: "var(--accent)",
    },
    ".cm-line": { padding: "0" },
    ".cm-gutters": {
      display: "var(--gutters-display, none)",
      background: "transparent",
      border: "none",
      color: "var(--muted)",
    },
    ".cm-activeLine": { backgroundColor: "transparent" },
    "&.cm-focused": { outline: "none" },
    ".cm-cursor": { borderLeftColor: "var(--accent)", borderLeftWidth: "2px" },
    ".cm-selectionBackground, &.cm-focused .cm-selectionBackground, ::selection": {
      backgroundColor: "var(--selection) !important",
    },
    ".cm-panels": {
      backgroundColor: "var(--bg-elev)",
      color: "var(--fg)",
      borderColor: "var(--border)",
    },
    ".cm-searchMatch": { backgroundColor: "var(--accent-soft)" },
    ".cm-searchMatch.cm-searchMatch-selected": { backgroundColor: "var(--selection)" },
    ".cm-lp-h1": { fontSize: "1.75em", fontWeight: "700", lineHeight: "1.3" },
    ".cm-lp-h2": { fontSize: "1.45em", fontWeight: "700", lineHeight: "1.3" },
    ".cm-lp-h3": { fontSize: "1.22em", fontWeight: "700" },
    ".cm-lp-h4": { fontSize: "1.08em", fontWeight: "700" },
    ".cm-lp-h5": { fontSize: "1.02em", fontWeight: "700" },
    ".cm-lp-h6": { fontSize: "0.98em", fontWeight: "700", color: "var(--muted)" },
    ".cm-lp-strong": { fontWeight: "700" },
    ".cm-lp-em": { fontStyle: "italic" },
    ".cm-lp-strike": { textDecoration: "line-through", color: "var(--muted)" },
    ".cm-lp-code": {
      fontFamily: "var(--font-mono)",
      fontSize: "0.9em",
      backgroundColor: "var(--bg-elev)",
      borderRadius: "4px",
      padding: "1px 4px",
    },
    ".cm-lp-link": { color: "var(--accent)" },
    ".cm-lp-codeblock": {
      fontFamily: "var(--font-mono)",
      fontSize: "0.92em",
      backgroundColor: "var(--bg-elev)",
    },
    ".cm-lp-quote": {
      borderLeft: "3px solid var(--border)",
      paddingLeft: "16px",
      color: "var(--fg-dim)",
    },
    ".cm-wikilink": {
      color: "var(--accent)",
      cursor: "pointer",
      textDecoration: "underline",
      textDecorationStyle: "dotted",
      textDecorationColor: "var(--accent)",
      textUnderlineOffset: "3px",
    },
    ".cm-wikilink:hover": {
      backgroundColor: "var(--accent-soft)",
      borderRadius: "3px",
    },
    ".cm-wikilink-missing": {
      color: "var(--muted)",
      cursor: "pointer",
      textDecoration: "underline",
      textDecorationStyle: "dashed",
      textUnderlineOffset: "3px",
    },
    ".cm-wikilink-missing:hover": {
      backgroundColor: "var(--bg-hover)",
      borderRadius: "3px",
    },
    ".tok-heading": { fontWeight: "700", color: "var(--fg)" },
    ".tok-heading1": { fontSize: "1.5em" },
    ".tok-heading2": { fontSize: "1.28em" },
    ".tok-heading3": { fontSize: "1.14em" },
    ".tok-strong": { fontWeight: "700", color: "var(--fg)" },
    ".tok-emphasis": { fontStyle: "italic" },
    ".tok-link, .tok-url": { color: "var(--accent)" },
    ".tok-string, .tok-string2": { color: "var(--ok)" },
    ".tok-comment, .tok-meta": { color: "var(--muted)" },
    ".tok-keyword, .tok-typeName": { color: "var(--accent-2)" },
  },
  { dark: true },
);

export class NoteEditor {
  readonly view: EditorView;
  private suppress = false;
  private readOnly = new Compartment();
  private livePreview = new Compartment();
  private spellcheck = new Compartment();

  constructor(parent: HTMLElement, onChange: () => void, options: NoteEditorOptions) {
    this.view = new EditorView({
      parent,
      state: EditorState.create({
        doc: "",
        extensions: [
          basicSetup,
          markdown(),
          this.readOnly.of(EditorState.readOnly.of(false)),
          this.livePreview.of(options.livePreview ? livePreviewPlugin() : []),
          this.spellcheck.of(
            EditorView.contentAttributes.of({
              spellcheck: options.spellcheck ? "true" : "false",
            }),
          ),
          EditorView.lineWrapping,
          helioTheme,
          wikiLinks(options),
          linkClicks(options),
          EditorView.updateListener.of((update) => {
            if (update.docChanged && !this.suppress) onChange();
          }),
        ],
      }),
    });
  }

  get value(): string {
    return this.view.state.doc.toString();
  }

  setValue(text: string): void {
    this.suppress = true;
    this.view.dispatch({
      changes: { from: 0, to: this.view.state.doc.length, insert: text },
    });
    this.suppress = false;
  }

  setSpellcheck(enabled: boolean): void {
    this.view.dispatch({
      effects: this.spellcheck.reconfigure(
        EditorView.contentAttributes.of({
          spellcheck: enabled ? "true" : "false",
        }),
      ),
    });
  }

  setLivePreview(enabled: boolean): void {
    this.view.dispatch({
      effects: this.livePreview.reconfigure(enabled ? livePreviewPlugin() : []),
    });
  }

  /** Recomputes link styling after notes are created, renamed or deleted. */
  refreshWikiLinks(): void {
    this.view.dispatch({ effects: refreshWikiLinksEffect.of(null) });
  }

  /** Used for notes too large to render until block rendering exists. */
  setReadOnly(value: boolean): void {
    this.view.dispatch({
      effects: this.readOnly.reconfigure(EditorState.readOnly.of(value)),
    });
  }

  focus(): void {
    this.view.focus();
  }

  /** Moves the caret to a 1-based line and scrolls it into view. */
  gotoLine(line: number): void {
    const target = Math.min(Math.max(1, line), this.view.state.doc.lines);
    const from = this.view.state.doc.line(target).from;
    this.view.dispatch({ selection: { anchor: from }, scrollIntoView: true });
    this.view.focus();
  }

  /** Puts the caret at the end of the document, ready to keep writing. */
  focusEnd(): void {
    const end = this.view.state.doc.length;
    this.view.dispatch({ selection: { anchor: end }, scrollIntoView: true });
    this.view.focus();
  }

  destroy(): void {
    this.view.destroy();
  }
}
