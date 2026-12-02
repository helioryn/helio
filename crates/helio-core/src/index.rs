//! The on-disk index: SQLite + FTS5, built incrementally and crash-resumable.
//!
//! Design rules that the numbers depend on:
//! - Batched transactions (one per `batch_size` notes). A crash loses at most
//!   one batch, and the next open picks up from the notes table.
//! - The index is disposable. `reset` deletes `.helio/` and the vault still opens.
//! - Nothing here reads the vault's other files, so `.obsidian` and attachments
//!   never slow down a scan.

use crate::error::{Error, Result};
use crate::parse::{self, path_key, ParsedNote};
use crate::vault::{Vault, VaultConfig, INDEX_DIR};
use rayon::prelude::*;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const SCHEMA_VERSION: i64 = 2;

#[derive(Debug, Clone)]
pub struct IndexOptions {
    /// Parser/writer parallelism. Defaults to the machine's core count.
    pub threads: usize,
    /// Notes per write transaction. Larger batches index faster and lose more
    /// work on a crash; 512 is the balance the harness measured.
    pub batch_size: usize,
    /// SQLite page cache in KiB.
    pub cache_size_kib: i64,
}

impl Default for IndexOptions {
    fn default() -> Self {
        Self {
            threads: std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(4),
            batch_size: 512,
            cache_size_kib: 64 * 1024,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Discover,
    Parse,
    Write,
    Resolve,
    Done,
}

#[derive(Debug, Clone, Copy)]
pub struct Progress {
    pub stage: Stage,
    pub done: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Timings {
    pub discover_ms: f64,
    pub parse_ms: f64,
    pub write_ms: f64,
    pub resolve_ms: f64,
}

#[derive(Debug, Clone, Default)]
pub struct SyncStats {
    pub notes_total: u64,
    pub notes_unchanged: u64,
    pub notes_parsed: u64,
    pub notes_deleted: u64,
    pub notes_renamed: u64,
    pub bytes_read: u64,
    pub errors: u64,
    pub elapsed_ms: f64,
    pub timings: Timings,
}

#[derive(Debug, Clone)]
pub struct NoteRow {
    pub id: i64,
    pub path: String,
    pub title: String,
}

#[derive(Debug, Clone, Default)]
pub struct IndexStats {
    pub notes: u64,
    pub links: u64,
    pub unresolved_links: u64,
    pub tags: u64,
    pub blocks: u64,
    pub headings: u64,
    pub db_bytes: u64,
    pub db_bytes_with_wal: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct HistoryEntry {
    pub id: String,
    pub ts_ms: i64,
    pub size: u64,
}

#[derive(Debug, Clone)]
pub struct Outgoing {
    pub target: String,
    pub anchor: Option<String>,
    pub resolved: bool,
    pub kind: crate::parse::LinkKind,
    pub line: u32,
}

pub struct Index {
    conn: Connection,
    vault: Vault,
    options: IndexOptions,
}

struct ExistingNote {
    id: i64,
    size: u64,
    mtime_ns: i64,
    hash: [u8; 16],
}

struct ReadyNote {
    file: crate::vault::DiscoveredFile,
    hash: [u8; 16],
    parsed: ParsedNote,
    is_new: bool,
}

enum Message {
    /// Boxed: a parsed 20 MB note is a large value to move through a channel,
    /// and every message would otherwise be sized for that worst case.
    Ready(Box<ReadyNote>),
    Failed(String),
}

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS notes (
    id            INTEGER PRIMARY KEY,
    path          TEXT NOT NULL,
    path_lc       TEXT NOT NULL,
    title         TEXT NOT NULL,
    title_lc      TEXT NOT NULL,
    size          INTEGER NOT NULL,
    mtime_ns      INTEGER NOT NULL,
    content_hash  BLOB NOT NULL,
    word_count    INTEGER NOT NULL,
    block_count   INTEGER NOT NULL,
    preview       TEXT NOT NULL,
    indexed_at    INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS notes_path_lc ON notes(path_lc);
CREATE INDEX IF NOT EXISTS notes_title_lc ON notes(title_lc);
CREATE INDEX IF NOT EXISTS notes_content_hash ON notes(content_hash);

CREATE TABLE IF NOT EXISTS aliases (
    note     INTEGER NOT NULL,
    alias    TEXT NOT NULL,
    alias_lc TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS aliases_note ON aliases(note);
CREATE INDEX IF NOT EXISTS aliases_lc ON aliases(alias_lc);

CREATE TABLE IF NOT EXISTS headings (
    note  INTEGER NOT NULL,
    level INTEGER NOT NULL,
    text  TEXT NOT NULL,
    line  INTEGER NOT NULL,
    block TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS headings_note ON headings(note);

CREATE TABLE IF NOT EXISTS tags (
    note   INTEGER NOT NULL,
    tag    TEXT NOT NULL,
    tag_lc TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS tags_note ON tags(note);
CREATE INDEX IF NOT EXISTS tags_lc ON tags(tag_lc);

CREATE TABLE IF NOT EXISTS links (
    note      INTEGER NOT NULL,
    target    TEXT NOT NULL,
    target_lc TEXT NOT NULL,
    anchor    TEXT,
    dst       INTEGER,
    kind      INTEGER NOT NULL,
    line      INTEGER NOT NULL,
    block     TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS links_note ON links(note);
CREATE INDEX IF NOT EXISTS links_dst ON links(dst);
CREATE INDEX IF NOT EXISTS links_target_lc ON links(target_lc);

CREATE TABLE IF NOT EXISTS blocks (
    note     INTEGER NOT NULL,
    ordinal  INTEGER NOT NULL,
    kind     INTEGER NOT NULL,
    line     INTEGER NOT NULL,
    block_id TEXT NOT NULL,
    text_len INTEGER NOT NULL,
    PRIMARY KEY (note, ordinal)
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS note_text (
    note     INTEGER PRIMARY KEY,
    title    TEXT NOT NULL,
    headings TEXT NOT NULL,
    body     TEXT NOT NULL
);

CREATE VIRTUAL TABLE IF NOT EXISTS fts USING fts5(
    title,
    headings,
    body,
    content='note_text',
    content_rowid='note',
    tokenize='unicode61 remove_diacritics 2'
);

CREATE TRIGGER IF NOT EXISTS note_text_ai AFTER INSERT ON note_text BEGIN
    INSERT INTO fts(rowid, title, headings, body)
    VALUES (new.note, new.title, new.headings, new.body);
END;

CREATE TRIGGER IF NOT EXISTS note_text_ad AFTER DELETE ON note_text BEGIN
    INSERT INTO fts(fts, rowid, title, headings, body)
    VALUES ('delete', old.note, old.title, old.headings, old.body);
END;

CREATE TRIGGER IF NOT EXISTS note_text_au AFTER UPDATE ON note_text BEGIN
    INSERT INTO fts(fts, rowid, title, headings, body)
    VALUES ('delete', old.note, old.title, old.headings, old.body);
    INSERT INTO fts(rowid, title, headings, body)
    VALUES (new.note, new.title, new.headings, new.body);
END;
"#;

impl Index {
    pub fn open(root: impl Into<PathBuf>, options: IndexOptions) -> Result<Self> {
        Self::open_with_config(root, options, VaultConfig::default())
    }

    pub fn open_with_config(
        root: impl Into<PathBuf>,
        options: IndexOptions,
        config: VaultConfig,
    ) -> Result<Self> {
        let vault = Vault::with_config(root, config)?;
        vault.ensure_index_dir()?;
        let conn = Connection::open(vault.db_path())?;
        configure(&conn, &options)?;

        let index = Self {
            conn,
            vault,
            options,
        };
        index.migrate()?;
        Ok(index)
    }

    pub fn vault(&self) -> &Vault {
        &self.vault
    }

    pub(crate) fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Deletes only the disposable index files. Sync state, plugin grants and
    /// other user data under `.helio/` must survive a rebuild.
    pub fn reset(root: impl AsRef<Path>) -> Result<()> {
        let dir = root.as_ref().join(INDEX_DIR);
        let meta = match std::fs::symlink_metadata(&dir) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return Err(Error::InvalidPath(dir.display().to_string()));
        }
        for name in [
            "index.sqlite",
            "index.sqlite-wal",
            "index.sqlite-shm",
            "index.sqlite-journal",
        ] {
            match std::fs::remove_file(dir.join(name)) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }

    fn migrate(&self) -> Result<()> {
        let version: i64 = self
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version > SCHEMA_VERSION {
            return Err(Error::SchemaTooNew {
                found: version,
                supported: SCHEMA_VERSION,
            });
        }
        if version < SCHEMA_VERSION {
            let tx = self.conn.unchecked_transaction()?;
            tx.execute_batch(SCHEMA)?;
            if version == 1 {
                // v2 added `preview`; v1 indexes are disposable but migrating is
                // cheaper than a forced reindex.
                tx.execute_batch("ALTER TABLE notes ADD COLUMN preview TEXT NOT NULL DEFAULT '';")?;
            }
            tx.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION};"))?;
            tx.commit()?;
        }
        Ok(())
    }

    /// Brings the index in line with the vault and returns what changed.
    ///
    /// The returned "ready" point is when this function returns: the note list,
    /// links and FTS table are all usable. A shell should paint the editor
    /// before this completes only if it wants progressive first-run rendering.
    pub fn sync<F>(&mut self, mut progress: F) -> Result<SyncStats>
    where
        F: FnMut(Progress),
    {
        let started = Instant::now();
        let mut stats = SyncStats::default();

        progress(Progress {
            stage: Stage::Discover,
            done: 0,
            total: 0,
        });
        let discovered = self.vault.discover()?;
        stats.timings.discover_ms = ms(started.elapsed());
        progress(Progress {
            stage: Stage::Discover,
            done: discovered.len(),
            total: discovered.len(),
        });

        let existing = self.load_existing()?;
        let on_disk: HashSet<&str> = discovered.iter().map(|f| f.rel.as_str()).collect();

        let mut changed: Vec<crate::vault::DiscoveredFile> = Vec::new();
        for file in &discovered {
            match existing.get(&file.rel) {
                Some(e) if e.size == file.size && e.mtime_ns == file.mtime_ns => {}
                _ => changed.push(file.clone()),
            }
        }

        // Remember which paths are brand new before `existing` is consumed, so
        // the writer knows whether to insert or update.
        let new_paths: HashSet<String> = changed
            .iter()
            .filter(|f| !existing.contains_key(&f.rel))
            .map(|f| f.rel.clone())
            .collect();

        let mut deleted: Vec<ExistingNote> = existing
            .into_iter()
            .filter(|(path, _)| !on_disk.contains(path.as_str()))
            .map(|(_, e)| e)
            .collect();

        stats.notes_total = discovered.len() as u64;
        stats.notes_unchanged = (discovered.len() - changed.len()) as u64;
        stats.notes_deleted = deleted.len() as u64;

        if changed.is_empty() && deleted.is_empty() {
            stats.timings.discover_ms = ms(started.elapsed());
            stats.elapsed_ms = ms(started.elapsed());
            progress(Progress {
                stage: Stage::Done,
                done: 0,
                total: 0,
            });
            return Ok(stats);
        }

        // Renames: a new path whose bytes match a vanished path is the same note.
        // Matching by content keeps outgoing links, tags and block ids attached.
        let mut rename_map: HashMap<[u8; 16], i64> = HashMap::new();
        for e in &deleted {
            rename_map.entry(e.hash).or_insert(e.id);
        }

        let parse_started = Instant::now();
        let total = changed.len();
        let mut done = 0usize;
        let mut batch: Vec<ReadyNote> = Vec::with_capacity(self.options.batch_size);
        let mut write_ms = 0.0f64;
        let mut write_errors: u64 = 0;
        let mut renamed_ids: Vec<i64> = Vec::new();

        let (tx, rx) = std::sync::mpsc::sync_channel::<Message>(self.options.threads * 3);
        let vault = self.vault.clone();
        let changed_ref = &changed;
        let new_paths_ref = &new_paths;
        let threads = self.options.threads;

        std::thread::scope(|scope| -> Result<()> {
            scope.spawn(move || {
                let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build();
                let work = || {
                    changed_ref.par_iter().for_each_with(tx, |tx, file| {
                        let msg = match read_and_parse(&vault, file) {
                            Ok((hash, parsed)) => Message::Ready(Box::new(ReadyNote {
                                file: file.clone(),
                                hash,
                                parsed,
                                is_new: new_paths_ref.contains(&file.rel),
                            })),
                            Err(e) => Message::Failed(format!("{}: {e}", file.rel)),
                        };
                        let _ = tx.send(msg);
                    });
                };
                match pool {
                    Ok(pool) => pool.install(work),
                    Err(_) => work(),
                }
            });

            for msg in rx {
                done += 1;
                match msg {
                    Message::Ready(ready) => {
                        let ready = *ready;
                        stats.bytes_read += ready.file.size;
                        stats.notes_parsed += 1;
                        batch.push(ready);
                        if batch.len() >= self.options.batch_size || done == total {
                            let t = Instant::now();
                            match self.write_batch(&mut batch, &mut rename_map, &mut stats) {
                                Ok(ids) => renamed_ids.extend(ids),
                                Err(e) => {
                                    write_errors += 1;
                                    eprintln!("helio: write batch failed: {e}");
                                }
                            }
                            write_ms += ms(t.elapsed());
                            progress(Progress {
                                stage: Stage::Write,
                                done,
                                total,
                            });
                        }
                    }
                    Message::Failed(what) => {
                        stats.errors += 1;
                        eprintln!("helio: skipped {what}");
                    }
                }
            }
            if !batch.is_empty() {
                let t = Instant::now();
                match self.write_batch(&mut batch, &mut rename_map, &mut stats) {
                    Ok(ids) => renamed_ids.extend(ids),
                    Err(e) => {
                        write_errors += 1;
                        eprintln!("helio: write batch failed: {e}");
                    }
                }
                write_ms += ms(t.elapsed());
            }
            Ok(())
        })?;

        stats.errors += write_errors;
        stats.timings.parse_ms = ms(parse_started.elapsed()) - write_ms;
        stats.timings.write_ms = write_ms;

        let resolve_started = Instant::now();
        progress(Progress {
            stage: Stage::Resolve,
            done: 0,
            total: 0,
        });
        // A path that was recognised as a rename reuses its old row; it must not
        // then be deleted as if it had vanished.
        deleted.retain(|d| !renamed_ids.contains(&d.id));
        self.delete_notes(&deleted)?;
        self.resolve_links(&renamed_ids, &deleted)?;
        stats.timings.resolve_ms = ms(resolve_started.elapsed());

        // Consolidate the WAL after a bulk build so the on-disk size is
        // meaningful. A single-note edit deliberately skips this: an editor
        // should not pay a checkpoint on every save.
        if stats.notes_parsed >= 200 {
            let _ = self
                .conn
                .execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA optimize;");
        }

        stats.elapsed_ms = ms(started.elapsed());
        progress(Progress {
            stage: Stage::Done,
            done: total,
            total,
        });
        Ok(stats)
    }

    fn load_existing(&self) -> Result<HashMap<String, ExistingNote>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, path, size, mtime_ns, content_hash FROM notes")?;
        let rows = stmt.query_map([], |row| {
            let hash: Vec<u8> = row.get(4)?;
            let mut h = [0u8; 16];
            let n = hash.len().min(16);
            h[..n].copy_from_slice(&hash[..n]);
            Ok((
                row.get::<_, String>(1)?,
                ExistingNote {
                    id: row.get(0)?,
                    size: row.get::<_, i64>(2)? as u64,
                    mtime_ns: row.get(3)?,
                    hash: h,
                },
            ))
        })?;
        let mut out = HashMap::new();
        for row in rows {
            let (path, note) = row?;
            out.insert(path, note);
        }
        Ok(out)
    }

    fn write_batch(
        &mut self,
        batch: &mut Vec<ReadyNote>,
        rename_map: &mut HashMap<[u8; 16], i64>,
        stats: &mut SyncStats,
    ) -> Result<Vec<i64>> {
        let tx = self.conn.transaction()?;
        let now = now_ms();
        // Every id touched by this batch, in insertion order. Used to resolve
        // only the links that can possibly have changed.
        let mut touched = Vec::new();
        for ready in batch.drain(..) {
            // A rename keeps the row (and all children) and only moves identity.
            if ready.is_new {
                if let Some(id) = rename_map.remove(&ready.hash) {
                    tx.execute(
                        "UPDATE notes SET path=?1, path_lc=?2, title=?3, title_lc=?4,
                            size=?5, mtime_ns=?6, indexed_at=?7
                         WHERE id=?8",
                        params![
                            ready.file.rel,
                            path_key(&ready.file.rel),
                            ready.parsed.title,
                            ready.parsed.title.to_lowercase(),
                            ready.file.size as i64,
                            ready.file.mtime_ns,
                            now,
                            id,
                        ],
                    )?;
                    tx.execute(
                        "UPDATE note_text SET title=?1 WHERE note=?2",
                        params![ready.parsed.title, id],
                    )?;
                    stats.notes_renamed += 1;
                    touched.push(id);
                    continue;
                }
            }

            let id: i64 = if ready.is_new {
                tx.query_row(
                    "INSERT INTO notes
                        (path, path_lc, title, title_lc, size, mtime_ns, content_hash,
                         word_count, block_count, preview, indexed_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                     RETURNING id",
                    params![
                        ready.file.rel,
                        path_key(&ready.file.rel),
                        ready.parsed.title,
                        ready.parsed.title.to_lowercase(),
                        ready.file.size as i64,
                        ready.file.mtime_ns,
                        &ready.hash[..],
                        ready.parsed.word_count as i64,
                        ready.parsed.blocks.len() as i64,
                        ready.parsed.preview,
                        now,
                    ],
                    |r| r.get(0),
                )?
            } else {
                tx.query_row(
                    "UPDATE notes SET
                        title=?1, title_lc=?2, size=?3, mtime_ns=?4, content_hash=?5,
                        word_count=?6, block_count=?7, preview=?8, indexed_at=?9
                     WHERE path_lc=?10
                     RETURNING id",
                    params![
                        ready.parsed.title,
                        ready.parsed.title.to_lowercase(),
                        ready.file.size as i64,
                        ready.file.mtime_ns,
                        &ready.hash[..],
                        ready.parsed.word_count as i64,
                        ready.parsed.blocks.len() as i64,
                        ready.parsed.preview,
                        now,
                        path_key(&ready.file.rel),
                    ],
                    |r| r.get(0),
                )?
            };

            delete_children(&tx, id)?;
            insert_children(&tx, id, &ready.parsed)?;
            touched.push(id);
        }
        tx.commit()?;
        Ok(touched)
    }

    /// Reconciles a specific set of vault-relative paths without walking the
    /// vault. This is the save path: an edit costs one stat, one parse and one
    /// note's rows, not a 50,000-file scan.
    ///
    /// Any disappearance falls back to a full `sync`, because deletes, renames
    /// and ghost resolution all need the whole picture. Bulk batches do the same
    /// to keep the parallel pipeline.
    pub fn sync_paths(&mut self, rels: &[String]) -> Result<SyncStats> {
        let started = Instant::now();
        let mut wanted: Vec<String> = Vec::with_capacity(rels.len());
        for rel in rels {
            let rel = rel.replace('\\', "/");
            if !self.vault.is_watched_rel(&rel) {
                continue;
            }
            if !wanted.contains(&rel) {
                wanted.push(rel);
            }
        }

        if wanted.is_empty() {
            return Ok(SyncStats {
                notes_total: self.note_count()?,
                elapsed_ms: ms(started.elapsed()),
                ..SyncStats::default()
            });
        }

        let vanished = wanted
            .iter()
            .any(|rel| !self.vault.root().join(rel).is_file());
        if vanished || wanted.len() > 500 {
            return self.sync(|_| {});
        }

        let mut stats = SyncStats::default();
        let mut ready: Vec<ReadyNote> = Vec::with_capacity(wanted.len());
        for rel in &wanted {
            let path = self.vault.root().join(rel);
            // Discovery never follows symlinks; an explicit watcher path must
            // not sneak one into the index either.
            if std::fs::symlink_metadata(&path)
                .map(|meta| meta.file_type().is_symlink())
                .unwrap_or(false)
            {
                continue;
            }
            let meta = std::fs::metadata(&path)?;
            let size = meta.len();
            let mtime = crate::vault::mtime_ns(&meta);

            let existing: Option<(i64, i64, Vec<u8>)> = self
                .conn
                .query_row(
                    "SELECT size, mtime_ns, content_hash FROM notes WHERE path_lc = ?1 LIMIT 1",
                    params![path_key(rel)],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            if let Some((s, m, _)) = &existing {
                if *s == size as i64 && *m == mtime {
                    stats.notes_unchanged += 1;
                    continue;
                }
            }

            let bytes = std::fs::read(&path)?;
            let hash = short_hash(&bytes);
            // A save that rewrote identical bytes (an editor, a sync tool) only
            // needs its mtime refreshed, not a re-parse.
            if let Some((_, _, old_hash)) = &existing {
                if old_hash.len() >= 16 && old_hash[..16] == hash {
                    self.conn.execute(
                        "UPDATE notes SET size = ?1, mtime_ns = ?2 WHERE path_lc = ?3",
                        params![size as i64, mtime, path_key(rel)],
                    )?;
                    stats.notes_unchanged += 1;
                    continue;
                }
            }
            let source = match String::from_utf8(bytes) {
                Ok(s) => s,
                Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
            };
            let parsed = parse::parse(rel, &source);
            stats.bytes_read += size;
            ready.push(ReadyNote {
                file: crate::vault::DiscoveredFile {
                    rel: rel.clone(),
                    path,
                    size,
                    mtime_ns: mtime,
                },
                hash,
                parsed,
                is_new: existing.is_none(),
            });
        }

        if !ready.is_empty() {
            stats.notes_parsed = ready.len() as u64;
            let mut rename_map: HashMap<[u8; 16], i64> = HashMap::new();
            let touched = self.write_batch(&mut ready, &mut rename_map, &mut stats)?;
            self.resolve_links(&touched, &[])?;
        }

        stats.notes_total = self.note_count()?;
        stats.elapsed_ms = ms(started.elapsed());
        Ok(stats)
    }

    /// Saves a note through the core: atomic write, then an index update for
    /// that note only. Search reflects the new text when this returns.
    pub fn save_note(&mut self, rel: &str, contents: &str) -> Result<SyncStats> {
        let rel = crate::vault::sanitize_rel(rel)?;
        if !rel.to_ascii_lowercase().ends_with(".md") {
            return Err(Error::InvalidPath(rel));
        }
        if let Ok(previous) = std::fs::read(self.vault.root().join(&rel)) {
            if previous != contents.as_bytes() {
                if let Err(e) = self.snapshot(&rel, &previous, false) {
                    eprintln!("helio: could not write history for {rel}: {e}");
                }
            }
        }
        self.vault.write_file(&rel, contents.as_bytes())?;
        self.sync_paths(std::slice::from_ref(&rel))
    }

    /// Deletes one note by moving it to the recoverable trash, then refreshes
    /// the index. If the file move fails, nothing changes. If the index refresh
    /// fails, the note is still recoverable and the error names its trash id.
    pub fn delete_note(&mut self, rel: &str) -> Result<crate::vault::TrashedNote> {
        let trashed = self.vault.trash_note(rel)?;
        if let Err(e) = self.sync(|_| {}) {
            return Err(Error::Sync(format!(
                "note moved to trash as {}; index refresh failed: {e}",
                trashed.id
            )));
        }
        Ok(trashed)
    }

    /// Moves or renames a note and refreshes the index. The content hash lets
    /// the index keep the note id, outbound links, tags and block ids.
    pub fn move_note(&mut self, from: &str, to: &str) -> Result<String> {
        let rel = self.vault.move_note(from, to)?;
        if let Err(e) = self.sync(|_| {}) {
            return Err(Error::Sync(format!(
                "note moved to {rel}; index refresh failed: {e}"
            )));
        }
        Ok(rel)
    }

    /// Restores a trashed note and refreshes the index. A path collision is
    /// refused by the vault, so an existing note is never overwritten.
    pub fn restore_note(&mut self, id: &str) -> Result<String> {
        let rel = self.vault.restore_trashed_note(id)?;
        if let Err(e) = self.sync(|_| {}) {
            return Err(Error::Sync(format!(
                "note restored to {rel}; index refresh failed: {e}"
            )));
        }
        Ok(rel)
    }

    /// Lists recent saved versions, newest first.
    pub fn history(&self, rel: &str) -> Result<Vec<HistoryEntry>> {
        let rel = crate::vault::sanitize_rel(rel)?;
        let dir = self.history_dir(&rel);
        let mut out = Vec::new();
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
            Err(e) => return Err(e.into()),
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("md") {
                continue;
            }
            let Some(id) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if !id.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let Ok(ts) = id.parse::<i64>() else {
                continue;
            };
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            out.push(HistoryEntry {
                id: id.to_string(),
                ts_ms: ts / 1_000_000,
                size,
            });
        }
        out.sort_by(|a, b| b.id.cmp(&a.id));
        Ok(out)
    }

    pub fn read_history(&self, rel: &str, id: &str) -> Result<String> {
        let rel = crate::vault::sanitize_rel(rel)?;
        let path = self.history_path(&rel, id)?;
        let bytes = std::fs::read(path)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Writes a saved version back through the normal save path, which first
    /// snapshots the current contents so the restore is itself undoable.
    pub fn restore_history(&mut self, rel: &str, id: &str) -> Result<SyncStats> {
        let contents = self.read_history(rel, id)?;
        let rel = crate::vault::sanitize_rel(rel)?;
        if let Ok(previous) = std::fs::read(self.vault.root().join(&rel)) {
            if previous != contents.as_bytes() {
                self.snapshot(&rel, &previous, true)?;
            }
        }
        self.vault.write_file(&rel, contents.as_bytes())?;
        self.sync_paths(std::slice::from_ref(&rel))
    }

    fn history_dir(&self, rel: &str) -> PathBuf {
        self.vault
            .root()
            .join(INDEX_DIR)
            .join("history")
            .join(history_key(rel))
    }

    fn history_path(&self, rel: &str, id: &str) -> Result<PathBuf> {
        if id.is_empty() || id.len() > 40 || !id.chars().all(|c| c.is_ascii_digit()) {
            return Err(Error::InvalidPath(id.to_string()));
        }
        let path = self.history_dir(rel).join(format!("{id}.md"));
        if !path.is_file() {
            return Err(Error::InvalidPath(format!(
                "no saved version {id} for {rel}"
            )));
        }
        Ok(path)
    }

    fn snapshot(&self, rel: &str, contents: &[u8], force: bool) -> Result<()> {
        const RETENTION: usize = 100;
        const MIN_INTERVAL_MS: i64 = 30_000;
        let dir = self.history_dir(rel);
        std::fs::create_dir_all(&dir)?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as i64)
            .unwrap_or(0);
        let mut ids: Vec<i64> = std::fs::read_dir(&dir)?
            .filter_map(|entry| entry.ok())
            .filter_map(|entry| {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("md") {
                    return None;
                }
                path.file_stem()?.to_str()?.parse::<i64>().ok()
            })
            .collect();
        ids.sort_unstable();
        if !force
            && ids
                .last()
                .map(|last| now - *last < MIN_INTERVAL_MS * 1_000_000)
                .unwrap_or(false)
        {
            return Ok(());
        }
        let mut id = now;
        while dir.join(format!("{id}.md")).exists() {
            id += 1;
        }
        let path = dir.join(format!("{id}.md"));
        let tmp = dir.join(format!(".{id}.tmp-{}", std::process::id()));
        std::fs::write(&tmp, contents)?;
        std::fs::rename(&tmp, &path)?;
        ids.push(id);
        ids.sort_unstable();
        while ids.len() > RETENTION {
            let oldest = ids.remove(0);
            let _ = std::fs::remove_file(dir.join(format!("{oldest}.md")));
        }
        Ok(())
    }

    fn delete_notes(&mut self, deleted: &[ExistingNote]) -> Result<()> {
        if deleted.is_empty() {
            return Ok(());
        }
        let tx = self.conn.transaction()?;
        for note in deleted {
            delete_children(&tx, note.id)?;
            tx.execute("DELETE FROM notes WHERE id = ?1", params![note.id])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Points links at notes, without rescanning the whole graph on every edit.
    ///
    /// A full rebuild resolves every note at once with two statements; a small
    /// incremental batch resolves only the notes it touched, which keeps an
    /// edit at single-digit milliseconds even with 100k unresolved ghost links.
    fn resolve_links(&mut self, written: &[i64], deleted: &[ExistingNote]) -> Result<()> {
        let tx = self.conn.transaction()?;

        // Inbound links to notes that no longer exist become ghosts.
        {
            let mut null_out = tx.prepare_cached("UPDATE links SET dst = NULL WHERE dst = ?1")?;
            for note in deleted {
                null_out.execute(params![note.id])?;
            }
        }

        let full_rebuild = written.len() >= 2000;
        if full_rebuild {
            tx.execute(
                r#"UPDATE links SET dst = (
                       SELECT id FROM notes WHERE path_lc = links.target_lc
                       UNION ALL
                       SELECT id FROM notes WHERE title_lc = links.target_lc
                       UNION ALL
                       SELECT note FROM aliases WHERE alias_lc = links.target_lc
                       LIMIT 1
                   )
                   WHERE dst IS NULL"#,
                [],
            )?;
        } else {
            let mut resolve_note = tx.prepare_cached(
                r#"UPDATE links SET dst = (
                       SELECT id FROM notes WHERE path_lc = links.target_lc
                       UNION ALL
                       SELECT id FROM notes WHERE title_lc = links.target_lc
                       UNION ALL
                       SELECT note FROM aliases WHERE alias_lc = links.target_lc
                       LIMIT 1
                   )
                   WHERE note = ?1 AND dst IS NULL"#,
            )?;
            let mut resolve_ghost = tx
                .prepare_cached("UPDATE links SET dst = ?1 WHERE target_lc = ?2 AND dst IS NULL")?;
            let mut keys =
                tx.prepare_cached("SELECT path_lc, title_lc FROM notes WHERE id = ?1")?;
            let mut aliases = tx.prepare_cached("SELECT alias_lc FROM aliases WHERE note = ?1")?;

            for id in written {
                resolve_note.execute(params![id])?;
                // A newly created (or renamed) note can satisfy ghosts elsewhere.
                let key_row = keys.query_row(params![id], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                });
                if let Ok((path_lc, title_lc)) = key_row {
                    resolve_ghost.execute(params![id, path_lc])?;
                    resolve_ghost.execute(params![id, title_lc])?;
                }
                let mut rows = aliases.query(params![id])?;
                while let Some(row) = rows.next()? {
                    let alias: String = row.get(0)?;
                    resolve_ghost.execute(params![id, alias])?;
                }
            }
        }

        tx.commit()?;
        Ok(())
    }

    pub fn note_list(&self) -> Result<Vec<NoteRow>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, path, title FROM notes ORDER BY title_lc, path")?;
        let rows = stmt.query_map([], |r| {
            Ok(NoteRow {
                id: r.get(0)?,
                path: r.get(1)?,
                title: r.get(2)?,
            })
        })?;
        let mut out = Vec::with_capacity(1024);
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn note_count(&self) -> Result<u64> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM notes", [], |r| r.get::<_, i64>(0))? as u64)
    }

    pub fn stats(&self) -> Result<IndexStats> {
        let db_bytes = std::fs::metadata(self.vault.db_path())
            .map(|m| m.len())
            .unwrap_or(0);
        let wal = self.vault.db_path().with_extension("sqlite-wal");
        Ok(IndexStats {
            notes: self.count("notes")?,
            links: self.count("links")?,
            tags: self.count("tags")?,
            blocks: self.count("blocks")?,
            headings: self.count("headings")?,
            unresolved_links: self.conn.query_row(
                "SELECT COUNT(*) FROM links WHERE dst IS NULL",
                [],
                |r| r.get::<_, i64>(0),
            )? as u64,
            db_bytes,
            db_bytes_with_wal: db_bytes + std::fs::metadata(wal).map(|m| m.len()).unwrap_or(0),
        })
    }

    fn count(&self, table: &str) -> Result<u64> {
        let sql = format!("SELECT COUNT(*) FROM {table}");
        Ok(self.conn.query_row(&sql, [], |r| r.get::<_, i64>(0))? as u64)
    }

    /// Notes that mention this note's title in text but do not link to it.
    pub fn unlinked_mentions(&self, path: &str, limit: usize) -> Result<Vec<NoteRow>> {
        let Some(target) = self.note_by_path(path)? else {
            return Ok(Vec::new());
        };
        let mut escaped = String::with_capacity(target.title.len() + 2);
        for c in target.title.chars() {
            if matches!(c, '\\' | '%' | '_') {
                escaped.push('\\');
            }
            escaped.push(c);
        }
        let needle = format!("%{escaped}%");
        let mut stmt = self.conn.prepare(
            "SELECT n.id, n.path, n.title
             FROM notes n
             WHERE n.id != ?1
               AND (
                 n.title_lc LIKE ?2 ESCAPE '\\'
                 OR EXISTS (SELECT 1 FROM note_text t WHERE t.note = n.id AND t.body LIKE ?2 ESCAPE '\\')
               )
               AND NOT EXISTS (
                 SELECT 1 FROM links l
                 WHERE l.note = n.id
                   AND (l.dst = ?1 OR l.target_lc = ?3 OR l.target_lc = ?4)
               )
             ORDER BY n.title_lc LIMIT ?5",
        )?;
        let rows = stmt.query_map(
            params![
                target.id,
                needle,
                path_key(&target.path),
                target.title.to_lowercase(),
                limit.clamp(1, 100) as i64
            ],
            |r| {
                Ok(NoteRow {
                    id: r.get(0)?,
                    path: r.get(1)?,
                    title: r.get(2)?,
                })
            },
        )?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Notes that link to `path`.
    pub fn backlinks(&self, path: &str) -> Result<Vec<NoteRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT n.id, n.path, n.title
             FROM links l JOIN notes n ON n.id = l.note
             WHERE l.dst = (SELECT id FROM notes WHERE path_lc = ?1 LIMIT 1)
             ORDER BY n.title_lc LIMIT 1000",
        )?;
        let rows = stmt.query_map(params![path_key(path)], |r| {
            Ok(NoteRow {
                id: r.get(0)?,
                path: r.get(1)?,
                title: r.get(2)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn outgoing_links(&self, path: &str) -> Result<Vec<Outgoing>> {
        let mut stmt = self.conn.prepare(
            "SELECT l.target, l.anchor, l.dst IS NOT NULL, l.kind, l.line
             FROM links l JOIN notes n ON n.id = l.note
             WHERE n.path_lc = ?1 ORDER BY l.line LIMIT 5000",
        )?;
        let rows = stmt.query_map(params![path_key(path)], |r| {
            Ok(Outgoing {
                target: r.get(0)?,
                anchor: r.get(1)?,
                resolved: r.get::<_, i64>(2)? != 0,
                kind: crate::parse::LinkKind::from_i64(r.get(3)?),
                line: r.get::<_, i64>(4)? as u32,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Unresolved link targets, most-linked first: the ghost nodes for
    /// autocomplete and the graph. Creating the missing note resolves them.
    pub fn ghosts(&self, limit: usize) -> Result<Vec<(String, u64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT target, COUNT(*) FROM links WHERE dst IS NULL
             GROUP BY target_lc ORDER BY COUNT(*) DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64))
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn headings(&self, path: &str) -> Result<Vec<(u8, String, u32)>> {
        let mut stmt = self.conn.prepare(
            "SELECT h.level, h.text, h.line FROM headings h
             JOIN notes n ON n.id = h.note WHERE n.path_lc = ?1 ORDER BY h.line",
        )?;
        let rows = stmt.query_map(params![path_key(path)], |r| {
            Ok((
                r.get::<_, i64>(0)? as u8,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)? as u32,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn note_by_path(&self, path: &str) -> Result<Option<NoteRow>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, path, title FROM notes WHERE path_lc = ?1 LIMIT 1",
                params![path_key(path)],
                |r| {
                    Ok(NoteRow {
                        id: r.get(0)?,
                        path: r.get(1)?,
                        title: r.get(2)?,
                    })
                },
            )
            .optional()?)
    }
}

fn history_key(rel: &str) -> String {
    let hash = blake3::hash(rel.as_bytes());
    let mut out = String::with_capacity(32);
    for byte in &hash.as_bytes()[..16] {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn delete_children(tx: &rusqlite::Transaction<'_>, id: i64) -> Result<()> {
    // `note_text` must be deleted before the note row: its trigger needs the old
    // values to remove the FTS entry.
    tx.execute("DELETE FROM note_text WHERE note = ?1", params![id])?;
    tx.execute("DELETE FROM links WHERE note = ?1", params![id])?;
    tx.execute("DELETE FROM tags WHERE note = ?1", params![id])?;
    tx.execute("DELETE FROM headings WHERE note = ?1", params![id])?;
    tx.execute("DELETE FROM blocks WHERE note = ?1", params![id])?;
    tx.execute("DELETE FROM aliases WHERE note = ?1", params![id])?;
    Ok(())
}

fn insert_children(tx: &rusqlite::Transaction<'_>, id: i64, note: &ParsedNote) -> Result<()> {
    if !note.links.is_empty() {
        let mut stmt = tx.prepare_cached(
            "INSERT INTO links (note, target, target_lc, anchor, dst, kind, line, block)
             VALUES (?1, ?2, ?3, ?4, NULL, ?5, ?6, ?7)",
        )?;
        for link in &note.links {
            stmt.execute(params![
                id,
                link.target,
                link.target.to_lowercase(),
                link.anchor,
                link.kind.as_i64(),
                link.line,
                link.block,
            ])?;
        }
    }

    if !note.tags.is_empty() {
        let mut stmt =
            tx.prepare_cached("INSERT INTO tags (note, tag, tag_lc) VALUES (?1, ?2, ?3)")?;
        for tag in &note.tags {
            stmt.execute(params![id, tag, tag.to_lowercase()])?;
        }
    }

    if !note.headings.is_empty() {
        let mut stmt = tx.prepare_cached(
            "INSERT INTO headings (note, level, text, line, block) VALUES (?1, ?2, ?3, ?4, ?5)",
        )?;
        for h in &note.headings {
            stmt.execute(params![id, h.level, h.text, h.line, h.block])?;
        }
    }

    if !note.blocks.is_empty() {
        let mut stmt = tx.prepare_cached(
            "INSERT INTO blocks (note, ordinal, kind, line, block_id, text_len)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?;
        for b in &note.blocks {
            stmt.execute(params![
                id,
                b.ordinal,
                b.kind.as_i64(),
                b.line,
                b.id,
                b.text_len
            ])?;
        }
    }

    if !note.frontmatter.aliases.is_empty() {
        let mut stmt =
            tx.prepare_cached("INSERT INTO aliases (note, alias, alias_lc) VALUES (?1, ?2, ?3)")?;
        for alias in &note.frontmatter.aliases {
            stmt.execute(params![id, alias, alias.to_lowercase()])?;
        }
    }

    let headings_text = note
        .headings
        .iter()
        .map(|h| h.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    tx.execute(
        "INSERT INTO note_text (note, title, headings, body) VALUES (?1, ?2, ?3, ?4)",
        params![id, note.title, headings_text, note.body],
    )?;
    Ok(())
}

fn read_and_parse(
    vault: &Vault,
    file: &crate::vault::DiscoveredFile,
) -> Result<([u8; 16], ParsedNote)> {
    let _ = vault;
    let bytes = std::fs::read(&file.path)?;
    let hash = short_hash(&bytes);
    let source = match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    };
    let parsed = parse::parse(&file.rel, &source);
    Ok((hash, parsed))
}

fn short_hash(bytes: &[u8]) -> [u8; 16] {
    let hash = blake3::hash(bytes);
    let mut out = [0u8; 16];
    out.copy_from_slice(&hash.as_bytes()[..16]);
    out
}

fn configure(conn: &Connection, options: &IndexOptions) -> Result<()> {
    conn.busy_timeout(Duration::from_secs(5))?;
    let _mode: String = conn.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))?;
    conn.execute_batch(&format!(
        "PRAGMA synchronous=NORMAL;
         PRAGMA temp_store=MEMORY;
         PRAGMA cache_size=-{};
         PRAGMA mmap_size=0;
         PRAGMA foreign_keys=OFF;",
        options.cache_size_kib
    ))?;
    Ok(())
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}
