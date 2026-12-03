import { getVersion } from "@tauri-apps/api/app";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { register as registerShortcut } from "@tauri-apps/plugin-global-shortcut";
import {
  api,
  type Heading,
  type HistoryEntry,
  type LicenseStatus,
  type Link,
  type NoteContent,
  type NoteMeta,
  type PluginsView,
  type SearchHit,
  type Stats,
  type SyncReport,
  type VaultInfo,
} from "./api";
import { NoteEditor } from "./editor";
import { renderGraph, type GraphNode } from "./graph";
import { applyPrefs, loadPrefs, savePrefs, type Prefs } from "./prefs";
import {
  checkAndroidUpdate,
  checkDesktopUpdate,
  downloadAndroidUpdate,
  installDesktopUpdate,
  type AndroidUpdate,
} from "./updates";
import type { Update } from "@tauri-apps/plugin-updater";
import "./styles.css";

/* --------------------------------------------------------------- helpers */

function h<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  className?: string,
  text?: string,
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

function ref<T extends HTMLElement>(root: ParentNode, name: string): T {
  const node = root.querySelector<T>(`[data-ref="${name}"]`);
  if (!node) throw new Error(`missing element: ${name}`);
  return node;
}

function message(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

function folderOf(path: string): string {
  const cut = path.lastIndexOf("/");
  return cut === -1 ? "" : path.slice(0, cut);
}

function formatNumber(n: number): string {
  return n.toLocaleString("en-US");
}

function formatBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  if (n < 1024 * 1024 * 1024) return `${(n / (1024 * 1024)).toFixed(1)} MB`;
  return `${(n / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

/** Escapes everything, then restores only the mark tags the index emits. */
function snippetHtml(snippet: string): string {
  return snippet
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/&lt;mark&gt;/g, "<mark>")
    .replace(/&lt;\/mark&gt;/g, "</mark>");
}

/* ----------------------------------------------------------------- state */

interface Shell {
  root: HTMLElement;
  vaultName: HTMLElement;
  search: HTMLInputElement;
  list: HTMLElement;
  results: HTMLElement;
  sidebarStatus: HTMLElement;
  listHeadTitle: HTMLElement;
  title: HTMLElement;
  path: HTMLElement;
  words: HTMLElement;
  saveState: HTMLElement;
  previewToggle: HTMLButtonElement;
  deleteNote: HTMLButtonElement;
  renameNote: HTMLButtonElement;
  graphPanel: HTMLElement;
  graphCanvas: HTMLElement;
  graphHint: HTMLElement;
  graphLocal: HTMLButtonElement;
  graphAll: HTMLButtonElement;
  settings: HTMLElement;
  settingsBody: HTMLElement;
  editorHost: HTMLElement;
  emptyState: HTMLElement;
  backlinks: HTMLElement;
  unlinked: HTMLElement;
  outgoing: HTMLElement;
  stats: HTMLElement;
  palette: HTMLElement;
  paletteInput: HTMLInputElement;
  paletteList: HTMLElement;
  progress: HTMLElement;
  progressFill: HTMLElement;
  progressLabel: HTMLElement;
  back: HTMLButtonElement;
  forward: HTMLButtonElement;
  breadcrumbs: HTMLElement;
  focusToggle: HTMLButtonElement;
  pinNote: HTMLButtonElement;
  tabBar: HTMLElement;
  splitPane: HTMLElement;
  splitHost: HTMLElement;
  splitTitle: HTMLElement;
  pinned: HTMLElement;
  recent: HTMLElement;
  railLinks: HTMLButtonElement;
  railOutline: HTMLButtonElement;
  railInfo: HTMLButtonElement;
  railLinksPanel: HTMLElement;
  railOutlinePanel: HTMLElement;
  railInfoPanel: HTMLElement;
  outline: HTMLElement;
  properties: HTMLElement;
  history: HTMLElement;
  confirm: HTMLElement;
  confirmTitle: HTMLElement;
  confirmBody: HTMLElement;
  confirmField: HTMLElement;
  confirmLabel: HTMLElement;
  confirmInput: HTMLInputElement;
  confirmAccept: HTMLButtonElement;
  confirmCancel: HTMLButtonElement;
}

const appRoot = document.getElementById("app")!;
const toastHost = document.getElementById("toasts")!;
/// The Android build is a preview: folder picking and the sync folder are
/// desktop-only until SAF and a mobile sync transport exist.
const isMobilePreview = /Android|iPhone|iPad|iPod/i.test(navigator.userAgent);
const isAndroid = /Android/i.test(navigator.userAgent);
const isIOS = /iPhone|iPad|iPod/i.test(navigator.userAgent);
const isTouchDevice = window.matchMedia("(pointer: coarse)").matches;
const osName = /Mac/i.test(navigator.platform)
  ? "mac"
  : /Win/i.test(navigator.platform)
    ? "windows"
    : "linux";
document.documentElement.dataset.os = osName;

let prefs = loadPrefs();
let systemAccent: string | null = null;
let license: LicenseStatus | null = null;
applyPrefs(prefs);
window
  .matchMedia("(prefers-color-scheme: light)")
  .addEventListener("change", () => {
    if (prefs.theme === "system") applyPrefs(prefs, systemAccent);
  });

let info: VaultInfo | null = null;
let shell: Shell | null = null;
let editor: NoteEditor | null = null;
let splitEditor: NoteEditor | null = null;

let notes: NoteMeta[] = [];
let byPath = new Map<string, NoteMeta>();
let byPathLower = new Map<string, NoteMeta>();
let byTitle = new Map<string, NoteMeta>();
/// Every folder in the compendium, including empty ones.
let folders = new Set<string>();
/// Folders whose children are rendered. Persisted per compendium.
let expanded = new Set<string>();
let treeDirty = true;
let cachedTree: TreeFolder | null = null;
let current: NoteContent | null = null;
let openSequence = 0;
let navHistory: string[] = [];
let navIndex = -1;
let focusMode = localStorage.getItem("helio:focus-mode") === "1";
let railTab: "links" | "outline" | "info" = "links";
interface NoteTab {
  path: string;
  title: string;
}
let tabs: NoteTab[] = [];
let activeTab = -1;
let pinnedPaths: string[] = [];
let recentPaths: string[] = [];
let searchHistory: string[] = [];
let savedSearches: Array<{ name: string; query: string }> = [];
let lineEnding = "\n";
let readOnly = false;
/// Live preview hides Markdown syntax outside the cursor line.
let livePreviewOn = localStorage.getItem("helio:live-preview") !== "0";
let graphOpen = false;
let graphCleanup: (() => void) | null = null;

let dirty = false;
let lastSavedAt = 0;
let saveTimer: number | undefined;
let searchTimer: number | undefined;
let vaultTimer: number | undefined;
let pendingVaultPaths = new Set<string>();
let confirmResolve: ((value: string | null) => void) | null = null;
let confirmReturnFocus: HTMLElement | null = null;

let hits: SearchHit[] = [];
let query = "";

type PaletteMode = "open" | "new" | "folder";
interface PaletteCommand {
  plugin: string;
  pluginName: string;
  id: string;
  title: string;
}
interface PaletteAction {
  title: string;
  hint: string;
  run: () => void | Promise<void>;
}
type PaletteRow =
  | { kind: "note"; meta: NoteMeta }
  | { kind: "command"; command: PaletteCommand }
  | { kind: "action"; action: PaletteAction };

let paletteMode: PaletteMode = "open";
let paletteRows: PaletteRow[] = [];
let paletteIndex = 0;
let pluginsView: PluginsView | null = null;
let lastSyncReport: SyncReport | null = null;
/// Folder the palette's "new note" or "new folder" will land in.
let paletteFolder: string | null = null;

let splashFill: HTMLElement | null = null;
let splashLabel: HTMLElement | null = null;

let unlistenVault: UnlistenFn | null = null;

/* ------------------------------------------------------------------ boot */

async function boot(): Promise<void> {
  window.addEventListener("error", (event) => {
    toast(event.message);
  });
  window.addEventListener("unhandledrejection", (event) => {
    toast(message(event.reason));
  });

  await api.onIndexProgress((p) => {
    if (!splashFill) return;
    const pct = p.total > 0 ? Math.round((p.done / p.total) * 100) : 0;
    splashFill.style.width = `${pct}%`;
    if (splashLabel) {
      splashLabel.textContent =
        p.total > 0
          ? `${p.stage} · ${formatNumber(p.done)} / ${formatNumber(p.total)}`
          : p.stage;
    }
  });

  try {
    const win = getCurrentWindow();
    await win.onCloseRequested((event) => {
      if (!dirty) return;
      event.preventDefault();
      void (async () => {
        await saveNow();
        if (!dirty) await win.destroy();
      })();
    });
  } catch {
    // Mobile webviews do not expose close requests; the OS manages the app.
  }

  bindGlobalKeys();
  if (!isMobilePreview) {
    void registerShortcut("CommandOrControl+Shift+C", async (event) => {
      if (event.state !== "Pressed") return;
      const win = getCurrentWindow();
      await win.show();
      await win.setFocus();
      openQuickCapture();
    }).catch(() => {
      // A global shortcut can be refused by the OS; the palette action remains.
    });
  }
  void api
    .systemAccent()
    .then((value) => {
      if (!value) return;
      systemAccent = value;
      applyPrefs(prefs, systemAccent);
    })
    .catch(() => {});
  void refreshLicense();
  if (prefs.autoUpdate) {
    window.setTimeout(() => void checkForUpdates(false), 5000);
  }

  showSplash("Opening your Helio…");
  try {
    const existing = await api.restoreVault();
    if (existing) {
      await enterVault(existing);
      return;
    }
  } catch (error) {
    console.warn("restore failed", error);
  }
  renderWelcome();
}

/* --------------------------------------------------------- open / welcome */

function showSplash(label: string): void {
  appRoot.innerHTML = `
    <div class="splash">
      <div class="splash-inner">
        <div class="logo-mark small">H</div>
        <div class="splash-label"></div>
        <div class="progress-track"><div class="progress-fill" data-ref="fill"></div></div>
        <div class="splash-sub" data-ref="label"></div>
      </div>
    </div>`;
  const labelEl = appRoot.querySelector<HTMLElement>(".splash-label");
  if (labelEl) labelEl.textContent = label;
  splashFill = ref(appRoot, "fill");
  splashLabel = ref(appRoot, "label");
}

function renderWelcome(error?: string): void {
  splashFill = null;
  splashLabel = null;
  editor?.destroy();
  editor = null;
  shell = null;
  info = null;

  appRoot.innerHTML = `
    <div class="welcome">
      <div class="welcome-card">
        <div class="logo-mark">H</div>
        <h1>Helio</h1>
        <p class="tagline">Your notes. Your files. No trust required.</p>
        <div class="welcome-actions">
          ${
            isMobilePreview
              ? ""
              : '<button class="btn primary" data-welcome="pick">Choose a Helio folder</button>'
          }
          <button class="btn ${isMobilePreview ? "primary" : ""}" data-welcome="sample">Create a sample Helio folder</button>
        </div>
        <p class="hint" data-welcome="hint"></p>
      </div>
    </div>`;

  const hint = appRoot.querySelector<HTMLElement>('[data-welcome="hint"]');
  if (hint) {
    hint.textContent = error
      ? `Could not open: ${error}`
      : isMobilePreview
        ? "Mobile preview: start with the sample Helio. Importing an existing vault is not wired up yet."
        : "Plain Markdown in a folder you own. Nothing leaves this machine.";
  }
  appRoot
    .querySelector('[data-welcome="pick"]')
    ?.addEventListener("click", () => void pickVault());
  appRoot
    .querySelector('[data-welcome="sample"]')
    ?.addEventListener("click", () => void startOpen(null, true));
}

async function pickVault(): Promise<void> {
  try {
    const picked = await openDialog({
      directory: true,
      multiple: false,
      title: "Choose a Helio folder",
    });
    if (typeof picked === "string" && picked.length > 0) {
      await startOpen(picked, false);
    }
  } catch (error) {
    toast(message(error));
  }
}

async function startOpen(path: string | null, sample: boolean): Promise<void> {
  showSplash(sample ? "Creating your sample Helio…" : "Opening Helio…");
  try {
    const next = sample ? await api.createSampleVault() : await api.openVault(path!);
    await enterVault(next);
  } catch (error) {
    renderWelcome(message(error));
    toast(message(error));
  }
}

async function enterVault(next: VaultInfo): Promise<void> {
  info = next;
  pluginsView = null;
  lastSyncReport = null;
  tabs = [];
  activeTab = -1;
  closeSplit();
  loadWorkspaceState();
  notes = [...next.notes];
  byPath = new Map(notes.map((n) => [n.path, n]));
  rebuildIndexes();
  folders = new Set(next.folders);
  for (const note of notes) addDir(folderOf(note.path));
  loadExpanded();
  treeDirty = true;
  cachedTree = null;
  hits = [];
  query = "";

  renderShell();
  applyFocusMode();
  updateNavButtons();
  renderBreadcrumbs(null);

  if (!unlistenVault) {
    unlistenVault = await api.onVaultChanged(onVaultChanged);
  }

  const last = prefs.restoreLast ? localStorage.getItem(lastKey()) : null;
  const start =
    (last && byPath.has(last) ? last : undefined) ??
    (prefs.restoreLast ? preferredStart() : undefined);
  if (start) {
    await openNote(start, { focus: false });
  } else {
    setEmpty(true);
  }
  renderList();
  renderStats(next.stats, next.open_ms, next.parsed, next.stats_partial);
  if (next.stats_partial) void refreshStats();
  void refreshPlugins();
}

function lastKey(): string {
  return `helio:last:${info?.root ?? ""}`;
}

function preferredStart(): string | undefined {
  const welcome = notes.find((n) => n.path.toLowerCase().endsWith("welcome.md"));
  return (welcome ?? notes[0])?.path;
}

/* ---------------------------------------------------------------- shell */

function shellTemplate(): string {
  return `
  <div class="titlebar-drag" data-tauri-drag-region></div>
  <div class="app">
    <aside class="sidebar">
      <div class="vault-head">
        <div class="vault-title"><span class="dot"></span><span data-ref="vaultName"></span></div>
        <div class="vault-tools">
          <button class="ghost-btn vault-switch" data-action="pick-vault">Switch</button>
          <button class="ghost-btn vault-settings" data-action="settings" title="Settings (⌘,)" aria-label="Settings">⚙</button>
        </div>
      </div>
      <div class="search-wrap">
        <input data-ref="search" class="search" type="text" placeholder="Search notes…" spellcheck="false" />
        <kbd>⌘⇧F</kbd>
      </div>
      <div class="sidebar-actions">
        <button class="new-note-action" data-action="new-note" title="New note (⌘N)">
          <span class="action-glyph">＋</span><span>New note</span>
        </button>
        <button class="capture-action" data-action="quick-capture" title="Quick capture (⌘⇧C)">
          <span class="action-glyph">✎</span><span>Capture</span>
        </button>
      </div>
      <div class="list-head">
        <span class="list-head-title" data-ref="listHeadTitle">Library</span>
        <span class="list-head-count" data-ref="sidebarStatus"></span>
        <button class="list-head-add" data-action="new-folder" title="New folder (⌘⇧N)" aria-label="New folder">＋</button>
      </div>
      <div class="scroll">
        <div class="quick-section" data-ref="pinned"></div>
        <div class="quick-section" data-ref="recent"></div>
        <div class="results" data-ref="results"></div>
        <div class="note-list" data-ref="list"></div>
      </div>
    </aside>

    <div
      class="pane-resizer"
      data-resizer="sidebar"
      role="separator"
      aria-orientation="vertical"
      aria-label="Resize sidebar"
      tabindex="0"
      title="Drag to resize; double-click to reset"
    ></div>

    <main class="editor-pane">
      <div class="workspace-bar">
        <div class="history-buttons">
          <button class="icon-btn" data-action="history-back" data-ref="back" title="Back" aria-label="Back" disabled>←</button>
          <button class="icon-btn" data-action="history-forward" data-ref="forward" title="Forward" aria-label="Forward" disabled>→</button>
        </div>
        <nav class="breadcrumbs" data-ref="breadcrumbs" aria-label="Note location"></nav>
        <div class="workspace-actions">
          <button class="ghost-btn" data-action="pin-note" data-ref="pinNote" title="Pin this note" disabled>Pin</button>
          <button class="ghost-btn" data-action="toggle-split" title="Split preview (⌘\)">Split</button>
          <button class="ghost-btn" data-action="toggle-focus" data-ref="focusToggle" title="Focus mode (⌘⇧D)">Focus</button>
        </div>
      </div>
      <div class="tab-bar" data-ref="tabBar"></div>
      <header class="note-head">
        <button class="ghost-btn mobile-only" data-action="toggle-menu" aria-label="Show notes">☰</button>
        <div class="note-titles">
          <div class="note-title" data-ref="title">No note open</div>
          <div class="note-path" data-ref="path"></div>
        </div>
        <div class="note-tools">
          <button class="ghost-btn" data-action="toggle-graph" title="Link graph">Graph</button>
          <button
            class="ghost-btn preview-toggle"
            data-action="toggle-preview"
            data-ref="previewToggle"
            title="Live preview: hide Markdown syntax outside the current line"
          >Preview</button>
          <button
            class="ghost-btn rename-btn"
            data-action="rename-note"
            data-ref="renameNote"
            title="Rename or move note"
            aria-label="Rename or move note"
            disabled
          >Rename</button>
          <button
            class="ghost-btn danger-btn"
            data-action="delete-note"
            data-ref="deleteNote"
            title="Delete note"
            aria-label="Delete note"
            disabled
          >Delete</button>
          <span class="save-state" data-ref="saveState">Ready</span>
        </div>
      </header>
      <div class="progress" data-ref="progress" hidden>
        <div class="progress-track"><div class="progress-fill" data-ref="progressFill"></div></div>
        <span data-ref="progressLabel"></span>
      </div>
      <div class="editor-host" data-ref="editorHost"></div>
      <div class="empty-state" data-ref="emptyState" hidden>
        <div>
          <h2>No note open</h2>
          <p>Pick a note on the left, or press <kbd>⌘K</kbd>.</p>
        </div>
      </div>
      <footer class="statusbar">
        <span data-ref="words">—</span>
        <span class="spacer"></span>
        <span class="muted">Plain Markdown · saved to disk</span>
      </footer>

      <div class="split-pane" data-ref="splitPane" hidden>
        <div class="split-head">
          <span class="split-title" data-ref="splitTitle">Preview</span>
          <button class="icon-btn" data-action="close-split" aria-label="Close split preview" title="Close split">✕</button>
        </div>
        <div class="split-host" data-ref="splitHost"></div>
      </div>

      <div class="graph-panel" data-ref="graphPanel" hidden>
        <header class="graph-head">
          <div class="seg">
            <button class="active" data-action="graph-local" data-ref="graphLocal">Local</button>
            <button data-action="graph-all" data-ref="graphAll">All notes</button>
          </div>
          <span class="graph-hint" data-ref="graphHint"></span>
          <button class="ghost-btn" data-action="graph-close">Close</button>
        </header>
        <div class="graph-canvas" data-ref="graphCanvas"></div>
      </div>
    </main>

    <div
      class="pane-resizer"
      data-resizer="rail"
      role="separator"
      aria-orientation="vertical"
      aria-label="Resize context rail"
      tabindex="0"
      title="Drag to resize; double-click to reset"
    ></div>

    <aside class="rail">
      <div class="rail-tabs" role="tablist" aria-label="Note context">
        <button class="active" data-action="rail-links" data-ref="railLinks" role="tab" aria-selected="true">Links</button>
        <button data-action="rail-outline" data-ref="railOutline" role="tab" aria-selected="false">Outline</button>
        <button data-action="rail-info" data-ref="railInfo" role="tab" aria-selected="false">Info</button>
      </div>
      <div class="rail-panel" data-ref="railLinksPanel">
        <section>
          <h3>Backlinks</h3>
          <div class="rail-list" data-ref="backlinks"></div>
        </section>
        <section>
          <h3>Unlinked mentions</h3>
          <div class="rail-list" data-ref="unlinked"></div>
        </section>
        <section>
          <h3>Links</h3>
          <div class="rail-list" data-ref="outgoing"></div>
        </section>
      </div>
      <div class="rail-panel" data-ref="railOutlinePanel" hidden>
        <section>
          <h3>Outline</h3>
          <div class="rail-list outline-list" data-ref="outline"></div>
        </section>
      </div>
      <div class="rail-panel" data-ref="railInfoPanel" hidden>
        <section>
          <h3>History</h3>
          <div class="rail-list history-list" data-ref="history"></div>
        </section>
        <section>
          <h3>Properties</h3>
          <div class="rail-list properties-list" data-ref="properties"></div>
        </section>
        <section>
          <h3>Helio</h3>
          <div class="stats" data-ref="stats"></div>
        </section>
      </div>
    </aside>

    <div class="palette" data-ref="palette" hidden>
      <div class="palette-box">
        <input data-ref="paletteInput" class="palette-input" type="text" spellcheck="false" autocomplete="off" />
        <div class="palette-list" data-ref="paletteList"></div>
        <div class="palette-foot"><kbd>↑</kbd><kbd>↓</kbd> move <kbd>↵</kbd> open <kbd>esc</kbd> close</div>
      </div>
    </div>

    <div class="scrim" data-action="close-menu"></div>

    <div class="settings" data-ref="settings" hidden>
      <div class="settings-box">
        <header>
          <h2>Settings</h2>
          <button class="ghost-btn" data-action="settings-close" aria-label="Close settings">✕</button>
        </header>
        <div class="settings-body" data-ref="settingsBody"></div>
        <footer class="settings-foot">Stored on this machine. No telemetry.</footer>
      </div>
    </div>

    <div class="confirm" data-ref="confirm" hidden>
      <div class="confirm-box" role="dialog" aria-modal="true" aria-labelledby="confirm-title">
        <h2 id="confirm-title" data-ref="confirmTitle"></h2>
        <p data-ref="confirmBody"></p>
        <label class="confirm-field" data-ref="confirmField" hidden>
          <span data-ref="confirmLabel"></span>
          <input data-ref="confirmInput" type="text" spellcheck="false" autocomplete="off" />
        </label>
        <div class="confirm-actions">
          <button class="btn" data-ref="confirmCancel" data-action="confirm-cancel">Cancel</button>
          <button class="btn danger" data-ref="confirmAccept" data-action="confirm-accept">Delete</button>
        </div>
      </div>
    </div>
  </div>`;
}

function renderShell(): void {
  editor?.destroy();
  editor = null;
  splitEditor?.destroy();
  splitEditor = null;
  splashFill = null;
  splashLabel = null;

  appRoot.innerHTML = shellTemplate();
  const root = appRoot.querySelector<HTMLElement>(".app");
  if (!root) throw new Error("missing app shell");
  shell = {
    root,
    vaultName: ref(root, "vaultName"),
    search: ref(root, "search"),
    list: ref(root, "list"),
    results: ref(root, "results"),
    sidebarStatus: ref(root, "sidebarStatus"),
    listHeadTitle: ref(root, "listHeadTitle"),
    title: ref(root, "title"),
    path: ref(root, "path"),
    words: ref(root, "words"),
    saveState: ref(root, "saveState"),
    previewToggle: ref(root, "previewToggle"),
    deleteNote: ref(root, "deleteNote"),
    renameNote: ref(root, "renameNote"),
    graphPanel: ref(root, "graphPanel"),
    graphCanvas: ref(root, "graphCanvas"),
    graphHint: ref(root, "graphHint"),
    graphLocal: ref(root, "graphLocal"),
    graphAll: ref(root, "graphAll"),
    settings: ref(root, "settings"),
    settingsBody: ref(root, "settingsBody"),
    editorHost: ref(root, "editorHost"),
    emptyState: ref(root, "emptyState"),
    backlinks: ref(root, "backlinks"),
    unlinked: ref(root, "unlinked"),
    outgoing: ref(root, "outgoing"),
    stats: ref(root, "stats"),
    palette: ref(root, "palette"),
    paletteInput: ref(root, "paletteInput"),
    paletteList: ref(root, "paletteList"),
    progress: ref(root, "progress"),
    progressFill: ref(root, "progressFill"),
    progressLabel: ref(root, "progressLabel"),
    back: ref(root, "back"),
    forward: ref(root, "forward"),
    breadcrumbs: ref(root, "breadcrumbs"),
    focusToggle: ref(root, "focusToggle"),
    pinNote: ref(root, "pinNote"),
    tabBar: ref(root, "tabBar"),
    splitPane: ref(root, "splitPane"),
    splitHost: ref(root, "splitHost"),
    splitTitle: ref(root, "splitTitle"),
    pinned: ref(root, "pinned"),
    recent: ref(root, "recent"),
    railLinks: ref(root, "railLinks"),
    railOutline: ref(root, "railOutline"),
    railInfo: ref(root, "railInfo"),
    railLinksPanel: ref(root, "railLinksPanel"),
    railOutlinePanel: ref(root, "railOutlinePanel"),
    railInfoPanel: ref(root, "railInfoPanel"),
    outline: ref(root, "outline"),
    properties: ref(root, "properties"),
    history: ref(root, "history"),
    confirm: ref(root, "confirm"),
    confirmTitle: ref(root, "confirmTitle"),
    confirmBody: ref(root, "confirmBody"),
    confirmField: ref(root, "confirmField"),
    confirmLabel: ref(root, "confirmLabel"),
    confirmInput: ref(root, "confirmInput"),
    confirmAccept: ref(root, "confirmAccept"),
    confirmCancel: ref(root, "confirmCancel"),
  };

  shell.vaultName.textContent = info?.name ?? "Helio";
  shell.previewToggle.classList.toggle("active", livePreviewOn);
  editor = new NoteEditor(shell.editorHost, onEditorChange, {
    onOpenLink: (target) => void followWikiLink(target),
    isResolved: (target) => findNote(target) !== undefined,
    livePreview: livePreviewOn,
    spellcheck: prefs.spellcheck,
  });
  shell.emptyState.hidden = true;
  setupResizers();
  applyFocusMode();
  updateNavButtons();
  updatePinButton();
  renderTabs();
  showRailTab(railTab);

  shell.search.addEventListener("input", () => {
    query = shell!.search.value;
    renderList();
    scheduleSearch();
  });
  window.addEventListener("blur", closeContextMenu);
  window.addEventListener("resize", closeContextMenu);

  shell.search.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      shell!.search.value = "";
      query = "";
      hits = [];
      renderHits();
      renderList();
      shell!.search.blur();
    }
  });

  root.addEventListener("click", (event) => {
    const target = (event.target as HTMLElement).closest<HTMLElement>("[data-action]");
    if (!target) return;
    switch (target.dataset.action) {
      case "pick-vault":
        void pickVault();
        break;
      case "new-note":
        openPalette("new");
        break;
      case "quick-capture":
        openQuickCapture();
        break;
      case "new-folder":
        openPalette("folder");
        break;
      case "toggle-preview":
        livePreviewOn = !livePreviewOn;
        editor?.setLivePreview(livePreviewOn);
        localStorage.setItem("helio:live-preview", livePreviewOn ? "1" : "0");
        shell?.previewToggle.classList.toggle("active", livePreviewOn);
        break;
      case "toggle-graph":
        if (graphOpen) closeGraph();
        else void openGraph(!current);
        break;
      case "graph-local":
        void openGraph(false);
        break;
      case "graph-all":
        void openGraph(true);
        break;
      case "graph-close":
        closeGraph();
        break;
      case "toggle-menu":
        shell?.root.classList.toggle("menu-open");
        break;
      case "close-menu":
        shell?.root.classList.remove("menu-open");
        break;
      case "settings":
        openSettings();
        break;
      case "settings-close":
        closeSettings();
        break;
      case "delete-note":
        void deleteCurrentNote();
        break;
      case "rename-note":
        void renameCurrentNote();
        break;
      case "history-back":
        void goHistory(-1);
        break;
      case "history-forward":
        void goHistory(1);
        break;
      case "toggle-focus":
        toggleFocusMode();
        break;
      case "toggle-split":
        toggleSplit();
        break;
      case "close-split":
        closeSplit();
        break;
      case "pin-note":
        togglePin();
        break;
      case "rail-links":
        showRailTab("links");
        break;
      case "rail-outline":
        showRailTab("outline");
        break;
      case "rail-info":
        showRailTab("info");
        break;
      case "confirm-cancel":
        closeConfirm(false);
        break;
      case "confirm-accept":
        closeConfirm(true);
        break;
    }
  });

  shell.palette.addEventListener("mousedown", (event) => {
    if (event.target === shell!.palette) closePalette();
  });
  shell.paletteInput.addEventListener("input", renderPalette);
  shell.paletteInput.addEventListener("keydown", onPaletteKey);
  shell.settings.addEventListener("mousedown", (event) => {
    if (event.target === shell!.settings) closeSettings();
  });
  shell.confirm.addEventListener("mousedown", (event) => {
    if (event.target === shell!.confirm) closeConfirm(false);
  });

  renderList();
  renderHits();
}

/* --------------------------------------------------------------- sidebar */

interface ParsedSearch {
  text: string;
  tag: string | null;
  folder: string | null;
}

function parseSearch(raw: string): ParsedSearch {
  const tokens = raw.match(/"[^"]*"|\S+/g) ?? [];
  const text: string[] = [];
  let tag: string | null = null;
  let folder: string | null = null;
  for (const token of tokens) {
    const lower = token.toLowerCase();
    if (token.startsWith("#") && token.length > 1) {
      tag = token.slice(1);
    } else if (lower.startsWith("tag:")) {
      tag = token.slice(4).replace(/^#/, "");
    } else if (lower.startsWith("folder:") || lower.startsWith("path:")) {
      folder = token.slice(token.indexOf(":") + 1).replace(/^\/+|\/+$/g, "");
    } else {
      text.push(token);
    }
  }
  return {
    text: text.join(" "),
    tag: tag || null,
    folder: folder || null,
  };
}

function rememberSearch(raw: string): void {
  const value = raw.trim();
  if (value.length < 2) return;
  searchHistory = [value, ...searchHistory.filter((item) => item !== value)].slice(0, 8);
  writePathList(listKey("search-history"), searchHistory);
}

function applySearch(raw: string): void {
  if (!shell) return;
  shell.search.value = raw;
  query = raw;
  renderList();
  scheduleSearch();
}

function renderSearchHints(): void {
  if (!shell) return;
  if (query.trim().length > 0) return;
  const nodes: HTMLElement[] = [];
  const section = (title: string) => {
    const label = h("div", "section-label", title);
    nodes.push(label);
  };
  if (searchHistory.length > 0) {
    section("Recent searches");
    for (const raw of searchHistory.slice(0, 6)) {
      const row = h("button", "hit search-hint");
      row.type = "button";
      row.append(h("span", "hit-title", raw));
      row.addEventListener("click", () => applySearch(raw));
      nodes.push(row);
    }
  }
  if (savedSearches.length > 0) {
    section("Saved searches");
    for (const saved of savedSearches.slice(0, 8)) {
      const row = h("button", "hit search-hint");
      row.type = "button";
      row.append(h("span", "hit-title", saved.name));
      row.append(h("span", "hit-snippet", saved.query));
      row.addEventListener("click", () => applySearch(saved.query));
      nodes.push(row);
    }
  }
  if (nodes.length === 0) {
    nodes.push(
      h(
        "div",
        "rail-empty",
        "Search all notes. Try folder:Projects, tag:rust, or a phrase in quotes.",
      ),
    );
  }
  shell.results.replaceChildren(...nodes);
}

function scheduleSearch(): void {
  window.clearTimeout(searchTimer);
  const parsed = parseSearch(query);
  if (parsed.text.trim().length < 2) {
    hits = [];
    if (query.trim().length === 0) renderSearchHints();
    else renderHits();
    return;
  }
  searchTimer = window.setTimeout(() => {
    void (async () => {
      try {
        hits = await api.search(parsed.text.trim(), parsed.tag, parsed.folder, 40);
      } catch {
        hits = [];
      }
      renderHits();
    })();
  }, 140);
}

interface TreeFolder {
  name: string;
  path: string;
  folders: TreeFolder[];
  notes: NoteMeta[];
  /// Notes in this folder and everything below it.
  count: number;
}

function addDir(path: string): void {
  let dir = path;
  while (dir) {
    folders.add(dir);
    dir = folderOf(dir);
  }
}

function addFolderChain(filePath: string): void {
  addDir(folderOf(filePath));
}

function expandedKey(): string {
  return `helio:expanded:${info?.root ?? ""}`;
}

function loadExpanded(): void {
  try {
    const raw = localStorage.getItem(expandedKey());
    const parsed: unknown = raw ? JSON.parse(raw) : [];
    expanded = new Set(
      Array.isArray(parsed)
        ? parsed.filter((value): value is string => typeof value === "string")
        : [],
    );
  } catch {
    expanded = new Set();
  }
}

function saveExpanded(): void {
  localStorage.setItem(expandedKey(), JSON.stringify([...expanded]));
}

function expandAncestors(filePath: string): void {
  let dir = folderOf(filePath);
  let changed = false;
  while (dir) {
    if (!expanded.has(dir)) {
      expanded.add(dir);
      changed = true;
    }
    dir = folderOf(dir);
  }
  if (changed) saveExpanded();
}

function renderList(): void {
  if (!shell) return;
  renderQuickSections();
  const parsed = parseSearch(query);
  const needle = parsed.text.trim().toLowerCase();
  const folder = parsed.folder?.toLowerCase() ?? null;

  // Filtering shows a flat result list; the tree is for browsing.
  if (query.trim()) {
    const filtered = notes.filter((n) => {
      const path = n.path.toLowerCase();
      if (folder && !path.startsWith(`${folder}/`)) return false;
      if (!needle) return true;
      return n.title.toLowerCase().includes(needle) || path.includes(needle);
    });
    shell.list.replaceChildren(
      ...filtered.slice(0, 300).map((n) => noteButton(n, 0, true)),
    );
    shell.listHeadTitle.textContent = "Results";
    shell.sidebarStatus.textContent = `${formatNumber(filtered.length)} match${
      filtered.length === 1 ? "" : "es"
    }`;
    return;
  }

  if (treeDirty || !cachedTree) {
    cachedTree = buildTree();
    treeDirty = false;
  }
  const nodes: HTMLElement[] = [];
  renderTree(cachedTree, 0, nodes);
  if (nodes.length === 0) {
    nodes.push(h("div", "rail-empty", "No notes yet. Press ⌘N to start one."));
  }
  shell.list.replaceChildren(...nodes);
  shell.listHeadTitle.textContent = "Library";
  shell.sidebarStatus.textContent = `${formatNumber(notes.length)} notes`;
}

function buildTree(): TreeFolder {
  const root: TreeFolder = { name: "", path: "", folders: [], notes: [], count: 0 };
  const map = new Map<string, TreeFolder>([["", root]]);

  const ensure = (path: string): TreeFolder => {
    const hit = map.get(path);
    if (hit) return hit;
    const parentPath = folderOf(path);
    const parent = ensure(parentPath);
    const node: TreeFolder = {
      name: path.slice(parentPath ? parentPath.length + 1 : 0),
      path,
      folders: [],
      notes: [],
      count: 0,
    };
    parent.folders.push(node);
    map.set(path, node);
    return node;
  };

  for (const folder of folders) ensure(folder);
  for (const note of notes) ensure(folderOf(note.path)).notes.push(note);

  const finalize = (node: TreeFolder): number => {
    node.folders.sort((a, b) =>
      a.name.localeCompare(b.name, undefined, { sensitivity: "base" }),
    );
    node.notes.sort((a, b) =>
      a.title.localeCompare(b.title, undefined, { sensitivity: "base" }),
    );
    let count = node.notes.length;
    for (const child of node.folders) count += finalize(child);
    node.count = count;
    return count;
  };
  finalize(root);
  return root;
}

function renderTree(node: TreeFolder, depth: number, out: HTMLElement[]): void {
  for (const child of node.folders) {
    out.push(folderRow(child, depth));
    if (expanded.has(child.path)) renderTree(child, depth + 1, out);
  }
  const cap = 300;
  for (const note of node.notes.slice(0, cap)) out.push(noteButton(note, depth, false));
  if (node.notes.length > cap) {
    out.push(
      h(
        "div",
        "rail-empty",
        `… ${formatNumber(node.notes.length - cap)} more — use search`,
      ),
    );
  }
}

function folderRow(node: TreeFolder, depth: number): HTMLElement {
  const row = h("div", "folder-row");
  row.dataset.folder = node.path;
  row.style.paddingLeft = `${depth * 12}px`;

  const main = h("button", "folder-main");
  main.type = "button";
  const open = expanded.has(node.path);
  main.append(h("span", "folder-chevron", open ? "▾" : "▸"));
  main.append(h("span", "folder-name", node.name));
  if (node.count > 0) {
    main.append(h("span", "folder-count", formatNumber(node.count)));
  }
  main.title = node.path;
  main.addEventListener("click", () => toggleFolder(node.path));

  const add = h("button", "folder-add", "＋");
  add.type = "button";
  add.title = `New note in ${node.path}`;
  add.setAttribute("aria-label", `New note in ${node.path}`);
  add.addEventListener("click", (event) => {
    event.stopPropagation();
    openPalette("new", node.path);
  });

  row.append(main, add);
  row.addEventListener("contextmenu", (event) => {
    event.preventDefault();
    folderMenu(node, event.clientX, event.clientY);
  });
  return row;
}

function toggleFolder(path: string): void {
  if (expanded.has(path)) expanded.delete(path);
  else expanded.add(path);
  saveExpanded();
  renderList();
}

let contextMenu: HTMLElement | null = null;
let contextDismiss: ((event: Event) => void) | null = null;

function closeContextMenu(): void {
  contextMenu?.remove();
  contextMenu = null;
  if (contextDismiss) {
    window.removeEventListener("pointerdown", contextDismiss);
    contextDismiss = null;
  }
}

function showContextMenu(items: Array<{ label: string; run: () => void }>, x: number, y: number): void {
  closeContextMenu();
  const menu = h("div", "context-menu");
  menu.setAttribute("role", "menu");
  for (const item of items) {
    const button = h("button", "context-item", item.label);
    button.type = "button";
    button.addEventListener("click", () => {
      closeContextMenu();
      item.run();
    });
    menu.append(button);
  }
  document.body.append(menu);
  const rect = menu.getBoundingClientRect();
  menu.style.left = `${Math.min(x, window.innerWidth - rect.width - 8)}px`;
  menu.style.top = `${Math.min(y, window.innerHeight - rect.height - 8)}px`;
  contextMenu = menu;
  window.setTimeout(() => {
    const dismiss = (event: Event) => {
      if (contextMenu && !contextMenu.contains(event.target as Node)) {
        closeContextMenu();
      }
    };
    contextDismiss = dismiss;
    window.addEventListener("pointerdown", dismiss);
  }, 0);
}

function noteMenu(meta: NoteMeta, x: number, y: number): void {
  showContextMenu(
    [
      { label: "Open", run: () => void openNote(meta.path) },
      {
        label: isPinned(meta.path) ? "Unpin" : "Pin",
        run: () => {
          if (current?.path !== meta.path) {
            void openNote(meta.path).then(() => togglePin());
          } else {
            togglePin();
          }
        },
      },
      {
        label: "Copy wiki link",
        run: () => {
          void navigator.clipboard?.writeText(`[[${meta.title}]]`);
          toast("Wiki link copied.");
        },
      },
      {
        label: "Rename or move…",
        run: () => {
          if (current?.path === meta.path) void renameCurrentNote();
          else void openNote(meta.path).then(() => renameCurrentNote());
        },
      },
      {
        label: "Delete…",
        run: () => {
          if (current?.path === meta.path) void deleteCurrentNote();
          else void openNote(meta.path).then(() => deleteCurrentNote());
        },
      },
    ],
    x,
    y,
  );
}

function folderMenu(node: TreeFolder, x: number, y: number): void {
  showContextMenu(
    [
      { label: "New note here", run: () => openPalette("new", node.path) },
      { label: expanded.has(node.path) ? "Collapse" : "Expand", run: () => toggleFolder(node.path) },
      {
        label: "Copy folder path",
        run: () => {
          void navigator.clipboard?.writeText(node.path);
          toast("Folder path copied.");
        },
      },
    ],
    x,
    y,
  );
}

function noteButton(
  meta: NoteMeta,
  depth = 0,
  showFolder = false,
): HTMLButtonElement {
  const button = h("button", "note-item");
  button.type = "button";
  button.dataset.path = meta.path;
  if (current?.path === meta.path) button.classList.add("active");
  if (depth > 0) button.style.paddingLeft = `${8 + depth * 12}px`;
  button.append(h("span", "note-item-title", meta.title));
  const folder = folderOf(meta.path);
  if (showFolder && folder) button.append(h("span", "note-item-path", folder));
  button.addEventListener("click", () => void openNote(meta.path));
  button.addEventListener("contextmenu", (event) => {
    event.preventDefault();
    noteMenu(meta, event.clientX, event.clientY);
  });
  return button;
}

async function saveCurrentSearch(): Promise<void> {
  if (!query.trim()) return;
  if (!isPro()) {
    void offerPro("Saved searches");
    return;
  }
  const name = await askText(
    "Save this search",
    "Give it a short name. Saved searches appear when the search box is empty.",
    "Name",
    query.trim(),
    "Save",
  );
  if (name === null || !name.trim()) return;
  savedSearches = [
    { name: name.trim(), query: query.trim() },
    ...savedSearches.filter((item) => item.name !== name.trim()),
  ].slice(0, 20);
  localStorage.setItem(listKey("saved-searches"), JSON.stringify(savedSearches));
  toast(`Saved search “${name.trim()}”.`);
}

function renderHits(): void {
  if (!shell) return;
  if (hits.length === 0) {
    shell.results.replaceChildren();
    return;
  }
  const header = h("div", "results-head");
  header.append(h("span", "section-label", "In content"));
  if (query.trim().length > 0) {
    const save = h("button", "results-save", "Save search");
    save.type = "button";
    save.addEventListener("click", () => void saveCurrentSearch());
    header.append(save);
  }
  const nodes: HTMLElement[] = [header];
  for (const hit of hits.slice(0, 20)) {
    const row = h("button", "hit");
    row.type = "button";
    row.append(h("span", "hit-title", hit.title));
    const snippet = h("span", "hit-snippet");
    snippet.innerHTML = snippetHtml(hit.snippet);
    row.append(snippet);
    row.addEventListener("click", () => {
      rememberSearch(query);
      void openNote(hit.path);
    });
    nodes.push(row);
  }
  shell.results.replaceChildren(...nodes);
}

/* ----------------------------------------------------------------- notes */

async function openNote(
  path: string,
  opts: { focus?: boolean; recordHistory?: boolean; addTab?: boolean } = {},
): Promise<void> {
  if (!info || !editor) return;
  if (graphOpen) closeGraph();
  if (dirty) {
    await saveNow();
    if (dirty) return;
  }
  const sequence = ++openSequence;
  try {
    const content = await api.readNote(path);
    // A slower read must not overwrite a note the user has already moved past.
    if (sequence !== openSequence) return;
    current = content;
    // Keep CRLF compendia as CRLF. CodeMirror works in LF internally.
    lineEnding = content.contents.includes("\r\n") ? "\r\n" : "\n";

    // The strategy's ceiling is a 20 MB note rendered from blocks. Until that
    // renderer exists, loading one into CodeMirror would freeze the window, so
    // the file is left untouched on disk and the editor explains why.
    const tooLarge = content.contents.length > 2_000_000;
    readOnly = tooLarge;
    editor.setReadOnly(tooLarge);
    if (tooLarge) {
      const mb = (content.contents.length / (1024 * 1024)).toFixed(1);
      editor.setValue(
        `This note is ${mb} MB.\n\n` +
          "Helio's streaming block renderer is not built yet, so very large notes are not opened in the editor. " +
          "The file on disk is untouched — open it in another editor if you need it.\n",
      );
    } else {
      editor.setValue(content.contents);
    }
    editor.setValue(content.contents);
    dirty = false;
    lastSavedAt = Date.now();

    if (shell) {
      shell.title.textContent = content.title;
      shell.path.textContent = content.path;
      shell.emptyState.hidden = true;
      shell.editorHost.style.display = "";
      setWords(content.words);
      setSaveState(tooLarge ? "Read-only · large note" : "Saved");
    }
    document.title = `${content.title} — Helio`;
    localStorage.setItem(lastKey(), path);
    shell?.root.classList.remove("menu-open");
    expandAncestors(content.path);
    if (opts.recordHistory !== false) recordHistory(content.path);
    recordRecent(content.path);
    renderBreadcrumbs(content.path);
    if (opts.addTab !== false) {
      const existing = tabs.findIndex((tab) => tab.path === content.path);
      if (existing >= 0) {
        activeTab = existing;
      } else {
        tabs.push({ path: content.path, title: content.title });
        activeTab = tabs.length - 1;
      }
    }
    renderTabs();

    renderList();
    renderHits();
    void loadRail(content.path);
    updateNoteActions();
    if (opts.focus !== false && !isTouchDevice) editor.focus();
  } catch (error) {
    toast(`Could not open ${path}: ${message(error)}`);
  }
}

function setEmpty(empty: boolean): void {
  if (!shell) return;
  shell.emptyState.hidden = !empty;
  shell.editorHost.style.display = empty ? "none" : "";
  if (empty) {
    shell.title.textContent = "No note open";
    shell.path.textContent = "";
    shell.words.textContent = "—";
    shell.backlinks.replaceChildren();
    shell.outgoing.replaceChildren();
    renderBreadcrumbs(null);
  }
  renderTabs();
  updateNoteActions();
}

function updateNoteActions(): void {
  if (!shell) return;
  shell.deleteNote.disabled = current === null;
  shell.renameNote.disabled = current === null;
  updatePinButton();
}

function onEditorChange(): void {
  if (!current) return;
  dirty = true;
  setSaveState("Unsaved");
  window.clearTimeout(saveTimer);
  saveTimer = window.setTimeout(() => void saveNow(), prefs.autosave);
}

async function saveNow(): Promise<void> {
  if (!current || !editor || !dirty || readOnly) return;
  const path = current.path;
  const text =
    lineEnding === "\r\n" ? editor.value.replace(/\n/g, "\r\n") : editor.value;
  setSaveState("Saving…");
  try {
    const result = await api.saveNote(path, text);
    lastSavedAt = Date.now();
    if (current?.path !== path) return;
    current.contents = text;
    current.words = result.words;
    dirty = false;
    setSaveState("Saved");
    setWords(result.words);

    if (result.title && result.title !== current.title) {
      current.title = result.title;
      const meta = byPath.get(path);
      if (meta) meta.title = result.title;
      const tab = tabs.find((item) => item.path === path);
      if (tab) tab.title = result.title;
      rebuildIndexes();
      renderList();
      renderTabs();
      if (shell) shell.title.textContent = result.title;
      document.title = `${result.title} — Helio`;
    }
  } catch (error) {
    setSaveState("Save failed");
    toast(`Could not save: ${message(error)}`);
  }
}

/* -------------------------------------------------------------- licensing */

function isPro(): boolean {
  return !!license && license.valid && license.edition === "pro";
}

async function refreshLicense(): Promise<void> {
  try {
    license = await api.licenseStatus();
  } catch {
    license = null;
  }
  if (shell) renderSettings();
}

function licenseLabel(): string {
  if (!license) return "Helio Free";
  if (license.valid && license.edition === "pro") return "Helio Pro";
  return "Helio Free";
}

async function importLicense(): Promise<void> {
  const token = await askText(
    "Import a Helio Pro licence",
    "Paste the licence token you received after purchase. It is verified offline and unlocks this copy of Helio.",
    "Licence",
    "",
    "Activate",
  );
  if (token === null || !token.trim()) return;
  try {
    license = await api.activateLicense(token.trim());
    if (shell) renderSettings();
    toast("Helio Pro activated.");
  } catch (error) {
    toast(`Could not activate the licence: ${message(error)}`);
  }
}

async function removeLicense(): Promise<void> {
  const confirmed = await askConfirm(
    "Remove this licence?",
    "The app returns to Helio Free. Your notes and settings are untouched; you can import the licence again later.",
    "Remove licence",
  );
  if (!confirmed) return;
  try {
    license = await api.deactivateLicense();
    if (shell) renderSettings();
    toast("Licence removed; Helio is back to the free edition.");
  } catch (error) {
    toast(`Could not remove the licence: ${message(error)}`);
  }
}

async function offerPro(feature: string): Promise<void> {
  const accepted = await askConfirm(
    `${feature} is part of Helio Pro`,
    "Helio Free keeps editing, files, search, graph and local plugins. Pro adds split preview, saved searches, unlinked mentions and the advanced workspace. Import a licence to unlock it.",
    "Import licence",
  );
  if (accepted) await importLicense();
}

/* --------------------------------------------------------- quick capture */

function closeQuickCapture(): void {
  document.querySelector(".quick-capture")?.remove();
}

function openQuickCapture(): void {
  closeQuickCapture();
  const overlay = h("div", "quick-capture");
  const box = h("div", "quick-capture-box");
  const title = h("input", "quick-capture-title");
  title.placeholder = "Capture title";
  title.autocomplete = "off";
  const body = h("textarea", "quick-capture-body");
  body.placeholder = "Write the thought. It will be saved as Markdown.";
  body.rows = 7;
  const foot = h("div", "quick-capture-foot");
  const hint = h("span", "settings-hint", "⌘↵ save · Esc cancel");
  const cancel = h("button", "btn", "Cancel");
  cancel.type = "button";
  const save = h("button", "btn primary", "Save note");
  save.type = "button";
  const submit = async () => {
    const clean = title.value.trim() || "Untitled capture";
    save.disabled = true;
    try {
      const created = await api.createNote(clean, prefs.newNoteFolder);
      await api.saveNote(created.path, `# ${clean}\n\n${body.value.trim()}\n`);
      registerNote({ path: created.path, title: clean }, true);
      closeQuickCapture();
      await openNote(created.path);
      editor?.focusEnd();
      void refreshStats();
      toast(`Captured “${clean}”.`);
    } catch (error) {
      save.disabled = false;
      toast(`Could not capture the note: ${message(error)}`);
    }
  };
  cancel.addEventListener("click", closeQuickCapture);
  save.addEventListener("click", () => void submit());
  overlay.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      event.preventDefault();
      closeQuickCapture();
    } else if ((event.metaKey || event.ctrlKey) && event.key === "Enter") {
      event.preventDefault();
      void submit();
    }
  });
  overlay.addEventListener("mousedown", (event) => {
    if (event.target === overlay) closeQuickCapture();
  });
  foot.append(hint, cancel, save);
  box.append(title, body, foot);
  overlay.append(box);
  document.body.append(overlay);
  title.focus();
}

/* -------------------------------------------------------------- file ops */

async function askConfirm(
  title: string,
  body: string,
  acceptLabel: string,
): Promise<boolean> {
  const value = await askModal(title, body, acceptLabel, null);
  return value !== null;
}

async function askText(
  title: string,
  body: string,
  label: string,
  initial: string,
  acceptLabel: string,
): Promise<string | null> {
  return askModal(title, body, acceptLabel, { label, initial });
}

function askModal(
  title: string,
  body: string,
  acceptLabel: string,
  field: { label: string; initial: string } | null,
): Promise<string | null> {
  if (!shell) return Promise.resolve(null);
  // A second request replaces the first safely; the first resolves cancelled.
  if (confirmResolve) closeConfirm(false);
  confirmReturnFocus =
    document.activeElement instanceof HTMLElement ? document.activeElement : null;
  shell.confirmTitle.textContent = title;
  shell.confirmBody.textContent = body;
  shell.confirmBody.hidden = body.length === 0;
  shell.confirmAccept.textContent = acceptLabel;
  shell.confirmField.hidden = field === null;
  if (field) {
    shell.confirmLabel.textContent = field.label;
    shell.confirmInput.value = field.initial;
  } else {
    shell.confirmInput.value = "";
  }
  shell.confirm.hidden = false;
  if (field) {
    shell.confirmInput.focus();
    shell.confirmInput.select();
  } else {
    shell.confirmCancel.focus();
  }
  return new Promise((resolve) => {
    confirmResolve = resolve;
  });
}

function closeConfirm(accept: boolean): void {
  if (!shell) return;
  const resolve = confirmResolve;
  confirmResolve = null;
  const field = !shell.confirmField.hidden;
  const value = accept ? (field ? shell.confirmInput.value.trim() : "") : null;
  shell.confirm.hidden = true;
  const restore = confirmReturnFocus;
  confirmReturnFocus = null;
  if (restore && restore.isConnected) restore.focus();
  resolve?.(value);
}

async function deleteCurrentNote(): Promise<void> {
  if (!current) return;
  const path = current.path;
  const title = current.title;

  // Never delete with unsaved text: a failed save must abort the operation.
  if (dirty) await saveNow();
  if (dirty) {
    toast("The note still has unsaved changes, so it was not deleted.");
    return;
  }

  const confirmed = await askConfirm(
    `Delete “${title}”?`,
    "The note moves to the Helio trash and can be restored with Undo. No other note is overwritten.",
    "Delete",
  );
  if (!confirmed) return;

  try {
    const trashed = await api.deleteNote(path);
    byPath.delete(path);
    forgetWorkspacePath(path);
    const removedTab = tabs.findIndex((tab) => tab.path === path);
    if (removedTab >= 0) tabs.splice(removedTab, 1);
    if (removedTab >= 0 && removedTab < activeTab) activeTab -= 1;
    rebuildIndexes();
    if (current?.path === path) {
      if (tabs.length > 0) {
        activeTab = Math.max(0, Math.min(removedTab, tabs.length - 1));
        await openNote(tabs[activeTab].path, {
          recordHistory: false,
          addTab: false,
          focus: false,
        });
      } else {
        activeTab = -1;
        current = null;
        dirty = false;
        readOnly = false;
        editor?.setValue("");
        editor?.setReadOnly(false);
        setEmpty(true);
        document.title = "Helio";
      }
    }
    renderList();
    renderTabs();
    updateNoteActions();
    void refreshStats();
    toast(`Deleted “${title}”.`, {
      label: "Undo",
      onAction: () => void undoDelete(trashed.trash_id, title),
    });
  } catch (error) {
    toast(`Could not delete “${title}”: ${message(error)}`);
  }
}

async function undoDelete(trashId: string, title: string): Promise<void> {
  try {
    const restored = await api.restoreNote(trashId);
    registerNote({ path: restored.path, title: restored.title }, true);
    await openNote(restored.path);
    toast(`Restored “${title}”.`);
    void refreshStats();
  } catch (error) {
    toast(`Could not restore “${title}”: ${message(error)}`);
  }
}

async function renameCurrentNote(): Promise<void> {
  if (!current) return;
  const from = current.path;
  const title = current.title;

  if (dirty) await saveNow();
  if (dirty) {
    toast("The note still has unsaved changes, so it was not moved.");
    return;
  }

  const proposed = await askText(
    `Rename or move “${title}”`,
    "Edit the full path. Folders are created when needed; an existing note is never overwritten.",
    "Path",
    from,
    "Rename",
  );
  if (proposed === null) return;
  const to = proposed.trim().replace(/\\/g, "/");
  if (!to || to === from) return;
  if (!to.toLowerCase().endsWith(".md")) {
    toast("The path must end in .md");
    return;
  }

  try {
    const moved = await api.moveNote(from, to);
    byPath.delete(from);
    replaceWorkspacePath(from, moved.path);
    const tab = tabs.find((item) => item.path === from);
    if (tab) {
      tab.path = moved.path;
      tab.title = moved.title;
    }
    registerNote({ path: moved.path, title: moved.title }, true);
    await openNote(moved.path);
    void refreshStats();
    toast(`Moved “${title}” to ${moved.path}.`, {
      label: "Undo",
      onAction: () => void undoMove(moved.path, from, title),
    });
  } catch (error) {
    toast(`Could not move “${title}”: ${message(error)}`);
  }
}

async function undoMove(from: string, to: string, title: string): Promise<void> {
  try {
    const moved = await api.moveNote(from, to);
    byPath.delete(from);
    replaceWorkspacePath(from, moved.path);
    const tab = tabs.find((item) => item.path === from);
    if (tab) {
      tab.path = moved.path;
      tab.title = moved.title;
    }
    registerNote({ path: moved.path, title: moved.title }, true);
    await openNote(moved.path);
    void refreshStats();
    toast(`Moved “${title}” back to ${moved.path}.`);
  } catch (error) {
    toast(`Could not undo the move: ${message(error)}`);
  }
}

function setSaveState(text: string): void {
  if (!shell) return;
  shell.saveState.textContent = text;
  shell.saveState.dataset.dirty = String(text === "Unsaved" || text === "Saving…");
}

function setWords(words: number): void {
  if (!shell) return;
  shell.words.textContent = `${formatNumber(words)} words`;
}

/* ------------------------------------------------------- workspace shell */

function listKey(kind: string): string {
  return `helio:${kind}:${info?.root ?? ""}`;
}

function readPathList(key: string): string[] {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(key) ?? "[]");
    if (!Array.isArray(value)) return [];
    return value.filter((item): item is string => typeof item === "string");
  } catch {
    return [];
  }
}

function writePathList(key: string, value: string[]): void {
  localStorage.setItem(key, JSON.stringify(value));
}

function loadWorkspaceState(): void {
  pinnedPaths = readPathList(listKey("pinned"));
  recentPaths = readPathList(listKey("recent"));
  searchHistory = readPathList(listKey("search-history"));
  try {
    const raw: unknown = JSON.parse(localStorage.getItem(listKey("saved-searches")) ?? "[]");
    savedSearches = Array.isArray(raw)
      ? raw.filter(
          (item): item is { name: string; query: string } =>
            !!item &&
            typeof item === "object" &&
            typeof (item as { name?: unknown }).name === "string" &&
            typeof (item as { query?: unknown }).query === "string",
        )
      : [];
  } catch {
    savedSearches = [];
  }
  navHistory = [];
  navIndex = -1;
  loadPaneWidths();
}

function recordHistory(path: string): void {
  if (navIndex >= 0 && navHistory[navIndex] === path) {
    updateNavButtons();
    return;
  }
  navHistory = navHistory.slice(0, navIndex + 1);
  navHistory.push(path);
  if (navHistory.length > 50) navHistory.shift();
  navIndex = navHistory.length - 1;
  updateNavButtons();
}

function recordRecent(path: string): void {
  recentPaths = [path, ...recentPaths.filter((item) => item !== path)].slice(0, 8);
  writePathList(listKey("recent"), recentPaths);
}

function renderTabs(): void {
  if (!shell) return;
  const nodes: HTMLElement[] = tabs.map((tab, index) => {
    const button = h("div", "tab" + (index === activeTab ? " active" : ""));
    button.dataset.tab = tab.path;
    const label = h("button", "tab-title", tab.title || tab.path);
    label.type = "button";
    label.title = tab.path;
    label.addEventListener("click", () => {
      if (index !== activeTab) void openNote(tab.path);
    });
    const close = h("button", "tab-close", "×");
    close.type = "button";
    close.title = `Close ${tab.title || tab.path}`;
    close.setAttribute("aria-label", `Close ${tab.title || tab.path}`);
    close.addEventListener("click", (event) => {
      event.stopPropagation();
      void closeTab(index);
    });
    button.append(label, close);
    return button;
  });
  const add = h("button", "tab-new", "+");
  add.type = "button";
  add.title = "New note";
  add.setAttribute("aria-label", "New note");
  add.addEventListener("click", () => openPalette("new"));
  nodes.push(add);
  shell.tabBar.replaceChildren(...nodes);
  const active = shell.tabBar.querySelector<HTMLElement>(".tab.active");
  if (active && typeof active.scrollIntoView === "function") {
    active.scrollIntoView({ block: "nearest", inline: "nearest" });
  }
}

async function closeTab(index: number): Promise<void> {
  const tab = tabs[index];
  if (!tab) return;
  if (current?.path === tab.path && dirty) {
    await saveNow();
    if (dirty) return;
  }
  const wasActive = index === activeTab;
  tabs.splice(index, 1);
  if (tabs.length === 0) {
    activeTab = -1;
    current = null;
    dirty = false;
    readOnly = false;
    editor?.setValue("");
    setEmpty(true);
    renderTabs();
    return;
  }
  if (wasActive) {
    const next = Math.min(index, tabs.length - 1);
    await openNote(tabs[next].path, { recordHistory: false, addTab: false });
  } else if (index < activeTab) {
    activeTab -= 1;
  }
  renderTabs();
}

function openSplit(path: string): void {
  if (!shell) return;
  void api
    .readNote(path)
    .then((content) => {
      if (!splitEditor) {
        splitEditor = new NoteEditor(shell!.splitHost, () => {}, {
          onOpenLink: () => {},
          isResolved: (target) => findNote(target) !== undefined,
          livePreview: livePreviewOn,
          spellcheck: false,
        });
        splitEditor.setReadOnly(true);
      }
      splitEditor.setValue(content.contents.replace(/\r\n/g, "\n"));
      shell!.splitTitle.textContent = `Preview · ${content.title}`;
      shell!.splitPane.hidden = false;
      shell!.root.classList.add("split");
    })
    .catch((error) => toast(`Could not open split preview: ${message(error)}`));
}

function toggleSplit(): void {
  if (!shell) return;
  if (!isPro()) {
    void offerPro("Split preview");
    return;
  }
  if (shell.root.classList.contains("split")) {
    closeSplit();
  } else if (current) {
    openSplit(current.path);
  } else {
    toast("Open a note first.");
  }
}

function closeSplit(): void {
  if (!shell) return;
  shell.root.classList.remove("split");
  shell.splitPane.hidden = true;
  splitEditor?.destroy();
  splitEditor = null;
}

function updateNavButtons(): void {
  if (!shell) return;
  shell.back.disabled = navIndex <= 0;
  shell.forward.disabled = navIndex < 0 || navIndex >= navHistory.length - 1;
}

async function goHistory(delta: number): Promise<void> {
  const next = navIndex + delta;
  if (next < 0 || next >= navHistory.length) return;
  navIndex = next;
  updateNavButtons();
  await openNote(navHistory[next], { recordHistory: false, focus: false });
}

function renderBreadcrumbs(path: string | null): void {
  if (!shell) return;
  if (!path) {
    shell.breadcrumbs.replaceChildren();
    return;
  }
  const nodes: HTMLElement[] = [];
  const root = h("button", "breadcrumb", "Helio");
  root.type = "button";
  root.addEventListener("click", () => {
    query = "";
    shell!.search.value = "";
    renderList();
    renderHits();
  });
  nodes.push(root);
  const parts = path.split("/");
  let prefix = "";
  for (let index = 0; index < parts.length; index += 1) {
    prefix = prefix ? `${prefix}/${parts[index]}` : parts[index];
    nodes.push(h("span", "breadcrumb-sep", "/"));
    const isNote = index === parts.length - 1;
    const label = isNote ? parts[index].replace(/\.md$/i, "") : parts[index];
    const item = h(
      isNote ? "span" : "button",
      `breadcrumb${isNote ? " current" : ""}`,
      label,
    );
    if (!isNote) {
      (item as HTMLButtonElement).type = "button";
      const folder = prefix;
      item.addEventListener("click", () => revealFolder(folder));
    }
    nodes.push(item);
  }
  shell.breadcrumbs.replaceChildren(...nodes);
}

function revealFolder(path: string): void {
  if (!shell) return;
  if (path) {
    let upto = "";
    for (const part of path.split("/")) {
      upto = upto ? `${upto}/${part}` : part;
      expanded.add(upto);
    }
  }
  saveExpanded();
  renderList();
  const row = shell.list.querySelector<HTMLElement>(
    `[data-folder="${CSS.escape(path)}"]`,
  );
  if (row && typeof row.scrollIntoView === "function") {
    row.scrollIntoView({ block: "nearest" });
  }
}

function toggleFocusMode(): void {
  if (!shell) return;
  focusMode = !focusMode;
  localStorage.setItem("helio:focus-mode", focusMode ? "1" : "0");
  applyFocusMode();
}

function applyFocusMode(): void {
  if (!shell) return;
  shell.root.classList.toggle("focus-mode", focusMode);
  shell.focusToggle.textContent = focusMode ? "Exit focus" : "Focus";
  shell.focusToggle.classList.toggle("active", focusMode);
}

function isPinned(path: string): boolean {
  return pinnedPaths.includes(path);
}

function updatePinButton(): void {
  if (!shell) return;
  shell.pinNote.disabled = current === null;
  const pinned = current ? isPinned(current.path) : false;
  shell.pinNote.textContent = pinned ? "Pinned" : "Pin";
  shell.pinNote.classList.toggle("active", pinned);
}

function togglePin(): void {
  if (!current) return;
  const path = current.path;
  if (isPinned(path)) {
    pinnedPaths = pinnedPaths.filter((item) => item !== path);
  } else {
    pinnedPaths = [path, ...pinnedPaths.filter((item) => item !== path)];
  }
  writePathList(listKey("pinned"), pinnedPaths);
  updatePinButton();
  renderList();
  toast(isPinned(path) ? "Pinned to the sidebar." : "Unpinned.");
}

function renderQuickSections(): void {
  if (!shell) return;
  if (query.trim().length > 0) {
    shell.pinned.replaceChildren();
    shell.recent.replaceChildren();
    return;
  }
  const render = (host: HTMLElement, title: string, paths: string[]) => {
    const valid = paths.filter((path) => byPath.has(path));
    if (valid.length === 0) {
      host.replaceChildren();
      return;
    }
    const heading = h("div", "quick-heading");
    heading.append(h("span", "", title));
    const rows: HTMLElement[] = [heading];
    for (const path of valid.slice(0, 8)) {
      const meta = byPath.get(path);
      if (meta) rows.push(noteButton(meta, 0, true));
    }
    host.replaceChildren(...rows);
  };
  render(shell.pinned, "Pinned", pinnedPaths);
  render(shell.recent, "Recent", recentPaths);
}

function forgetWorkspacePath(path: string): void {
  pinnedPaths = pinnedPaths.filter((item) => item !== path);
  recentPaths = recentPaths.filter((item) => item !== path);
  navHistory = navHistory.filter((item) => item !== path);
  navIndex = Math.min(navIndex, navHistory.length - 1);
  writePathList(listKey("pinned"), pinnedPaths);
  writePathList(listKey("recent"), recentPaths);
  updateNavButtons();
}

function replaceWorkspacePath(from: string, to: string): void {
  const replace = (items: string[]) =>
    items.map((item) => (item === from ? to : item));
  pinnedPaths = replace(pinnedPaths);
  recentPaths = replace(recentPaths);
  navHistory = replace(navHistory);
  writePathList(listKey("pinned"), pinnedPaths);
  writePathList(listKey("recent"), recentPaths);
}

function paneStorageKey(): string {
  return `helio:panes:${info?.root ?? ""}`;
}

function applyPaneWidths(): void {
  const root = document.documentElement;
  const raw = localStorage.getItem(paneStorageKey());
  if (!raw) return;
  try {
    const widths = JSON.parse(raw) as { sidebar?: number; rail?: number };
    if (Number.isFinite(widths.sidebar)) {
      root.style.setProperty("--sidebar-width", `${widths.sidebar}px`);
    }
    if (Number.isFinite(widths.rail)) {
      root.style.setProperty("--rail-width", `${widths.rail}px`);
    }
  } catch {
    // Ignore corrupt layout state; defaults are fine.
  }
}

function loadPaneWidths(): void {
  applyPaneWidths();
}

function savePaneWidth(side: string, width: number): void {
  let widths: { sidebar?: number; rail?: number } = {};
  try {
    widths = JSON.parse(localStorage.getItem(paneStorageKey()) ?? "{}");
  } catch {
    widths = {};
  }
  if (side === "sidebar") widths.sidebar = width;
  else widths.rail = width;
  localStorage.setItem(paneStorageKey(), JSON.stringify(widths));
}

function setupResizers(): void {
  for (const handle of document.querySelectorAll<HTMLElement>("[data-resizer]")) {
    const side = handle.dataset.resizer ?? "sidebar";
    const variable = side === "sidebar" ? "--sidebar-width" : "--rail-width";
    const defaultWidth = side === "sidebar" ? 274 : 304;
    const min = side === "sidebar" ? 200 : 220;
    const max = side === "sidebar" ? 420 : 520;

    const currentWidth = () => {
      const value = Number.parseFloat(
        getComputedStyle(document.documentElement).getPropertyValue(variable),
      );
      return Number.isFinite(value) ? value : defaultWidth;
    };

    handle.addEventListener("dblclick", () => {
      document.documentElement.style.setProperty(variable, `${defaultWidth}px`);
      savePaneWidth(side, defaultWidth);
    });

    handle.addEventListener("keydown", (event) => {
      if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
      event.preventDefault();
      const direction = event.key === "ArrowLeft" ? -1 : 1;
      const delta = side === "sidebar" ? direction : -direction;
      const width = Math.min(max, Math.max(min, currentWidth() + delta * 10));
      document.documentElement.style.setProperty(variable, `${width}px`);
      savePaneWidth(side, width);
    });

    handle.addEventListener("pointerdown", (event) => {
      if (event.button !== 0) return;
      event.preventDefault();
      const startX = event.clientX;
      const startWidth = currentWidth();
      handle.classList.add("dragging");
      document.body.style.cursor = "col-resize";
      document.body.style.userSelect = "none";

      const move = (moveEvent: PointerEvent) => {
        const raw = side === "sidebar"
          ? startWidth + moveEvent.clientX - startX
          : startWidth - (moveEvent.clientX - startX);
        const width = Math.min(max, Math.max(min, raw));
        document.documentElement.style.setProperty(variable, `${width}px`);
      };
      const up = () => {
        handle.classList.remove("dragging");
        document.body.style.cursor = "";
        document.body.style.userSelect = "";
        savePaneWidth(side, currentWidth());
        window.removeEventListener("pointermove", move);
        window.removeEventListener("pointerup", up);
      };
      window.addEventListener("pointermove", move);
      window.addEventListener("pointerup", up);
    });
  }
}

/* ------------------------------------------------------------------ rail */

function showRailTab(tab: "links" | "outline" | "info"): void {
  if (!shell) return;
  railTab = tab;
  const entries = [
    ["links", shell.railLinks, shell.railLinksPanel],
    ["outline", shell.railOutline, shell.railOutlinePanel],
    ["info", shell.railInfo, shell.railInfoPanel],
  ] as const;
  for (const [name, button, panel] of entries) {
    const active = name === tab;
    button.classList.toggle("active", active);
    button.setAttribute("aria-selected", String(active));
    panel.hidden = !active;
  }
}

async function loadRail(path: string): Promise<void> {
  if (!shell) return;
  try {
    const [backlinks, unlinked, links, headings, history] = await Promise.all([
      api.backlinks(path),
      api.unlinked(path),
      api.outgoing(path),
      api.headings(path),
      api.history(path),
    ]);
    if (current?.path !== path) return;
    renderBacklinks(backlinks);
    renderUnlinked(unlinked);
    renderOutgoing(links);
    renderOutline(headings);
    renderHistory(history);
    renderProperties(current?.contents ?? "");
  } catch {
    // The rail is supplementary; a failure should not interrupt writing.
  }
}

function renderHistory(entries: HistoryEntry[]): void {
  if (!shell) return;
  if (entries.length === 0) {
    shell.history.replaceChildren(
      h("div", "rail-empty", "No saved versions yet. Helio keeps a previous copy when you save over an existing note."),
    );
    return;
  }
  shell.history.replaceChildren(
    ...entries.slice(0, 30).map((entry) => {
      const row = h("button", "rail-link history-row");
      row.type = "button";
      const when = new Date(entry.ts_ms).toLocaleString([], {
        month: "short",
        day: "numeric",
        hour: "2-digit",
        minute: "2-digit",
      });
      row.append(h("span", "", when), h("span", "kind", formatBytes(entry.size)));
      row.title = "Restore this version";
      row.addEventListener("click", () => void restoreHistory(entry));
      return row;
    }),
  );
}

async function restoreHistory(entry: HistoryEntry): Promise<void> {
  if (!current) return;
  const path = current.path;
  const confirmed = await askConfirm(
    "Restore this version?",
    "The current contents are saved as a new version first, so this restore can itself be undone.",
    "Restore",
  );
  if (!confirmed) return;
  try {
    await api.restoreHistory(path, entry.id);
    await openNote(path, { recordHistory: false, addTab: false, focus: false });
    toast("Version restored.");
  } catch (error) {
    toast(`Could not restore the version: ${message(error)}`);
  }
}

function renderProperties(contents: string): void {
  if (!shell) return;
  const match = contents.match(/^---\r?\n([\s\S]*?)\r?\n---(?:\r?\n|$)/);
  if (!match) {
    shell.properties.replaceChildren(
      h("div", "rail-empty", "No frontmatter in this note."),
    );
    return;
  }
  const rows: HTMLElement[] = [];
  for (const line of match[1].split(/\r?\n/)) {
    if (!line.trim() || line.trimStart().startsWith("#")) continue;
    const cut = line.indexOf(":");
    if (cut === -1) continue;
    const key = line.slice(0, cut).trim();
    const value = line.slice(cut + 1).trim();
    if (!key) continue;
    const row = h("div", "property-row");
    row.append(h("span", "property-key", key), h("span", "property-value", value));
    rows.push(row);
  }
  shell.properties.replaceChildren(
    ...(rows.length > 0
      ? rows
      : [h("div", "rail-empty", "Frontmatter is empty.")]),
  );
}

function renderOutline(headings: Heading[]): void {
  if (!shell) return;
  if (headings.length === 0) {
    shell.outline.replaceChildren(h("div", "rail-empty", "No headings in this note."));
    return;
  }
  shell.outline.replaceChildren(
    ...headings.slice(0, 500).map((heading) => {
      const row = h(
        "button",
        `rail-link outline-level-${Math.min(6, Math.max(1, heading.level))}`,
      );
      row.type = "button";
      row.append(h("span", "", heading.text || "Untitled heading"));
      row.title = `Go to line ${heading.line}`;
      row.addEventListener("click", () => editor?.gotoLine(heading.line));
      return row;
    }),
  );
}

function renderBacklinks(list: NoteMeta[]): void {
  if (!shell) return;
  if (list.length === 0) {
    shell.backlinks.replaceChildren(h("div", "rail-empty", "Nothing links here yet."));
    return;
  }
  shell.backlinks.replaceChildren(
    ...list.slice(0, 40).map((meta) => {
      const row = h("button", "rail-link");
      row.type = "button";
      row.append(h("span", "", meta.title));
      row.addEventListener("click", () => void openNote(meta.path));
      return row;
    }),
  );
}

function renderUnlinked(list: NoteMeta[]): void {
  if (!shell) return;
  if (!isPro()) {
    const locked = h("div", "rail-empty", "Unlinked mentions are part of Helio Pro.");
    const unlock = h("button", "ghost-btn", "Import licence");
    unlock.type = "button";
    unlock.style.marginTop = "8px";
    unlock.addEventListener("click", () => void importLicense());
    locked.append(unlock);
    shell.unlinked.replaceChildren(locked);
    return;
  }
  if (list.length === 0) {
    shell.unlinked.replaceChildren(
      h("div", "rail-empty", "No unlinked mentions."),
    );
    return;
  }
  shell.unlinked.replaceChildren(
    ...list.slice(0, 30).map((meta) => {
      const row = h("button", "rail-link");
      row.type = "button";
      row.append(h("span", "", meta.title));
      row.addEventListener("click", () => void openNote(meta.path));
      return row;
    }),
  );
}

function renderOutgoing(links: Link[]): void {
  if (!shell) return;
  if (links.length === 0) {
    shell.outgoing.replaceChildren(h("div", "rail-empty", "No links in this note."));
    return;
  }
  const seen = new Set<string>();
  const rows: HTMLElement[] = [];
  for (const link of links) {
    const key = `${link.kind}:${link.target}:${link.anchor ?? ""}`;
    if (seen.has(key)) continue;
    seen.add(key);
    if (rows.length >= 60) break;

    const label = link.anchor ? `${link.target}#${link.anchor}` : link.target;
    const row = h("button", link.resolved ? "rail-link" : "rail-link ghost");
    row.type = "button";
    row.title = link.resolved
      ? `Open ${label}`
      : `"${label}" does not exist yet — click to create it`;
    row.append(h("span", "", label));
    if (link.kind !== "wiki") row.append(h("span", "kind", link.kind));

    if (link.resolved) {
      row.addEventListener("click", () => {
        const match = findNote(link.target);
        if (match) void openNote(match.path);
        else void followWikiLink(link.target);
      });
    } else {
      row.append(h("span", "make", "create"));
      row.addEventListener("click", () => void followWikiLink(link.target));
    }
    rows.push(row);
  }
  shell.outgoing.replaceChildren(...rows);
}

/// Finds a note by title, then by path, case-insensitively.
function findNote(target: string): NoteMeta | undefined {
  const lower = target.trim().toLowerCase();
  if (!lower) return undefined;
  const byTitleHit = byTitle.get(lower);
  if (byTitleHit) return byTitleHit;
  return byPathLower.get(lower.endsWith(".md") ? lower : `${lower}.md`);
}

const ATTACHMENT_RE =
  /\.(png|jpe?g|gif|webp|avif|svg|pdf|mp4|mov|m4v|mp3|wav|ogg|zip|tar|gz)$/i;

let attachmentView: HTMLElement | null = null;

function closeAttachment(): void {
  attachmentView?.remove();
  attachmentView = null;
}

function attachmentMime(path: string): string {
  const ext = path.split(".").pop()?.toLowerCase() ?? "";
  const types: Record<string, string> = {
    png: "image/png",
    jpg: "image/jpeg",
    jpeg: "image/jpeg",
    gif: "image/gif",
    webp: "image/webp",
    avif: "image/avif",
    svg: "image/svg+xml",
    pdf: "application/pdf",
    mp4: "video/mp4",
    m4v: "video/mp4",
    mov: "video/quicktime",
    mp3: "audio/mpeg",
    wav: "audio/wav",
    ogg: "audio/ogg",
  };
  return types[ext] ?? "application/octet-stream";
}

async function openAttachment(rawPath: string): Promise<void> {
  const candidates = [rawPath.replace(/^\/+/, "")];
  if (current && !rawPath.includes("/")) {
    candidates.push(`${folderOf(current.path)}/${rawPath}`);
  }
  let loaded: { path: string; data: string } | null = null;
  let lastError: unknown = null;
  for (const path of candidates) {
    try {
      loaded = await api.readAttachment(path);
      break;
    } catch (error) {
      lastError = error;
    }
  }
  if (!loaded) {
    toast(`Could not open attachment: ${message(lastError)}`);
    return;
  }

  closeAttachment();
  const overlay = h("div", "attachment-view");
  const box = h("div", "attachment-box");
  const head = h("div", "attachment-head");
  head.append(h("span", "attachment-name", loaded.path));
  const close = h("button", "icon-btn", "✕");
  close.type = "button";
  close.title = "Close preview";
  close.setAttribute("aria-label", "Close preview");
  close.addEventListener("click", closeAttachment);
  head.append(close);
  const body = h("div", "attachment-body");
  const mime = attachmentMime(loaded.path);
  const src = `data:${mime};base64,${loaded.data}`;
  if (mime.startsWith("image/")) {
    const image = h("img", "attachment-image");
    image.src = src;
    image.alt = loaded.path;
    body.append(image);
  } else if (mime.startsWith("video/")) {
    const video = h("video", "attachment-media");
    video.src = src;
    video.controls = true;
    body.append(video);
  } else if (mime.startsWith("audio/")) {
    const audio = h("audio", "attachment-media");
    audio.src = src;
    audio.controls = true;
    body.append(audio);
  } else if (mime === "application/pdf") {
    const frame = h("iframe", "attachment-frame");
    frame.src = src;
    frame.title = loaded.path;
    body.append(frame);
  } else {
    body.append(
      h(
        "div",
        "rail-empty",
        "This file type cannot be previewed yet. It is safe on disk in the Helio folder.",
      ),
    );
  }
  box.append(head, body);
  overlay.append(box);
  overlay.addEventListener("mousedown", (event) => {
    if (event.target === overlay) closeAttachment();
  });
  document.body.append(overlay);
  attachmentView = overlay;
}

/// Follows a link from the editor or the rail. A missing target is created at
/// the exact path the link names, so the link resolves immediately.
async function followWikiLink(rawTarget: string): Promise<void> {
  const target = rawTarget.replace(/\\/g, "/").trim();
  if (!target) return;

  const existing = findNote(target);
  if (existing) {
    await openNote(existing.path);
    return;
  }
  if (ATTACHMENT_RE.test(target)) {
    await openAttachment(target);
    return;
  }
  try {
    const created = await api.createNoteAt(target);
    registerNote({ path: created.path, title: created.title }, true);
    await openNote(created.path);
    if (current) void loadRail(current.path);
    void refreshStats();
    toast(`Created ${created.path}`);
  } catch (error) {
    toast(`Could not create ${target}: ${message(error)}`);
  }
}

/* ---------------------------------------------------------------- plugins */

function enabledCommands(): PaletteCommand[] {
  if (!pluginsView) return [];
  const commands: PaletteCommand[] = [];
  for (const plugin of pluginsView.plugins) {
    if (plugin.state !== "enabled") continue;
    for (const command of plugin.commands) {
      commands.push({
        plugin: plugin.id,
        pluginName: plugin.name,
        id: command.id,
        title: command.title,
      });
    }
  }
  return commands;
}

async function refreshPlugins(): Promise<void> {
  try {
    pluginsView = await api.plugins();
  } catch {
    pluginsView = null;
  }
  await refreshPluginStyles();
  if (shell && !shell.settings.hidden) renderSettings();
}

async function refreshPluginStyles(): Promise<void> {
  try {
    const css = await api.pluginStyles();
    let tag = document.getElementById("plugin-styles") as HTMLStyleElement | null;
    if (!tag) {
      tag = document.createElement("style");
      tag.id = "plugin-styles";
      document.head.append(tag);
    }
    tag.textContent = css;
  } catch {
    // Styles are decorative; a failure must not break the editor.
  }
}

async function runPluginCommand(command: PaletteCommand): Promise<void> {
  closePalette();
  try {
    const result = await api.runPluginCommand(command.plugin, command.id);
    registerNote({ path: result.path, title: result.title }, true);
    await openNote(result.path);
    if (result.created) toast(`Created ${result.path}`);
    void refreshStats();
  } catch (error) {
    toast(`Could not run ${command.title}: ${message(error)}`);
  }
}

async function grantPlugin(id: string): Promise<void> {
  try {
    pluginsView = await api.grantPlugin(id);
    await refreshPluginStyles();
    if (shell && !shell.settings.hidden) renderSettings();
    toast("Plugin granted for this Helio folder.");
  } catch (error) {
    toast(`Could not grant: ${message(error)}`);
  }
}

async function revokePlugin(id: string): Promise<void> {
  try {
    pluginsView = await api.revokePlugin(id);
    await refreshPluginStyles();
    if (shell && !shell.settings.hidden) renderSettings();
    toast("Plugin revoked.");
  } catch (error) {
    toast(`Could not revoke: ${message(error)}`);
  }
}

async function installExample(): Promise<void> {
  try {
    pluginsView = await api.installExamplePlugin();
    await refreshPluginStyles();
    if (shell && !shell.settings.hidden) renderSettings();
    toast("Example plugin installed; review its capabilities before granting.");
  } catch (error) {
    toast(`Could not install the example: ${message(error)}`);
  }
}

function pluginCard(plugin: PluginsView["plugins"][number]): HTMLElement {
  const card = h("div", "plugin-card");
  const head = h("div", "plugin-head");
  head.append(
    h("span", "plugin-name", plugin.name),
    h("span", "plugin-version", plugin.version),
    h("span", "plugin-tier", plugin.tier),
  );
  const labels: Record<string, string> = {
    enabled: "Enabled",
    consent: "Needs permission",
    disabled: "Not granted",
    invalid: "Invalid",
  };
  head.append(
    h("span", `plugin-state ${plugin.state}`, labels[plugin.state] ?? plugin.state),
  );
  card.append(head);
  if (plugin.description) card.append(h("p", "plugin-desc", plugin.description));
  card.append(
    h(
      "div",
      "plugin-caps",
      plugin.capabilities.length > 0
        ? plugin.capabilities.join(" · ")
        : "no capabilities",
    ),
  );
  if (plugin.state === "invalid") {
    card.append(h("p", "plugin-error", plugin.error ?? "Invalid manifest"));
    return card;
  }
  const actions = h("div", "plugin-actions");
  if (plugin.state === "enabled") {
    const revoke = h("button", "settings-btn", "Revoke");
    revoke.type = "button";
    revoke.addEventListener("click", () => void revokePlugin(plugin.id));
    actions.append(revoke);
  } else {
    const grant = h("button", "settings-btn", "Grant");
    grant.type = "button";
    grant.addEventListener("click", () => void grantPlugin(plugin.id));
    actions.append(
      grant,
      h("span", "settings-hint", "Allows the capabilities above."),
    );
  }
  card.append(actions);
  return card;
}

function renderPluginCards(parent: HTMLElement): void {
  if (!pluginsView) {
    parent.append(h("p", "settings-section-hint", "Loading plugins…"));
    return;
  }
  if (pluginsView.plugins.length === 0) {
    parent.append(
      h(
        "p",
        "settings-section-hint",
        "Plugins live in .helio/plugins and stay inert until their capabilities are granted for this Helio folder.",
      ),
    );
  }
  for (const plugin of pluginsView.plugins) parent.append(pluginCard(plugin));

  const exampleId = "com.helio.daily-note";
  if (!pluginsView.plugins.some((plugin) => plugin.id === exampleId)) {
    const example = h("div", "plugin-card");
    const head = h("div", "plugin-head");
    head.append(
      h("span", "plugin-name", "Example: daily note"),
      h("span", "plugin-version", "1.0.0"),
    );
    example.append(head);
    example.append(
      h(
        "p",
        "plugin-desc",
        "A declarative command that opens today's journal note from a template. Installing grants nothing.",
      ),
    );
    const install = h("button", "settings-btn", "Install example");
    install.type = "button";
    install.addEventListener("click", () => void installExample());
    const actions = h("div", "plugin-actions");
    actions.append(install);
    example.append(actions);
    parent.append(example);
  }

  if (pluginsView.audit.length > 0) {
    const audit = h("div", "plugin-audit");
    audit.append(h("div", "plugin-audit-title", "Recent plugin activity"));
    for (const entry of pluginsView.audit.slice(-8).reverse()) {
      const when = new Date(entry.ts).toLocaleTimeString([], {
        hour: "2-digit",
        minute: "2-digit",
      });
      audit.append(
        h(
          "div",
          "",
          `${when} · ${entry.plugin} · ${entry.action} ${entry.capability} · ${entry.detail}`,
        ),
      );
    }
    parent.append(audit);
  }
}

/* ------------------------------------------------------------------- sync */

async function chooseSyncFolder(): Promise<void> {
  try {
    const picked = await openDialog({
      directory: true,
      multiple: false,
      title: "Choose a shared sync folder",
    });
    if (typeof picked === "string" && picked) {
      prefs.syncFolder = picked;
      savePrefs(prefs);
      lastSyncReport = null;
      renderSettings();
    }
  } catch (error) {
    toast(message(error));
  }
}

async function runSync(): Promise<void> {
  if (!prefs.syncFolder) {
    toast("Choose a shared sync folder first.");
    return;
  }
  // Sync reconciles files on disk. Flush unsaved editor content first so a merge
  // cannot be overwritten by the next autosave.
  if (dirty) {
    await saveNow();
    if (dirty) {
      toast("Save the open note before syncing.");
      return;
    }
  }
  try {
    const report = await api.syncNow(prefs.syncFolder);
    lastSyncReport = report;

    const fresh = await api.listNotes();
    notes = fresh;
    byPath = new Map(notes.map((note) => [note.path, note]));
    for (const note of notes) addDir(folderOf(note.path));
    rebuildIndexes();
    renderList();
    if (shell && !shell.settings.hidden) renderSettings();

    if (current && report.merged.includes(current.path) && !dirty) {
      const updated = await api.readNote(current.path);
      applyExternal(updated);
    }
    void refreshStats();
    toast(
      `Sync complete: ${report.pulled} pulled, ${report.pushed} pushed.`,
    );
  } catch (error) {
    toast(`Sync failed: ${message(error)}`);
  }
}

/* --------------------------------------------------------------- settings */

function openSettings(): void {
  if (!shell) return;
  renderSettings();
  shell.settings.hidden = false;
}

function closeSettings(): void {
  if (shell) shell.settings.hidden = true;
}

function renderSettings(): void {
  if (!shell || !info) return;
  const body = shell.settingsBody;
  body.replaceChildren();

  const section = (title: string): HTMLElement => {
    const node = h("section", "settings-section");
    node.append(h("h3", "", title));
    body.append(node);
    return node;
  };

  const row = (
    parent: HTMLElement,
    label: string,
    control: HTMLElement,
    hint?: string,
  ): HTMLElement => {
    const wrapper = h("div", "settings-row");
    const text = h("div", "settings-label");
    text.append(h("span", "", label));
    if (hint) text.append(h("span", "settings-hint", hint));
    wrapper.append(text, control);
    parent.append(wrapper);
    return wrapper;
  };

  const select = (
    choices: Array<[string, string]>,
    value: string,
    onChange: (value: string) => void,
  ): HTMLSelectElement => {
    const element = h("select", "settings-select");
    for (const [optionValue, label] of choices) {
      const option = h("option", "", label);
      option.value = optionValue;
      element.append(option);
    }
    element.value = value;
    element.addEventListener("change", () => onChange(element.value));
    return element;
  };

  const checkbox = (
    checked: boolean,
    onChange: (value: boolean) => void,
  ): HTMLInputElement => {
    const element = h("input", "settings-check");
    element.type = "checkbox";
    element.checked = checked;
    element.addEventListener("change", () => onChange(element.checked));
    return element;
  };

  const persist = (): void => {
    savePrefs(prefs);
    applyPrefs(prefs, systemAccent);
  };

  const appearance = section("Appearance");
  row(
    appearance,
    "Theme",
    select(
      [
        ["system", "System"],
        ["light", "Light"],
        ["dark", "Dark"],
      ],
      prefs.theme,
      (value) => {
        prefs.theme = value as Prefs["theme"];
        persist();
      },
    ),
  );
  row(
    appearance,
    "Accent",
    select(
      [
        ["system", "Follow system"],
        ["amber", "Amber"],
        ["blue", "Blue"],
        ["green", "Green"],
        ["rose", "Rose"],
      ],
      prefs.accent,
      (value) => {
        prefs.accent = value as Prefs["accent"];
        persist();
      },
    ),
    "System uses the OS highlight color when it can be read, with amber as fallback.",
  );
  row(
    appearance,
    "Density",
    select(
      [
        ["comfortable", "Comfortable"],
        ["compact", "Compact"],
      ],
      prefs.density,
      (value) => {
        prefs.density = value as Prefs["density"];
        persist();
      },
    ),
  );
  row(
    appearance,
    "Editor font",
    select(
      [
        ["serif", "Serif"],
        ["sans", "Sans"],
        ["mono", "Mono"],
      ],
      prefs.font,
      (value) => {
        prefs.font = value as Prefs["font"];
        persist();
      },
    ),
  );
  const importObsidian = h("button", "settings-btn", "Import appearance…");
  importObsidian.type = "button";
  importObsidian.addEventListener("click", () => void importObsidianAppearance());
  row(
    appearance,
    "From Obsidian",
    importObsidian,
    "Reads .obsidian/appearance.json for theme, font size and text font. The vault is not modified.",
  );

  const sizeControl = h("div", "settings-control");
  const size = h("input", "settings-range");
  size.type = "range";
  size.min = "13";
  size.max = "22";
  size.step = "0.5";
  size.value = String(prefs.fontSize);
  const sizeValue = h("span", "settings-value", `${prefs.fontSize}px`);
  size.addEventListener("input", () => {
    prefs.fontSize = Number(size.value);
    sizeValue.textContent = `${prefs.fontSize}px`;
    persist();
  });
  sizeControl.append(size, sizeValue);
  row(appearance, "Font size", sizeControl);

  row(
    appearance,
    "Line width",
    select(
      [
        ["620", "Narrow"],
        ["760", "Medium"],
        ["860", "Wide"],
        ["1020", "Full"],
      ],
      String(prefs.lineWidth),
      (value) => {
        prefs.lineWidth = Number(value);
        persist();
      },
    ),
  );

  const editing = section("Editing");
  row(
    editing,
    "Autosave",
    select(
      [
        ["250", "250 ms"],
        ["500", "500 ms"],
        ["1000", "1 second"],
      ],
      String(prefs.autosave),
      (value) => {
        prefs.autosave = Number(value);
        savePrefs(prefs);
      },
    ),
  );
  row(
    editing,
    "Spellcheck",
    checkbox(prefs.spellcheck, (value) => {
      prefs.spellcheck = value;
      savePrefs(prefs);
      editor?.setSpellcheck(value);
    }),
    "Browser spellchecking while you write.",
  );
  row(
    editing,
    "Line numbers",
    checkbox(prefs.lineNumbers, (value) => {
      prefs.lineNumbers = value;
      persist();
    }),
  );

  const files = section("Files");
  const folderChoices: Array<[string, string]> = [
    ["", "Helio root"],
    ["Inbox", "Inbox"],
  ];
  for (const folder of [...folders].sort((a, b) => a.localeCompare(b))) {
    if (folder !== "Inbox") folderChoices.push([folder, folder]);
  }
  if (!folderChoices.some(([value]) => value === prefs.newNoteFolder)) {
    folderChoices.unshift([prefs.newNoteFolder, prefs.newNoteFolder]);
  }
  row(
    files,
    "New notes go to",
    select(folderChoices, prefs.newNoteFolder, (value) => {
      prefs.newNoteFolder = value;
      savePrefs(prefs);
    }),
  );
  row(
    files,
    "Restore last note",
    checkbox(prefs.restoreLast, (value) => {
      prefs.restoreLast = value;
      savePrefs(prefs);
    }),
    "Reopen the note you had open when Helio last quit.",
  );

  const sync = isMobilePreview ? null : section("Sync — experimental");
  if (sync) {
    sync.append(
      h(
        "p",
        "settings-warning",
        "Alpha transport. Deletions, renames and attachments are not synchronised; a deleted or renamed note can reappear on another device. Back up before syncing.",
      ),
    );
    const syncTarget = h("div", "settings-control settings-path-block");
    syncTarget.append(
      h("span", "settings-path", prefs.syncFolder || "No folder chosen"),
    );
    const choose = h("button", "settings-btn", "Choose…");
    choose.type = "button";
    choose.addEventListener("click", () => void chooseSyncFolder());
    syncTarget.append(choose);
    row(
      sync,
      "Shared folder",
      syncTarget,
      "A folder both devices can see: iCloud, Dropbox, a network drive. Notes stay Markdown; snapshots are JSON.",
    );

    const syncNowButton = h("button", "settings-btn", "Sync now");
    syncNowButton.type = "button";
    syncNowButton.disabled = !prefs.syncFolder;
    syncNowButton.addEventListener("click", () => void runSync());
    row(
      sync,
      "Run a sync",
      syncNowButton,
      lastSyncReport
        ? `Last: ${lastSyncReport.pulled} pulled · ${lastSyncReport.pushed} pushed`
        : "Pulls peers, merges, then publishes this replica.",
    );
    if (lastSyncReport && lastSyncReport.merged.length > 0) {
      const mergedList = h("div", "plugin-audit");
      mergedList.append(h("div", "plugin-audit-title", "Merged notes"));
      for (const path of lastSyncReport.merged.slice(0, 8)) {
        mergedList.append(h("div", "", path));
      }
      sync.append(mergedList);
    }
  }

  const licensing = section("Licence");
  const licenseBox = h("div", "settings-control settings-path-block");
  licenseBox.append(h("span", "settings-path", licenseLabel()));
  if (license?.error) licenseBox.append(h("span", "settings-hint", license.error));
  licensing.append(licenseBox);
  const licenceActions = h("div", "settings-control");
  const importButton = h("button", "settings-btn", "Import licence…");
  importButton.type = "button";
  importButton.addEventListener("click", () => void importLicense());
  licenceActions.append(importButton);
  if (isPro()) {
    const remove = h("button", "settings-btn", "Remove");
    remove.type = "button";
    remove.addEventListener("click", () => void removeLicense());
    licenceActions.append(remove);
  }
  row(
    licensing,
    isPro() ? "Helio Pro is active" : "Helio Free",
    licenceActions,
    isPro()
      ? "Licence verified offline. Your notes and preferences are unchanged."
      : "Pro unlocks split preview, saved searches and unlinked mentions. Import a licence you received after purchase.",
  );

  const updates = section("Updates");
  if (isIOS) {
    updates.append(
      h(
        "p",
        "settings-section-hint",
        "Updates are delivered by the App Store when an iOS build is available.",
      ),
    );
  } else {
    const updateButton = h("button", "settings-btn", "Check now");
    updateButton.type = "button";
    updateButton.addEventListener("click", () => void checkForUpdates(true));
    row(
      updates,
      "Check for updates",
      updateButton,
      isAndroid
        ? "Downloads are opened in your browser; Android asks you to confirm each install. Your notes stay in place."
        : "Uses the signed release feed. The check sends no notes, file names or folder information.",
    );
    row(
      updates,
      "Check automatically",
      checkbox(prefs.autoUpdate, (value) => {
        prefs.autoUpdate = value;
        savePrefs(prefs);
      }),
      "After launch, quietly ask whether a newer release exists.",
    );
  }

  const backups = isMobilePreview ? null : section("Backup");
  if (backups) {
    const backupButton = h("button", "settings-btn", "Back up now…");
    backupButton.type = "button";
    backupButton.addEventListener("click", () => void backupCompendium());
    row(
      backups,
      "Create a backup",
      backupButton,
      "A verified folder with notes, attachments, plugin grants and sync state. The disposable index and trash are excluded.",
    );

    const restoreButton = h("button", "settings-btn", "Restore…");
    restoreButton.type = "button";
    restoreButton.addEventListener("click", () => void restoreCompendium());
    row(
      backups,
      "Restore",
      restoreButton,
      "Verifies every checksum and restores into an empty folder. An existing note is never overwritten.",
    );
  }

  const compendium = section("Helio");
  const pathBlock = h("div", "settings-control settings-path-block");
  pathBlock.append(h("span", "settings-path", info.root));
  row(compendium, "Location", pathBlock);

  const rebuild = h("button", "settings-btn", "Rebuild index");
  rebuild.type = "button";
  rebuild.addEventListener("click", () => void rebuildIndex());
  row(
    compendium,
    "Index",
    rebuild,
    "Safe: deletes .helio/index.sqlite and re-reads every note.",
  );

  if (isMobilePreview) {
    row(
      compendium,
      "Mobile preview",
      h("span", "settings-hint", "Folder switching and sync are desktop-only for now."),
    );
  } else {
    const openAnother = h("button", "settings-btn", "Open another Helio folder…");
    openAnother.type = "button";
    openAnother.addEventListener("click", () => {
      closeSettings();
      void pickVault();
    });
    row(compendium, "Switch", openAnother);
  }

  const pluginsSection = section("Plugins");
  renderPluginCards(pluginsSection);

  const about = section("About");
  const aboutBox = h("div", "settings-about");
  const version = h("div", "", "Helio 0.1.0");
  aboutBox.append(
    version,
    h(
      "div",
      "",
      "Core: helio-core 0.1.0 · App licence FSL-1.1-ALv2 · Core licence Apache-2.0",
    ),
    h("div", "", "No telemetry. Your notes never leave this machine."),
  );
  about.append(aboutBox);
  void getVersion()
    .then((value) => {
      version.textContent = `Helio ${value}`;
    })
    .catch(() => {});
}

async function rebuildIndex(): Promise<void> {
  if (!info) return;
  closeSettings();
  showSplash("Rebuilding the index…");
  try {
    const fresh = await api.rebuildIndex();
    await enterVault(fresh);
  } catch (error) {
    renderWelcome(message(error));
    toast(message(error));
  }
}

async function currentVersion(): Promise<string> {
  try {
    return await getVersion();
  } catch {
    return "0.1.0";
  }
}

async function checkForUpdates(manual: boolean): Promise<void> {
  if (isAndroid) {
    await checkForAndroidUpdate(manual);
    return;
  }
  if (isIOS) {
    if (manual) toast("Updates are delivered by the App Store.");
    return;
  }
  try {
    const update = await checkDesktopUpdate();
    if (!update) {
      if (manual) toast("Helio is up to date.");
      return;
    }
    if (manual) {
      await offerDesktopUpdate(update);
    } else {
      toast(`Helio ${update.version} is available.`, {
        label: "Install",
        onAction: () => void offerDesktopUpdate(update),
      });
    }
  } catch (error) {
    if (manual) toast(`Update check failed: ${message(error)}`);
  }
}

async function offerDesktopUpdate(update: Update): Promise<void> {
  const confirmed = await askConfirm(
    `Update to Helio ${update.version}?`,
    update.body?.trim() ||
      "A signed release is ready. Helio will download it, verify the signature, and restart.",
    "Download & install",
  );
  if (!confirmed) return;
  if (dirty) await saveNow();
  if (dirty) {
    toast("The open note still has unsaved changes, so the update was not installed.");
    return;
  }
  try {
    toast(`Downloading Helio ${update.version}…`);
    await installDesktopUpdate(update, () => {});
  } catch (error) {
    toast(`Update failed: ${message(error)}`);
  }
}

async function checkForAndroidUpdate(manual: boolean): Promise<void> {
  try {
    const version = await currentVersion();
    const update = await checkAndroidUpdate(version);
    if (!update) {
      if (manual) toast("Helio is up to date.");
      return;
    }
    if (manual) {
      await offerAndroidUpdate(update);
    } else {
      toast(`Helio ${update.version} is available.`, {
        label: "Download",
        onAction: () => void offerAndroidUpdate(update),
      });
    }
  } catch (error) {
    if (manual) toast(`Update check failed: ${message(error)}`);
  }
}

async function offerAndroidUpdate(update: AndroidUpdate): Promise<void> {
  const notes = update.notes.trim().slice(0, 600);
  const confirmed = await askConfirm(
    `Download Helio ${update.version}?`,
    `${notes ? `${notes}\n\n` : ""}This opens the signed APK in your browser (${formatBytes(
      update.size,
    )}). Android will ask you to confirm the install. Your notes stay in place.`,
    "Download APK",
  );
  if (!confirmed) return;
  try {
    await downloadAndroidUpdate(update);
    toast("Download started. Open the APK to install the update.");
  } catch (error) {
    toast(`Could not open the download: ${message(error)}`);
  }
}

async function importObsidianAppearance(): Promise<void> {
  try {
    const picked = await openDialog({
      directory: true,
      multiple: false,
      title: "Choose an Obsidian vault",
    });
    if (typeof picked !== "string" || !picked) return;
    const appearance = await api.importObsidianAppearance(picked);
    if (appearance.theme === "obsidian") prefs.theme = "dark";
    else if (appearance.theme === "moonstone") prefs.theme = "light";
    else if (appearance.theme === "system") prefs.theme = "system";
    if (appearance.base_font_size) {
      prefs.fontSize = Math.min(22, Math.max(13, appearance.base_font_size));
    }
    const font = (appearance.text_font ?? "").toLowerCase();
    if (font.includes("mono")) prefs.font = "mono";
    else if (font.includes("serif")) prefs.font = "serif";
    else if (font) prefs.font = "sans";
    savePrefs(prefs);
    applyPrefs(prefs, systemAccent);
    renderSettings();
    toast("Imported Obsidian appearance. The vault was not modified.");
  } catch (error) {
    toast(`Could not import Obsidian appearance: ${message(error)}`);
  }
}

async function backupCompendium(): Promise<void> {
  try {
    const picked = await openDialog({
      directory: true,
      multiple: false,
      title: "Choose where to save the backup",
    });
    if (typeof picked !== "string" || !picked) return;
    const report = await api.backupCompendium(picked);
    toast(
      `Backed up ${formatNumber(report.files)} files (${formatBytes(report.bytes)}) to ${report.root}.`,
    );
  } catch (error) {
    toast(`Backup failed: ${message(error)}`);
  }
}

async function restoreCompendium(): Promise<void> {
  try {
    const source = await openDialog({
      directory: true,
      multiple: false,
      title: "Choose a Helio backup",
    });
    if (typeof source !== "string" || !source) return;
    const destination = await openDialog({
      directory: true,
      multiple: false,
      title: "Choose an empty folder for the restored Helio",
    });
    if (typeof destination !== "string" || !destination) return;

    const confirmed = await askConfirm(
      "Restore this backup?",
      `Helio will verify every file, restore into ${destination}, and open the restored Helio. The destination must be empty.`,
      "Restore",
    );
    if (!confirmed) return;

    const restored = await api.restoreCompendium(source, destination);
    closeSettings();
    await enterVault(restored);
    toast(`Restored ${formatNumber(restored.notes.length)} notes.`);
  } catch (error) {
    toast(`Restore failed: ${message(error)}`);
  }
}

async function openGraph(whole: boolean): Promise<void> {
  if (!shell) return;
  if (!whole && !current) {
    toast("Open a note first, or use the all-notes graph.");
    return;
  }

  graphCleanup?.();
  graphCleanup = null;
  shell.graphCanvas.replaceChildren();
  graphOpen = true;
  shell.graphPanel.hidden = false;
  shell.graphLocal.classList.toggle("active", !whole);
  shell.graphAll.classList.toggle("active", whole);
  shell.graphLocal.disabled = !current;
  shell.graphHint.textContent = "Building graph…";

  try {
    const data = await api.graph(whole ? null : current?.path ?? null, whole);
    if (!graphOpen) return;
    graphCleanup = renderGraph(shell.graphCanvas, data, (node) => {
      void openGraphNode(node);
    });
    const parts = [
      `${formatNumber(data.nodes.length)} notes`,
      `${formatNumber(data.edges.length)} links`,
    ];
    if (data.truncated) parts.push("showing a subset");
    shell.graphHint.textContent = `${parts.join(" · ")} — click a node to open it`;
  } catch (error) {
    closeGraph();
    toast(`Could not build the graph: ${message(error)}`);
  }
}

async function openGraphNode(node: GraphNode): Promise<void> {
  closeGraph();
  if (node.path) await openNote(node.path);
  else await followWikiLink(node.label);
}

function closeGraph(): void {
  graphOpen = false;
  if (graphCleanup) {
    graphCleanup();
    graphCleanup = null;
  }
  if (shell) {
    shell.graphPanel.hidden = true;
    shell.graphCanvas.replaceChildren();
  }
}

function renderStats(
  stats: Stats,
  openMs?: number,
  parsed?: number,
  partial = false,
): void {
  if (!shell) return;
  const rows: HTMLElement[] = [];
  const row = (label: string, value: string) => {
    const r = h("div", "stat");
    r.append(h("span", "stat-label", label), h("span", "stat-value", value));
    rows.push(r);
  };
  const unknown = partial ? "…" : "0";
  row("notes", formatNumber(stats.notes));
  row("links", partial ? unknown : formatNumber(stats.links));
  row("unresolved", partial ? unknown : formatNumber(stats.unresolved));
  row("tags", partial ? unknown : formatNumber(stats.tags));
  row("blocks", partial ? unknown : formatNumber(stats.blocks));
  row(
    "index",
    stats.db_mb < 1
      ? `${Math.max(1, Math.round(stats.db_mb * 1024))} KB`
      : `${stats.db_mb.toFixed(1)} MB`,
  );
  if (openMs !== undefined) {
    row("opened in", `${openMs.toFixed(0)} ms`);
  }
  if (parsed !== undefined) {
    row("parsed now", formatNumber(parsed));
  }
  shell.stats.replaceChildren(...rows);
}

async function refreshStats(): Promise<void> {
  try {
    const stats = await api.vaultStats();
    renderStats(stats);
  } catch {
    // ignore
  }
}

/* -------------------------------------------------- external file changes */

function onVaultChanged(paths: string[]): void {
  const markdown = paths.filter((p) => p.toLowerCase().endsWith(".md"));
  if (markdown.length === 0) return;
  for (const path of markdown) pendingVaultPaths.add(path);
  window.clearTimeout(vaultTimer);
  vaultTimer = window.setTimeout(() => void flushExternal(), 120);
}

async function flushExternal(): Promise<void> {
  const paths = [...pendingVaultPaths];
  pendingVaultPaths.clear();
  if (paths.length === 0) return;
  try {
    const outcome = await api.syncExternal(paths);
    // Our own saves echo back through the watcher with nothing changed; do not
    // rebuild a 50,000-item list for them.
    let changed = false;
    for (const meta of outcome.updates) {
      const previous = byPath.get(meta.path);
      if (!previous || previous.title !== meta.title) {
        byPath.set(meta.path, meta);
        addFolderChain(meta.path);
        changed = true;
      }
    }
    for (const removed of outcome.removed) {
      if (byPath.delete(removed)) changed = true;
    }
    if (changed) {
      rebuildIndexes();
      renderList();
    }

    if (current && paths.includes(current.path) && !dirty) {
      const quiet = Date.now() - lastSavedAt > 1500;
      if (quiet) {
        const fresh = await api.readNote(current.path);
        if (fresh.contents !== editor?.value) applyExternal(fresh);
      }
    }
    if (outcome.parsed > 0) void refreshStats();
  } catch {
    // The next event retries; a stale index is better than a broken UI.
  }
}

function applyExternal(fresh: NoteContent): void {
  if (!editor) return;
  // Never swap a huge external edit into the editor; the read-only placeholder
  // stays and the file is safe on disk.
  if (fresh.contents.length > 2_000_000) return;
  readOnly = false;
  editor.setReadOnly(false);
  current = fresh;
  lineEnding = fresh.contents.includes("\r\n") ? "\r\n" : "\n";
  editor.setValue(fresh.contents.replace(/\r\n/g, "\n"));
  dirty = false;
  lastSavedAt = Date.now();
  const tab = tabs.find((item) => item.path === fresh.path);
  if (tab) tab.title = fresh.title;
  renderTabs();
  renderProperties(fresh.contents);
  if (shell) {
    shell.title.textContent = fresh.title;
    setWords(fresh.words);
    setSaveState("Reloaded from disk");
  }
}

function rebuildIndexes(): void {
  notes = [...byPath.values()].sort((a, b) =>
    a.title.localeCompare(b.title, undefined, { sensitivity: "base" }),
  );
  byTitle = new Map(notes.map((n) => [n.title.toLowerCase(), n]));
  byPathLower = new Map(notes.map((n) => [n.path.toLowerCase(), n]));
  treeDirty = true;
  editor?.refreshWikiLinks();
}

/// Adds a note to the in-memory model without re-reading the vault.
function registerNote(meta: NoteMeta, expand: boolean): void {
  byPath.set(meta.path, meta);
  addFolderChain(meta.path);
  rebuildIndexes();
  if (expand) expandAncestors(meta.path);
  renderList();
}

/* --------------------------------------------------------------- palette */

function openPalette(mode: PaletteMode, folder: string | null = null): void {
  if (!shell) return;
  paletteMode = mode;
  paletteFolder = folder;
  const noteFolder = folder ?? prefs.newNoteFolder;
  paletteIndex = 0;
  shell.palette.hidden = false;
  shell.paletteInput.value = "";
  shell.paletteInput.placeholder =
    mode === "new"
      ? noteFolder
        ? `New note in ${noteFolder}…`
        : "New note at the Helio root…"
      : mode === "folder"
        ? folder
          ? `New folder in ${folder}…`
          : "New folder name…"
        : "Jump to a note…";
  renderPalette();
  shell.paletteInput.focus();
}

function closePalette(): void {
  if (!shell) return;
  shell.palette.hidden = true;
}

function filteredNotes(needle: string): NoteMeta[] {
  if (!needle) return notes.slice(0, 60);
  const scored: { meta: NoteMeta; score: number }[] = [];
  for (const meta of notes) {
    const title = meta.title.toLowerCase();
    let score = -1;
    if (title.startsWith(needle)) score = 0;
    else if (title.includes(needle)) score = 1;
    else if (meta.path.toLowerCase().includes(needle)) score = 2;
    if (score >= 0) scored.push({ meta, score });
    if (scored.length > 2000) break;
  }
  scored.sort(
    (a, b) =>
      a.score - b.score ||
      a.meta.title.localeCompare(b.meta.title, undefined, { sensitivity: "base" }),
  );
  return scored.slice(0, 60).map((s) => s.meta);
}

function builtinActions(): PaletteAction[] {
  const actions: PaletteAction[] = [
    {
      title: "New note",
      hint: "⌘N",
      run: () => openPalette("new"),
    },
    {
      title: "Quick capture",
      hint: "⌘⇧C",
      run: () => openQuickCapture(),
    },
    {
      title: "New folder",
      hint: "⌘⇧N",
      run: () => openPalette("folder"),
    },
    {
      title: focusMode ? "Exit focus mode" : "Enter focus mode",
      hint: "⌘⇧D",
      run: () => toggleFocusMode(),
    },
    {
      title: "Toggle split preview",
      hint: "⌘\\",
      run: () => toggleSplit(),
    },
    {
      title: "Toggle link graph",
      hint: "graph",
      run: () => {
        if (graphOpen) closeGraph();
        else void openGraph(!current);
      },
    },
    {
      title: "Search notes",
      hint: "⌘⇧F",
      run: () => focusSearch(),
    },
    {
      title: "Settings",
      hint: "⌘,",
      run: () => openSettings(),
    },
  ];
  if (current) {
    actions.unshift(
      {
        title: isPinned(current.path) ? "Unpin this note" : "Pin this note",
        hint: current.path,
        run: () => togglePin(),
      },
      {
        title: "Rename or move this note",
        hint: current.path,
        run: () => void renameCurrentNote(),
      },
      {
        title: "Delete this note",
        hint: current.path,
        run: () => void deleteCurrentNote(),
      },
    );
  }
  if (!isMobilePreview) {
    actions.push(
      {
        title: "Create a verified backup",
        hint: "Settings → Backup",
        run: () => void backupCompendium(),
      },
      {
        title: "Check for updates",
        hint: "signed release feed",
        run: () => void checkForUpdates(true),
      },
    );
  }
  return actions;
}

function renderPalette(): void {
  if (!shell) return;
  const needle = shell.paletteInput.value.trim().toLowerCase();

  if (paletteMode === "new" || paletteMode === "folder") {
    paletteRows = [];
    const isNote = paletteMode === "new";
    const typed = shell.paletteInput.value.trim();
    const row = h("button", "palette-item active");
    row.type = "button";
    row.append(
      h("span", "title", typed.length > 0 ? typed : isNote ? "Untitled" : "New folder"),
      h(
        "span",
        "hint",
        typed.length > 0 ? "↵ create" : isNote ? "type a title" : "type a name",
      ),
    );
    row.addEventListener("click", () => void submitPalette());
    shell.paletteList.replaceChildren(row);
    return;
  }

  const actions = builtinActions().filter((action) => {
    if (!needle) return true;
    return (
      action.title.toLowerCase().includes(needle) ||
      action.hint.toLowerCase().includes(needle)
    );
  });
  const commands = enabledCommands().filter((command) => {
    if (!needle) return true;
    return (
      command.title.toLowerCase().includes(needle) ||
      command.pluginName.toLowerCase().includes(needle)
    );
  });
  const noteMatches = filteredNotes(needle);
  paletteRows = [
    ...actions.map((action) => ({ kind: "action" as const, action })),
    ...commands.map((command) => ({ kind: "command" as const, command })),
    ...noteMatches.map((meta) => ({ kind: "note" as const, meta })),
  ];
  if (paletteRows.length === 0) {
    shell.paletteList.replaceChildren(h("div", "rail-empty", "Nothing matches."));
    return;
  }
  if (paletteIndex >= paletteRows.length) paletteIndex = 0;
  const rows = paletteRows.map((entry, index) => {
    const row = h("button", "palette-item" + (index === paletteIndex ? " active" : ""));
    row.type = "button";
    if (entry.kind === "action") {
      row.append(
        h("span", "title", entry.action.title),
        h("span", "path", entry.action.hint),
        h("span", "hint", "run"),
      );
      row.addEventListener("click", () => {
        closePalette();
        void entry.action.run();
      });
    } else if (entry.kind === "command") {
      row.append(
        h("span", "title", entry.command.title),
        h("span", "path", entry.command.pluginName),
        h("span", "hint", "run"),
      );
      row.addEventListener("click", () => void runPluginCommand(entry.command));
    } else {
      row.append(h("span", "title", entry.meta.title));
      const folder = folderOf(entry.meta.path);
      if (folder) row.append(h("span", "path", folder));
      row.addEventListener("click", () => {
        closePalette();
        void openNote(entry.meta.path);
      });
    }
    return row;
  });
  shell.paletteList.replaceChildren(...rows);
}

function onPaletteKey(event: KeyboardEvent): void {
  if (!shell) return;
  if (event.key === "Escape") {
    event.preventDefault();
    closePalette();
    return;
  }
  if (event.key === "Enter") {
    event.preventDefault();
    void submitPalette();
    return;
  }
  if (paletteMode === "open" && (event.key === "ArrowDown" || event.key === "ArrowUp")) {
    event.preventDefault();
    if (paletteRows.length === 0) return;
    const delta = event.key === "ArrowDown" ? 1 : -1;
    paletteIndex = (paletteIndex + delta + paletteRows.length) % paletteRows.length;
    renderPalette();
    const active = shell.paletteList.querySelector<HTMLElement>(".palette-item.active");
    active?.scrollIntoView({ block: "nearest" });
  }
}

async function submitPalette(): Promise<void> {
  if (!shell) return;

  if (paletteMode === "folder") {
    const name = shell.paletteInput.value.trim();
    if (!name) return;
    const path = paletteFolder ? `${paletteFolder}/${name}` : name;
    closePalette();
    try {
      const created = await api.createFolder(path);
      addDir(created);
      if (paletteFolder) expanded.add(paletteFolder);
      expanded.add(created);
      treeDirty = true;
      saveExpanded();
      renderList();
      toast(`Created folder ${created}`);
    } catch (error) {
      toast(`Could not create the folder: ${message(error)}`);
    }
    return;
  }

  if (paletteMode === "new") {
    const title = shell.paletteInput.value.trim();
    if (!title) return;
    closePalette();
    try {
      const created = await api.createNote(
        title,
        paletteFolder ?? prefs.newNoteFolder,
      );
      registerNote({ path: created.path, title: created.title }, true);
      await openNote(created.path);
      editor?.focusEnd();
      void refreshStats();
    } catch (error) {
      toast(`Could not create the note: ${message(error)}`);
    }
    return;
  }

  const chosen = paletteRows[paletteIndex];
  if (!chosen) return;
  closePalette();
  if (chosen.kind === "action") await chosen.action.run();
  else if (chosen.kind === "command") await runPluginCommand(chosen.command);
  else await openNote(chosen.meta.path);
}

/* ------------------------------------------------------------- shortcuts */

function bindGlobalKeys(): void {
  document.addEventListener("keydown", (event) => {
    if (attachmentView && event.key === "Escape") {
      event.preventDefault();
      closeAttachment();
      return;
    }
    if (contextMenu && event.key === "Escape") {
      event.preventDefault();
      closeContextMenu();
      return;
    }
    if (shell && !shell.confirm.hidden) {
      if (event.key === "Escape") {
        event.preventDefault();
        closeConfirm(false);
      } else if (event.key === "Enter") {
        event.preventDefault();
        closeConfirm(true);
      }
      return;
    }
    if (event.key === "Escape" && shell && !shell.settings.hidden) {
      event.preventDefault();
      closeSettings();
      return;
    }
    if (event.key === "Escape" && graphOpen && (!shell || shell.palette.hidden)) {
      event.preventDefault();
      closeGraph();
      return;
    }
    const mod = event.metaKey || event.ctrlKey;
    if (!mod) return;
    const key = event.key.toLowerCase();
    if (key === "k") {
      event.preventDefault();
      if (shell) openPalette("open");
    } else if (key === "f" && event.shiftKey) {
      event.preventDefault();
      focusSearch();
    } else if (key === "\\") {
      event.preventDefault();
      toggleSplit();
    } else if (key === "d" && event.shiftKey) {
      event.preventDefault();
      toggleFocusMode();
    } else if (key === "n" && event.shiftKey) {
      event.preventDefault();
      openPalette("folder");
    } else if (key === "n") {
      event.preventDefault();
      openPalette("new");
    } else if (key === "s") {
      event.preventDefault();
      void saveNow();
    } else if (key === ",") {
      event.preventDefault();
      if (shell) openSettings();
    }
  });
}

function focusSearch(): void {
  if (!shell) return;
  shell.search.focus();
  shell.search.select();
}

/* ---------------------------------------------------------------- toasts */

function toast(text: string, action?: { label: string; onAction: () => void }): void {
  const node = document.createElement("div");
  node.className = "toast";
  node.setAttribute("role", "status");
  node.append(h("span", "toast-text", text));
  let timer: number | undefined;
  const dismiss = () => {
    if (timer !== undefined) window.clearTimeout(timer);
    node.style.opacity = "0";
    node.style.transition = "opacity 200ms";
    window.setTimeout(() => node.remove(), 220);
  };
  if (action) {
    const button = h("button", "toast-action", action.label);
    button.type = "button";
    button.addEventListener("click", () => {
      dismiss();
      action.onAction();
    });
    node.append(button);
  }
  toastHost.append(node);
  timer = window.setTimeout(dismiss, action ? 10000 : 6000);
}

function renderStartupError(error: unknown): void {
  appRoot.replaceChildren();
  const box = h("div", "startup-error");
  box.append(h("h1", "", "Helio could not start"));
  const detail = h(
    "pre",
    "",
    error instanceof Error && error.stack ? error.stack : message(error),
  );
  box.append(detail);
  const reload = h("button", "btn primary", "Reload");
  reload.type = "button";
  reload.addEventListener("click", () => window.location.reload());
  box.append(reload);
  appRoot.append(box);
}

window.addEventListener("error", (event) => {
  if (appRoot.childElementCount === 0) {
    renderStartupError(event.error ?? event.message);
  }
});
window.addEventListener("unhandledrejection", (event) => {
  if (appRoot.childElementCount === 0) {
    renderStartupError(event.reason);
  }
});

void boot().catch((error) => {
  console.error(error);
  renderStartupError(error);
});
