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
