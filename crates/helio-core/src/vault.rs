//! Vault discovery: finding the Markdown files that make up a vault.

use crate::error::{Error, Result};
use rayon::prelude::*;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;
use walkdir::{DirEntry, WalkDir};

/// Directory names never indexed. `.obsidian` holds Obsidian's config, `.helio`
/// holds our own index, and the rest are VCS/tooling noise that can be huge.
/// Vault-local directory holding the disposable index.
pub const INDEX_DIR: &str = ".helio";

/// Recoverable deletions live here, not under `.helio`, so rebuilding the
/// disposable index cannot destroy a note the user deleted by mistake.
pub const TRASH_DIR: &str = ".trash";
const TRASH_SUBDIR: &str = "helio";

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

pub const DEFAULT_IGNORE_DIRS: &[&str] = &[
    ".obsidian",
    ".helio",
    ".git",
    ".hg",
    ".svn",
    ".trash",
    "node_modules",
    ".venv",
    "target",
];

#[derive(Debug, Clone)]
pub struct VaultConfig {
    /// Directory names skipped at any depth.
    pub ignore_dirs: Vec<String>,
    /// Only files with these extensions are notes (lowercase, no dot).
    pub extensions: Vec<String>,
    /// Files larger than this are skipped and counted, rather than attempting a
    /// multi-gigabyte read. A 20 MB note must still index comfortably.
    pub max_file_bytes: u64,
}

impl Default for VaultConfig {
    fn default() -> Self {
        Self {
            ignore_dirs: DEFAULT_IGNORE_DIRS.iter().map(|s| s.to_string()).collect(),
            extensions: vec!["md".to_string()],
            max_file_bytes: 64 * 1024 * 1024,
        }
    }
}

#[derive(Debug, Clone)]
pub struct DiscoveredFile {
    /// Vault-relative path with forward slashes, e.g. `Projects/Plan.md`.
    pub rel: String,
    pub path: PathBuf,
    pub size: u64,
    /// Modification time in nanoseconds since the Unix epoch.
    pub mtime_ns: i64,
}

/// A note moved out of the compendium but kept recoverable.
#[derive(Debug, Clone)]
pub struct TrashedNote {
    /// Opaque identifier under `.trash/helio/`; never contains a path separator.
    pub id: String,
    /// Original vault-relative path, e.g. `Projects/Plan.md`.
    pub original_rel: String,
    /// Where the file currently lives. Exposed for recovery, not for editing.
    pub trash_path: PathBuf,
}

#[derive(Debug, Clone)]
pub struct Vault {
    root: PathBuf,
    config: VaultConfig,
}

impl Vault {
    pub fn open(root: impl Into<PathBuf>) -> Result<Self> {
        Self::with_config(root, VaultConfig::default())
    }

    pub fn with_config(root: impl Into<PathBuf>, config: VaultConfig) -> Result<Self> {
        let root = root.into();
        if !root.is_dir() {
            return Err(Error::MissingVault(root));
        }
        // Absolutise without resolving symlinks: the user picked this path and
        // the same vault must hash to the same identity when reopened.
        let root = if root.is_absolute() {
            root
        } else {
            std::env::current_dir()?.join(root)
        };
        Ok(Self { root, config })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Creates the `.helio` directory. Kept out of `open` so that callers that
    /// only browse a vault never write to it.
    pub fn ensure_index_dir(&self) -> Result<PathBuf> {
        let dir = self.root.join(INDEX_DIR);
        if let Ok(meta) = std::fs::symlink_metadata(&dir) {
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return Err(Error::InvalidPath(dir.display().to_string()));
            }
        }
        std::fs::create_dir_all(&dir)?;
        let canonical_root = self.root.canonicalize()?;
        if !dir
            .canonicalize()
            .map_err(|_| Error::InvalidPath(dir.display().to_string()))?
            .starts_with(&canonical_root)
        {
            return Err(Error::InvalidPath(dir.display().to_string()));
        }
        Ok(dir)
    }

    pub fn db_path(&self) -> PathBuf {
        self.root.join(INDEX_DIR).join("index.sqlite")
    }

    /// Walks the vault and stats every candidate file in parallel.
    ///
    /// The walk itself is sequential because directory entries have to be read
    /// sequentially anyway; the `stat` calls are the expensive part and are
    /// spread across cores. Results are sorted by path so runs are comparable.
    pub fn discover(&self) -> Result<Vec<DiscoveredFile>> {
        let mut paths: Vec<PathBuf> = Vec::new();

        let walker = WalkDir::new(&self.root)
            .follow_links(false)
            .sort_by_file_name()
            .into_iter()
            .filter_entry(|e| self.should_descend(e));

        for entry in walker {
            let entry = match entry {
                Ok(e) => e,
                Err(_) => continue,
            };
            if !entry.file_type().is_file() {
                continue;
            }
            if !self.is_note_path(entry.path()) {
                continue;
            }
            paths.push(entry.into_path());
        }

        let mut files: Vec<DiscoveredFile> = paths
            .par_iter()
            .filter_map(|path| {
                let meta = std::fs::metadata(path).ok()?;
                if !meta.is_file() {
                    return None;
                }
                if meta.len() > self.config.max_file_bytes {
                    return None;
                }
                let rel = relative_path(&self.root, path)?;
                Some(DiscoveredFile {
                    rel,
                    path: path.clone(),
                    size: meta.len(),
                    mtime_ns: mtime_ns(&meta),
                })
            })
            .collect();

        files.sort_by(|a, b| a.rel.cmp(&b.rel));
        Ok(files)
    }

    /// Every folder in the vault, including empty ones. The index only knows
    /// notes, so the sidebar needs this to show a folder created a moment ago.
    pub fn list_dirs(&self) -> Result<Vec<String>> {
        let mut out = Vec::new();
        let walker = WalkDir::new(&self.root)
            .follow_links(false)
            .sort_by_file_name()
            .into_iter()
            .filter_entry(|e| self.should_descend(e));
        for entry in walker {
            let entry = match entry {
                Ok(e) => e,
                Err(_) => continue,
            };
            if entry.depth() == 0 || !entry.file_type().is_dir() {
                continue;
            }
            if let Some(rel) = relative_path(&self.root, entry.path()) {
                out.push(rel);
            }
        }
        out.sort();
        Ok(out)
    }

    fn should_descend(&self, entry: &DirEntry) -> bool {
        if entry.depth() == 0 {
            return true;
        }
        let name = entry.file_name().to_string_lossy();
        if name.starts_with('.') {
            return false;
        }
        !self.config.ignore_dirs.iter().any(|d| d == &*name)
    }

    fn is_note_path(&self, path: &Path) -> bool {
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            return false;
        };
        let ext = ext.to_ascii_lowercase();
        self.config.extensions.iter().any(|e| e == &ext)
    }

    /// Vault-relative path for an absolute path, if it is inside the vault.
    pub fn rel_from_path(&self, path: &Path) -> Option<String> {
        relative_path(&self.root, path)
    }

    /// True for paths the index cares about. Hidden files, ignored directories
    /// and non-note extensions are all rejected here, which is also what stops
    /// the watcher from reacting to its own `.helio/` writes.
    pub fn is_watched_rel(&self, rel: &str) -> bool {
        let rel = rel.replace('\\', "/");
        let drive_prefix = rel.len() >= 2 && rel.as_bytes()[1] == b':';
        if rel.starts_with('/') || drive_prefix || !self.is_note_path(Path::new(&rel)) {
            return false;
        }
        for part in rel.split('/') {
            if part.is_empty() || part == "." || part == ".." || part.starts_with('.') {
                return false;
            }
            if self.config.ignore_dirs.iter().any(|d| d == part) {
                return false;
            }
        }
        true
    }

    /// Writes a file atomically: temp file in the same directory, fsync, rename.
    /// A reader (or a crash) sees either the old contents or the new ones.
    pub fn write_file(&self, rel: &str, contents: &[u8]) -> Result<PathBuf> {
        let rel = sanitize_rel(rel)?;
        let path = self.root.join(&rel);
        let parent = path
            .parent()
            .ok_or_else(|| Error::InvalidPath(rel.clone()))?
            .to_path_buf();
        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .ok_or_else(|| Error::InvalidPath(rel.clone()))?;

        // A symlinked directory inside the vault must not let a write escape it.
        // Check the nearest existing ancestor *before* creating directories, then
        // re-check the parent after creation to close the common race.
        let canonical_root = self.root.canonicalize()?;
        let mut existing = parent.as_path();
        while !existing.exists() {
            existing = existing
                .parent()
                .ok_or_else(|| Error::InvalidPath(rel.clone()))?;
        }
        let canonical_existing = existing
            .canonicalize()
            .map_err(|_| Error::InvalidPath(rel.clone()))?;
        if !canonical_existing.starts_with(&canonical_root) {
            return Err(Error::InvalidPath(rel));
        }

        std::fs::create_dir_all(&parent)?;
        let canonical_parent = parent
            .canonicalize()
            .map_err(|_| Error::InvalidPath(rel.clone()))?;
        if !canonical_parent.starts_with(&canonical_root) {
            return Err(Error::InvalidPath(rel));
        }

        let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp = parent.join(format!(
            ".{file_name}.helio-tmp-{}-{counter}",
            std::process::id()
        ));
        {
            use std::io::Write;
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(contents)?;
            f.sync_all()?;
        }
        match std::fs::rename(&tmp, &path) {
            Ok(()) => Ok(path),
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                Err(e.into())
            }
        }
    }

    /// Reads a note that a plugin requested. Restricted to watched notes and to
    /// files that really live inside the vault, so a symlink cannot turn a
    /// `vault.read` grant into a read of `/etc` or the app's own state.
    pub fn read_checked(&self, rel: &str) -> Result<String> {
        let rel = sanitize_rel(rel)?;
        if !self.is_watched_rel(&rel) {
            return Err(Error::InvalidPath(rel));
        }
        let path = self.root.join(&rel);
        let canonical_root = self.root.canonicalize()?;
        let canonical = path
            .canonicalize()
            .map_err(|_| Error::InvalidPath(rel.clone()))?;
        if !canonical.starts_with(&canonical_root) {
            return Err(Error::InvalidPath(rel));
        }
        self.read_file(&canonical)
    }

    /// Moves one watched note into `.trash/helio/<id>/<original path>`.
    ///
    /// The move is a single rename, so a crash leaves either the original file
    /// or a complete trash entry, never a half-written note. All validation
    /// happens before the rename: a failure leaves the note where it was.
    pub fn trash_note(&self, rel: &str) -> Result<TrashedNote> {
        let rel = sanitize_rel(rel)?;
        if !self.is_watched_rel(&rel) {
            return Err(Error::InvalidPath(rel));
        }

        let source = self.root.join(&rel);
        let meta = std::fs::symlink_metadata(&source)?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(Error::InvalidPath(rel));
        }

        let canonical_root = self.root.canonicalize()?;
        let canonical_source = source
            .canonicalize()
            .map_err(|_| Error::InvalidPath(rel.clone()))?;
        if !canonical_source.starts_with(&canonical_root) {
            return Err(Error::InvalidPath(rel));
        }

        let trash_root = self.trash_root()?;
        let now = std::time::SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let base = format!("{now}-{counter}");
        let mut id = base.clone();
        let mut suffix = 1;
        while trash_root.join(&id).exists() {
            id = format!("{base}-{suffix}");
            suffix += 1;
        }

        let entry = trash_root.join(&id);
        let destination = entry.join(&rel);
        let parent = destination
            .parent()
            .ok_or_else(|| Error::InvalidPath(rel.clone()))?;
        std::fs::create_dir_all(parent)?;
        let canonical_trash = trash_root.canonicalize()?;
        let canonical_parent = parent
            .canonicalize()
            .map_err(|_| Error::InvalidPath(rel.clone()))?;
        if !canonical_parent.starts_with(&canonical_trash) {
            let _ = std::fs::remove_dir_all(&entry);
            return Err(Error::InvalidPath(rel));
        }

        // Same-filesystem rename: atomic, and no copy can be left half-written.
        std::fs::rename(&source, &destination)?;

        Ok(TrashedNote {
            id,
            original_rel: rel,
            trash_path: destination,
        })
    }

    /// Restores a trashed note to its original path.
    ///
    /// Refuses when the target already exists: a restore must never overwrite a
    /// newer note. The trash entry is only removed after a successful rename.
    pub fn restore_trashed_note(&self, id: &str) -> Result<String> {
        if id.is_empty() || id.len() > 96 || !id.chars().all(|c| c.is_ascii_digit() || c == '-') {
            return Err(Error::InvalidPath(id.to_string()));
        }

        let trash_root = self.trash_root()?;
        let entry = trash_root.join(id);
        let meta = std::fs::symlink_metadata(&entry)?;
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return Err(Error::InvalidPath(id.to_string()));
        }
        let canonical_trash = trash_root.canonicalize()?;
        let canonical_entry = entry
            .canonicalize()
            .map_err(|_| Error::InvalidPath(id.to_string()))?;
        if !canonical_entry.starts_with(&canonical_trash) {
            return Err(Error::InvalidPath(id.to_string()));
        }

        let mut found: Option<PathBuf> = None;
        for item in WalkDir::new(&entry).follow_links(false) {
            let item = item.map_err(|e| {
                Error::Io(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    e.to_string(),
                ))
            })?;
            if item.file_type().is_symlink() {
                return Err(Error::InvalidPath(format!(
                    "trash entry {id} contains a symlink"
                )));
            }
            if item.file_type().is_file() {
                if found.is_some() {
                    return Err(Error::InvalidPath(format!(
                        "trash entry {id} contains more than one file"
                    )));
                }
                found = Some(item.into_path());
            }
        }
        let source = found.ok_or_else(|| {
            Error::InvalidPath(format!("trash entry {id} does not contain a note"))
        })?;

        let rel =
            relative_path(&entry, &source).ok_or_else(|| Error::InvalidPath(id.to_string()))?;
        let rel = sanitize_rel(&rel)?;
        if !self.is_watched_rel(&rel) {
            return Err(Error::InvalidPath(rel));
        }

        let target = self.root.join(&rel);
        if std::fs::symlink_metadata(&target).is_ok() {
            return Err(Error::InvalidPath(format!(
                "a note already exists at {rel}; restore was not attempted"
            )));
        }

        let parent = target
            .parent()
            .ok_or_else(|| Error::InvalidPath(rel.clone()))?;
        // Case-insensitive file systems would otherwise let a restore replace a
        // note whose name differs only in case.
        if let Some(name) = target.file_name() {
            let wanted = name.to_string_lossy().to_lowercase();
            if let Ok(entries) = std::fs::read_dir(parent) {
                for entry in entries.flatten() {
                    if entry.file_name().to_string_lossy().to_lowercase() == wanted {
                        return Err(Error::InvalidPath(format!(
                            "a note already exists at {rel}; restore was not attempted"
                        )));
                    }
                }
            }
        }

        let canonical_root = self.root.canonicalize()?;
        let mut existing = parent;
        while !existing.exists() {
            existing = existing
                .parent()
                .ok_or_else(|| Error::InvalidPath(rel.clone()))?;
        }
        let canonical_existing = existing
            .canonicalize()
            .map_err(|_| Error::InvalidPath(rel.clone()))?;
        if !canonical_existing.starts_with(&canonical_root) {
            return Err(Error::InvalidPath(rel));
        }
        std::fs::create_dir_all(parent)?;
        let canonical_parent = parent
            .canonicalize()
            .map_err(|_| Error::InvalidPath(rel.clone()))?;
        if !canonical_parent.starts_with(&canonical_root) {
            return Err(Error::InvalidPath(rel));
        }

        std::fs::rename(&source, &target)?;
        // The note is back on disk; cleaning the empty entry is best-effort.
        let _ = std::fs::remove_dir_all(&entry);
        Ok(rel)
    }

    fn trash_root(&self) -> Result<PathBuf> {
        let root = self.root.join(TRASH_DIR).join(TRASH_SUBDIR);
        for dir in [self.root.join(TRASH_DIR), root.clone()] {
            if let Ok(meta) = std::fs::symlink_metadata(&dir) {
                if meta.file_type().is_symlink() || !meta.is_dir() {
                    return Err(Error::InvalidPath(dir.display().to_string()));
                }
            }
        }
        std::fs::create_dir_all(&root)?;
        let canonical_root = self.root.canonicalize()?;
        if !root
            .canonicalize()
            .map_err(|_| Error::InvalidPath(root.display().to_string()))?
            .starts_with(&canonical_root)
        {
            return Err(Error::InvalidPath(root.display().to_string()));
        }
        Ok(root)
    }

    /// Moves or renames a note without rewriting its bytes.
    ///
    /// A rename is a single same-filesystem `rename`: a crash leaves either the
    /// old path or the new one, never a partial copy. An existing destination
    /// (including a case-only variant on case-insensitive file systems) is
    /// refused, so a move can never overwrite another note.
    pub fn move_note(&self, from: &str, to: &str) -> Result<String> {
        let from = sanitize_rel(from)?;
        let to = sanitize_rel(to)?;
        if !self.is_watched_rel(&from) || !self.is_watched_rel(&to) {
            return Err(Error::InvalidPath(if self.is_watched_rel(&from) {
                to
            } else {
                from
            }));
        }
        if from == to {
            return Err(Error::InvalidPath(to));
        }

        let source = self.root.join(&from);
        let source_meta = std::fs::symlink_metadata(&source)?;
        if source_meta.file_type().is_symlink() || !source_meta.is_file() {
            return Err(Error::InvalidPath(from));
        }
        let canonical_root = self.root.canonicalize()?;
        let canonical_source = source
            .canonicalize()
            .map_err(|_| Error::InvalidPath(from.clone()))?;
        if !canonical_source.starts_with(&canonical_root) {
            return Err(Error::InvalidPath(from));
        }

        let target = self.root.join(&to);
        let same_file = std::fs::symlink_metadata(&target)
            .ok()
            .and_then(|meta| {
                if meta.file_type().is_symlink() {
                    None
                } else {
                    target.canonicalize().ok()
                }
            })
            .map(|canonical| canonical == canonical_source)
            .unwrap_or(false);
        if std::fs::symlink_metadata(&target).is_ok() && !same_file {
            return Err(Error::InvalidPath(format!(
                "a note already exists at {to}; the move was not attempted"
            )));
        }

        let parent = target
            .parent()
            .ok_or_else(|| Error::InvalidPath(to.clone()))?;
        // Catch a case variant the exact path check cannot see on a
        // case-insensitive file system; allow the source itself (case rename).
        if let Some(name) = target.file_name() {
            let wanted = name.to_string_lossy().to_lowercase();
            if let Ok(entries) = std::fs::read_dir(parent) {
                for entry in entries.flatten() {
                    if entry.file_name().to_string_lossy().to_lowercase() == wanted
                        && entry.path() != source
                    {
                        return Err(Error::InvalidPath(format!(
                            "a note already exists at {to}; the move was not attempted"
                        )));
                    }
                }
            }
        }

        let mut existing = parent;
        while !existing.exists() {
            existing = existing
                .parent()
                .ok_or_else(|| Error::InvalidPath(to.clone()))?;
        }
        let canonical_existing = existing
            .canonicalize()
            .map_err(|_| Error::InvalidPath(to.clone()))?;
        if !canonical_existing.starts_with(&canonical_root) {
            return Err(Error::InvalidPath(to));
        }
        std::fs::create_dir_all(parent)?;
        let canonical_parent = parent
            .canonicalize()
            .map_err(|_| Error::InvalidPath(to.clone()))?;
        if !canonical_parent.starts_with(&canonical_root) {
            return Err(Error::InvalidPath(to));
        }

        std::fs::rename(&source, &target)?;
        Ok(to)
    }

    /// Reads a non-note attachment for preview. The same confinement rules
    /// apply: no traversal, hidden/internal paths or symlinks, and a size cap.
    pub fn read_asset(&self, rel: &str) -> Result<Vec<u8>> {
        const MAX_ASSET_BYTES: u64 = 32 * 1024 * 1024;
        let rel = sanitize_rel(rel)?;
        for part in rel.split('/') {
            if part.is_empty()
                || part == "."
                || part == ".."
                || part.starts_with('.')
                || self.config.ignore_dirs.iter().any(|dir| dir == part)
            {
                return Err(Error::InvalidPath(rel));
            }
        }
        let path = self.root.join(&rel);
        let meta = std::fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > MAX_ASSET_BYTES {
            return Err(Error::InvalidPath(rel));
        }
        let canonical_root = self.root.canonicalize()?;
        let canonical = path
            .canonicalize()
            .map_err(|_| Error::InvalidPath(rel.clone()))?;
        if !canonical.starts_with(&canonical_root) {
            return Err(Error::InvalidPath(rel));
        }
        Ok(std::fs::read(&canonical)?)
    }

    pub fn read(&self, rel: &str) -> Result<String> {
        self.read_file(&self.root.join(rel))
    }

    /// Reads a note as UTF-8. Invalid sequences become replacement characters
    /// instead of failing the whole index, which is what a text editor should do.
    pub fn read_file(&self, path: &Path) -> Result<String> {
        let bytes = std::fs::read(path)?;
        Ok(match String::from_utf8(bytes) {
            Ok(s) => s,
            Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
        })
    }
}

fn relative_path(root: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(root).ok()?;
    let mut out = String::with_capacity(rel.as_os_str().len());
    for (i, part) in rel.components().enumerate() {
        if i > 0 {
            out.push('/');
        }
        out.push_str(&part.as_os_str().to_string_lossy());
    }
    Some(out)
}

/// Rejects absolute paths, parent traversal and empty names. Vault writes must
/// never escape the vault root, whatever a plugin or an imported link asks for.
pub fn sanitize_rel(rel: &str) -> Result<String> {
    let rel = rel.replace('\\', "/");
    // Reject absolute paths and Windows drive prefixes; a colon elsewhere is a
    // legal filename character ("10:30 standup.md") and must keep working.
    let drive_prefix = rel.len() >= 2 && rel.as_bytes()[1] == b':';
    if rel.starts_with('/') || drive_prefix {
        return Err(Error::InvalidPath(rel));
    }
    let mut parts = Vec::new();
    for part in rel.split('/') {
        match part {
            "" | "." => {}
            ".." => return Err(Error::InvalidPath(rel)),
            p => parts.push(p),
        }
    }
    if parts.is_empty() {
        return Err(Error::InvalidPath(rel));
    }
    Ok(parts.join("/"))
}

pub fn mtime_ns(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos().min(i64::MAX as u128) as i64)
        .unwrap_or(0)
}
