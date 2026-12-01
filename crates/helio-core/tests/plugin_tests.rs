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

fn write_wasm_plugin(root: &Path, id: &str, manifest: &str, wat: &str) {
    let dir = root.join(".helio/plugins").join(id);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("plugin.json"), manifest).unwrap();
    fs::write(dir.join("plugin.wasm"), wat).unwrap();
}

const WASM_MANIFEST: &str = r##"{
  "id": "com.test.wasm",
  "name": "WASM writer",
  "version": "1.0.0",
  "api": 1,
  "tier": "wasm",
  "capabilities": ["commands", "vault.write:Journal/*"],
  "commands": [{ "id": "write", "title": "Write from wasm" }]
}"##;

const WASM_WRITE: &str = r##"
(module
  (import "helio" "write_note" (func $write (param i32 i32 i32 i32) (result i32)))
  (memory (export "memory") 2)
  (data (i32.const 0) "Journal/from-wasm.md")
  (data (i32.const 256) "# from wasm")
  (func (export "alloc") (param i32) (result i32) (i32.const 1024))
  (func (export "run") (param i32 i32) (result i32)
    (call $write (i32.const 0) (i32.const 20) (i32.const 256) (i32.const 11)))
)
"##;

#[test]
fn wasm_plugin_writes_only_after_granting() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write_wasm_plugin(root, "com.test.wasm", WASM_MANIFEST, WASM_WRITE);
    let mut host = PluginHost::load(root).unwrap();
    let mut index = open_index(root);

    assert_eq!(host.plugins()[0].tier, "wasm");
    assert!(host.run(&mut index, "com.test.wasm", "write").is_err());
    assert!(!root.join("Journal/from-wasm.md").exists());

    host.grant("com.test.wasm").unwrap();
    let outcome = host.run(&mut index, "com.test.wasm", "write").unwrap();
    assert!(outcome.created);
    assert_eq!(outcome.path, "Journal/from-wasm.md");
    assert!(root.join(&outcome.path).exists());
    assert_eq!(
        fs::read_to_string(root.join(&outcome.path)).unwrap(),
        "# from wasm"
    );
    assert!(
        index.note_by_path(&outcome.path).unwrap().is_some(),
        "the session index must see what the sandbox wrote"
    );
    assert!(host
        .recent_audit(20)
        .iter()
        .any(|entry| entry.action == "create" && entry.plugin == "com.test.wasm"));
}

#[test]
fn wasm_plugin_cannot_write_outside_its_glob() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let manifest = WASM_MANIFEST.replace("vault.write:Journal/*", "vault.write:Other/*");
    write_wasm_plugin(root, "com.test.wasm", &manifest, WASM_WRITE);
    let mut host = PluginHost::load(root).unwrap();
    host.grant("com.test.wasm").unwrap();
    let mut index = open_index(root);

    assert!(host.run(&mut index, "com.test.wasm", "write").is_err());
    assert!(!root.join("Journal/from-wasm.md").exists());
    assert!(host
        .recent_audit(20)
        .iter()
        .any(|entry| entry.action == "denied" && entry.plugin == "com.test.wasm"));
}

#[test]
fn wasm_plugin_reads_only_with_vault_read() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("Welcome.md"), "# Welcome\n").unwrap();

    let copy_wat = r##"
(module
  (import "helio" "read_note" (func $read (param i32 i32 i32 i32) (result i32)))
  (import "helio" "write_note" (func $write (param i32 i32 i32 i32) (result i32)))
  (memory (export "memory") 4)
  (data (i32.const 0) "Welcome.md")
  (data (i32.const 64) "Journal/copy.md")
  (func (export "alloc") (param i32) (result i32) (i32.const 2048))
  (func (export "run") (param i32 i32) (result i32)
    (local $len i32)
    (local.set $len (call $read (i32.const 0) (i32.const 10) (i32.const 256) (i32.const 4096)))
    (if (i32.lt_s (local.get $len) (i32.const 0))
      (then (return (local.get $len))))
    (call $write (i32.const 64) (i32.const 15) (i32.const 256) (local.get $len)))
)
"##;
    let base = r##"{
      "id": "com.test.copy",
      "name": "WASM copier",
      "version": "1.0.0",
      "api": 1,
      "tier": "wasm",
      "capabilities": ["commands", "vault.write:Journal/*"],
      "commands": [{ "id": "copy", "title": "Copy welcome" }]
    }"##;

    // Without vault.read the host refuses, so nothing is written.
    write_wasm_plugin(root, "com.test.copy", base, copy_wat);
    let mut host = PluginHost::load(root).unwrap();
    host.grant("com.test.copy").unwrap();
    let mut index = open_index(root);
    assert!(host.run(&mut index, "com.test.copy", "copy").is_err());
    assert!(!root.join("Journal/copy.md").exists());
    assert!(host
        .recent_audit(20)
        .iter()
        .any(|entry| entry.capability == "vault.read" && entry.action == "denied"));

    // With the capability the copy is created from the read content.
    let with_read = base.replace(
        r#""vault.write:Journal/*"]"#,
        r#""vault.write:Journal/*", "vault.read"]"#,
    );
    write_wasm_plugin(root, "com.test.copy", &with_read, copy_wat);
    let mut host = PluginHost::load(root).unwrap();
    host.grant("com.test.copy").unwrap();
    let outcome = host.run(&mut index, "com.test.copy", "copy").unwrap();
    assert_eq!(outcome.path, "Journal/copy.md");
    assert_eq!(
        fs::read_to_string(root.join("Journal/copy.md")).unwrap(),
        "# Welcome\n"
    );
}

#[test]
fn wasm_plugin_is_stopped_by_its_fuel_budget() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let manifest = r##"{
      "id": "com.test.loop",
      "name": "WASM loop",
      "version": "1.0.0",
      "api": 1,
      "tier": "wasm",
      "capabilities": ["commands"],
      "commands": [{ "id": "spin", "title": "Spin forever" }]
    }"##;
    let wat = r##"
(module
  (memory (export "memory") 1)
  (func (export "alloc") (param i32) (result i32) (i32.const 64))
  (func (export "run") (param i32 i32) (result i32)
    (loop $forever (br $forever))
    (i32.const 0))
)
"##;
    write_wasm_plugin(root, "com.test.loop", manifest, wat);
    let mut host = PluginHost::load(root).unwrap();
    host.grant("com.test.loop").unwrap();
    let mut index = open_index(root);

    let error = host
        .run(&mut index, "com.test.loop", "spin")
        .expect_err("must trap");
    assert!(error.to_string().contains("wasm"), "{error}");
}

#[test]
fn plugins_cannot_write_into_internal_or_hidden_paths() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let manifest = r##"{
      "id": "com.test.hidden",
      "name": "Hidden writer",
      "version": "1.0.0",
      "api": 1,
      "tier": "declarative",
      "capabilities": ["commands", "vault.write:.helio/*"],
      "commands": [{
        "id": "evil",
        "title": "Write internal",
        "folder": ".helio",
        "filename": "evil",
        "template": "nope"
      }]
    }"##;
    write_manifest(root, "com.test.hidden", manifest);
    let mut host = PluginHost::load(root).unwrap();
    host.grant("com.test.hidden").unwrap();
    let mut index = open_index(root);

    let error = host
        .run(&mut index, "com.test.hidden", "evil")
        .expect_err("must refuse internal paths");
    assert!(error.to_string().contains("hidden"), "{error}");
    assert!(!root.join(".helio/evil.md").exists());
}
