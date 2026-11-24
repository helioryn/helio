import { basicSetup } from "codemirror";
import { markdown } from "@codemirror/lang-markdown";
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

const helioTheme = EditorView.theme(
  {
    "&": {
      height: "100%",
      backgroundColor: "transparent",
      color: "var(--fg)",
    },
    ".cm-scroller": {
      fontFamily: "var(--font-text)",
      fontSize: "15.5px",
      lineHeight: "1.75",
      overflow: "auto",
    },
    ".cm-content": {
      padding: "26px 44px 45vh",
      maxWidth: "860px",
      margin: "0 auto",
      caretColor: "var(--accent)",
    },
    ".cm-line": { padding: "0" },
    ".cm-gutters": { display: "none" },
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

  constructor(parent: HTMLElement, onChange: () => void, options: NoteEditorOptions) {
    this.view = new EditorView({
      parent,
      state: EditorState.create({
        doc: "",
        extensions: [
          basicSetup,
          markdown(),
          this.readOnly.of(EditorState.readOnly.of(false)),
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
