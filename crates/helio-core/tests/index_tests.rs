use helio_core::search::SearchQuery;
use helio_core::{Index, IndexOptions};
use std::fs;
use std::path::{Path, PathBuf};

fn vault() -> tempfile::TempDir {
    tempfile::tempdir().expect("tempdir")
}

fn write(root: &Path, rel: &str, body: &str) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, body).unwrap();
}

fn open(root: &Path) -> Index {
    Index::open(root, IndexOptions::default()).expect("open index")
}

fn sync(index: &mut Index) -> helio_core::SyncStats {
    index.sync(|_| {}).expect("sync")
}

#[test]
fn fts5_is_compiled_in() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE VIRTUAL TABLE t USING fts5(body);")
        .unwrap();
    conn.execute("INSERT INTO t(body) VALUES ('hello world')", [])
        .unwrap();
    let n: i64 = conn
        .query_row("SELECT COUNT(*) FROM t WHERE t MATCH 'hello'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(n, 1);
}

#[test]
fn builds_links_tags_and_search() {
    let dir = vault();
    let root = dir.path();
    write(
        root,
        "Projects/Plan.md",
        "# Plan\n\nTagged #project/alpha. See [[Notes/Alpha]] and [[Missing Note]].\n",
    );
    write(
        root,
        "Notes/Alpha.md",
        "---\ntitle: Alpha Note\naliases: [A1]\n---\n\nQuartzite is a rare mineral.\n",
    );
    write(root, "Journal/Day.md", "Linked from [[A1]].\n");

    let mut index = open(root);
    let stats = sync(&mut index);
    assert_eq!(stats.notes_total, 3);
    assert_eq!(stats.notes_parsed, 3);
    assert_eq!(stats.errors, 0);

    let list = index.note_list().unwrap();
    assert_eq!(list.len(), 3);

    // Alias resolution: [[A1]] points at Notes/Alpha.md.
    let alpha = index.note_by_path("Notes/Alpha.md").unwrap().unwrap();
    assert_eq!(alpha.title, "Alpha Note");
    let back = index.backlinks("Notes/Alpha.md").unwrap();
    assert_eq!(back.len(), 2, "Plan + Journal link here: {back:?}");

    // Unresolved links survive as ghosts.
    let ghosts = index.ghosts(10).unwrap();
    assert_eq!(ghosts[0].0, "Missing Note");
    assert_eq!(ghosts[0].1, 1);

    // Search hits body, title and heading columns.
    let hits = index.search(&SearchQuery::new("quartzite")).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].path, "Notes/Alpha.md");
    assert!(hits[0].snippet.contains("Quartzite"));

    let hits = index.search(&SearchQuery::new("project/alpha")).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].path, "Projects/Plan.md");

    // Tag filter.
    let mut q = SearchQuery::new("plan");
    q.tag = Some("project/alpha".into());
    let hits = index.search(&q).unwrap();
    assert_eq!(hits.len(), 1, "only Plan is tagged");

    // Headings carry line numbers.
    let heads = index.headings("Projects/Plan.md").unwrap();
    assert_eq!(heads[0].0, 1);
    assert_eq!(heads[0].1, "Plan");

    // Every block has a stable id.
    let stats = index.stats().unwrap();
    assert!(stats.blocks >= 3);
    assert_eq!(stats.unresolved_links, 1);
}

#[test]
fn rebuilding_the_index_preserves_plugin_and_sync_state() {
    let dir = vault();
    let root = dir.path();
    write(root, "note.md", "# Note\n");
    fs::create_dir_all(root.join(".helio/plugins")).unwrap();
    fs::create_dir_all(root.join(".helio/sync")).unwrap();
    fs::write(root.join(".helio/plugins/grants.json"), "{}").unwrap();
    fs::write(root.join(".helio/sync/state.loro"), "state").unwrap();
    fs::write(root.join(".helio/index.sqlite"), "index").unwrap();
    fs::write(root.join(".helio/index.sqlite-wal"), "wal").unwrap();

    Index::reset(root).unwrap();
    assert!(!root.join(".helio/index.sqlite").exists());
    assert!(!root.join(".helio/index.sqlite-wal").exists());
    assert!(root.join(".helio/plugins/grants.json").is_file());
    assert!(root.join(".helio/sync/state.loro").is_file());

    // A rebuild still works and sees the note.
    let mut index = Index::open(root, IndexOptions::default()).unwrap();
    index.sync(|_| {}).unwrap();
    assert_eq!(index.note_count().unwrap(), 1);
}

#[test]
fn unlinked_mentions_find_text_without_a_link() {
    let dir = vault();
    let root = dir.path();
    write(root, "Alpha.md", "# Alpha\n\nTarget.\n");
    write(root, "Mention.md", "We discussed Alpha in passing.\n");
    write(root, "Linked.md", "See [[Alpha]].\n");

    let mut index = open(root);
    sync(&mut index);
    let mentions = index.unlinked_mentions("Alpha.md", 20).unwrap();
    assert_eq!(mentions.len(), 1);
    assert_eq!(mentions[0].path, "Mention.md");
}

#[test]
fn search_can_be_scoped_to_a_folder() {
    let dir = vault();
    let root = dir.path();
    write(root, "Projects/Plan.md", "# Plan\n\nquartzite\n");
    write(root, "Archive/Plan.md", "# Old plan\n\nquartzite\n");
    write(root, "Projects/Other.md", "# Other\n\nquartzite\n");

    let mut index = open(root);
    sync(&mut index);
    let mut q = SearchQuery::new("quartzite");
    q.folder = Some("Projects".into());
    let hits = index.search(&q).unwrap();
    assert_eq!(hits.len(), 2);
    assert!(hits.iter().all(|hit| hit.path.starts_with("Projects/")));

    q.folder = Some("Archive/".into());
    assert_eq!(index.search(&q).unwrap().len(), 1);
}

#[test]
fn second_sync_is_a_noop() {
    let dir = vault();
    let root = dir.path();
    for i in 0..20 {
        write(
            root,
            &format!("n{i}.md"),
            &format!("# Note {i}\n\nbody {i}\n"),
        );
    }
    let mut index = open(root);
    let first = sync(&mut index);
    assert_eq!(first.notes_parsed, 20);
    let second = sync(&mut index);
    assert_eq!(second.notes_parsed, 0);
    assert_eq!(second.notes_unchanged, 20);
    assert_eq!(index.note_count().unwrap(), 20);
}

#[test]
fn edited_note_replaces_rows_without_duplicates() {
    let dir = vault();
    let root = dir.path();
    write(root, "a.md", "# A\n\noldword #oldtag [[b]]\n");
    write(root, "b.md", "# B\n\nbee\n");

    let mut index = open(root);
    sync(&mut index);
    assert_eq!(index.search(&SearchQuery::new("oldword")).unwrap().len(), 1);

    write(root, "a.md", "# A\n\nnewword #newtag [[b]]\n");
    let stats = sync(&mut index);
    assert_eq!(stats.notes_parsed, 1);
    assert_eq!(stats.notes_deleted, 0);

    assert!(index
        .search(&SearchQuery::new("oldword"))
        .unwrap()
        .is_empty());
    assert_eq!(index.search(&SearchQuery::new("newword")).unwrap().len(), 1);
    assert_eq!(index.note_count().unwrap(), 2);

    let mut q = SearchQuery::new("a");
    q.tag = Some("#newtag".into());
    assert_eq!(index.search(&q).unwrap().len(), 1, "old tag must be gone");
}

#[test]
fn rename_keeps_note_identity_and_backlinks() {
    let dir = vault();
    let root = dir.path();
    write(root, "target.md", "# Target\n\ntext\n");
    write(root, "source.md", "Link to [[target]]\n");

    let mut index = open(root);
    sync(&mut index);
    let before = index.note_by_path("target.md").unwrap().unwrap();

    fs::rename(root.join("target.md"), root.join("renamed.md")).unwrap();
    let stats = sync(&mut index);
    assert_eq!(stats.notes_renamed, 1, "content-hash rename detection");

    let after = index.note_by_path("renamed.md").unwrap().unwrap();
    assert_eq!(
        after.id, before.id,
        "the row (and block ids) survive a rename"
    );
    assert!(index.note_by_path("target.md").unwrap().is_none());
    assert_eq!(index.note_count().unwrap(), 2);

    // The link text still says [[target]] but must now resolve to the renamed id.
    let back = index.backlinks("renamed.md").unwrap();
    assert_eq!(back.len(), 1);
    assert_eq!(back[0].path, "source.md");
}

#[test]
fn deleted_note_leaves_a_ghost() {
    let dir = vault();
    let root = dir.path();
    write(root, "keeper.md", "See [[gone]]\n");
    write(root, "gone.md", "# Gone\n");

    let mut index = open(root);
    sync(&mut index);
    assert!(index.backlinks("gone.md").unwrap().len() == 1);

    fs::remove_file(root.join("gone.md")).unwrap();
    let stats = sync(&mut index);
    assert_eq!(stats.notes_deleted, 1);

    let ghosts = index.ghosts(10).unwrap();
    assert_eq!(ghosts[0].0, "gone");
    assert_eq!(index.note_count().unwrap(), 1);
}

#[test]
fn ghost_resolves_when_the_note_appears() {
    let dir = vault();
    let root = dir.path();
    write(root, "a.md", "Before [[future]]\n");

    let mut index = open(root);
    sync(&mut index);
    assert_eq!(index.ghosts(10).unwrap().len(), 1);

    write(root, "future.md", "# Future\n");
    sync(&mut index);
    assert!(index.ghosts(10).unwrap().is_empty());
    assert_eq!(index.backlinks("future.md").unwrap().len(), 1);
}

#[test]
fn ignored_directories_are_not_indexed() {
    let dir = vault();
    let root = dir.path();
    write(root, "note.md", "# Note\n");
    write(root, ".obsidian/workspace.json", "{}");
    write(root, ".trash/deleted.md", "# Deleted\n");
    write(root, "node_modules/pkg/readme.md", "# Nope\n");

    let mut index = open(root);
    sync(&mut index);
    let list = index.note_list().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].path, "note.md");
}

#[test]
fn list_dirs_includes_empty_folders_and_skips_noise() {
    let dir = vault();
    let root = dir.path();
    write(root, "Projects/Plan.md", "# Plan\n");
    fs::create_dir_all(root.join("Projects/Archive")).unwrap();
    fs::create_dir_all(root.join("Empty")).unwrap();
    fs::create_dir_all(root.join(".obsidian")).unwrap();
    fs::create_dir_all(root.join("node_modules/pkg")).unwrap();

    let vault = helio_core::Vault::open(root).unwrap();
    let dirs = vault.list_dirs().unwrap();
    assert!(dirs.contains(&"Projects".to_string()));
    assert!(dirs.contains(&"Projects/Archive".to_string()));
    assert!(
        dirs.contains(&"Empty".to_string()),
        "empty folders must be listed: {dirs:?}"
    );
    assert!(!dirs
        .iter()
        .any(|d| d.contains("obsidian") || d.contains("node_modules")));
}

#[test]
fn local_graph_follows_links_both_ways() {
    let dir = vault();
    let root = dir.path();
    write(root, "a.md", "# A\n\n[[b]]\n");
    write(root, "b.md", "# B\n\n[[c]]\n");
    write(root, "c.md", "# C\n");

    let mut index = open(root);
    sync(&mut index);

    let one = index.graph(Some("a.md"), 1, 100).unwrap();
    assert_eq!(one.nodes.len(), 2, "a and its neighbour b");
    assert_eq!(one.edges.len(), 1);
    assert!(one.focus.is_some());

    let two = index.graph(Some("a.md"), 2, 100).unwrap();
    assert_eq!(two.nodes.len(), 3, "c is two hops away");
    assert_eq!(two.edges.len(), 2);

    // A backlink is a neighbour too.
    let c_graph = index.graph(Some("c.md"), 1, 100).unwrap();
    assert_eq!(c_graph.nodes.len(), 2);
}

#[test]
fn graph_shows_missing_targets_as_ghosts() {
    let dir = vault();
    let root = dir.path();
    write(root, "a.md", "# A\n\n[[b]] and [[Nowhere]]\n");
    write(root, "b.md", "# B\n");

    let mut index = open(root);
    sync(&mut index);

    let graph = index.graph(Some("a.md"), 1, 100).unwrap();
    let ghost = graph.nodes.iter().find(|n| n.missing).expect("ghost node");
    assert_eq!(ghost.label, "Nowhere");
    assert!(ghost.path.is_none());
    assert!(graph.edges.iter().any(|e| e.target == ghost.id));
}

#[test]
fn whole_graph_caps_by_degree() {
    let dir = vault();
    let root = dir.path();
    write(root, "hub.md", "[[a]] [[b]] [[c]]\n");
    for name in ["a", "b", "c", "lonely"] {
        write(root, &format!("{name}.md"), &format!("# {name}\n"));
    }

    let mut index = open(root);
    sync(&mut index);

    let all = index.graph(None, 1, 100).unwrap();
    assert_eq!(all.nodes.len(), 4, "lonely has no links and is omitted");
    assert_eq!(all.focus, None);

    let capped = index.graph(None, 1, 2).unwrap();
    assert_eq!(capped.nodes.len(), 2);
}

#[test]
fn reset_rebuilds_from_markdown() {
    let dir = vault();
    let root = dir.path();
    write(root, "a.md", "alpha\n");
    write(root, "b.md", "beta\n");

    let mut index = open(root);
    sync(&mut index);
    drop(index);

    Index::reset(root).unwrap();
    let mut index = open(root);
    let stats = sync(&mut index);
    assert_eq!(stats.notes_parsed, 2);
    assert_eq!(index.search(&SearchQuery::new("alpha")).unwrap().len(), 1);
}

#[test]
fn notes_larger_than_the_cap_are_skipped() {
    let dir = vault();
    let root = dir.path();
    write(root, "small.md", "ok\n");
    write(root, "huge.md", &"x".repeat(2048));

    let mut index = Index::open_with_config(
        root,
        IndexOptions::default(),
        helio_core::VaultConfig {
            max_file_bytes: 1024,
            ..Default::default()
        },
    )
    .unwrap();
    sync(&mut index);
    assert_eq!(index.note_list().unwrap().len(), 1);
}

#[test]
fn nested_paths_and_windows_links_resolve() {
    let dir = vault();
    let root: PathBuf = dir.path().to_path_buf();
    write(&root, "Areas/Health/Longevity.md", "# Longevity\n");
    write(&root, "index.md", "[[Areas\\Health\\Longevity]]\n");

    let mut index = open(&root);
    sync(&mut index);
    let back = index.backlinks("Areas/Health/Longevity.md").unwrap();
    assert_eq!(back.len(), 1);
}
