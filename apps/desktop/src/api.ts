import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export interface NoteMeta {
  path: string;
  title: string;
}

export interface Stats {
  notes: number;
  links: number;
  unresolved: number;
  tags: number;
  blocks: number;
  db_mb: number;
}

export interface VaultInfo {
  root: string;
  name: string;
  notes: NoteMeta[];
  folders: string[];
  stats: Stats;
  open_ms: number;
  parsed: number;
  unchanged: number;
  stats_partial: boolean;
}

export interface NoteContent {
  path: string;
  title: string;
  contents: string;
  words: number;
}

export interface SaveResult {
  words: number;
  parsed: number;
  title: string;
}

export interface DeletedNote {
  path: string;
  trash_id: string;
}

export interface LicenseStatus {
  valid: boolean;
  edition: string;
  id: string | null;
  entitlements: string[];
  updates_until_ms: number | null;
  expires_at_ms: number | null;
  error: string | null;
}

export interface BackupReport {
  root: string;
  files: number;
  bytes: number;
}

export interface SearchHit {
  path: string;
  title: string;
  snippet: string;
  score: number;
}

export interface HistoryEntry {
  id: string;
  ts_ms: number;
  size: number;
}

export interface ObsidianAppearance {
  theme: string | null;
  base_font_size: number | null;
  interface_font: string | null;
  text_font: string | null;
}

export interface Attachment {
  path: string;
  data: string;
}

export interface Heading {
  level: number;
  text: string;
  line: number;
}

export interface Link {
  target: string;
  anchor: string | null;
  resolved: boolean;
  kind: string;
}

export interface GraphNode {
  id: string;
  label: string;
  path: string | null;
  degree: number;
  missing: boolean;
}

export interface GraphEdge {
  source: string;
  target: string;
}

export interface GraphData {
  nodes: GraphNode[];
  edges: GraphEdge[];
  focus: string | null;
  truncated: boolean;
}

export interface PluginCommand {
  id: string;
  title: string;
}

export interface PluginInfo {
  id: string;
  name: string;
  version: string;
  description: string;
  tier: string;
  state: "enabled" | "consent" | "disabled" | "invalid";
  capabilities: string[];
  missing: string[];
  commands: PluginCommand[];
  has_style: boolean;
  error: string | null;
}

export interface AuditEntry {
  ts: number;
  plugin: string;
  capability: string;
  action: string;
  detail: string;
}

export interface PluginsView {
  plugins: PluginInfo[];
  audit: AuditEntry[];
  errors: string[];
}

export interface SyncReport {
  pulled: number;
  merged: string[];
  pushed: number;
  peers: number;
}

export interface PluginRun {
  path: string;
  title: string;
  created: boolean;
}

export interface SyncOutcome {
  parsed: number;
  updates: NoteMeta[];
  removed: string[];
}

export interface IndexProgress {
  stage: string;
  done: number;
  total: number;
}

// One-word argument names on purpose: Tauri maps snake_case parameters to
// camelCase in JS, and single words sidestep that entirely.
export const api = {
  openVault: (path: string) => invoke<VaultInfo>("open_vault", { path }),
  restoreVault: () => invoke<VaultInfo | null>("restore_vault"),
  rebuildIndex: () => invoke<VaultInfo>("rebuild_index"),
  createSampleVault: () => invoke<VaultInfo>("create_sample_vault"),
  listNotes: () => invoke<NoteMeta[]>("list_notes"),
  readNote: (path: string) => invoke<NoteContent>("read_note", { path }),
  saveNote: (path: string, contents: string) =>
    invoke<SaveResult>("save_note", { path, contents }),
  deleteNote: (path: string) =>
    invoke<DeletedNote>("delete_note", { path }),
  moveNote: (from: string, to: string) =>
    invoke<NoteContent>("move_note", { from, to }),
  restoreNote: (trashId: string) =>
    invoke<NoteContent>("restore_note", { trashId }),
  backupCompendium: (destination: string) =>
    invoke<BackupReport>("backup_compendium", { destination }),
  restoreCompendium: (source: string, destination: string) =>
    invoke<VaultInfo>("restore_compendium", { source, destination }),
  createNote: (title: string, folder: string | null = null) =>
    invoke<NoteContent>("create_note", { title, folder }),
  createFolder: (path: string) => invoke<string>("create_folder", { path }),
  createNoteAt: (target: string) => invoke<NoteContent>("create_note_at", { target }),
  search: (
    text: string,
    tag: string | null = null,
    folder: string | null = null,
    limit = 50,
  ) => invoke<SearchHit[]>("search", { text, tag, folder, limit }),
  backlinks: (path: string) => invoke<NoteMeta[]>("backlinks", { path }),
  unlinked: (path: string) => invoke<NoteMeta[]>("unlinked", { path }),
  history: (path: string) => invoke<HistoryEntry[]>("history", { path }),
  restoreHistory: (path: string, id: string) =>
    invoke<NoteContent>("restore_history", { path, id }),
  headings: (path: string) => invoke<Heading[]>("headings", { path }),
  readAttachment: (path: string) =>
    invoke<Attachment>("read_attachment", { path }),
  importObsidianAppearance: (root: string) =>
    invoke<ObsidianAppearance>("import_obsidian_appearance", { root }),
  outgoing: (path: string) => invoke<Link[]>("outgoing", { path }),
  graph: (focus: string | null, whole: boolean) =>
    invoke<GraphData>("graph", { focus, whole }),
  plugins: () => invoke<PluginsView>("plugins"),
  grantPlugin: (id: string) => invoke<PluginsView>("grant_plugin", { id }),
  revokePlugin: (id: string) => invoke<PluginsView>("revoke_plugin", { id }),
  installExamplePlugin: () => invoke<PluginsView>("install_example_plugin"),
  runPluginCommand: (plugin: string, command: string) =>
    invoke<PluginRun>("run_plugin_command", { plugin, command }),
  pluginStyles: () => invoke<string>("plugin_styles"),
  syncNow: (folder: string) => invoke<SyncReport>("sync_now", { folder }),
  syncExternal: (paths: string[]) => invoke<SyncOutcome>("sync_external", { paths }),
  vaultStats: () => invoke<Stats>("vault_stats"),
  systemAccent: () => invoke<string | null>("system_accent_color"),
  licenseStatus: () => invoke<LicenseStatus>("license_status"),
  activateLicense: (token: string) =>
    invoke<LicenseStatus>("activate_license", { token }),
  deactivateLicense: () => invoke<LicenseStatus>("deactivate_license"),
  onIndexProgress: (cb: (p: IndexProgress) => void): Promise<UnlistenFn> =>
    listen<IndexProgress>("index-progress", (event) => cb(event.payload)),
  onVaultChanged: (cb: (paths: string[]) => void): Promise<UnlistenFn> =>
    listen<string[]>("vault-changed", (event) => cb(event.payload)),
};
