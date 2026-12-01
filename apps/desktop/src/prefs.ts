// Application preferences. Small enough to live in localStorage today; the
// shape is deliberately plain so it can move to a settings.json later without
// touching the UI.

export type Theme = "system" | "light" | "dark";
export type FontChoice = "serif" | "sans" | "mono";

export interface Prefs {
  theme: Theme;
  font: FontChoice;
  fontSize: number;
  lineWidth: number;
  /** Autosave delay in milliseconds. */
  autosave: number;
  spellcheck: boolean;
  lineNumbers: boolean;
  /** Folder for new notes; "" means the compendium root. */
  newNoteFolder: string;
  /** Shared folder used by the manual sync. "" means not configured. */
  syncFolder: string;
  restoreLast: boolean;
  /** Check the signed release feed after launch. */
  autoUpdate: boolean;
}

export const DEFAULT_PREFS: Prefs = {
  theme: "system",
  font: "serif",
  fontSize: 15.5,
  lineWidth: 860,
  autosave: 500,
  spellcheck: true,
  lineNumbers: false,
  newNoteFolder: "Inbox",
  syncFolder: "",
  restoreLast: true,
  autoUpdate: true,
};

const KEY = "helio:prefs";

const FONTS: Record<FontChoice, string> = {
  serif: 'ui-serif, "New York", "Iowan Old Style", Georgia, serif',
  sans: '-apple-system, BlinkMacSystemFont, "SF Pro Text", "Segoe UI", system-ui, sans-serif',
  mono: 'ui-monospace, "SF Mono", Menlo, monospace',
};

export function loadPrefs(): Prefs {
  try {
    const raw = localStorage.getItem(KEY);
    const parsed: unknown = raw ? JSON.parse(raw) : {};
    if (!parsed || typeof parsed !== "object") return { ...DEFAULT_PREFS };
    const value = parsed as Partial<Prefs>;
    const theme: Theme =
      value.theme === "light" || value.theme === "dark" ? value.theme : "system";
    const font: FontChoice =
      value.font === "sans" || value.font === "mono" ? value.font : "serif";
    return {
      theme,
      font,
      fontSize: numberIn(value.fontSize, 13, 22, DEFAULT_PREFS.fontSize),
      lineWidth: numberIn(value.lineWidth, 520, 1200, DEFAULT_PREFS.lineWidth),
      autosave: numberIn(value.autosave, 150, 2000, DEFAULT_PREFS.autosave),
      spellcheck:
        typeof value.spellcheck === "boolean"
          ? value.spellcheck
          : DEFAULT_PREFS.spellcheck,
      lineNumbers:
        typeof value.lineNumbers === "boolean"
          ? value.lineNumbers
          : DEFAULT_PREFS.lineNumbers,
      newNoteFolder:
        typeof value.newNoteFolder === "string"
          ? value.newNoteFolder
          : DEFAULT_PREFS.newNoteFolder,
      syncFolder:
        typeof value.syncFolder === "string"
          ? value.syncFolder
          : DEFAULT_PREFS.syncFolder,
      restoreLast:
        typeof value.restoreLast === "boolean"
          ? value.restoreLast
          : DEFAULT_PREFS.restoreLast,
      autoUpdate:
        typeof value.autoUpdate === "boolean"
          ? value.autoUpdate
          : DEFAULT_PREFS.autoUpdate,
    };
  } catch {
    return { ...DEFAULT_PREFS };
  }
}

export function savePrefs(prefs: Prefs): void {
  localStorage.setItem(KEY, JSON.stringify(prefs));
}

/** Applies everything that is expressed in CSS variables. */
export function applyPrefs(prefs: Prefs): void {
  const root = document.documentElement;
  const systemLight = window.matchMedia("(prefers-color-scheme: light)").matches;
  root.dataset.theme =
    prefs.theme === "system" ? (systemLight ? "light" : "dark") : prefs.theme;
  root.style.setProperty("--font-text", FONTS[prefs.font]);
  root.style.setProperty("--editor-size", `${prefs.fontSize}px`);
  root.style.setProperty("--editor-width", `${prefs.lineWidth}px`);
  root.style.setProperty("--gutters-display", prefs.lineNumbers ? "flex" : "none");
}

function numberIn(value: unknown, lo: number, hi: number, fallback: number): number {
  const n = typeof value === "number" ? value : Number(value);
  if (!Number.isFinite(n)) return fallback;
  return Math.min(hi, Math.max(lo, n));
}
