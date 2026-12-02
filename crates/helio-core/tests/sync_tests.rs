use helio_core::sync::SyncEngine;
use helio_core::{Index, IndexOptions};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

fn write(root: &Path, rel: &str, body: &str) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, body).unwrap();
}

fn read(root: &Path, rel: &str) -> String {
    fs::read_to_string(root.join(rel)).unwrap()
}

fn index(root: &Path) -> Index {
    let mut index = Index::open(root, IndexOptions::default()).unwrap();
    index.sync(|_| {}).unwrap();
    index
}

fn id_list(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

const NOTES: &[&str] = &["plain.md", "front.md", "table.md", "crlf.md", "empty.md"];

const FRONT: &str = "---\ntitle: Frontiers\ntags: [a, b]\naliases:\n  - front\n---\n\n# Frontiers\n\nText with a [[link]] and #tag.\n";
const TABLE: &str = "# Table\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\n```rust\nfn main() {}\n```\n\nUnicode: 日本語, Ünïcode, 🙂.\n";

fn seed(root: &Path) {
    write(root, "plain.md", "# Plain\n\nOne line. Two line.\n");
    write(root, "front.md", FRONT);
    write(root, "table.md", TABLE);
    write(root, "crlf.md", "# CRLF\r\n\r\nline one\r\nline two\r\n");
    write(root, "empty.md", "");
}

#[test]
fn snapshot_bootstraps_byte_identical_files() {
    let a_dir = tempfile::tempdir().unwrap();
    let b_dir = tempfile::tempdir().unwrap();
    let a_root = a_dir.path();
    let b_root = b_dir.path();
    seed(a_root);

    let mut a = SyncEngine::open(a_root).unwrap();
    let bundle = a.export_updates(&id_list(NOTES), &HashMap::new()).unwrap();
    assert_eq!(bundle.notes.len(), NOTES.len());

    let mut b = SyncEngine::open(b_root).unwrap();
    let mut b_index = index(b_root);
    let report = b.import(&bundle, &mut b_index).unwrap();
    assert_eq!(report.notes, NOTES.len());

    for note in NOTES {
        assert_eq!(
            read(a_root, note),
            read(b_root, note),
            "{note} must round-trip byte for byte"
        );
    }
    // The empty note is created too, not skipped for being empty.
    assert!(b_root.join("empty.md").exists());
}

#[test]
fn two_replicas_converge_without_conflict_files() {
    let a_dir = tempfile::tempdir().unwrap();
    let b_dir = tempfile::tempdir().unwrap();
    let a_root = a_dir.path();
    let b_root = b_dir.path();
    write(a_root, "note.md", "line one\nline two\n");

    // Pair: B imports A's snapshot before either side edits.
    let mut a = SyncEngine::open(a_root).unwrap();
    let bundle = a
        .export_updates(&id_list(&["note.md"]), &HashMap::new())
        .unwrap();
    // B already has the file (as a normal vault copy would).
    write(b_root, "note.md", "line one\nline two\n");
    let mut b = SyncEngine::open(b_root).unwrap();
    let mut b_index = index(b_root);
    b.import(&bundle, &mut b_index).unwrap();

    // Both sides now share history.
    let a_base = a.version_vector("note.md").unwrap();
    let b_base = b.version_vector("note.md").unwrap();
    let remote_from_b: HashMap<String, Vec<u8>> = [("note.md".to_string(), b_base.clone())].into();
    let remote_from_a: HashMap<String, Vec<u8>> = [("note.md".to_string(), a_base.clone())].into();

    // Concurrent edits to different lines.
    write(a_root, "note.md", "line one A\nline two\n");
    a.record_edit("note.md", "line one A\nline two\n").unwrap();
    write(b_root, "note.md", "line one\nline two B\n");
    b.record_edit("note.md", "line one\nline two B\n").unwrap();

    let a_changes = a
        .export_updates(&id_list(&["note.md"]), &remote_from_b)
        .unwrap();
    b.import(&a_changes, &mut b_index).unwrap();

    let b_changes = b
        .export_updates(&id_list(&["note.md"]), &remote_from_a)
        .unwrap();
    let mut a_index = index(a_root);
    a.import(&b_changes, &mut a_index).unwrap();

    let a_text = read(a_root, "note.md");
    let b_text = read(b_root, "note.md");
    assert_eq!(a_text, b_text, "replicas must converge");
    assert!(a_text.contains("line one A"));
    assert!(a_text.contains("line two B"));
    assert!(!a_text.contains("conflicted"));

    // No conflict copies anywhere.
    let names: Vec<String> = fs::read_dir(a_root)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".md"))
        .collect();
    assert_eq!(names, vec!["note.md".to_string()]);
    assert!(!fs::read_dir(a_root)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_lowercase())
        .any(|name| name.contains("conflict")));
}

#[test]
fn external_edits_are_reconciled_before_export() {
    let a_dir = tempfile::tempdir().unwrap();
    let b_dir = tempfile::tempdir().unwrap();
    let a_root = a_dir.path();
    let b_root = b_dir.path();
    write(a_root, "note.md", "# Note\n\noriginal\n");

    let mut a = SyncEngine::open(a_root).unwrap();
    let bundle = a
        .export_updates(&id_list(&["note.md"]), &HashMap::new())
        .unwrap();
    let mut b = SyncEngine::open(b_root).unwrap();
    let mut b_index = index(b_root);
    b.import(&bundle, &mut b_index).unwrap();

    // An external editor (git, iCloud) changes the file behind the engine.
    write(a_root, "note.md", "# Note\n\nedited elsewhere\n");
    let changes = a
        .export_updates(&id_list(&["note.md"]), &HashMap::new())
        .unwrap();
    b.import(&changes, &mut b_index).unwrap();

    assert_eq!(read(b_root, "note.md"), "# Note\n\nedited elsewhere\n");
}

#[test]
fn crdt_state_survives_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "note.md", "v1\n");

    {
        let mut engine = SyncEngine::open(root).unwrap();
        let _ = engine.export_updates(&id_list(&["note.md"]), &HashMap::new());
        write(root, "note.md", "v2\n");
        engine.record_edit("note.md", "v2\n").unwrap();
    }

    let mut reopened = SyncEngine::open(root).unwrap();
    let vv = reopened.version_vector("note.md").unwrap();
    assert!(!vv.is_empty());
    assert!(!reopened.reconcile("note.md").unwrap());
}

#[test]
fn shared_folder_transport_carries_changes_both_ways() {
    let a_dir = tempfile::tempdir().unwrap();
    let b_dir = tempfile::tempdir().unwrap();
    let shared = tempfile::tempdir().unwrap();
    let a_root = a_dir.path();
    let b_root = b_dir.path();
    let shared_dir = shared.path();
    write(a_root, "note.md", "# Note\n\nv1\n");

    let mut a = SyncEngine::open(a_root).unwrap();
    let mut a_index = index(a_root);
    let first = a
        .sync_folder(shared_dir, &mut a_index, &id_list(&["note.md"]))
        .unwrap();
    assert_eq!(first.pushed, 1);

    // A second device with no files adopts the peer's notes.
    let mut b = SyncEngine::open(b_root).unwrap();
    let mut b_index = index(b_root);
    let adopted = b.sync_folder(shared_dir, &mut b_index, &[]).unwrap();
    assert_eq!(adopted.pulled, 1);
    assert_eq!(read(b_root, "note.md"), "# Note\n\nv1\n");

    // B edits, publishes; A pulls it.
    write(b_root, "note.md", "# Note\n\nv1 plus B\n");
    b.sync_folder(shared_dir, &mut b_index, &id_list(&["note.md"]))
        .unwrap();
    a.sync_folder(shared_dir, &mut a_index, &id_list(&["note.md"]))
        .unwrap();
    assert_eq!(read(a_root, "note.md"), "# Note\n\nv1 plus B\n");

    // A edits, publishes; B pulls it.
    write(a_root, "note.md", "# Note\n\nv1 plus B plus A\n");
    a.sync_folder(shared_dir, &mut a_index, &id_list(&["note.md"]))
        .unwrap();
    b.sync_folder(shared_dir, &mut b_index, &id_list(&["note.md"]))
        .unwrap();
    assert_eq!(read(b_root, "note.md"), "# Note\n\nv1 plus B plus A\n");
}

#[test]
fn deleting_a_file_locally_does_not_wipe_peers() {
    let a_dir = tempfile::tempdir().unwrap();
    let b_dir = tempfile::tempdir().unwrap();
    let shared = tempfile::tempdir().unwrap();
    let a_root = a_dir.path();
    let b_root = b_dir.path();
    let shared_dir = shared.path();
    write(a_root, "note.md", "# Note\n\nkeep me\n");

    let mut a = SyncEngine::open(a_root).unwrap();
    let mut a_index = index(a_root);
    a.sync_folder(shared_dir, &mut a_index, &id_list(&["note.md"]))
        .unwrap();
    let mut b = SyncEngine::open(b_root).unwrap();
    let mut b_index = index(b_root);
    b.sync_folder(shared_dir, &mut b_index, &[]).unwrap();
    assert_eq!(read(b_root, "note.md"), "# Note\n\nkeep me\n");

    // Deletion sync is not implemented. A local delete must not turn into an
    // empty update that erases the note on the other device.
    fs::remove_file(a_root.join("note.md")).unwrap();
    a.sync_folder(shared_dir, &mut a_index, &id_list(&["note.md"]))
        .unwrap();
    b.sync_folder(shared_dir, &mut b_index, &id_list(&["note.md"]))
        .unwrap();
    assert_eq!(read(b_root, "note.md"), "# Note\n\nkeep me\n");
}

#[test]
fn fresh_replica_refuses_to_clobber_local_content() {
    let a_dir = tempfile::tempdir().unwrap();
    let b_dir = tempfile::tempdir().unwrap();
    let a_root = a_dir.path();
    let b_root = b_dir.path();
    write(a_root, "note.md", "# From peer\n");
    let mut a = SyncEngine::open(a_root).unwrap();
    let bundle = a
        .export_updates(&id_list(&["note.md"]), &HashMap::new())
        .unwrap();

    write(b_root, "note.md", "# Local edit\n");
    let mut b = SyncEngine::open(b_root).unwrap();
    let mut b_index = index(b_root);
    let error = b
        .import(&bundle, &mut b_index)
        .expect_err("must refuse to clobber");
    assert!(error.to_string().contains("refusing"), "{error}");
    assert_eq!(read(b_root, "note.md"), "# Local edit\n");
}

#[test]
fn sync_ignores_paths_outside_the_vault() {
    let a_dir = tempfile::tempdir().unwrap();
    let b_dir = tempfile::tempdir().unwrap();
    let a_root = a_dir.path();
    let b_root = b_dir.path();
    write(a_root, "note.md", "# Note\n");
    let mut a = SyncEngine::open(a_root).unwrap();
    let bundle = a
        .export_updates(&id_list(&["note.md"]), &HashMap::new())
        .unwrap();

    let mut evil = bundle.clone();
    evil.notes[0].path = "../escape.md".to_string();
    let mut b = SyncEngine::open(b_root).unwrap();
    let mut b_index = index(b_root);
    let report = b.import(&evil, &mut b_index).unwrap();
    assert!(report.merged.is_empty());
    assert!(!b_root.parent().unwrap().join("escape.md").exists());

    let mut hidden = bundle;
    hidden.notes[0].path = ".helio/index.sqlite".to_string();
    let report = b.import(&hidden, &mut b_index).unwrap();
    assert!(report.merged.is_empty());
}

#[test]
fn truncated_peer_state_leaves_local_notes_intact() {
    let a_dir = tempfile::tempdir().unwrap();
    let shared = tempfile::tempdir().unwrap();
    let root = a_dir.path();
    write(root, "note.md", "# Note\n\nlocal\n");

    let mut a = SyncEngine::open(root).unwrap();
    let mut a_index = index(root);
    a.sync_folder(shared.path(), &mut a_index, &id_list(&["note.md"]))
        .unwrap();
    fs::write(shared.path().join("state-999.json"), b"{\"notes\":[").unwrap();

    let error = a
        .sync_folder(shared.path(), &mut a_index, &id_list(&["note.md"]))
        .expect_err("a truncated peer file must abort the pull");
    assert!(error.to_string().contains("sync"), "{error}");
    assert_eq!(read(root, "note.md"), "# Note\n\nlocal\n");
}

#[test]
fn duplicate_updates_are_idempotent() {
    let a_dir = tempfile::tempdir().unwrap();
    let b_dir = tempfile::tempdir().unwrap();
    write(a_dir.path(), "note.md", "# Note\n\none\n");
    let mut a = SyncEngine::open(a_dir.path()).unwrap();
    let mut bundle = a
        .export_updates(&id_list(&["note.md"]), &HashMap::new())
        .unwrap();
    bundle.notes.push(bundle.notes[0].clone());

    let mut b = SyncEngine::open(b_dir.path()).unwrap();
    let mut b_index = index(b_dir.path());
    b.import(&bundle, &mut b_index).unwrap();
    assert_eq!(read(b_dir.path(), "note.md"), "# Note\n\none\n");
    assert_eq!(b_index.note_count().unwrap(), 1);
}

#[test]
fn corrupt_local_sync_state_is_recoverable_from_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "note.md", "# Note\n\nsafe\n");

    let mut engine = SyncEngine::open(root).unwrap();
    engine
        .export_updates(&id_list(&["note.md"]), &HashMap::new())
        .unwrap();
    let sync_dir = root.join(".helio/sync");
    let state = fs::read_dir(&sync_dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.extension().and_then(|e| e.to_str()) == Some("loro"))
        .unwrap();
    drop(engine);
    fs::write(&state, b"not a loro snapshot").unwrap();

    let mut broken = SyncEngine::open(root).unwrap();
    assert!(broken.reconcile("note.md").is_err());
    assert_eq!(read(root, "note.md"), "# Note\n\nsafe\n");

    // `.helio/sync` is disposable state: remove it and reseed from the file.
    drop(broken);
    fs::remove_dir_all(&sync_dir).unwrap();
    let mut recovered = SyncEngine::open(root).unwrap();
    assert!(recovered.reconcile("note.md").is_ok());
    assert_eq!(read(root, "note.md"), "# Note\n\nsafe\n");
}

#[test]
fn a_locally_deleted_note_is_not_resurrected_by_a_pull() {
    let a_dir = tempfile::tempdir().unwrap();
    let b_dir = tempfile::tempdir().unwrap();
    let shared = tempfile::tempdir().unwrap();
    let a_root = a_dir.path();
    let b_root = b_dir.path();
    write(a_root, "note.md", "# Note\n\nkeep me\n");

    let mut a = SyncEngine::open(a_root).unwrap();
    let mut a_index = index(a_root);
    a.sync_folder(shared.path(), &mut a_index, &id_list(&["note.md"]))
        .unwrap();
    let mut b = SyncEngine::open(b_root).unwrap();
    let mut b_index = index(b_root);
    b.sync_folder(shared.path(), &mut b_index, &[]).unwrap();
    assert!(b_root.join("note.md").is_file());

    fs::remove_file(b_root.join("note.md")).unwrap();
    b_index.sync(|_| {}).unwrap();
    b.sync_folder(shared.path(), &mut b_index, &[]).unwrap();
    assert!(
        !b_root.join("note.md").exists(),
        "a local deletion must not be undone by an older peer snapshot"
    );
}

#[test]
fn rename_is_not_propagated_yet() {
    let a_dir = tempfile::tempdir().unwrap();
    let b_dir = tempfile::tempdir().unwrap();
    let shared = tempfile::tempdir().unwrap();
    let a_root = a_dir.path();
    let b_root = b_dir.path();
    write(a_root, "note.md", "# Note\n\nbody\n");

    let mut a = SyncEngine::open(a_root).unwrap();
    let mut a_index = index(a_root);
    a.sync_folder(shared.path(), &mut a_index, &id_list(&["note.md"]))
        .unwrap();
    let mut b = SyncEngine::open(b_root).unwrap();
    let mut b_index = index(b_root);
    b.sync_folder(shared.path(), &mut b_index, &[]).unwrap();

    fs::rename(a_root.join("note.md"), a_root.join("renamed.md")).unwrap();
    a_index.sync(|_| {}).unwrap();
    a.sync_folder(shared.path(), &mut a_index, &id_list(&["renamed.md"]))
        .unwrap();
    b.sync_folder(
        shared.path(),
        &mut b_index,
        &id_list(&["note.md", "renamed.md"]),
    )
    .unwrap();

    // Known experimental limitation: no tombstones/path identity, so B keeps
    // the old note and also receives the new one. This test is deliberately
    // updated when rename propagation is implemented.
    assert!(b_root.join("note.md").is_file());
    assert!(b_root.join("renamed.md").is_file());
}
