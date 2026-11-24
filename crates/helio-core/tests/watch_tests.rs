use helio_core::search::SearchQuery;
use helio_core::{Index, IndexOptions, Vault, VaultWatcher, WatchOptions};
use std::fs;
use std::sync::mpsc;
use std::time::Duration;

fn write(root: &std::path::Path, rel: &str, body: &str) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, body).unwrap();
}

#[test]
fn watcher_reports_markdown_edits_and_ignores_noise() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "Projects/Plan.md", "# Plan\n");

    let vault = Vault::open(root).unwrap();
    let (tx, rx) = mpsc::channel();
    let watcher = VaultWatcher::spawn(
        &vault,
        WatchOptions {
            debounce: Duration::from_millis(80),
            ..Default::default()
        },
        move |paths| {
            let _ = tx.send(paths);
        },
    )
    .expect("watcher starts");

    write(root, "Projects/Plan.md", "# Plan\n\nchanged\n");
    let batch = rx
        .recv_timeout(Duration::from_secs(10))
        .expect("an event for the edited note");
    assert!(
        batch.iter().any(|p| p == "Projects/Plan.md"),
        "unexpected batch: {batch:?}"
    );

    // Let trailing events from that write settle before asserting silence.
    while rx.recv_timeout(Duration::from_millis(300)).is_ok() {}

    // Attachments, the index directory and hidden directories are not the
    // watcher's business; indexing must never wake itself.
    write(root, "image.png", "not a note");
    write(root, ".helio/index.sqlite", "index bytes");
    write(root, ".obsidian/workspace.json", "{}");
    let noise = rx.recv_timeout(Duration::from_millis(700));
    assert!(
        noise.is_err(),
        "unexpected event for ignored path: {noise:?}"
    );

    drop(watcher);
}

#[test]
fn save_note_is_searchable_when_it_returns() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "a.md", "# A\n\noriginal\n");
    write(root, "b.md", "# B\n\nother\n");

    let mut index = Index::open(root, IndexOptions::default()).unwrap();
    index.sync(|_| {}).unwrap();

    let stats = index
        .save_note("a.md", "# A\n\nsaffron token\n")
        .expect("save");
    assert_eq!(stats.notes_parsed, 1, "only the saved note is re-indexed");
    assert_eq!(stats.notes_total, 2);

    let hits = index.search(&SearchQuery::new("saffron")).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].path, "a.md");
    assert!(index
        .search(&SearchQuery::new("original"))
        .unwrap()
        .is_empty());

    // The write is durable on disk, not just in the index.
    let on_disk = fs::read_to_string(root.join("a.md")).unwrap();
    assert!(on_disk.contains("saffron"));

    // A second save of unchanged content is a no-op.
    let stats = index.save_note("a.md", "# A\n\nsaffron token\n").unwrap();
    assert_eq!(stats.notes_parsed, 0);
    assert_eq!(stats.notes_unchanged, 1);
}

#[test]
fn save_note_creates_parents_and_resolves_ghosts() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "index.md", "See [[Areas/Health]]\n");

    let mut index = Index::open(root, IndexOptions::default()).unwrap();
    index.sync(|_| {}).unwrap();
    assert_eq!(index.ghosts(10).unwrap().len(), 1);

    index
        .save_note("Areas/Health.md", "# Health\n\nnew\n")
        .unwrap();

    let back = index.backlinks("Areas/Health.md").unwrap();
    assert_eq!(back.len(), 1, "the ghost resolved to the new note");
    assert!(index.ghosts(10).unwrap().is_empty());
}

#[test]
fn sync_paths_is_incremental() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "one.md", "# One\n");

    let mut index = Index::open(root, IndexOptions::default()).unwrap();
    index.sync(|_| {}).unwrap();

    write(root, "two.md", "# Two\n\nquinine\n");
    let stats = index.sync_paths(&["two.md".to_string()]).unwrap();
    assert_eq!(stats.notes_parsed, 1);
    assert_eq!(stats.notes_total, 2);
    assert_eq!(index.search(&SearchQuery::new("quinine")).unwrap().len(), 1);

    let stats = index.sync_paths(&["two.md".to_string()]).unwrap();
    assert_eq!(stats.notes_parsed, 0);
    assert_eq!(stats.notes_unchanged, 1);

    // Paths that the index would never include are ignored, not indexed.
    write(root, "two.png", "x");
    let stats = index.sync_paths(&["two.png".to_string()]).unwrap();
    assert_eq!(stats.notes_parsed, 0);
    assert_eq!(index.note_count().unwrap(), 2);
}

#[test]
fn sync_paths_falls_back_when_a_note_disappears() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "keep.md", "# Keep\n");
    write(root, "gone.md", "# Gone\n");

    let mut index = Index::open(root, IndexOptions::default()).unwrap();
    index.sync(|_| {}).unwrap();

    fs::remove_file(root.join("gone.md")).unwrap();
    let stats = index.sync_paths(&["gone.md".to_string()]).unwrap();
    assert_eq!(stats.notes_deleted, 1);
    assert_eq!(index.note_count().unwrap(), 1);
}

#[test]
fn writes_cannot_escape_the_vault() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "note.md", "# Note\n");
    let vault = Vault::open(root).unwrap();

    assert!(vault.write_file("../escaped.md", b"nope").is_err());
    assert!(vault.write_file("/tmp/escaped.md", b"nope").is_err());
    assert!(vault.write_file("C:/escaped.md", b"nope").is_err());
    assert!(!root.parent().unwrap().join("escaped.md").exists());

    // Colons inside a filename are legal and must keep working.
    vault
        .write_file("Journal/10:30 standup.md", b"# Standup\n")
        .unwrap();
    assert!(root.join("Journal/10:30 standup.md").exists());
}
