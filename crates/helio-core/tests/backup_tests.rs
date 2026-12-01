use helio_core::backup;
use helio_core::Vault;
use std::fs;
use std::path::Path;

fn write(root: &Path, rel: &str, body: &[u8]) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, body).unwrap();
}

#[test]
fn backup_and_restore_preserve_notes_attachments_and_state() {
    let vault_dir = tempfile::tempdir().unwrap();
    let backup_parent = tempfile::tempdir().unwrap();
    let root = vault_dir.path();

    write(
        root,
        "Note.md",
        b"---\r\nstatus: final\r\n---\r\n\r\n# Note\r\n\xff\xfe\r\n",
    );
    write(root, "attachments/picture.bin", &[0, 1, 2, 255, 254]);
    write(root, ".obsidian/app.json", b"{\"theme\":\"moonstone\"}");
    write(
        root,
        ".helio/plugins/grants.json",
        b"{\"com.example\":[\"vault.read\"]}",
    );
    write(root, ".helio/sync/state.loro", b"crdt-state");
    fs::create_dir_all(root.join("Empty folder")).unwrap();

    // These are deliberately excluded: disposable index, trash and VCS data.
    write(root, ".helio/index.sqlite", b"index");
    write(root, ".trash/removed.md", b"# Removed\n");
    write(root, ".git/config", b"[core]\n");

    let vault = Vault::open(root).unwrap();
    let report = backup::create(&vault, backup_parent.path()).unwrap();
    assert_eq!(report.files, 5);
    let manifest = backup::verify(&report.root).unwrap();
    assert_eq!(manifest.version, 1);
    assert!(manifest.dirs.iter().any(|d| d == "Empty folder"));
    assert!(!report.root.join("files/.helio/index.sqlite").exists());
    assert!(!report.root.join("files/.trash").exists());
    assert!(!report.root.join("files/.git").exists());

    let restored = backup_parent.path().join("restored");
    let _ = fs::remove_dir_all(&restored);
    let result = backup::restore(&report.root, &restored).unwrap();
    assert_eq!(result.files, 5);

    assert_eq!(
        fs::read(restored.join("Note.md")).unwrap(),
        fs::read(root.join("Note.md")).unwrap()
    );
    assert_eq!(
        fs::read(restored.join("attachments/picture.bin")).unwrap(),
        vec![0, 1, 2, 255, 254]
    );
    assert!(restored.join(".obsidian/app.json").is_file());
    assert!(restored.join(".helio/plugins/grants.json").is_file());
    assert!(restored.join(".helio/sync/state.loro").is_file());
    assert!(restored.join("Empty folder").is_dir());
    assert!(!restored.join(".helio/index.sqlite").exists());
    assert!(!restored.join(".trash").exists());
    assert!(!restored.join(".git").exists());
    assert!(!restored.join("manifest.json").exists());

    let _ = fs::remove_dir_all(&restored);
}

#[test]
fn verify_detects_a_changed_file_and_restore_refuses() {
    let vault_dir = tempfile::tempdir().unwrap();
    let backup_parent = tempfile::tempdir().unwrap();
    let root = vault_dir.path();
    write(root, "Note.md", b"# Original\n");

    let vault = Vault::open(root).unwrap();
    let report = backup::create(&vault, backup_parent.path()).unwrap();
    fs::write(report.root.join("files/Note.md"), b"# Tampered\n").unwrap();

    assert!(backup::verify(&report.root).is_err());
    let destination = backup_parent.path().join("restored");
    assert!(backup::restore(&report.root, &destination).is_err());
    assert!(!destination.exists());
}

#[test]
fn verify_rejects_a_backup_without_a_manifest() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "files/Note.md", b"# Note\n");
    assert!(backup::verify(dir.path()).is_err());
    let destination = dir.path().join("restored");
    assert!(backup::restore(dir.path(), &destination).is_err());
    assert!(!destination.exists());
}

#[test]
fn restore_refuses_a_non_empty_destination() {
    let vault_dir = tempfile::tempdir().unwrap();
    let backup_parent = tempfile::tempdir().unwrap();
    write(vault_dir.path(), "Note.md", b"# Note\n");
    let vault = Vault::open(vault_dir.path()).unwrap();
    let report = backup::create(&vault, backup_parent.path()).unwrap();

    let destination = backup_parent.path().join("occupied");
    write(&destination, "keep.md", b"# Keep\n");
    assert!(backup::restore(&report.root, &destination).is_err());
    assert_eq!(
        fs::read_to_string(destination.join("keep.md")).unwrap(),
        "# Keep\n"
    );
    assert!(!destination.join("Note.md").exists());
}

#[test]
fn backup_refuses_a_destination_inside_the_compendium() {
    let vault_dir = tempfile::tempdir().unwrap();
    write(vault_dir.path(), "Note.md", b"# Note\n");
    let vault = Vault::open(vault_dir.path()).unwrap();
    assert!(backup::create(&vault, vault_dir.path()).is_err());
    assert!(!vault_dir.path().join("Helio-backup").exists());
}

#[test]
fn verify_rejects_a_manifest_that_escapes_the_backup() {
    let vault_dir = tempfile::tempdir().unwrap();
    let backup_parent = tempfile::tempdir().unwrap();
    write(vault_dir.path(), "Note.md", b"# Note\n");
    let vault = Vault::open(vault_dir.path()).unwrap();
    let report = backup::create(&vault, backup_parent.path()).unwrap();

    let manifest_path = report.root.join("manifest.json");
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
    manifest["files"][0]["path"] = serde_json::json!("../escape.md");
    fs::write(&manifest_path, serde_json::to_vec(&manifest).unwrap()).unwrap();

    assert!(backup::verify(&report.root).is_err());
    let destination = backup_parent.path().join("restored");
    assert!(backup::restore(&report.root, &destination).is_err());
    assert!(!destination.exists());
}

#[cfg(unix)]
#[test]
fn backup_skips_symlinks_instead_of_following_them() {
    use std::os::unix::fs::symlink;

    let vault_dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let backup_parent = tempfile::tempdir().unwrap();
    let root = vault_dir.path();
    write(root, "Note.md", b"# Note\n");
    fs::write(outside.path().join("secret.txt"), "secret").unwrap();
    symlink(outside.path().join("secret.txt"), root.join("link.txt")).unwrap();
    symlink(outside.path(), root.join("Linked folder")).unwrap();

    let vault = Vault::open(root).unwrap();
    let report = backup::create(&vault, backup_parent.path()).unwrap();
    assert_eq!(report.files, 1);
    assert!(!report.root.join("files/link.txt").exists());
    assert!(!report.root.join("files/Linked folder").exists());
    backup::verify(&report.root).unwrap();
}

#[test]
fn interrupted_backup_is_detected_as_incomplete() {
    let vault_dir = tempfile::tempdir().unwrap();
    let backup_parent = tempfile::tempdir().unwrap();
    write(vault_dir.path(), "A.md", b"# A\n");
    write(vault_dir.path(), "B.md", b"# B\n");
    let vault = Vault::open(vault_dir.path()).unwrap();
    let report = backup::create(&vault, backup_parent.path()).unwrap();

    // Simulate an interruption after copying only part of the vault.
    fs::remove_file(report.root.join("files/B.md")).unwrap();
    assert!(backup::verify(&report.root).is_err());
    let destination = backup_parent.path().join("restored");
    assert!(backup::restore(&report.root, &destination).is_err());
    assert!(!destination.exists());
}
