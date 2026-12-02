use helio_core::vault::sanitize_rel;
use helio_core::Vault;
use std::fs;
use std::path::Path;

fn write(root: &Path, rel: &str, body: &str) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, body).unwrap();
}

#[test]
fn watched_paths_reject_traversal_and_internal_state() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "note.md", "ok");
    let vault = Vault::open(root).unwrap();

    assert!(vault.is_watched_rel("note.md"));
    assert!(vault.is_watched_rel("Projects/Plan.md"));
    for bad in [
        "../escape.md",
        "a/../b.md",
        "a\\..\\b.md",
        "/etc/passwd.md",
        ".helio/index.sqlite",
        ".obsidian/workspace.md",
        "node_modules/x.md",
        "note.txt",
        "C:/escape.md",
    ] {
        assert!(!vault.is_watched_rel(bad), "{bad} must be rejected");
    }
}

#[test]
fn sanitize_rel_rejects_escapes_but_keeps_legal_names() {
    for bad in ["../x.md", "/etc/x.md", "C:/x.md", "a/../../b.md", ""] {
        assert!(sanitize_rel(bad).is_err(), "{bad} must be rejected");
    }
    assert_eq!(sanitize_rel("./a/./b.md").unwrap(), "a/b.md");
    assert_eq!(
        sanitize_rel("Journal/10:30 standup.md").unwrap(),
        "Journal/10:30 standup.md"
    );
}

#[cfg(unix)]
#[test]
fn incremental_sync_skips_symlinked_notes() {
    use helio_core::{Index, IndexOptions};
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "note.md", "ok");
    fs::write(outside.path().join("secret.md"), "secret").unwrap();
    symlink(outside.path().join("secret.md"), root.join("evil.md")).unwrap();

    let mut index = Index::open(root, IndexOptions::default()).unwrap();
    index.sync(|_| {}).unwrap();
    assert!(index.note_by_path("evil.md").unwrap().is_none());
    index.sync_paths(&["evil.md".to_string()]).unwrap();
    assert!(index.note_by_path("evil.md").unwrap().is_none());
}

#[cfg(unix)]
#[test]
fn symlinked_index_directory_is_rejected() {
    use helio_core::{Index, IndexOptions};
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "note.md", "ok");
    symlink(outside.path(), root.join(".helio")).unwrap();

    let vault = Vault::open(root).unwrap();
    assert!(vault.ensure_index_dir().is_err());
    assert!(Index::open(root, IndexOptions::default()).is_err());
    assert!(!outside.path().join("index.sqlite").exists());
}

#[test]
fn attachment_reads_are_confined_to_the_vault() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("assets")).unwrap();
    fs::write(root.join("assets/picture.png"), [1u8, 2, 3]).unwrap();
    let vault = Vault::open(root).unwrap();
    assert_eq!(
        vault.read_asset("assets/picture.png").unwrap(),
        vec![1, 2, 3]
    );

    for bad in [
        "../outside.png",
        "/etc/passwd",
        ".helio/index.sqlite",
        ".hidden/picture.png",
        "assets/../note.md",
        "",
    ] {
        assert!(vault.read_asset(bad).is_err(), "{bad} must be refused");
    }
}

#[cfg(unix)]
#[test]
fn attachment_reads_refuse_symlinks() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(outside.path().join("secret.png"), b"secret").unwrap();
    symlink(outside.path().join("secret.png"), root.join("evil.png")).unwrap();
    let vault = Vault::open(root).unwrap();
    assert!(vault.read_asset("evil.png").is_err());
}

#[cfg(unix)]
#[test]
fn writes_cannot_escape_through_a_symlinked_directory() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "note.md", "ok");
    symlink(outside.path(), root.join("link")).unwrap();

    let vault = Vault::open(root).unwrap();
    assert!(vault.write_file("link/escaped.md", b"nope").is_err());
    assert!(!outside.path().join("escaped.md").exists());
}

#[cfg(unix)]
#[test]
fn checked_reads_cannot_escape_through_a_symlinked_file() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "note.md", "ok");
    fs::write(outside.path().join("secret.md"), "secret").unwrap();
    symlink(outside.path().join("secret.md"), root.join("evil.md")).unwrap();

    let vault = Vault::open(root).unwrap();
    assert!(vault.read_checked("evil.md").is_err());
    // The unchecked read is used only for paths that came from the index, which
    // never contains symlinks; it still follows the link here by design.
    assert_eq!(vault.read("evil.md").unwrap(), "secret");
}

#[test]
fn writes_stay_inside_a_normal_vault() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "note.md", "ok");
    let vault = Vault::open(root).unwrap();
    vault
        .write_file("Projects/New Note.md", b"# New\n")
        .unwrap();
    assert_eq!(
        fs::read_to_string(root.join("Projects/New Note.md")).unwrap(),
        "# New\n"
    );
}
