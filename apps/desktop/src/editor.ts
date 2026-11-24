import { basicSetup } from "codemirror";
import { markdown } from "@codemirror/lang-markdown";
import { Compartment, EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";

/**
 * The Markdown source editor. Deliberately thin: CodeMirror owns the document
 * while a note is open, Helio owns the disk and the index.
 *
 * Highlighting follows the app's CSS variables, so light and dark mode come
 * from the stylesheet rather than a second theme definition.
 */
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

  constructor(parent: HTMLElement, onChange: () => void) {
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
