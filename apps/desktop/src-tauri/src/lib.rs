//! The Tauri shell for Helio. All vault logic lives in `helio_core`; this crate
//! owns the window, the IPC surface and small UI concerns like "which vault was
//! open last".
//!
//! Blocking work (opening an index, syncing, parsing, searching) is pushed onto
//! the blocking pool so the webview never waits on the async runtime's threads.

mod license;
use helio_core::index::Outgoing;
use helio_core::plugins::{self, PluginHost, PluginState};
use helio_core::search::SearchQuery;
use helio_core::sync::{SyncEngine, SyncReport};
use helio_core::{
    Index, IndexOptions, LinkKind, NoteRow, Stage, Vault, VaultWatcher, WatchOptions,
};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tauri::{AppHandle, Emitter, Manager, State};

struct Session {
    vault: Vault,
    index: Index,
}

#[derive(Default)]
struct AppState {
    session: Arc<Mutex<Option<Session>>>,
    watcher: Arc<Mutex<Option<VaultWatcher>>>,
}

#[derive(Serialize, Clone)]
struct NoteMeta {
    path: String,
    title: String,
}

#[derive(Serialize, Clone)]
struct StatsDto {
    notes: u64,
    links: u64,
    unresolved: u64,
    tags: u64,
    blocks: u64,
    db_mb: f64,
}

#[derive(Serialize, Clone)]
struct VaultInfo {
    root: String,
    name: String,
    notes: Vec<NoteMeta>,
    /// Every folder, including empty ones, so the sidebar can show a folder
    /// that was just created before any note exists inside it.
    folders: Vec<String>,
    stats: StatsDto,
    open_ms: f64,
    parsed: u64,
    unchanged: u64,
    /// Counting links/blocks/tags is a full scan of a large index. It is not
    /// part of "ready": the shell shows the note list immediately and fills the
    /// rail a moment later.
    stats_partial: bool,
}

#[derive(Serialize, Clone)]
struct NoteContent {
    path: String,
    title: String,
    contents: String,
    words: u32,
}

#[derive(Serialize, Clone)]
struct SaveResult {
    words: u32,
    parsed: u64,
    title: String,
}

#[derive(Serialize, Clone)]
struct DeletedNoteDto {
    path: String,
    trash_id: String,
}

#[derive(Serialize, Clone)]
struct BackupDto {
    root: String,
    files: u64,
    bytes: u64,
}

#[derive(Serialize, Clone)]
struct SearchHitDto {
    path: String,
    title: String,
    snippet: String,
    score: f64,
}

#[derive(Serialize, Clone)]
struct HistoryDto {
    id: String,
    ts_ms: i64,
    size: u64,
}

#[derive(Serialize, Clone)]
struct ObsidianAppearance {
    theme: Option<String>,
    base_font_size: Option<f64>,
    interface_font: Option<String>,
    text_font: Option<String>,
}

#[derive(Serialize, Clone)]
struct AttachmentDto {
    path: String,
    data: String,
}

#[derive(Serialize, Clone)]
struct HeadingDto {
    level: u8,
    text: String,
    line: u32,
}

#[derive(Serialize, Clone)]
struct LinkDto {
    target: String,
    anchor: Option<String>,
    resolved: bool,
    kind: String,
}

#[derive(Serialize, Clone)]
struct GraphNodeDto {
    id: String,
    label: String,
    path: Option<String>,
    degree: u32,
    missing: bool,
}

#[derive(Serialize, Clone)]
struct GraphEdgeDto {
    source: String,
    target: String,
}

#[derive(Serialize, Clone)]
struct GraphDto {
    nodes: Vec<GraphNodeDto>,
    edges: Vec<GraphEdgeDto>,
    focus: Option<String>,
    truncated: bool,
}

#[derive(Serialize, Clone)]
struct PluginCommandDto {
    id: String,
    title: String,
}

#[derive(Serialize, Clone)]
struct PluginDto {
    id: String,
    name: String,
    version: String,
    description: String,
    tier: String,
    /// "enabled" | "consent" | "disabled" | "invalid"
    state: String,
    capabilities: Vec<String>,
    missing: Vec<String>,
    commands: Vec<PluginCommandDto>,
    has_style: bool,
    error: Option<String>,
}

#[derive(Serialize, Clone)]
struct AuditDto {
    ts: i64,
    plugin: String,
    capability: String,
    action: String,
    detail: String,
}

#[derive(Serialize, Clone)]
struct PluginsView {
    plugins: Vec<PluginDto>,
    audit: Vec<AuditDto>,
    errors: Vec<String>,
}

#[derive(Serialize, Clone)]
struct PluginRunDto {
    path: String,
    title: String,
    created: bool,
}

#[derive(Serialize, Clone)]
struct SyncOutcome {
    parsed: u64,
    updates: Vec<NoteMeta>,
    removed: Vec<String>,
}

#[derive(Serialize, Clone)]
struct ProgressDto {
    stage: String,
    done: usize,
    total: usize,
}

fn plugins_view(host: &PluginHost) -> PluginsView {
    PluginsView {
        errors: host.load_errors().to_vec(),
        audit: host
            .recent_audit(50)
            .into_iter()
            .map(|entry| AuditDto {
                ts: entry.ts,
                plugin: entry.plugin,
                capability: entry.capability,
                action: entry.action,
                detail: entry.detail,
            })
            .collect(),
        plugins: host
            .plugins()
            .iter()
            .map(|plugin| {
                let (state, missing, error) = match &plugin.state {
                    PluginState::Enabled => ("enabled", Vec::new(), None),
                    PluginState::Disabled => ("disabled", plugin.capabilities.clone(), None),
                    PluginState::NeedsConsent(missing) => ("consent", missing.clone(), None),
                    PluginState::Invalid(message) => ("invalid", Vec::new(), Some(message.clone())),
                };
                PluginDto {
                    id: plugin.id.clone(),
                    name: plugin.name.clone(),
                    version: plugin.version.clone(),
                    description: plugin.description.clone(),
                    tier: plugin.tier.clone(),
                    state: state.to_string(),
                    capabilities: plugin.capabilities.clone(),
                    missing,
                    commands: plugin
                        .commands
                        .iter()
                        .map(|command| PluginCommandDto {
                            id: command.id.clone(),
                            title: command.title.clone(),
                        })
                        .collect(),
                    has_style: plugin.style_file.is_some(),
                    error,
                }
            })
            .collect(),
    }
}

fn to_meta(row: &NoteRow) -> NoteMeta {
    NoteMeta {
        path: row.path.clone(),
        title: row.title.clone(),
    }
}

/// Index size including the WAL. Small compendia keep their pages in the WAL
/// until a checkpoint, so counting only the main file reads as "0.0 MB".
fn index_size_mb(index: &Index) -> f64 {
    let db = index.vault().db_path();
    let mut bytes = std::fs::metadata(&db).map(|m| m.len()).unwrap_or(0);
    bytes += std::fs::metadata(db.with_extension("sqlite-wal"))
        .map(|m| m.len())
        .unwrap_or(0);
    bytes as f64 / (1024.0 * 1024.0)
}

fn stage_name(stage: Stage) -> &'static str {
    match stage {
        Stage::Discover => "discover",
        Stage::Parse => "parse",
        Stage::Write => "write",
        Stage::Resolve => "resolve",
        Stage::Done => "done",
    }
}

fn link_kind(kind: LinkKind) -> &'static str {
    match kind {
        LinkKind::Wiki => "wiki",
        LinkKind::Embed => "embed",
        LinkKind::Markdown => "markdown",
    }
}

fn config_file(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_config_dir()
        .map_err(|e| format!("no config dir: {e}"))?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("last-helio.txt"))
}

fn save_last_compendium(app: &AppHandle, root: &Path) {
    if let Ok(path) = config_file(app) {
        if std::fs::write(&path, root.display().to_string()).is_ok() {
            // One-time cleanup of pre-rename config files.
            let _ = std::fs::remove_file(path.with_file_name("last-compendium.txt"));
            let _ = std::fs::remove_file(path.with_file_name("last-vault.txt"));
        }
    }
}

fn load_last_compendium(app: &AppHandle) -> Option<String> {
    let path = config_file(app).ok()?;
    let text = std::fs::read_to_string(&path)
        // Read an old name once so existing installs still auto-open.
        .or_else(|_| std::fs::read_to_string(path.with_file_name("last-compendium.txt")))
        .or_else(|_| std::fs::read_to_string(path.with_file_name("last-vault.txt")))
        .ok()?;
    let text = text.trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

/// Opens a vault, builds or reuses its index, and starts watching it.
#[tauri::command]
async fn open_vault(
    path: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<VaultInfo, String> {
    let root = PathBuf::from(&path);
    if !root.is_dir() {
        return Err(format!("not a folder: {path}"));
    }

    let started = Instant::now();
    let index_app = app.clone();
    let index_root = root.clone();
    let (index, info) = tauri::async_runtime::spawn_blocking(move || {
        let mut index =
            Index::open(&index_root, IndexOptions::default()).map_err(|e| e.to_string())?;
        let stats = index
            .sync(|p| {
                let _ = index_app.emit(
                    "index-progress",
                    ProgressDto {
                        stage: stage_name(p.stage).to_string(),
                        done: p.done,
                        total: p.total,
                    },
                );
            })
            .map_err(|e| e.to_string())?;
        let notes = index.note_list().map_err(|e| e.to_string())?;
        let folders = index.vault().list_dirs().map_err(|e| e.to_string())?;
        let db_mb = index_size_mb(&index);
        let info = VaultInfo {
            root: index_root.display().to_string(),
            name: index_root
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| index_root.display().to_string()),
            notes: notes.iter().map(to_meta).collect(),
            folders,
            stats: StatsDto {
                notes: notes.len() as u64,
                links: 0,
                unresolved: 0,
                tags: 0,
                blocks: 0,
                db_mb,
            },
            open_ms: 0.0,
            parsed: stats.notes_parsed,
            unchanged: stats.notes_unchanged,
            stats_partial: true,
        };
        Ok::<_, String>((index, info))
    })
    .await
    .map_err(|e| e.to_string())??;

    let mut info = info;
    info.open_ms = started.elapsed().as_secs_f64() * 1000.0;

    let vault = Vault::open(&root).map_err(|e| e.to_string())?;
    let watch_app = app.clone();
    let watcher = match VaultWatcher::spawn(&vault, WatchOptions::default(), move |paths| {
        let _ = watch_app.emit("vault-changed", paths);
    }) {
        Ok(watcher) => Some(watcher),
        Err(error) => {
            // Android, network folders and exhausted inotify watches can all
            // refuse a watcher. Saving and searching still work without one.
            eprintln!("helio: watcher unavailable: {error}");
            None
        }
    };

    {
        let mut session = state
            .session
            .lock()
            .map_err(|_| "Helio lock poisoned")?;
        *session = Some(Session { vault, index });
    }
    // Dropping the previous watcher outside the lock; it joins its thread.
    let previous = {
        let mut slot = state.watcher.lock().map_err(|_| "watcher lock poisoned")?;
        let previous = slot.take();
        *slot = watcher;
        previous
    };
    drop(previous);

    save_last_compendium(&app, &root);
    Ok(info)
}

/* -------------------------------------------------------------- plugins */

#[tauri::command]
async fn plugins(state: State<'_, AppState>) -> Result<PluginsView, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let guard = session.lock().map_err(|_| "Helio lock poisoned")?;
        let s = guard.as_ref().ok_or("no Helio folder is open")?;
        let host = PluginHost::load(s.vault.root()).map_err(|e| e.to_string())?;
        Ok::<_, String>(plugins_view(&host))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn grant_plugin(id: String, state: State<'_, AppState>) -> Result<PluginsView, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let guard = session.lock().map_err(|_| "Helio lock poisoned")?;
        let s = guard.as_ref().ok_or("no Helio folder is open")?;
        let mut host = PluginHost::load(s.vault.root()).map_err(|e| e.to_string())?;
        host.grant(&id).map_err(|e| e.to_string())?;
        Ok::<_, String>(plugins_view(&host))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn revoke_plugin(id: String, state: State<'_, AppState>) -> Result<PluginsView, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let guard = session.lock().map_err(|_| "Helio lock poisoned")?;
        let s = guard.as_ref().ok_or("no Helio folder is open")?;
        let mut host = PluginHost::load(s.vault.root()).map_err(|e| e.to_string())?;
        host.revoke(&id).map_err(|e| e.to_string())?;
        Ok::<_, String>(plugins_view(&host))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn install_example_plugin(state: State<'_, AppState>) -> Result<PluginsView, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let guard = session.lock().map_err(|_| "Helio lock poisoned")?;
        let s = guard.as_ref().ok_or("no Helio folder is open")?;
        plugins::install_example(s.vault.root()).map_err(|e| e.to_string())?;
        let host = PluginHost::load(s.vault.root()).map_err(|e| e.to_string())?;
        Ok::<_, String>(plugins_view(&host))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn run_plugin_command(
    plugin: String,
    command: String,
    state: State<'_, AppState>,
) -> Result<PluginRunDto, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut guard = session.lock().map_err(|_| "Helio lock poisoned")?;
        let s = guard.as_mut().ok_or("no Helio folder is open")?;
        let mut host = PluginHost::load(s.vault.root()).map_err(|e| e.to_string())?;
        let outcome = host
            .run(&mut s.index, &plugin, &command)
            .map_err(|e| e.to_string())?;
        Ok::<_, String>(PluginRunDto {
            path: outcome.path,
            title: outcome.title,
            created: outcome.created,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn plugin_styles(state: State<'_, AppState>) -> Result<String, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let guard = session.lock().map_err(|_| "Helio lock poisoned")?;
        let s = guard.as_ref().ok_or("no Helio folder is open")?;
        let host = PluginHost::load(s.vault.root()).map_err(|e| e.to_string())?;
        Ok::<_, String>(host.styles())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// One sync pass against a shared folder: capture local edits, adopt peers,
/// merge, then publish this replica's snapshots.
#[tauri::command]
async fn sync_now(folder: String, state: State<'_, AppState>) -> Result<SyncReport, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut guard = session.lock().map_err(|_| "Helio lock poisoned")?;
        let s = guard.as_mut().ok_or("no Helio folder is open")?;
        let paths: Vec<String> = s
            .index
            .note_list()
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|note| note.path)
            .collect();
        let mut engine = SyncEngine::open(s.vault.root()).map_err(|e| e.to_string())?;
        engine
            .sync_folder(std::path::Path::new(&folder), &mut s.index, &paths)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Creates a verified backup directory under the chosen parent folder.
#[tauri::command]
async fn backup_compendium(
    destination: String,
    state: State<'_, AppState>,
) -> Result<BackupDto, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let guard = session.lock().map_err(|_| "Helio lock poisoned")?;
        let s = guard.as_ref().ok_or("no Helio folder is open")?;
        let report = helio_core::backup::create(&s.vault, Path::new(&destination))
            .map_err(|e| e.to_string())?;
        Ok::<_, String>(BackupDto {
            root: report.root.display().to_string(),
            files: report.files,
            bytes: report.bytes,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Restores a verified backup into a clean location and opens it.
#[tauri::command]
async fn restore_compendium(
    source: String,
    destination: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<VaultInfo, String> {
    {
        let guard = state
            .session
            .lock()
            .map_err(|_| "Helio lock poisoned")?;
        if guard.is_none() {
            return Err("no Helio folder is open".into());
        }
    }
    let restore_to = destination.clone();
    tauri::async_runtime::spawn_blocking(move || {
        helio_core::backup::restore(Path::new(&source), Path::new(&restore_to))
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    open_vault(destination, app, state).await
}

/// Deletes and rebuilds the index for the open compendium. The index is
/// disposable by design, so this is safe; the session and watcher are replaced
/// with fresh ones.
#[tauri::command]
async fn rebuild_index(app: AppHandle, state: State<'_, AppState>) -> Result<VaultInfo, String> {
    let root = {
        let mut guard = state
            .session
            .lock()
            .map_err(|_| "Helio lock poisoned")?;
        let session = guard.take().ok_or("no Helio folder is open")?;
        session.vault.root().to_path_buf()
    };
    Index::reset(&root).map_err(|e| e.to_string())?;
    open_vault(root.display().to_string(), app, state).await
}

#[tauri::command]
async fn restore_vault(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<VaultInfo>, String> {
    let Some(path) = load_last_compendium(&app) else {
        return Ok(None);
    };
    if !Path::new(&path).is_dir() {
        return Ok(None);
    }
    open_vault(path, app, state).await.map(Some)
}

/// Writes a small, linked vault into ~/Documents/Helio and opens it. Intended
/// for a first run so the app is useful before pointing it at a real vault.
#[tauri::command]
async fn create_sample_vault(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<VaultInfo, String> {
    // Desktop uses Documents; mobile has no writable Documents directory, so
    // fall back to the app's private data directory.
    let base = match app.path().document_dir() {
        Ok(dir) if std::fs::create_dir_all(&dir).is_ok() => dir.join("Helio"),
        _ => app
            .path()
            .app_data_dir()
            .map_err(|e| format!("no data directory: {e}"))?
            .join("Helio"),
    };
    std::fs::create_dir_all(&base).map_err(|e| e.to_string())?;

    for (rel, body) in SAMPLE_NOTES {
        let path = base.join(rel);
        if path.exists() {
            continue;
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(path, body).map_err(|e| e.to_string())?;
    }

    open_vault(base.display().to_string(), app, state).await
}

#[tauri::command]
async fn list_notes(state: State<'_, AppState>) -> Result<Vec<NoteMeta>, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let guard = session.lock().map_err(|_| "Helio lock poisoned")?;
        let s = guard.as_ref().ok_or("no Helio folder is open")?;
        let notes = s.index.note_list().map_err(|e| e.to_string())?;
        Ok::<_, String>(notes.iter().map(to_meta).collect())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn read_note(path: String, state: State<'_, AppState>) -> Result<NoteContent, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let guard = session.lock().map_err(|_| "Helio lock poisoned")?;
        let s = guard.as_ref().ok_or("no Helio folder is open")?;
        let row = s
            .index
            .note_by_path(&path)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("note not found: {path}"))?;
        let contents = s.vault.read(&row.path).map_err(|e| e.to_string())?;
        let words = contents.split_whitespace().count() as u32;
        Ok::<_, String>(NoteContent {
            path: row.path,
            title: row.title,
            contents,
            words,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn save_note(
    path: String,
    contents: String,
    state: State<'_, AppState>,
) -> Result<SaveResult, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut guard = session.lock().map_err(|_| "Helio lock poisoned")?;
        let s = guard.as_mut().ok_or("no Helio folder is open")?;
        let stats = s
            .index
            .save_note(&path, &contents)
            .map_err(|e| e.to_string())?;
        // An edit to the first H1 changes the note's title; report it so the
        // header and the sidebar can follow without a full refresh.
        let title = s
            .index
            .note_by_path(&path)
            .ok()
            .flatten()
            .map(|row| row.title)
            .unwrap_or_default();
        Ok::<_, String>(SaveResult {
            words: contents.split_whitespace().count() as u32,
            parsed: stats.notes_parsed,
            title,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Moves one note to the recoverable trash and refreshes the index.
#[tauri::command]
async fn delete_note(
    path: String,
    state: State<'_, AppState>,
) -> Result<DeletedNoteDto, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut guard = session.lock().map_err(|_| "Helio lock poisoned")?;
        let s = guard.as_mut().ok_or("no Helio folder is open")?;
        let trashed = s.index.delete_note(&path).map_err(|e| e.to_string())?;
        Ok::<_, String>(DeletedNoteDto {
            path: trashed.original_rel,
            trash_id: trashed.id,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Moves or renames one note and returns its content at the new path.
#[tauri::command]
async fn move_note(
    from: String,
    to: String,
    state: State<'_, AppState>,
) -> Result<NoteContent, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut guard = session.lock().map_err(|_| "Helio lock poisoned")?;
        let s = guard.as_mut().ok_or("no Helio folder is open")?;
        let rel = s.index.move_note(&from, &to).map_err(|e| e.to_string())?;
        let row = s
            .index
            .note_by_path(&rel)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("moved note is not indexed: {rel}"))?;
        let contents = s.vault.read(&row.path).map_err(|e| e.to_string())?;
        let words = contents.split_whitespace().count() as u32;
        Ok::<_, String>(NoteContent {
            path: row.path,
            title: row.title,
            contents,
            words,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Restores a trashed note and returns its content so the shell can open it.
#[tauri::command]
async fn restore_note(trash_id: String, state: State<'_, AppState>) -> Result<NoteContent, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut guard = session.lock().map_err(|_| "Helio lock poisoned")?;
        let s = guard.as_mut().ok_or("no Helio folder is open")?;
        let rel = s.index.restore_note(&trash_id).map_err(|e| e.to_string())?;
        let row = s
            .index
            .note_by_path(&rel)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("restored note is not indexed: {rel}"))?;
        let contents = s.vault.read(&row.path).map_err(|e| e.to_string())?;
        let words = contents.split_whitespace().count() as u32;
        Ok::<_, String>(NoteContent {
            path: row.path,
            title: row.title,
            contents,
            words,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Validates a folder path for creation. Hidden names and the directories the
/// index ignores are reserved: a note inside them would silently vanish.
fn clean_folder(folder: &str) -> Result<String, String> {
    let rel = helio_core::vault::sanitize_rel(folder).map_err(|e| e.to_string())?;
    for part in rel.split('/') {
        if part.starts_with('.') || helio_core::vault::DEFAULT_IGNORE_DIRS.contains(&part) {
            return Err(format!("“{part}” is reserved"));
        }
    }
    Ok(rel)
}

#[tauri::command]
async fn create_folder(path: String, state: State<'_, AppState>) -> Result<String, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let guard = session.lock().map_err(|_| "Helio lock poisoned")?;
        let s = guard.as_ref().ok_or("no Helio folder is open")?;
        let rel = clean_folder(&path)?;
        std::fs::create_dir_all(s.vault.root().join(&rel)).map_err(|e| e.to_string())?;
        Ok::<_, String>(rel)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn create_note(
    title: String,
    folder: Option<String>,
    state: State<'_, AppState>,
) -> Result<NoteContent, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut guard = session.lock().map_err(|_| "Helio lock poisoned")?;
        let s = guard.as_mut().ok_or("no Helio folder is open")?;

        let title = title
            .trim()
            .trim_end_matches(".md")
            .replace(['/', '\\'], "-");
        if title.is_empty() {
            return Err("the note needs a title".to_string());
        }

        let dir = match folder.as_deref() {
            Some("") => String::new(),
            Some(f) if !f.trim().is_empty() => clean_folder(f)?,
            _ => "Inbox".to_string(),
        };
        let mut rel = if dir.is_empty() {
            format!("{title}.md")
        } else {
            format!("{dir}/{title}.md")
        };
        let mut suffix = 2;
        while s.vault.root().join(&rel).exists() {
            rel = if dir.is_empty() {
                format!("{title} {suffix}.md")
            } else {
                format!("{dir}/{title} {suffix}.md")
            };
            suffix += 1;
        }
        let contents = format!("# {title}\n\n");
        s.index
            .save_note(&rel, &contents)
            .map_err(|e| e.to_string())?;
        Ok::<_, String>(NoteContent {
            path: rel,
            title,
            contents,
            words: 1,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Creates a note at the exact path a ghost link points at, so the link
/// resolves the moment the note exists. Used by "create" on unresolved links.
#[tauri::command]
async fn create_note_at(target: String, state: State<'_, AppState>) -> Result<NoteContent, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut guard = session.lock().map_err(|_| "Helio lock poisoned")?;
        let s = guard.as_mut().ok_or("no Helio folder is open")?;

        let target = target.trim().trim_matches('/');
        let target = target.strip_suffix(".md").unwrap_or(target);
        if target.is_empty() {
            return Err("the link target is empty".to_string());
        }
        let title = target
            .rsplit('/')
            .next()
            .unwrap_or(target)
            .trim()
            .to_string();
        if title.is_empty() {
            return Err("the link target has no name".to_string());
        }

        let mut rel = format!("{target}.md");
        let mut suffix = 2;
        while s.vault.root().join(&rel).exists() {
            rel = format!("{target} {suffix}.md");
            suffix += 1;
        }
        let contents = format!("# {title}\n\n");
        s.index
            .save_note(&rel, &contents)
            .map_err(|e| e.to_string())?;
        Ok::<_, String>(NoteContent {
            path: rel,
            title,
            contents,
            words: 1,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn search(
    text: String,
    tag: Option<String>,
    folder: Option<String>,
    limit: Option<usize>,
    state: State<'_, AppState>,
) -> Result<Vec<SearchHitDto>, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let guard = session.lock().map_err(|_| "Helio lock poisoned")?;
        let s = guard.as_ref().ok_or("no Helio folder is open")?;
        let hits = s
            .index
            .search(&SearchQuery {
                text,
                limit: limit.unwrap_or(50).clamp(1, 200),
                tag,
                folder,
            })
            .map_err(|e| e.to_string())?;
        Ok::<_, String>(
            hits.into_iter()
                .map(|h| SearchHitDto {
                    path: h.path,
                    title: h.title,
                    snippet: h.snippet,
                    score: h.score,
                })
                .collect(),
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn backlinks(path: String, state: State<'_, AppState>) -> Result<Vec<NoteMeta>, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let guard = session.lock().map_err(|_| "Helio lock poisoned")?;
        let s = guard.as_ref().ok_or("no Helio folder is open")?;
        let rows = s.index.backlinks(&path).map_err(|e| e.to_string())?;
        Ok::<_, String>(rows.iter().map(to_meta).collect())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Reads the small, documented subset of `.obsidian/appearance.json` that
/// Helio can map to its own preferences. Nothing is written to the vault.
#[tauri::command]
fn import_obsidian_appearance(root: String) -> Result<ObsidianAppearance, String> {
    let path = Path::new(&root).join(".obsidian").join("appearance.json");
    let bytes = std::fs::read(&path).map_err(|e| format!("could not read {}: {e}", path.display()))?;
    let value: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|e| format!("appearance.json is invalid: {e}"))?;
    let text = |key: &str| value.get(key).and_then(|v| v.as_str()).map(str::to_string);
    Ok(ObsidianAppearance {
        theme: text("theme"),
        base_font_size: value.get("baseFontSize").and_then(|v| v.as_f64()),
        interface_font: text("interfaceFontFamily"),
        text_font: text("textFontFamily"),
    })
}

#[tauri::command]
async fn read_attachment(
    path: String,
    state: State<'_, AppState>,
) -> Result<AttachmentDto, String> {
    use base64::Engine as _;
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let guard = session.lock().map_err(|_| "Helio lock poisoned")?;
        let s = guard.as_ref().ok_or("no Helio folder is open")?;
        let bytes = s.vault.read_asset(&path).map_err(|e| e.to_string())?;
        Ok::<_, String>(AttachmentDto {
            path,
            data: base64::engine::general_purpose::STANDARD.encode(bytes),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn history(path: String, state: State<'_, AppState>) -> Result<Vec<HistoryDto>, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let guard = session.lock().map_err(|_| "Helio lock poisoned")?;
        let s = guard.as_ref().ok_or("no Helio folder is open")?;
        let rows = s.index.history(&path).map_err(|e| e.to_string())?;
        Ok::<_, String>(
            rows.into_iter()
                .map(|entry| HistoryDto {
                    id: entry.id,
                    ts_ms: entry.ts_ms,
                    size: entry.size,
                })
                .collect(),
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn restore_history(
    path: String,
    id: String,
    state: State<'_, AppState>,
) -> Result<NoteContent, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut guard = session.lock().map_err(|_| "Helio lock poisoned")?;
        let s = guard.as_mut().ok_or("no Helio folder is open")?;
        s.index
            .restore_history(&path, &id)
            .map_err(|e| e.to_string())?;
        let row = s
            .index
            .note_by_path(&path)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("note not found: {path}"))?;
        let contents = s.vault.read(&row.path).map_err(|e| e.to_string())?;
        let words = contents.split_whitespace().count() as u32;
        Ok::<_, String>(NoteContent {
            path: row.path,
            title: row.title,
            contents,
            words,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn unlinked(path: String, state: State<'_, AppState>) -> Result<Vec<NoteMeta>, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let guard = session.lock().map_err(|_| "Helio lock poisoned")?;
        let s = guard.as_ref().ok_or("no Helio folder is open")?;
        let rows = s.index.unlinked_mentions(&path, 30).map_err(|e| e.to_string())?;
        Ok::<_, String>(rows.iter().map(to_meta).collect())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn headings(path: String, state: State<'_, AppState>) -> Result<Vec<HeadingDto>, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let guard = session.lock().map_err(|_| "Helio lock poisoned")?;
        let s = guard.as_ref().ok_or("no Helio folder is open")?;
        let rows = s.index.headings(&path).map_err(|e| e.to_string())?;
        Ok::<_, String>(
            rows.into_iter()
                .map(|(level, text, line)| HeadingDto { level, text, line })
                .collect(),
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn outgoing(path: String, state: State<'_, AppState>) -> Result<Vec<LinkDto>, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let guard = session.lock().map_err(|_| "Helio lock poisoned")?;
        let s = guard.as_ref().ok_or("no Helio folder is open")?;
        let links = s.index.outgoing_links(&path).map_err(|e| e.to_string())?;
        Ok::<_, String>(
            links
                .into_iter()
                .map(
                    |Outgoing {
                         target,
                         anchor,
                         resolved,
                         kind,
                         ..
                     }| LinkDto {
                        target,
                        anchor,
                        resolved,
                        kind: link_kind(kind).to_string(),
                    },
                )
                .collect(),
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Called by the UI after a `vault-changed` event: brings those paths into the
/// index and reports what changed, so the note list can be patched without
/// re-fetching 50,000 titles.
/// The link graph around a note, or a degree-capped overview of the whole
/// compendium.
#[tauri::command]
async fn graph(
    focus: Option<String>,
    whole: bool,
    state: State<'_, AppState>,
) -> Result<GraphDto, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let guard = session.lock().map_err(|_| "Helio lock poisoned")?;
        let s = guard.as_ref().ok_or("no Helio folder is open")?;
        let raw = if whole {
            s.index.graph(None, 1, 300).map_err(|e| e.to_string())?
        } else {
            s.index
                .graph(focus.as_deref(), 2, 150)
                .map_err(|e| e.to_string())?
        };
        Ok::<_, String>(GraphDto {
            focus: raw.focus.map(|id| id.to_string()),
            truncated: raw.truncated,
            nodes: raw
                .nodes
                .into_iter()
                .map(|node| GraphNodeDto {
                    id: node.id.to_string(),
                    label: node.label,
                    path: node.path,
                    degree: node.degree,
                    missing: node.missing,
                })
                .collect(),
            edges: raw
                .edges
                .into_iter()
                .map(|edge| GraphEdgeDto {
                    source: edge.source.to_string(),
                    target: edge.target.to_string(),
                })
                .collect(),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn sync_external(
    paths: Vec<String>,
    state: State<'_, AppState>,
) -> Result<SyncOutcome, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut guard = session.lock().map_err(|_| "Helio lock poisoned")?;
        let s = guard.as_mut().ok_or("no Helio folder is open")?;
        let stats = s.index.sync_paths(&paths).map_err(|e| e.to_string())?;
        let mut updates = Vec::new();
        let mut removed = Vec::new();
        for path in &paths {
            match s.index.note_by_path(path) {
                Ok(Some(row)) => updates.push(to_meta(&row)),
                Ok(None) => removed.push(path.clone()),
                Err(e) => return Err(e.to_string()),
            }
        }
        Ok::<_, String>(SyncOutcome {
            parsed: stats.notes_parsed,
            updates,
            removed,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}


/// Best-effort OS accent color as `#rrggbb`. Returns `None` when the platform
/// does not expose one; the shell then uses Helio's amber fallback.
#[tauri::command]
fn license_status(app: AppHandle) -> license::LicenseStatus {
    license::current_status(&app)
}

#[tauri::command]
fn activate_license(app: AppHandle, token: String) -> Result<license::LicenseStatus, String> {
    license::activate(&app, &token)
}

#[tauri::command]
fn deactivate_license(app: AppHandle) -> Result<license::LicenseStatus, String> {
    license::deactivate(&app)
}

#[tauri::command]
fn system_accent_color() -> Option<String> {
    system_accent()
}

#[cfg(target_os = "macos")]
fn system_accent() -> Option<String> {
    let output = std::process::Command::new("defaults")
        .args(["read", "-g", "AppleHighlightColor"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let mut parts = text.split_whitespace();
    let r: f32 = parts.next()?.parse().ok()?;
    let g: f32 = parts.next()?.parse().ok()?;
    let b: f32 = parts.next()?.parse().ok()?;
    Some(format!(
        "#{:02x}{:02x}{:02x}",
        (r.clamp(0.0, 1.0) * 255.0).round() as u8,
        (g.clamp(0.0, 1.0) * 255.0).round() as u8,
        (b.clamp(0.0, 1.0) * 255.0).round() as u8
    ))
}

#[cfg(target_os = "windows")]
fn system_accent() -> Option<String> {
    let output = std::process::Command::new("reg")
        .args([
            "query",
            "HKCU\\Software\\Microsoft\\Windows\\DWM",
            "/v",
            "ColorizationColor",
        ])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let value = text
        .lines()
        .find_map(|line| line.split_whitespace().last())?
        .trim_start_matches("0x");
    let color = u32::from_str_radix(value, 16).ok()? & 0x00ff_ffff;
    Some(format!(
        "#{:02x}{:02x}{:02x}",
        (color >> 16) & 0xff,
        (color >> 8) & 0xff,
        color & 0xff
    ))
}

#[cfg(target_os = "linux")]
fn system_accent() -> Option<String> {
    let output = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "accent-color"])
        .output()
        .ok()?;
    let value = String::from_utf8_lossy(&output.stdout);
    let name = value.trim().trim_matches('\'');
    let hex = match name {
        "blue" => "#3584e4",
        "teal" => "#2190a4",
        "green" => "#3a944a",
        "yellow" => "#c88800",
        "orange" => "#ed5b00",
        "red" => "#e62d42",
        "pink" => "#d56199",
        "purple" => "#9141ac",
        "slate" => "#6f8396",
        _ => return None,
    };
    Some(hex.to_string())
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn system_accent() -> Option<String> {
    None
}

#[tauri::command]
async fn vault_stats(state: State<'_, AppState>) -> Result<StatsDto, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let guard = session.lock().map_err(|_| "Helio lock poisoned")?;
        let s = guard.as_ref().ok_or("no Helio folder is open")?;
        let counts = s.index.stats().map_err(|e| e.to_string())?;
        Ok::<_, String>(StatsDto {
            notes: counts.notes,
            links: counts.links,
            unresolved: counts.unresolved_links,
            tags: counts.tags,
            blocks: counts.blocks,
            db_mb: counts.db_bytes_with_wal as f64 / (1024.0 * 1024.0),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build());
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_global_shortcut::Builder::new().build());
    builder
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            open_vault,
            rebuild_index,
            backup_compendium,
            restore_compendium,
            restore_vault,
            create_sample_vault,
            list_notes,
            read_note,
            save_note,
            delete_note,
            move_note,
            restore_note,
            create_note,
            create_note_at,
            create_folder,
            search,
            backlinks,
            history,
            restore_history,
            unlinked,
            read_attachment,
            import_obsidian_appearance,
            headings,
            outgoing,
            graph,
            plugins,
            grant_plugin,
            revoke_plugin,
            install_example_plugin,
            run_plugin_command,
            plugin_styles,
            sync_now,
            sync_external,
            vault_stats,
            system_accent_color,
            license_status,
            activate_license,
            deactivate_license,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Helio");
}

const SAMPLE_NOTES: &[(&str, &str)] = &[
    (
        "Welcome.md",
        r#"# Welcome to Helio

Helio is a local-first notebook: your notes are plain Markdown files in a folder you own.

- Press **⌘K** to jump between notes.
- Press **⌘⇧F** to search every word in your Helio.
- Press **⌘N** for a new note, **⌘S** to save immediately.
- Write links like [[Projects/Helio]] and [[Areas/Writing]]; missing ones show up as ghost links.
- Everything is indexed locally. Nothing leaves this machine.

Start with [[Projects/Helio]] or read [[Reference/Shortcuts]].

#welcome
"#,
    ),
    (
        "Projects/Helio.md",
        r#"---
title: Helio
tags: [project, rust]
---

# Helio

A notebook that opens instantly at 50,000 notes.

## Done

- [x] Rust core: scan, parse, index, search
- [x] Benchmark gate: 111 ms open, 17 ms search, 60 MB
- [x] File watcher and the save path
- [x] This Tauri shell

## Next

- [ ] Sync with [[Reference/Conflict policy]]
- [ ] Plugin host with per-vault capabilities
- [ ] Mobile shells over the same core

Writing workflow: [[Areas/Writing]]. Syntax reference: [[Reference/Markdown]].
"#,
    ),
    (
        "Areas/Writing.md",
        r#"# Writing

How notes get written here.

> Make the smallest thing that is honest.

- One idea per note.
- Link instead of filing: [[Projects/Helio]], [[Journal/2026-11-24]].
- Capture first in [[Inbox/Scratch]], tidy later.

#area/writing
"#,
    ),
    (
        "Journal/2026-11-24.md",
        r#"# 2026-11-24

## Today

- Measured the core: 50k notes, warm open 111 ms, search p95 17 ms.
- Started the desktop shell.
- Decided the editor is CodeMirror 6 on every desktop.

## Table

| Metric | Target | Now |
|---|---|---|
| Open | 800 ms | 111 ms |
| Search p95 | 50 ms | 17 ms |
| Memory | 150 MB | 60 MB |

#journal
"#,
    ),
    (
        "Reference/Markdown.md",
        r#"# Markdown

What this editor stores, unchanged, in `.md`:

## Headings

Three levels above this one.

## Lists

- plain item
- item with a [[Welcome|link]]
- [ ] open task
- [x] finished task

## Code

```rust
fn open(vault: &Path) -> Result<Index> {
    Index::open(vault, IndexOptions::default())
}
```

## Quote

> Files stay the source of truth.

## Table

| Syntax | Meaning |
|---|---|
| `[[Note]]` | link to a note |
| `![[image.png]]` | embed |
| `#tag` | tag |

#reference
"#,
    ),
    (
        "Reference/Shortcuts.md",
        r#"# Shortcuts

| Keys | Action |
|---|---|
| ⌘K | Quick open |
| ⌘⇧F | Search all notes |
| ⌘N | New note |
| ⌘⇧N | New folder |
| ⌘S | Save now |
| Click / ⌥-click | Follow a wiki link / edit it |
| Esc | Close the palette |

Back to [[Welcome]].
"#,
    ),
    (
        "Inbox/Scratch.md",
        r#"# Scratch

Things to process later.

- [ ] Rename a note and watch links follow
- [ ] Try 50,000 notes
- [ ] Read [[Reference/Markdown]]

#inbox
"#,
    ),
];
