// Application preferences. Small enough to live in localStorage today; the
// shape is deliberately plain so it can move to a settings.json later without
// touching the UI.

export type Theme = "system" | "light" | "dark";
export type FontChoice = "serif" | "sans" | "mono";
export type AccentChoice = "system" | "amber" | "blue" | "green" | "rose";
export type Density = "comfortable" | "compact";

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
  /** Accent color; "system" follows the OS with an amber fallback. */
  accent: AccentChoice;
  /** Row and control density. */
  density: Density;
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
  accent: "system",
  density: "comfortable",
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
      accent: isAccent(value.accent) ? value.accent : DEFAULT_PREFS.accent,
      density:
        value.density === "compact" || value.density === "comfortable"
          ? value.density
          : DEFAULT_PREFS.density,
    };
  } catch {
    return { ...DEFAULT_PREFS };
  }
}

export function savePrefs(prefs: Prefs): void {
  localStorage.setItem(KEY, JSON.stringify(prefs));
}

/** Applies everything that is expressed in CSS variables. */
const ACCENTS: Record<Exclude<AccentChoice, "system">, { light: string; dark: string }> = {
  amber: { light: "#a5611a", dark: "#e2a659" },
  blue: { light: "#2f6b9a", dark: "#8ab4f8" },
  green: { light: "#3f7a34", dark: "#8fbf7f" },
  rose: { light: "#a43a5a", dark: "#e6a3b1" },
};

function isAccent(value: unknown): value is AccentChoice {
  return (
    value === "system" ||
    value === "amber" ||
    value === "blue" ||
    value === "green" ||
    value === "rose"
  );
}

function rgba(hex: string, alpha: number): string {
  const clean = hex.replace("#", "");
  const full = clean.length === 3
    ? clean.split("").map((c) => c + c).join("")
    : clean.padEnd(6, "0");
  const r = Number.parseInt(full.slice(0, 2), 16);
  const g = Number.parseInt(full.slice(2, 4), 16);
  const b = Number.parseInt(full.slice(4, 6), 16);
  return `rgba(${r}, ${g}, ${b}, ${alpha})`;
}

function onColor(hex: string): string {
  const clean = hex.replace("#", "").padEnd(6, "0");
  const r = Number.parseInt(clean.slice(0, 2), 16) / 255;
  const g = Number.parseInt(clean.slice(2, 4), 16) / 255;
  const b = Number.parseInt(clean.slice(4, 6), 16) / 255;
  const luminance = 0.2126 * r + 0.7152 * g + 0.0722 * b;
  return luminance > 0.55 ? "#1a1409" : "#fffdf9";
}

export function applyPrefs(prefs: Prefs, systemAccent?: string | null): void {
  const root = document.documentElement;
  const systemLight = window.matchMedia("(prefers-color-scheme: light)").matches;
  const resolved = prefs.theme === "system" ? (systemLight ? "light" : "dark") : prefs.theme;
  root.dataset.theme = resolved;
  root.dataset.density = prefs.density;
  const accent =
    prefs.accent === "system"
      ? systemAccent || (resolved === "light" ? "#a5611a" : "#e2a659")
      : ACCENTS[prefs.accent][resolved];
  root.style.setProperty("--accent", accent);
  root.style.setProperty("--accent-soft", rgba(accent, 0.14));
  root.style.setProperty("--selection", rgba(accent, 0.24));
  root.style.setProperty("--focus-ring", accent);
  root.style.setProperty("--on-accent", onColor(accent));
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
