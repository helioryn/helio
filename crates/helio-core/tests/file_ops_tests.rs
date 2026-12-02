use helio_core::search::SearchQuery;
use helio_core::{Index, IndexOptions};
use std::fs;
use std::path::Path;

fn write(root: &Path, rel: &str, body: &str) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, body).unwrap();
}

fn open(root: &Path) -> Index {
    let mut index = Index::open(root, IndexOptions::default()).unwrap();
    index.sync(|_| {}).unwrap();
    index
}

#[test]
fn delete_preserves_exact_bytes_and_updates_index_and_graph() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let body = "---\r\ntitle: Café\r\naliases: [A1]\r\n---\r\n\r\n# Café\r\n\r\nQuartzite [[Other Note]].\r\n";
    write(root, "Notes/Alpha.md", body);
    write(root, "Index.md", "Links to [[Notes/Alpha]].\n");

    let mut index = open(root);
    assert_eq!(index.note_count().unwrap(), 2);
    assert_eq!(
        index.search(&SearchQuery::new("quartzite")).unwrap().len(),
        1
    );
    assert_eq!(index.backlinks("Notes/Alpha.md").unwrap().len(), 1);

    let before = fs::read(root.join("Notes/Alpha.md")).unwrap();
    let trashed = index.delete_note("Notes/Alpha.md").unwrap();

    assert!(!root.join("Notes/Alpha.md").exists());
    assert_eq!(fs::read(&trashed.trash_path).unwrap(), before);
    assert_eq!(trashed.original_rel, "Notes/Alpha.md");
    assert!(trashed.trash_path.starts_with(root.join(".trash/helio")));

    assert_eq!(index.note_count().unwrap(), 1);
    assert!(index.note_by_path("Notes/Alpha.md").unwrap().is_none());
    assert!(index
        .search(&SearchQuery::new("quartzite"))
        .unwrap()
        .is_empty());
    assert!(index.backlinks("Notes/Alpha.md").unwrap().is_empty());
    let ghosts = index.ghosts(10).unwrap();
    assert!(
        ghosts.iter().any(|(target, _)| target.contains("Alpha")),
        "the inbound link must become a ghost: {ghosts:?}"
    );
}

#[test]
fn restore_returns_exact_bytes_and_resolves_links_again() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let body = "# Alpha\n\nQuartzite.\n";
    write(root, "Notes/Alpha.md", body);
    write(root, "Index.md", "Links to [[Notes/Alpha]].\n");

    let mut index = open(root);
    let before = fs::read(root.join("Notes/Alpha.md")).unwrap();
    let trashed = index.delete_note("Notes/Alpha.md").unwrap();
    let id = trashed.id.clone();

    let rel = index.restore_note(&id).unwrap();
    assert_eq!(rel, "Notes/Alpha.md");
    assert_eq!(fs::read(root.join(&rel)).unwrap(), before);
    assert_eq!(
        fs::read(&trashed.trash_path).unwrap_err().kind(),
        std::io::ErrorKind::NotFound
    );
    assert_eq!(index.note_count().unwrap(), 2);
    assert_eq!(
        index.search(&SearchQuery::new("quartzite")).unwrap().len(),
        1
    );
    assert_eq!(index.backlinks(&rel).unwrap().len(), 1);

    // A second restore must fail and leave the restored note alone.
    assert!(index.restore_note(&id).is_err());
    assert_eq!(fs::read(root.join(&rel)).unwrap(), before);
}

#[test]
fn restore_refuses_to_overwrite_a_new_note_at_the_same_path() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "Alpha.md", "# Original\n");
    let mut index = open(root);
    let trashed = index.delete_note("Alpha.md").unwrap();

    write(root, "Alpha.md", "# Newer note\n");
    index.sync(|_| {}).unwrap();

    let error = index.restore_note(&trashed.id).unwrap_err().to_string();
    assert!(error.contains("already exists"), "{error}");
    assert_eq!(
        fs::read_to_string(root.join("Alpha.md")).unwrap(),
        "# Newer note\n"
    );
    assert!(
        trashed.trash_path.exists(),
        "the trashed copy must be preserved"
    );
}

#[test]
fn restore_refuses_to_overwrite_a_case_variant() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "Alpha.md", "# Original\n");
    let mut index = open(root);
    let trashed = index.delete_note("Alpha.md").unwrap();

    write(root, "alpha.md", "# Different note\n");
    index.sync(|_| {}).unwrap();

    assert!(index.restore_note(&trashed.id).is_err());
    assert_eq!(
        fs::read_to_string(root.join("alpha.md")).unwrap(),
        "# Different note\n"
    );
    assert!(trashed.trash_path.exists());
}

#[test]
fn delete_refuses_escaping_hidden_internal_and_non_note_paths() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "note.md", "safe");

    let mut index = open(root);
    for bad in [
        "../outside.md",
        "a/../../outside.md",
        "/tmp/outside.md",
        "C:/outside.md",
        ".hidden.md",
        ".hidden/note.md",
        ".helio/index.sqlite",
        ".obsidian/note.md",
        "notes.txt",
        "",
    ] {
        assert!(index.delete_note(bad).is_err(), "{bad} must be refused");
        assert!(root.join("note.md").exists(), "{bad} moved the wrong file");
    }
}

#[cfg(unix)]
#[test]
fn delete_refuses_a_symlinked_note_without_touching_its_target() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "note.md", "safe");
    fs::write(outside.path().join("secret.md"), "secret").unwrap();
    symlink(outside.path().join("secret.md"), root.join("evil.md")).unwrap();

    let mut index = open(root);
    assert!(index.delete_note("evil.md").is_err());
    assert!(root.join("evil.md").exists());
    assert_eq!(
        fs::read_to_string(outside.path().join("secret.md")).unwrap(),
        "secret"
    );
}

#[test]
fn delete_leaves_the_note_when_trash_setup_fails() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "note.md", "safe");
    fs::write(root.join(".trash"), "not a directory").unwrap();

    let mut index = open(root);
    assert!(index.delete_note("note.md").is_err());
    assert_eq!(fs::read_to_string(root.join("note.md")).unwrap(), "safe");
}

#[cfg(unix)]
#[test]
fn delete_refuses_a_symlinked_trash_directory() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "note.md", "safe");
    symlink(outside.path(), root.join(".trash")).unwrap();

    let mut index = open(root);
    assert!(index.delete_note("note.md").is_err());
    assert_eq!(fs::read_to_string(root.join("note.md")).unwrap(), "safe");
    assert!(
        fs::read_dir(outside.path()).unwrap().next().is_none(),
        "nothing may be written through a symlinked trash"
    );
}

#[test]
fn restore_rejects_traversal_ids_and_absent_entries() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "note.md", "safe");
    let mut index = open(root);

    for bad in ["", "..", "../x", "1/2", "abc", "1234567890123456789012345678901234567890123456789012345678901234567890123456789012345678901234567890"] {
        assert!(index.restore_note(bad).is_err(), "{bad} must be refused");
    }
    assert!(index.restore_note("999999999999999999").is_err());
    assert!(root.join("note.md").exists());
}

#[test]
fn delete_preserves_bytes_that_are_not_valid_utf8() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let body = b"# Note\n\n\xff\xfe raw bytes\n".to_vec();
    fs::write(root.join("note.md"), &body).unwrap();

    let mut index = open(root);
    let trashed = index.delete_note("note.md").unwrap();
    assert!(!root.join("note.md").exists());
    assert_eq!(fs::read(&trashed.trash_path).unwrap(), body);
}

#[test]
fn saving_a_note_keeps_a_restorable_previous_version() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "note.md", "# Version one\n");
    let mut index = open(root);

    index.save_note("note.md", "# Version two\n").unwrap();
    let history = index.history("note.md").unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(
        index.read_history("note.md", &history[0].id).unwrap(),
        "# Version one\n"
    );

    index.restore_history("note.md", &history[0].id).unwrap();
    assert_eq!(
        fs::read_to_string(root.join("note.md")).unwrap(),
        "# Version one\n"
    );
    assert_eq!(index.search(&SearchQuery::new("version")).unwrap().len(), 1);
}

#[test]
fn move_preserves_bytes_identity_links_and_search() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let body = "---\r\ntitle: Café\r\n---\r\n\r\n# Café\r\n\r\nQuartzite.\r\n";
    write(root, "Notes/Alpha.md", body);
    write(root, "Index.md", "See [[Café]].\n");

    let mut index = open(root);
    let before = index.note_by_path("Notes/Alpha.md").unwrap().unwrap();
    let original = fs::read(root.join("Notes/Alpha.md")).unwrap();

    let rel = index
        .move_note("Notes/Alpha.md", "Archive/Alpha.md")
        .unwrap();
    assert_eq!(rel, "Archive/Alpha.md");
    assert!(!root.join("Notes/Alpha.md").exists());
    assert_eq!(fs::read(root.join(&rel)).unwrap(), original);

    let after = index.note_by_path(&rel).unwrap().unwrap();
    assert_eq!(after.id, before.id, "the note id and its children survive");
    assert_eq!(index.backlinks(&rel).unwrap().len(), 1);
    assert_eq!(
        index.search(&SearchQuery::new("quartzite")).unwrap().len(),
        1
    );
    assert_eq!(index.note_count().unwrap(), 2);
}

#[test]
fn move_refuses_existing_and_case_variant_destinations() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "A.md", "# A\n");
    write(root, "B.md", "# B\n");

    let mut index = open(root);
    assert!(index.move_note("A.md", "B.md").is_err());
    assert!(index.move_note("A.md", "b.md").is_err());
    assert_eq!(fs::read_to_string(root.join("A.md")).unwrap(), "# A\n");
    assert_eq!(fs::read_to_string(root.join("B.md")).unwrap(), "# B\n");
}

#[test]
fn move_refuses_escaping_hidden_internal_and_non_note_paths() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "note.md", "safe");
    let mut index = open(root);

    for bad in [
        "../outside.md",
        "a/../../outside.md",
        "/tmp/outside.md",
        "C:/outside.md",
        ".hidden.md",
        ".hidden/note.md",
        ".helio/index.sqlite",
        ".obsidian/note.md",
        "notes.txt",
        "",
    ] {
        assert!(index.move_note("note.md", bad).is_err(), "dest {bad}");
        assert!(index.move_note(bad, "other.md").is_err(), "source {bad}");
        assert!(root.join("note.md").exists(), "{bad} moved the note");
    }
    assert!(index.move_note("note.md", "note.md").is_err());
    assert!(root.join("note.md").exists());
}

#[cfg(unix)]
#[test]
fn move_refuses_symlinked_sources_and_parents() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "note.md", "safe");
    fs::write(outside.path().join("secret.md"), "secret").unwrap();
    symlink(outside.path().join("secret.md"), root.join("evil.md")).unwrap();
    symlink(outside.path(), root.join("Link")).unwrap();

    let mut index = open(root);
    assert!(index.move_note("evil.md", "moved.md").is_err());
    assert!(index.move_note("note.md", "Link/moved.md").is_err());
    assert!(root.join("note.md").exists());
    assert!(!outside.path().join("moved.md").exists());
}

#[test]
fn move_leaves_the_note_when_the_parent_is_not_a_directory() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "note.md", "safe");
    fs::write(root.join("Blocked"), "not a directory").unwrap();

    let mut index = open(root);
    assert!(index.move_note("note.md", "Blocked/note.md").is_err());
    assert_eq!(fs::read_to_string(root.join("note.md")).unwrap(), "safe");
}

#[test]
fn move_allows_a_case_only_rename() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "Alpha.md", "# Alpha\n");

    let mut index = open(root);
    index.move_note("Alpha.md", "alpha.md").unwrap();
    assert_eq!(index.note_count().unwrap(), 1);
    assert_eq!(
        fs::read_to_string(root.join("alpha.md")).unwrap(),
        "# Alpha\n"
    );
}
