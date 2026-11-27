use helio_core::plugins::{glob_matches, install_example, PluginHost, PluginState};
use helio_core::{Index, IndexOptions};
use std::fs;
use std::path::Path;

fn write_manifest(root: &Path, id: &str, manifest: &str) {
    let dir = root.join(".helio/plugins").join(id);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("plugin.json"), manifest).unwrap();
}

fn open_index(root: &Path) -> Index {
    let mut index = Index::open(root, IndexOptions::default()).unwrap();
    index.sync(|_| {}).unwrap();
    index
}

const MANIFEST: &str = r##"{
  "id": "com.test.daily",
  "name": "Test daily",
  "version": "1.0.0",
  "api": 1,
  "tier": "declarative",
  "capabilities": ["commands", "vault.write:Journal/*"],
  "commands": [{
    "id": "today",
    "title": "Open today",
    "folder": "Journal",
    "filename": "{{date}}",
    "template": "# {{date}}\n\nmarker-quartz\n"
  }]
}"##;

#[test]
fn plugin_is_inert_until_granted() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write_manifest(root, "com.test.daily", MANIFEST);

    let mut host = PluginHost::load(root).unwrap();
    assert_eq!(host.plugins().len(), 1);
    assert_eq!(host.plugins()[0].state, PluginState::Disabled);
    assert!(host.styles().is_empty());

    host.grant("com.test.daily").unwrap();
    assert_eq!(host.plugins()[0].state, PluginState::Enabled);

    host.revoke("com.test.daily").unwrap();
    assert_eq!(host.plugins()[0].state, PluginState::Disabled);
}

#[test]
fn adding_a_capability_forces_reconsent() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write_manifest(root, "com.test.daily", MANIFEST);

    let mut host = PluginHost::load(root).unwrap();
    host.grant("com.test.daily").unwrap();
    assert_eq!(host.plugins()[0].state, PluginState::Enabled);

    // The same plugin, now asking to inject CSS.
    let upgraded = MANIFEST.replace(
        r#""capabilities": ["commands", "vault.write:Journal/*"],"#,
        r#""capabilities": ["commands", "vault.write:Journal/*", "ui.style"],"#,
    );
    write_manifest(root, "com.test.daily", &upgraded);

    let host = PluginHost::load(root).unwrap();
    match &host.plugins()[0].state {
        PluginState::NeedsConsent(missing) => assert_eq!(missing, &vec!["ui.style".to_string()]),
        other => panic!("expected NeedsConsent, got {other:?}"),
    }
}

#[test]
fn invalid_manifests_are_reported_not_fatal() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write_manifest(
        root,
        "com.test.bad",
        r#"{"id":"com.test.bad","name":"Bad","version":"1.0.0","api":99,"capabilities":[]}"#,
    );
    write_manifest(root, "com.test.daily", MANIFEST);

    let host = PluginHost::load(root).unwrap();
    assert_eq!(host.plugins().len(), 2);
    let bad = host.plugin("com.test.bad").unwrap();
    assert!(matches!(bad.state, PluginState::Invalid(_)));
    assert_eq!(
        host.plugin("com.test.daily").unwrap().state,
        PluginState::Disabled
    );
}

#[test]
fn command_creates_a_note_and_is_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write_manifest(root, "com.test.daily", MANIFEST);
    let mut host = PluginHost::load(root).unwrap();
    host.grant("com.test.daily").unwrap();
    let mut index = open_index(root);

    let first = host
        .run(&mut index, "com.test.daily", "today")
        .expect("run");
    assert!(first.created);
    assert!(first.path.starts_with("Journal/"));
    assert!(first.path.ends_with(".md"));
    let on_disk = fs::read_to_string(root.join(&first.path)).unwrap();
    assert!(on_disk.contains("marker-quartz"));

    // It is indexed immediately, and a second run opens the same note.
    let hits = index
        .search(&helio_core::SearchQuery::new("marker-quartz"))
        .unwrap();
    assert_eq!(hits.len(), 1);
    let second = host.run(&mut index, "com.test.daily", "today").unwrap();
    assert!(!second.created);
    assert_eq!(second.path, first.path);
    assert_eq!(index.note_count().unwrap(), 1);

    let audit = host.recent_audit(10);
    assert!(audit.iter().any(|entry| entry.action == "create"));
    assert!(audit.iter().all(|entry| entry.plugin == "com.test.daily"));
}

#[test]
fn writes_outside_the_granted_glob_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let manifest = MANIFEST.replace(r#""folder": "Journal""#, r#""folder": "Private""#);
    write_manifest(root, "com.test.daily", &manifest);
    let mut host = PluginHost::load(root).unwrap();
    host.grant("com.test.daily").unwrap();
    let mut index = open_index(root);

    let error = host
        .run(&mut index, "com.test.daily", "today")
        .expect_err("must refuse");
    assert!(error.to_string().contains("not allowed"));
    assert!(!root.join("Private").exists());
    assert!(host
        .recent_audit(10)
        .iter()
        .any(|entry| entry.action == "denied"));
}

#[test]
fn styles_are_returned_only_when_granted() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let manifest = r##"{
      "id": "com.test.styled",
      "name": "Styled",
      "version": "1.0.0",
      "api": 1,
      "tier": "declarative",
      "capabilities": ["commands", "vault.write:Journal/*", "ui.style"],
      "commands": [],
      "style": "plugin.css"
    }"##;
    let plugin_dir = root.join(".helio/plugins/com.test.styled");
    fs::create_dir_all(&plugin_dir).unwrap();
    fs::write(plugin_dir.join("plugin.json"), manifest).unwrap();
    fs::write(plugin_dir.join("plugin.css"), ".cm-content { color: red; }").unwrap();

    let mut host = PluginHost::load(root).unwrap();
    assert_eq!(host.plugins()[0].state, PluginState::Disabled);
    assert!(host.styles().is_empty());
    host.grant("com.test.styled").unwrap();
    assert!(host.styles().contains("color: red"));
}

#[test]
fn the_example_plugin_runs_after_granting() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let id = install_example(root).unwrap();
    let mut host = PluginHost::load(root).unwrap();
    host.grant(&id).unwrap();
    let mut index = open_index(root);

    let outcome = host.run(&mut index, &id, "today").unwrap();
    assert!(outcome.created);
    assert!(outcome.path.starts_with("Journal/"));
    assert!(root.join(&outcome.path).exists());
    assert!(host.styles().contains("cm-lp-h3"));
    assert_eq!(
        index
            .search(&helio_core::SearchQuery::new("Links"))
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn the_example_plugin_installs_and_needs_consent() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let id = install_example(root).unwrap();
    let host = PluginHost::load(root).unwrap();
    let plugin = host.plugin(&id).expect("example plugin");
    assert!(plugin
        .capabilities
        .iter()
        .any(|c| c == "vault.write:Journal/*"));
    assert!(matches!(
        plugin.state,
        PluginState::Disabled | PluginState::NeedsConsent(_)
    ));
    assert!(!plugin.commands.is_empty());
    assert!(glob_matches("Journal/*", "Journal/x.md"));
}
