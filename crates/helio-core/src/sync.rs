//! Sync: a CRDT per note, with the Markdown file remaining the source of truth.
//!
//! Each note has a Loro document containing its text. The CRDT state lives in
//! `.helio/sync/` and is disposable in the same sense as the index: if it is
//! lost, the note re-initializes from the file (with no history). Merging two
//! replicas writes the merged Markdown back to disk, so every other tool keeps
//! seeing plain files.
//!
//! Bootstrap rule: a second replica must import a snapshot before editing.
//! Two replicas that independently initialize from the same file have distinct
//! operation histories, and merging them would duplicate the text. `import`
//! therefore builds fresh documents from the incoming snapshot, never from the
//! local file.

use crate::error::{Error, Result};
use crate::index::Index;
use crate::vault::{sanitize_rel, Vault};
use loro::{ExportMode, LoroDoc, UpdateOptions, VersionVector};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const SYNC_DIR: &str = ".helio/sync";
const TEXT_KEY: &str = "content";

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SyncBundle {
    pub notes: Vec<NoteChange>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoteChange {
    pub path: String,
    pub updates: Vec<u8>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SyncReport {
    pub pulled: usize,
    pub merged: Vec<String>,
    pub pushed: usize,
    pub peers: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MergeReport {
    /// Notes whose file changed as a result of the merge.
    pub merged: Vec<String>,
    pub notes: usize,
}

pub struct SyncEngine {
    vault: Vault,
    sync_dir: PathBuf,
    replica: u64,
    docs: HashMap<String, LoroDoc>,
}

impl SyncEngine {
    pub fn open(root: impl Into<PathBuf>) -> Result<Self> {
        let vault = Vault::open(root)?;
        // `.helio` and `.helio/sync` are app-owned state; never follow a symlink
        // out of the vault through them.
        vault.ensure_index_dir()?;
        let sync_dir = vault.root().join(SYNC_DIR);
        if let Ok(meta) = fs::symlink_metadata(&sync_dir) {
            if meta.file_type().is_symlink() {
                return Err(Error::Sync("sync directory is a symlink".into()));
            }
        }
        fs::create_dir_all(&sync_dir)?;
        let canonical_root = vault.root().canonicalize()?;
        if !sync_dir
            .canonicalize()
            .map_err(|e| Error::Sync(e.to_string()))?
            .starts_with(&canonical_root)
        {
            return Err(Error::Sync("sync directory escapes the vault".into()));
        }
        let replica = load_or_create_replica(&sync_dir)?;
        Ok(Self {
            vault,
            sync_dir,
            replica,
            docs: HashMap::new(),
        })
    }

    /// Records a local edit. Call after the file has been written; the first
    /// call on a note seeds the CRDT from the file.
    pub fn record_edit(&mut self, rel: &str, contents: &str) -> Result<()> {
        if !self.vault.is_watched_rel(rel) {
            return Err(Error::Sync(format!("{rel} is not a watched note")));
        }
        self.ensure_doc(rel, true)?;
        let doc = self.doc(rel)?;
        let text = doc.get_text(TEXT_KEY);
        if text.to_string() != contents {
            text.update(contents, UpdateOptions::default())
                .map_err(sync_error)?;
            doc.commit();
        }
        self.persist(rel)
    }

    /// Brings the CRDT in line with a file edited outside the app. Returns true
    /// if the document changed.
    pub fn reconcile(&mut self, rel: &str) -> Result<bool> {
        if !self.vault.is_watched_rel(rel) {
            return Err(Error::Sync(format!("{rel} is not a watched note")));
        }
        // A deleted local file must not be reconciled to empty: deletion sync is
        // not implemented, and propagating emptiness would wipe the note on peers.
        if !self.vault.root().join(rel).is_file() {
            return Ok(false);
        }
        let contents = self.vault.read_checked(rel)?;
        self.ensure_doc(rel, true)?;
        let doc = self.doc(rel)?;
        let text = doc.get_text(TEXT_KEY);
        if text.to_string() == contents {
            return Ok(false);
        }
        text.update(&contents, UpdateOptions::default())
            .map_err(sync_error)?;
        doc.commit();
        self.persist(rel)?;
        Ok(true)
    }

    /// The compact version vector for one note, used by peers to ask for only
    /// the operations they are missing.
    pub fn version_vector(&mut self, rel: &str) -> Result<Vec<u8>> {
        self.reconcile(rel)?;
        Ok(self.doc(rel)?.oplog_vv().encode())
    }

    /// Exports changes for `rels` that the peer with `remote` vectors does not
    /// have. With no remote vector, a full snapshot is sent.
    pub fn export_updates(
        &mut self,
        rels: &[String],
        remote: &HashMap<String, Vec<u8>>,
    ) -> Result<SyncBundle> {
        let mut bundle = SyncBundle::default();
        for rel in rels {
            if !self.vault.is_watched_rel(rel) {
                continue;
            }
            if !self.vault.root().join(rel).is_file() && !self.docs.contains_key(rel) {
                continue;
            }
            self.reconcile(rel)?;
            let doc = self.doc(rel)?;
            let updates = match remote.get(rel) {
                Some(bytes) => {
                    let vv = VersionVector::decode(bytes).map_err(sync_error)?;
                    doc.export(ExportMode::updates(&vv)).map_err(sync_error)?
                }
                None => doc.export(ExportMode::Snapshot).map_err(sync_error)?,
            };
            if !updates.is_empty() {
                bundle.notes.push(NoteChange {
                    path: rel.clone(),
                    updates,
                });
            }
        }
        Ok(bundle)
    }

    /// Applies a peer's changes, writes the merged Markdown and reindexes what
    /// changed. New notes are created; existing files are replaced with the
    /// merge result, never a conflict copy.
    pub fn import(&mut self, bundle: &SyncBundle, index: &mut Index) -> Result<MergeReport> {
        let mut report = MergeReport {
            notes: bundle.notes.len(),
            ..MergeReport::default()
        };
        for change in &bundle.notes {
            // A bundle is untrusted input: a path from a peer must not escape the
            // vault or target internal state.
            let rel = match sanitize_rel(&change.path) {
                Ok(rel) if self.vault.is_watched_rel(&rel) => rel,
                _ => {
                    eprintln!("sync: ignoring path outside the vault: {:?}", change.path);
                    continue;
                }
            };
            let had_state = self.sync_path(&rel).is_file();
            let exists = self.vault.root().join(&rel).is_file();
            // Do not resurrect a note this device deleted. Deletion propagation
            // needs tombstones; recreating it from a peer snapshot is worse.
            if had_state && !exists {
                eprintln!("sync: {rel} was deleted locally; not recreating it from a peer");
                continue;
            }
            let local = if exists {
                match self.vault.read_checked(&rel) {
                    Ok(text) => text,
                    Err(_) => {
                        eprintln!("sync: skipping unsafe path {rel}");
                        continue;
                    }
                }
            } else {
                String::new()
            };

            self.ensure_doc(&rel, false)?;
            if had_state {
                // Capture any edit made to the file since the last sync.
                self.reconcile(&rel)?;
            }
            let doc = self.doc(&rel)?;
            doc.import(&change.updates).map_err(sync_error)?;
            doc.commit();
            let merged = doc.get_text(TEXT_KEY).to_string();

            // A replica that has never synced must not silently clobber content
            // that exists only on this device. Refuse and leave the file intact.
            if !had_state && exists && !local.is_empty() && merged != local {
                self.docs.remove(&rel);
                return Err(Error::Sync(format!(
                    "refusing to overwrite {rel}: it has local content that is not in the sync state. Sync before editing, or remove the local file and sync again."
                )));
            }

            self.persist(&rel)?;
            let on_disk = if exists {
                self.vault.read_checked(&rel).unwrap_or_default()
            } else {
                String::new()
            };
            if !exists || merged != on_disk {
                self.vault.write_file(&rel, merged.as_bytes())?;
                index.sync_paths(std::slice::from_ref(&rel))?;
                report.merged.push(rel.clone());
            }
        }
        Ok(report)
    }

    /// One full pass against a shared folder: reconcile local edits, adopt peers,
    /// then publish this replica's snapshots. Full snapshots keep the alpha
    /// transport simple and idempotent; the relay will use delta vectors.
    pub fn sync_folder(
        &mut self,
        dir: &Path,
        index: &mut Index,
        note_paths: &[String],
    ) -> Result<SyncReport> {
        fs::create_dir_all(dir)?;
        let has_state = self.has_state();
        if has_state {
            for path in note_paths {
                self.reconcile(path)?;
            }
        }

        let peers = self.peer_files(dir).len();
        let pulled = self.pull(dir, index)?;

        // Notes that exist only locally (first sync, or created since) need a
        // document before they can be published.
        for path in note_paths {
            if !self.docs.contains_key(path) {
                self.reconcile(path)?;
            }
        }
        let keys: Vec<String> = self.docs.keys().cloned().collect();
        let pushed = self.push(dir, &keys)?;

        Ok(SyncReport {
            pulled: pulled.notes,
            merged: pulled.merged,
            pushed,
            peers,
        })
    }

    /// Writes this replica's snapshots to `state-<id>.json`.
    pub fn push(&mut self, dir: &Path, rels: &[String]) -> Result<usize> {
        let bundle = self.export_updates(rels, &HashMap::new())?;
        fs::create_dir_all(dir)?;
        let path = dir.join(format!("state-{}.json", self.replica));
        let tmp = dir.join(format!(
            ".state-{}.tmp-{}",
            self.replica,
            std::process::id()
        ));
        fs::write(
            &tmp,
            serde_json::to_vec_pretty(&bundle).map_err(sync_error)?,
        )?;
        fs::rename(&tmp, path)?;
        Ok(bundle.notes.len())
    }

    /// Imports every other replica's snapshots in `dir`.
    pub fn pull(&mut self, dir: &Path, index: &mut Index) -> Result<MergeReport> {
        let mut total = MergeReport::default();
        for path in self.peer_files(dir) {
            if fs::metadata(&path).map(|m| m.len()).unwrap_or(0) > 128 * 1024 * 1024 {
                eprintln!("sync: ignoring oversized peer state {}", path.display());
                continue;
            }
            let bytes = fs::read(&path)?;
            let bundle: SyncBundle = serde_json::from_slice(&bytes).map_err(sync_error)?;
            let report = self.import(&bundle, index)?;
            total.notes += report.notes;
            total.merged.extend(report.merged);
        }
        Ok(total)
    }

    fn has_state(&self) -> bool {
        fs::read_dir(&self.sync_dir)
            .map(|entries| {
                entries.filter_map(|entry| entry.ok()).any(|entry| {
                    entry.path().extension().and_then(|ext| ext.to_str()) == Some("loro")
                })
            })
            .unwrap_or(false)
    }

    fn peer_files(&self, dir: &Path) -> Vec<PathBuf> {
        let ours = format!("state-{}.json", self.replica);
        let Ok(entries) = fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut files: Vec<PathBuf> = entries
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| {
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                name.starts_with("state-") && name.ends_with(".json") && name != ours
            })
            .collect();
        files.sort();
        files
    }

    fn doc(&self, rel: &str) -> Result<&LoroDoc> {
        self.docs
            .get(rel)
            .ok_or_else(|| Error::Sync(format!("no document for {rel}")))
    }

    /// Loads a document, or creates one. `seed_from_file` is only true for
    /// local edits and exports; imports must start empty so the snapshot is the
    /// single origin of history.
    fn ensure_doc(&mut self, rel: &str, seed_from_file: bool) -> Result<()> {
        if self.docs.contains_key(rel) {
            return Ok(());
        }
        let path = self.sync_path(rel);
        let doc = if path.is_file() {
            let bytes = fs::read(&path)?;
            LoroDoc::from_snapshot(&bytes).map_err(sync_error)?
        } else {
            let doc = LoroDoc::new();
            doc.set_peer_id(self.replica).map_err(sync_error)?;
            if seed_from_file {
                let contents = if self.vault.root().join(rel).is_file() {
                    self.vault.read_checked(rel)?
                } else {
                    String::new()
                };
                if !contents.is_empty() {
                    doc.get_text(TEXT_KEY)
                        .insert(0, &contents)
                        .map_err(sync_error)?;
                    doc.commit();
                }
            }
            doc
        };
        if doc.peer_id() != self.replica {
            doc.set_peer_id(self.replica).map_err(sync_error)?;
        }
        self.docs.insert(rel.to_string(), doc);
        if !path.is_file() {
            self.persist(rel)?;
        }
        Ok(())
    }

    fn persist(&self, rel: &str) -> Result<()> {
        let Some(doc) = self.docs.get(rel) else {
            return Ok(());
        };
        let bytes = doc.export(ExportMode::Snapshot).map_err(sync_error)?;
        let path = self.sync_path(rel);
        fs::create_dir_all(&self.sync_dir)?;
        let tmp = self
            .sync_dir
            .join(format!(".{}.tmp-{}", doc_key(rel), std::process::id()));
        fs::write(&tmp, bytes)?;
        fs::rename(&tmp, path)?;
        Ok(())
    }

    fn sync_path(&self, rel: &str) -> PathBuf {
        self.sync_dir.join(format!("{}.loro", doc_key(rel)))
    }
}

fn doc_key(rel: &str) -> String {
    let hash = blake3::hash(rel.as_bytes());
    let mut out = String::with_capacity(32);
    for byte in &hash.as_bytes()[..16] {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn load_or_create_replica(sync_dir: &Path) -> Result<u64> {
    let path = sync_dir.join("replica-id");
    if let Ok(text) = fs::read_to_string(&path) {
        if let Ok(value) = text.trim().parse::<u64>() {
            if value != 0 {
                return Ok(value);
            }
        }
    }
    let seed = format!("{}:{}:{}", sync_dir.display(), now_ms(), std::process::id());
    let hash = blake3::hash(seed.as_bytes());
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&hash.as_bytes()[..8]);
    let value = u64::from_le_bytes(bytes) | 1;
    fs::write(&path, value.to_string())?;
    Ok(value)
}

fn sync_error(error: impl std::fmt::Display) -> Error {
    Error::Sync(error.to_string())
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
