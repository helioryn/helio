//! Verified, inspectable backups of a compendium.
//!
//! A backup is a directory, not an opaque archive: notes and attachments stay
//! in their normal layout under `files/`, and `manifest.json` records every
//! path, size and BLAKE3 hash. The manifest is written last, so an interrupted
//! backup is detectable and a restore refuses it instead of producing a partial
//! vault.
//!
//! The disposable SQLite index and the recoverable `.trash` are excluded. Plugin
//! grants, sync state and tool configuration (`.obsidian`, etc.) are included.

use crate::error::{Error, Result};
use crate::vault::{sanitize_rel, Vault};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use walkdir::WalkDir;

pub const BACKUP_VERSION: u32 = 1;
const MANIFEST: &str = "manifest.json";
const FILES_DIR: &str = "files";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupFile {
    pub path: String,
    pub size: u64,
    pub blake3: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupManifest {
    pub version: u32,
    pub created_at: i64,
    pub files: Vec<BackupFile>,
    pub dirs: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct BackupReport {
    pub root: PathBuf,
    pub files: u64,
    pub bytes: u64,
}

/// Creates `<destination>/Helio-backup-<timestamp>/` and returns its path.
/// `destination` must be an existing directory outside the compendium.
pub fn create(vault: &Vault, destination: &Path) -> Result<BackupReport> {
    let vault_root = vault.root().canonicalize()?;
    let parent = destination
        .canonicalize()
        .map_err(|_| Error::InvalidPath(destination.display().to_string()))?;
    if !parent.is_dir() || parent.starts_with(&vault_root) {
        return Err(Error::InvalidPath(destination.display().to_string()));
    }

    let stamp = jiff::ZonedDateTime::now()
        .strftime("%Y%m%d-%H%M%S")
        .to_string();
    let base = format!("Helio-backup-{stamp}");
    let mut root = parent.join(&base);
    let mut suffix = 2;
    while root.exists() {
        root = parent.join(format!("{base}-{suffix}"));
        suffix += 1;
    }
    std::fs::create_dir(&root)?;
    let files_root = root.join(FILES_DIR);
    std::fs::create_dir(&files_root)?;

    match create_into(vault, &root, &files_root) {
        Ok(report) => Ok(report),
        Err(error) => {
            let _ = std::fs::remove_dir_all(&root);
            Err(error)
        }
    }
}

fn create_into(vault: &Vault, root: &Path, files_root: &Path) -> Result<BackupReport> {
    let vault_root = vault.root();
    let mut manifest = BackupManifest {
        version: BACKUP_VERSION,
        created_at: now_ms(),
        files: Vec::new(),
        dirs: Vec::new(),
    };
    let mut bytes = 0u64;

    let walker = WalkDir::new(vault_root)
        .follow_links(false)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|entry| {
            if entry.depth() == 0 || !entry.file_type().is_dir() {
                return true;
            }
            !skip_dir(&entry.file_name().to_string_lossy())
        });

    for item in walker {
        let item = item.map_err(|e| {
            Error::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                e.to_string(),
            ))
        })?;
        if item.depth() == 0 || item.file_type().is_symlink() {
            continue;
        }
        let rel = relative_path(vault_root, item.path())
            .ok_or_else(|| Error::InvalidPath(item.path().display().to_string()))?;
        let rel = sanitize_rel(&rel)?;
        if item.file_type().is_dir() {
            manifest.dirs.push(rel);
            continue;
        }
        if !item.file_type().is_file() || skip_file(&rel) {
            continue;
        }

        let destination = files_root.join(&rel);
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let size = copy_file_checked(item.path(), &destination)?;
        bytes += size;
        manifest.files.push(BackupFile {
            path: rel,
            size,
            blake3: hash_file(&destination)?,
        });
    }

    manifest.dirs.sort();
    manifest.files.sort_by(|a, b| a.path.cmp(&b.path));
    let manifest_path = root.join(MANIFEST);
    let encoded = serde_json::to_vec_pretty(&manifest)
        .map_err(|e| Error::InvalidPath(format!("could not encode backup manifest: {e}")))?;
    write_atomic(&manifest_path, &encoded)?;

    Ok(BackupReport {
        root: root.to_path_buf(),
        files: manifest.files.len() as u64,
        bytes,
    })
}

/// Verifies the manifest and every file hash. Returns the manifest so callers
/// can report what will be restored.
pub fn verify(root: &Path) -> Result<BackupManifest> {
    let root = root
        .canonicalize()
        .map_err(|_| Error::InvalidPath(root.display().to_string()))?;
    let manifest_path = root.join(MANIFEST);
    let bytes = std::fs::read(&manifest_path)?;
    let manifest: BackupManifest = serde_json::from_slice(&bytes)
        .map_err(|e| Error::InvalidPath(format!("backup manifest is invalid: {e}")))?;
    if manifest.version != BACKUP_VERSION {
        return Err(Error::InvalidPath(format!(
            "backup version {} is not supported (expected {BACKUP_VERSION})",
            manifest.version
        )));
    }

    let files_root = root.join(FILES_DIR);
    let mut seen: HashSet<String> = HashSet::new();
    for file in &manifest.files {
        let rel = sanitize_rel(&file.path)?;
        if !seen.insert(rel.clone()) {
            return Err(Error::InvalidPath(format!(
                "backup manifest lists {rel} twice"
            )));
        }
        let path = files_root.join(&rel);
        let meta = std::fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(Error::InvalidPath(format!(
                "backup entry {rel} is not a regular file"
            )));
        }
        if meta.len() != file.size {
            return Err(Error::InvalidPath(format!(
                "backup entry {rel} is {} bytes, manifest says {}",
                meta.len(),
                file.size
            )));
        }
        if hash_file(&path)? != file.blake3 {
            return Err(Error::InvalidPath(format!(
                "backup entry {rel} failed its checksum"
            )));
        }
    }
    for dir in &manifest.dirs {
        let rel = sanitize_rel(dir)?;
        let path = files_root.join(&rel);
        if let Ok(meta) = std::fs::symlink_metadata(&path) {
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return Err(Error::InvalidPath(format!(
                    "backup directory {rel} is not a directory"
                )));
            }
        }
    }
    Ok(manifest)
}

/// Restores a verified backup into a clean location. The destination may be
/// absent or an empty directory. Everything is copied into a sibling staging
/// directory and verified before it is renamed into place, so an interrupted
/// restore leaves the destination untouched.
pub fn restore(root: &Path, destination: &Path) -> Result<BackupReport> {
    let manifest = verify(root)?;
    let backup_root = root
        .canonicalize()
        .map_err(|_| Error::InvalidPath(root.display().to_string()))?;
    let files_root = backup_root.join(FILES_DIR);

    let destination = if destination.is_absolute() {
        destination.to_path_buf()
    } else {
        std::env::current_dir()?.join(destination)
    };
    let parent = destination
        .parent()
        .ok_or_else(|| Error::InvalidPath(destination.display().to_string()))?;
    std::fs::create_dir_all(parent)?;
    let canonical_parent = parent
        .canonicalize()
        .map_err(|_| Error::InvalidPath(destination.display().to_string()))?;
    if canonical_parent.starts_with(&backup_root) {
        return Err(Error::InvalidPath(
            "the restore destination cannot be inside the backup".into(),
        ));
    }

    let destination_exists = std::fs::symlink_metadata(&destination).is_ok();
    if destination_exists {
        let meta = std::fs::symlink_metadata(&destination)?;
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return Err(Error::InvalidPath(
                "the restore destination must be a directory".into(),
            ));
        }
        if std::fs::read_dir(&destination)?.next().is_some() {
            return Err(Error::InvalidPath(
                "the restore destination must be empty".into(),
            ));
        }
    }

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let staging = parent.join(format!(".helio-restore-{}-{stamp}", std::process::id()));
    std::fs::create_dir(&staging)?;

    let result = (|| -> Result<()> {
        for dir in &manifest.dirs {
            let rel = sanitize_rel(dir)?;
            std::fs::create_dir_all(staging.join(&rel))?;
        }
        for file in &manifest.files {
            let rel = sanitize_rel(&file.path)?;
            let source = files_root.join(&rel);
            let target = staging.join(&rel);
            if let Some(dir) = target.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let size = std::fs::copy(&source, &target)?;
            if size != file.size || hash_file(&target)? != file.blake3 {
                return Err(Error::InvalidPath(format!(
                    "restored entry {rel} failed verification"
                )));
            }
        }
        Ok(())
    })();

    if let Err(error) = result {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(error);
    }
    if destination_exists {
        // It is empty; removing it lets the rename be atomic.
        std::fs::remove_dir(&destination)?;
    }
    if let Err(error) = std::fs::rename(&staging, &destination) {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(error.into());
    }

    Ok(BackupReport {
        root: destination,
        files: manifest.files.len() as u64,
        bytes: manifest.files.iter().map(|f| f.size).sum(),
    })
}

fn skip_dir(name: &str) -> bool {
    matches!(
        name,
        ".trash" | ".git" | ".hg" | ".svn" | "node_modules" | "target" | ".venv" | "__pycache__"
    )
}

fn skip_file(rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    (rel.starts_with(".helio/")
        && matches!(
            name,
            "index.sqlite" | "index.sqlite-wal" | "index.sqlite-shm"
        ))
        || name == ".DS_Store"
        || name.contains(".helio-tmp-")
}

fn copy_file_checked(source: &Path, destination: &Path) -> Result<u64> {
    let before = std::fs::metadata(source)?;
    if !before.is_file() {
        return Err(Error::InvalidPath(source.display().to_string()));
    }
    let bytes = std::fs::copy(source, destination)?;
    sync_file(destination)?;
    let after = std::fs::metadata(source)?;
    if before.len() != after.len()
        || crate::vault::mtime_ns(&before) != crate::vault::mtime_ns(&after)
    {
        return Err(Error::InvalidPath(format!(
            "{} changed while it was being backed up; try again",
            source.display()
        )));
    }
    Ok(bytes)
}

fn hash_file(path: &Path) -> Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

fn write_atomic(path: &Path, contents: &[u8]) -> Result<()> {
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    {
        use std::io::Write;
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(contents)?;
        file.sync_all()?;
    }
    std::fs::rename(&tmp, path)?;
    if let Some(parent) = path.parent() {
        if let Ok(dir) = std::fs::File::open(parent) {
            let _ = dir.sync_all();
        }
    }
    Ok(())
}

fn sync_file(path: &Path) -> Result<()> {
    let file = std::fs::File::open(path)?;
    file.sync_all()?;
    Ok(())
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

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
