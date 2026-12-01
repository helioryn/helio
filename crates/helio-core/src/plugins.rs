//! The plugin host: manifests, capabilities, per-compendium grants, an audit
//! log, and the declarative tier.
//!
//! Declarative plugins contain no code. They declare commands that create a
//! note from a template, and optionally a stylesheet. That is enough for the
//! workflows people install plugins for (daily notes, templates), and it is the
//! tier that works unchanged on every platform.
//!
//! The security model is the point: a plugin is inert until its declared
//! capabilities are granted for this compendium, every write is checked against
//! a glob, and adding a capability forces re-consent. WASM and JS tiers will
//! slot into the same grant and audit machinery.

use crate::error::{Error, Result};
use crate::index::Index;
use crate::vault::sanitize_rel;
use jiff::ZonedDateTime;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use wasmtime::{Caller, Config, Engine, Linker, Module, Store, StoreLimits, StoreLimitsBuilder};

pub const PLUGINS_DIR: &str = ".helio/plugins";
pub const API_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommandSpec {
    pub id: String,
    pub title: String,
    /// Body template; supports `{{title}}`, `{{date}}`, `{{time}}`, `{{datetime}}`.
    /// Required for declarative plugins, unused by WASM ones.
    #[serde(default)]
    pub template: String,
    /// Folder for the created note. `None` or empty means the compendium root.
    #[serde(default)]
    pub folder: Option<String>,
    /// Filename template, without `.md`. Required for declarative plugins.
    #[serde(default)]
    pub filename: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    pub api: u32,
    #[serde(default = "declarative")]
    pub tier: String,
    /// WASM entry module, relative to the plugin directory.
    #[serde(default)]
    pub entry: Option<String>,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub commands: Vec<CommandSpec>,
    /// Stylesheet filename inside the plugin directory.
    #[serde(default)]
    pub style: Option<String>,
}

fn declarative() -> String {
    "declarative".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginState {
    /// Every declared capability is granted.
    Enabled,
    /// Some capabilities are granted, others are new.
    NeedsConsent(Vec<String>),
    /// Nothing granted yet.
    Disabled,
    /// The manifest is unusable.
    Invalid(String),
}

#[derive(Debug, Clone)]
pub struct Plugin {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub capabilities: Vec<String>,
    pub commands: Vec<CommandSpec>,
    pub tier: String,
    pub entry: Option<PathBuf>,
    pub dir: PathBuf,
    pub style_file: Option<PathBuf>,
    pub state: PluginState,
    pub granted: Vec<String>,
}

impl Plugin {
    pub fn command(&self, id: &str) -> Option<&CommandSpec> {
        self.commands.iter().find(|command| command.id == id)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditEntry {
    pub ts: i64,
    pub plugin: String,
    pub capability: String,
    pub action: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct RunOutcome {
    pub path: String,
    pub title: String,
    /// False when the note already existed and was opened instead of rewritten.
    pub created: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct GrantsFile {
    #[serde(default)]
    plugins: HashMap<String, Grant>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Grant {
    capabilities: Vec<String>,
    granted_at: i64,
}

pub struct PluginHost {
    root: PathBuf,
    plugins_dir: PathBuf,
    plugins: Vec<Plugin>,
    grants: GrantsFile,
    load_errors: Vec<String>,
}

impl PluginHost {
    /// Reads the plugin directory and grants. Never writes: a compendium with no
    /// plugins costs one `is_dir` check.
    pub fn load(root: &Path) -> Result<Self> {
        let plugins_dir = root.join(PLUGINS_DIR);
        if let Ok(meta) = fs::symlink_metadata(&plugins_dir) {
            if meta.file_type().is_symlink() {
                return Err(Error::Plugin(
                    "the plugins directory is a symlink; refusing to load it".into(),
                ));
            }
        }
        let grants = read_grants(&plugins_dir).unwrap_or_default();
        let mut plugins = Vec::new();
        let mut load_errors = Vec::new();

        if plugins_dir.is_dir() {
            let entries = fs::read_dir(&plugins_dir)?;
            for entry in entries {
                let entry = match entry {
                    Ok(entry) => entry,
                    Err(e) => {
                        load_errors.push(format!("reading plugins directory: {e}"));
                        continue;
                    }
                };
                if !entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    continue;
                }
                let dir = entry.path();
                let manifest_path = dir.join("plugin.json");
                if !manifest_path.is_file() {
                    continue;
                }
                let fallback_id = entry.file_name().to_string_lossy().into_owned();
                match load_one(&dir, &manifest_path) {
                    Ok((manifest, style_file, entry)) => {
                        let granted = grants
                            .plugins
                            .get(&manifest.id)
                            .map(|grant| grant.capabilities.clone())
                            .unwrap_or_default();
                        let state = state_for(&manifest.capabilities, &granted);
                        plugins.push(Plugin {
                            id: manifest.id,
                            name: manifest.name,
                            version: manifest.version,
                            description: manifest.description,
                            capabilities: manifest.capabilities,
                            commands: manifest.commands,
                            tier: manifest.tier,
                            entry,
                            dir,
                            style_file,
                            state,
                            granted,
                        });
                    }
                    Err(message) => plugins.push(Plugin {
                        id: fallback_id.clone(),
                        name: fallback_id,
                        version: "—".to_string(),
                        description: String::new(),
                        capabilities: Vec::new(),
                        commands: Vec::new(),
                        tier: "—".to_string(),
                        entry: None,
                        dir,
                        style_file: None,
                        state: PluginState::Invalid(message),
                        granted: Vec::new(),
                    }),
                }
            }
        }

        plugins.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.id.cmp(&b.id))
        });

        Ok(Self {
            root: root.to_path_buf(),
            plugins_dir,
            plugins,
            grants,
            load_errors,
        })
    }

    pub fn plugins(&self) -> &[Plugin] {
        &self.plugins
    }

    pub fn load_errors(&self) -> &[String] {
        &self.load_errors
    }

    pub fn plugin(&self, id: &str) -> Option<&Plugin> {
        self.plugins.iter().find(|plugin| plugin.id == id)
    }

    /// Grants every capability the manifest currently declares. The UI shows
    /// that list before this is called; there is no partial grant.
    pub fn grant(&mut self, id: &str) -> Result<()> {
        let plugin = self
            .plugin(id)
            .ok_or_else(|| Error::Plugin(format!("no plugin with id {id}")))?;
        if matches!(plugin.state, PluginState::Invalid(_)) {
            return Err(Error::Plugin("this plugin's manifest is invalid".into()));
        }
        let capabilities = plugin.capabilities.clone();
        self.grants.plugins.insert(
            id.to_string(),
            Grant {
                capabilities,
                granted_at: now_ms(),
            },
        );
        self.write_grants()?;
        self.refresh_states();
        Ok(())
    }

    pub fn revoke(&mut self, id: &str) -> Result<()> {
        self.grants.plugins.remove(id);
        self.write_grants()?;
        self.refresh_states();
        Ok(())
    }

    fn write_grants(&self) -> Result<()> {
        fs::create_dir_all(&self.plugins_dir)?;
        let path = self.plugins_dir.join("grants.json");
        let json =
            serde_json::to_vec_pretty(&self.grants).map_err(|e| Error::Plugin(e.to_string()))?;
        let tmp = self
            .plugins_dir
            .join(format!(".grants.json.tmp-{}", std::process::id()));
        fs::write(&tmp, json)?;
        fs::rename(&tmp, path)?;
        Ok(())
    }

    fn refresh_states(&mut self) {
        for plugin in &mut self.plugins {
            if matches!(plugin.state, PluginState::Invalid(_)) {
                continue;
            }
            plugin.granted = self
                .grants
                .plugins
                .get(&plugin.id)
                .map(|grant| grant.capabilities.clone())
                .unwrap_or_default();
            plugin.state = state_for(&plugin.capabilities, &plugin.granted);
        }
    }

    /// CSS from enabled plugins that were granted `ui.style`. Each block is
    /// prefixed with the plugin id so the source is visible in devtools.
    pub fn styles(&self) -> String {
        let mut out = String::new();
        for plugin in &self.plugins {
            if plugin.state != PluginState::Enabled {
                continue;
            }
            if !plugin.capabilities.iter().any(|cap| cap == "ui.style") {
                continue;
            }
            let Some(path) = &plugin.style_file else {
                continue;
            };
            if let Ok(css) = fs::read_to_string(path) {
                if !css_is_safe(&css) {
                    self.audit(
                        &plugin.id,
                        "ui.style",
                        "denied",
                        "stylesheet contains remote or scriptable CSS",
                    );
                    continue;
                }
                out.push_str(&format!("/* plugin: {} */\n{}\n", plugin.id, css));
            }
        }
        out
    }

    /// Runs a command from either tier. State and the `commands` capability are
    /// checked once here; the tier decides how the command executes.
    pub fn run(
        &mut self,
        index: &mut Index,
        plugin_id: &str,
        command_id: &str,
    ) -> Result<RunOutcome> {
        let plugin = self
            .plugin(plugin_id)
            .cloned()
            .ok_or_else(|| Error::Plugin(format!("no plugin with id {plugin_id}")))?;
        if plugin.state != PluginState::Enabled {
            self.audit(
                plugin_id,
                "commands",
                "denied",
                "plugin is not enabled for this compendium",
            );
            return Err(Error::Plugin(
                "grant this plugin's capabilities before running it".into(),
            ));
        }
        if !plugin.capabilities.iter().any(|cap| cap == "commands") {
            return Err(Error::Plugin("plugin did not declare 'commands'".into()));
        }
        if plugin.command(command_id).is_none() {
            return Err(Error::Plugin(format!(
                "no command {command_id} in {plugin_id}"
            )));
        }
        match plugin.tier.as_str() {
            "wasm" => self.run_wasm(index, &plugin, command_id),
            _ => self.run_declarative(index, &plugin, command_id),
        }
    }

    fn run_declarative(
        &mut self,
        index: &mut Index,
        plugin: &Plugin,
        command_id: &str,
    ) -> Result<RunOutcome> {
        let command = plugin
            .command(command_id)
            .cloned()
            .ok_or_else(|| Error::Plugin(format!("no command {command_id}")))?;

        let now = ZonedDateTime::now();
        let date = now.strftime("%Y-%m-%d").to_string();
        let time = now.strftime("%H:%M").to_string();
        let datetime = now.strftime("%Y-%m-%d %H:%M").to_string();

        let mut filename = expand(&command.filename, "", &date, &time, &datetime);
        filename = filename.trim().trim_end_matches(".md").to_string();
        let filename = sanitize_component(&filename);
        if filename.is_empty() {
            return Err(Error::Plugin("command produced an empty filename".into()));
        }
        let title = filename.clone();

        let folder = command.folder.as_deref().unwrap_or("").trim();
        let rel = if folder.is_empty() {
            format!("{filename}.md")
        } else {
            let folder = sanitize_rel(folder).map_err(|e| Error::Plugin(e.to_string()))?;
            format!("{folder}/{filename}.md")
        };
        let rel = sanitize_rel(&rel).map_err(|e| Error::Plugin(e.to_string()))?;

        if !index.vault().is_watched_rel(&rel) {
            self.audit(
                &plugin.id,
                "vault.write",
                "denied",
                &format!("{rel} is not a watched note"),
            );
            return Err(Error::Plugin(format!(
                "plugin may not write {rel}: it is hidden, ignored or internal"
            )));
        }

        if !allowed_write(&plugin.granted, &rel) {
            self.audit(
                &plugin.id,
                "vault.write",
                "denied",
                &format!("{rel} is outside the granted globs"),
            );
            return Err(Error::Plugin(format!(
                "plugin is not allowed to write {rel}"
            )));
        }

        let body = expand(&command.template, &title, &date, &time, &datetime);

        if let Some(row) = index.note_by_path(&rel)? {
            self.audit(&plugin.id, "vault.read", "open", &row.path);
            return Ok(RunOutcome {
                path: row.path,
                title: row.title,
                created: false,
            });
        }

        index.save_note(&rel, &body)?;
        self.audit(&plugin.id, "vault.write", "create", &rel);
        Ok(RunOutcome {
            path: rel,
            title,
            created: true,
        })
    }

    /// Instantiates the module in a fresh store: no WASI, no filesystem, no
    /// network, a 64 MiB memory ceiling and a fuel budget. The only way out is
    /// the three host functions, each of which checks a capability.
    fn run_wasm(
        &mut self,
        index: &mut Index,
        plugin: &Plugin,
        command_id: &str,
    ) -> Result<RunOutcome> {
        let entry = plugin
            .entry
            .as_ref()
            .ok_or_else(|| Error::Plugin("plugin has no WASM entry".into()))?;
        let mut config = Config::new();
        config.consume_fuel(true);
        let engine = Engine::new(&config).map_err(wasm_error)?;
        let module = Module::from_file(&engine, entry).map_err(wasm_error)?;
        let mut linker = Linker::new(&engine);
        register_host_functions(&mut linker)?;

        // A separate connection keeps the host state 'static and isolates the
        // plugin's writes from the session connection while it runs.
        let local = Index::open(&self.root, crate::IndexOptions::default())
            .map_err(|e| Error::Plugin(format!("opening index for wasm: {e}")))?;

        let (code, last_write, audits) = {
            let mut store = Store::new(
                &engine,
                WasmHost {
                    index: local,
                    plugin_id: plugin.id.clone(),
                    capabilities: plugin.granted.clone(),
                    audit: Vec::new(),
                    last_write: None,
                    limiter: StoreLimitsBuilder::new()
                        .memory_size(64 * 1024 * 1024)
                        .build(),
                },
            );
            store.limiter(|state| &mut state.limiter);
            store.set_fuel(30_000_000).map_err(wasm_error)?;
            let instance = linker
                .instantiate(&mut store, &module)
                .map_err(wasm_error)?;
            let memory = instance
                .get_memory(&mut store, "memory")
                .ok_or_else(|| Error::Plugin("wasm plugin must export memory".into()))?;
            let alloc = instance
                .get_typed_func::<i32, i32>(&mut store, "alloc")
                .map_err(|_| Error::Plugin("wasm plugin must export alloc(len) -> ptr".into()))?;
            let ptr = alloc
                .call(&mut store, command_id.len() as i32)
                .map_err(wasm_error)?;
            if ptr < 0 {
                return Err(Error::Plugin("alloc returned a negative pointer".into()));
            }
            memory
                .write(&mut store, ptr as usize, command_id.as_bytes())
                .map_err(wasm_error)?;
            let run = instance
                .get_typed_func::<(i32, i32), i32>(&mut store, "run")
                .map_err(|_| {
                    Error::Plugin("wasm plugin must export run(ptr, len) -> i32".into())
                })?;
            let code = run
                .call(&mut store, (ptr, command_id.len() as i32))
                .map_err(wasm_error)?;
            let data = store.data_mut();
            (
                code,
                data.last_write.take(),
                std::mem::take(&mut data.audit),
            )
        };

        for entry in audits {
            self.append_audit(entry);
        }
        if code != 0 {
            return Err(Error::Plugin(format!(
                "wasm command exited with code {code}"
            )));
        }
        let (path, created) =
            last_write.ok_or_else(|| Error::Plugin("wasm command did not write a note".into()))?;
        // Bring the session's connection up to date for the note just written.
        index.sync_paths(std::slice::from_ref(&path))?;
        let title = index
            .note_by_path(&path)?
            .map(|row| row.title)
            .unwrap_or_else(|| path.clone());
        Ok(RunOutcome {
            path,
            title,
            created,
        })
    }

    pub fn recent_audit(&self, limit: usize) -> Vec<AuditEntry> {
        let path = self.plugins_dir.join("audit.log");
        let Ok(text) = fs::read_to_string(path) else {
            return Vec::new();
        };
        let mut entries: Vec<AuditEntry> = text
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect();
        if entries.len() > limit {
            entries.drain(..entries.len() - limit);
        }
        entries
    }

    fn audit(&self, plugin: &str, capability: &str, action: &str, detail: &str) {
        self.append_audit(audit_entry(plugin, capability, action, detail));
    }

    fn append_audit(&self, entry: AuditEntry) {
        let dir = self.plugins_dir.clone();
        let _ = fs::create_dir_all(&dir);
        let path = dir.join("audit.log");
        // Keep the log from growing without bound; one rotation is enough.
        if let Ok(meta) = fs::metadata(&path) {
            if meta.len() > 1024 * 1024 {
                let _ = fs::rename(&path, dir.join("audit.log.1"));
            }
        }
        if let Ok(line) = serde_json::to_string(&entry) {
            use std::io::Write;
            if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(&path) {
                let _ = writeln!(file, "{line}");
            }
        }
    }
}

fn audit_entry(plugin: &str, capability: &str, action: &str, detail: &str) -> AuditEntry {
    AuditEntry {
        ts: now_ms(),
        plugin: plugin.to_string(),
        capability: capability.to_string(),
        action: action.to_string(),
        detail: detail.to_string(),
    }
}

/// State shared with the WASM host functions during one command.
struct WasmHost {
    index: Index,
    plugin_id: String,
    capabilities: Vec<String>,
    audit: Vec<AuditEntry>,
    last_write: Option<(String, bool)>,
    limiter: StoreLimits,
}

fn wasm_error(error: impl std::fmt::Display) -> Error {
    Error::Plugin(format!("wasm: {error}"))
}

fn guest_string(caller: &mut Caller<'_, WasmHost>, ptr: i32, len: i32) -> Option<String> {
    if ptr < 0 || !(0..=4 * 1024 * 1024).contains(&len) {
        return None;
    }
    let memory = caller.get_export("memory")?.into_memory()?;
    let mut bytes = vec![0u8; len as usize];
    memory.read(&*caller, ptr as usize, &mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// The only imports a WASM plugin can see. There is no WASI, so there is no
/// filesystem or socket access to grant in the first place.
fn register_host_functions(linker: &mut Linker<WasmHost>) -> Result<()> {
    linker
        .func_wrap(
            "helio",
            "log",
            |mut caller: Caller<'_, WasmHost>, ptr: i32, len: i32| {
                if let Some(text) = guest_string(&mut caller, ptr, len) {
                    eprintln!("[plugin {}] {text}", caller.data().plugin_id);
                }
            },
        )
        .map_err(wasm_error)?;

    linker
        .func_wrap(
            "helio",
            "read_note",
            |mut caller: Caller<'_, WasmHost>,
             path_ptr: i32,
             path_len: i32,
             out_ptr: i32,
             out_cap: i32|
             -> i32 {
                let Some(path) = guest_string(&mut caller, path_ptr, path_len) else {
                    return -4;
                };
                let rel = match sanitize_rel(path.trim()) {
                    Ok(rel) => rel,
                    Err(_) => return -1,
                };
                let (bytes, error) = {
                    let state = caller.data_mut();
                    let allowed = state
                        .capabilities
                        .iter()
                        .any(|capability| capability == "vault.read")
                        && state.index.vault().is_watched_rel(&rel);
                    if !allowed {
                        state.audit.push(audit_entry(
                            &state.plugin_id,
                            "vault.read",
                            "denied",
                            &rel,
                        ));
                        (Vec::new(), -1)
                    } else {
                        match state.index.vault().read_checked(&rel) {
                            Ok(text) => (text.into_bytes(), 0),
                            Err(_) => (Vec::new(), -3),
                        }
                    }
                };
                if error != 0 {
                    return error;
                }
                if out_cap < 0 || bytes.len() > out_cap as usize || out_ptr < 0 {
                    return -2;
                }
                let Some(memory) = caller
                    .get_export("memory")
                    .and_then(|export| export.into_memory())
                else {
                    return -4;
                };
                if memory.write(&mut caller, out_ptr as usize, &bytes).is_err() {
                    return -4;
                }
                bytes.len() as i32
            },
        )
        .map_err(wasm_error)?;

    linker
        .func_wrap(
            "helio",
            "write_note",
            |mut caller: Caller<'_, WasmHost>,
             path_ptr: i32,
             path_len: i32,
             body_ptr: i32,
             body_len: i32|
             -> i32 {
                let Some(path) = guest_string(&mut caller, path_ptr, path_len) else {
                    return -4;
                };
                let Some(body) = guest_string(&mut caller, body_ptr, body_len) else {
                    return -4;
                };
                let state = caller.data_mut();
                let rel = match sanitize_rel(path.trim()) {
                    Ok(rel) => rel,
                    Err(_) => {
                        state.audit.push(audit_entry(
                            &state.plugin_id,
                            "vault.write",
                            "denied",
                            &path,
                        ));
                        return -1;
                    }
                };
                if !state.index.vault().is_watched_rel(&rel) {
                    state.audit.push(audit_entry(
                        &state.plugin_id,
                        "vault.write",
                        "denied",
                        &format!("{rel} is not a watched note"),
                    ));
                    return -1;
                }
                if !allowed_write(&state.capabilities, &rel) {
                    state
                        .audit
                        .push(audit_entry(&state.plugin_id, "vault.write", "denied", &rel));
                    return -1;
                }
                let existed = state.index.note_by_path(&rel).ok().flatten().is_some();
                match state.index.save_note(&rel, &body) {
                    Ok(_) => {
                        state.audit.push(audit_entry(
                            &state.plugin_id,
                            "vault.write",
                            if existed { "open" } else { "create" },
                            &rel,
                        ));
                        state.last_write = Some((rel, !existed));
                        0
                    }
                    Err(_) => -4,
                }
            },
        )
        .map_err(wasm_error)?;

    Ok(())
}

/// Stylesheets may style the app, not fetch or execute. Remote resources and
/// CSS escape tricks are refused rather than partially stripped: there is no
/// asset or network capability for the style tier yet.
pub fn css_is_safe(css: &str) -> bool {
    if css.contains('\\') {
        return false;
    }
    let compact: String = css
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_ascii_lowercase();
    const BANNED: &[&str] = &[
        "@import",
        "url(",
        "expression(",
        "javascript:",
        "behavior:",
        "-moz-binding",
    ];
    !BANNED.iter().any(|needle| compact.contains(needle))
}

fn state_for(declared: &[String], granted: &[String]) -> PluginState {
    if declared.is_empty() {
        return PluginState::Enabled;
    }
    if granted.is_empty() {
        return PluginState::Disabled;
    }
    let missing: Vec<String> = declared
        .iter()
        .filter(|cap| !granted.contains(cap))
        .cloned()
        .collect();
    if missing.is_empty() {
        PluginState::Enabled
    } else {
        PluginState::NeedsConsent(missing)
    }
}

fn load_one(
    dir: &Path,
    manifest_path: &Path,
) -> std::result::Result<(Manifest, Option<PathBuf>, Option<PathBuf>), String> {
    let text = fs::read_to_string(manifest_path).map_err(|e| format!("plugin.json: {e}"))?;
    let manifest: Manifest =
        serde_json::from_str(&text).map_err(|e| format!("plugin.json: {e}"))?;
    validate(&manifest)?;
    let style_file = match &manifest.style {
        Some(style) => {
            let path = dir.join(style);
            if !path.is_file() {
                return Err(format!("stylesheet {style} is missing"));
            }
            Some(path)
        }
        None => None,
    };
    let entry = if manifest.tier == "wasm" {
        let name = manifest.entry.as_deref().unwrap_or("plugin.wasm");
        let path = dir.join(name);
        if !path.is_file() {
            return Err(format!("{name} is missing"));
        }
        Some(path)
    } else {
        None
    };
    Ok((manifest, style_file, entry))
}

fn validate(manifest: &Manifest) -> std::result::Result<(), String> {
    if !valid_id(&manifest.id) {
        return Err(format!(
            "id {:?} must be 3-100 lowercase letters, digits, dots or hyphens",
            manifest.id
        ));
    }
    if !valid_version(&manifest.version) {
        return Err(format!(
            "version {:?} is not MAJOR.MINOR.PATCH",
            manifest.version
        ));
    }
    if manifest.api != API_VERSION {
        return Err(format!(
            "plugin targets API {} but this build supports {API_VERSION}",
            manifest.api
        ));
    }
    if manifest.tier != "declarative" && manifest.tier != "wasm" {
        return Err(format!(
            "tier {:?} is not supported yet; use 'declarative' or 'wasm'",
            manifest.tier
        ));
    }
    if manifest.name.trim().is_empty() {
        return Err("name is empty".into());
    }
    for cap in &manifest.capabilities {
        if !valid_capability(cap) {
            return Err(format!("unknown capability {cap:?}"));
        }
    }
    let mut ids = std::collections::HashSet::new();
    for command in &manifest.commands {
        if !valid_command_id(&command.id) {
            return Err(format!(
                "command id {:?} must be a lowercase slug",
                command.id
            ));
        }
        if !ids.insert(&command.id) {
            return Err(format!("duplicate command id {:?}", command.id));
        }
        if command.title.trim().is_empty() {
            return Err(format!("command {:?} has no title", command.id));
        }
        if manifest.tier == "declarative" {
            if command.filename.trim().is_empty() {
                return Err(format!("command {:?} has no filename", command.id));
            }
            if command.template.trim().is_empty() {
                return Err(format!("command {:?} has no template", command.id));
            }
            if command.filename.contains('/') || command.filename.contains('\\') {
                return Err(format!(
                    "command {:?} filename must not contain a path",
                    command.id
                ));
            }
        }
    }
    if let Some(style) = &manifest.style {
        if style.contains('/') || style.contains('\\') || !style.ends_with(".css") {
            return Err("style must be a .css filename in the plugin directory".into());
        }
    }
    if manifest.tier == "wasm" {
        let entry = manifest.entry.as_deref().unwrap_or("plugin.wasm");
        if entry.contains('/') || entry.contains('\\') || !entry.ends_with(".wasm") {
            return Err("entry must be a .wasm filename in the plugin directory".into());
        }
    }
    Ok(())
}

fn valid_id(id: &str) -> bool {
    let len = id.chars().count();
    (3..=100).contains(&len)
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-')
        && !id.starts_with('.')
        && !id.ends_with('.')
        && !id.contains("..")
}

fn valid_version(version: &str) -> bool {
    let parts: Vec<&str> = version.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
}

fn valid_command_id(id: &str) -> bool {
    let len = id.chars().count();
    (1..=64).contains(&len)
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !id.starts_with('-')
        && !id.ends_with('-')
}

pub fn valid_capability(cap: &str) -> bool {
    match cap {
        "vault.read" | "ui.panel" | "ui.style" | "commands" | "background" | "editor.decorate"
        | "timer" | "clipboard" | "settings" => true,
        _ => {
            if let Some(glob) = cap.strip_prefix("vault.write:") {
                return !glob.is_empty() && !glob.contains("..");
            }
            if let Some(key) = cap.strip_prefix("secrets:") {
                return !key.is_empty();
            }
            if let Some(host) = cap.strip_prefix("net:") {
                return !host.is_empty() && !host.contains('/') && !host.contains(' ');
            }
            false
        }
    }
}

/// Glob with `*` (any run, including `/`) and `?` (one character).
pub fn glob_matches(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut star_text = 0usize;

    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            pi += 1;
            star_text = ti;
        } else if let Some(position) = star {
            pi = position + 1;
            star_text += 1;
            ti = star_text;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn allowed_write(capabilities: &[String], rel: &str) -> bool {
    capabilities.iter().any(|cap| {
        cap.strip_prefix("vault.write:")
            .map(|glob| glob_matches(glob, rel))
            .unwrap_or(false)
    })
}

fn expand(template: &str, title: &str, date: &str, time: &str, datetime: &str) -> String {
    template
        .replace("{{title}}", title)
        .replace("{{date}}", date)
        .replace("{{time}}", time)
        .replace("{{datetime}}", datetime)
}

fn sanitize_component(name: &str) -> String {
    name.replace(['/', '\\', ':'], "-")
        .trim()
        .trim_matches('.')
        .to_string()
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn read_grants(plugins_dir: &Path) -> Result<GrantsFile> {
    let path = plugins_dir.join("grants.json");
    if !path.is_file() {
        return Ok(GrantsFile::default());
    }
    let text = fs::read_to_string(path)?;
    serde_json::from_str(&text).map_err(|e| Error::Plugin(format!("grants.json: {e}")))
}

/// Writes the example plugin. It is installed but not granted: the user sees
/// its capabilities and approves them, which is the whole point of the model.
pub fn install_example(root: &Path) -> Result<String> {
    const ID: &str = "com.helio.daily-note";
    // Validate `.helio` before creating plugin directories inside it.
    crate::Vault::open(root)?.ensure_index_dir()?;
    let dir = root.join(PLUGINS_DIR).join(ID);
    fs::create_dir_all(&dir)?;
    let manifest_path = dir.join("plugin.json");
    if !manifest_path.is_file() {
        fs::write(manifest_path, EXAMPLE_MANIFEST)?;
    }
    let style_path = dir.join("plugin.css");
    if !style_path.is_file() {
        fs::write(style_path, EXAMPLE_STYLE)?;
    }
    Ok(ID.to_string())
}

const EXAMPLE_MANIFEST: &str = r##"{
  "id": "com.helio.daily-note",
  "name": "Daily note",
  "version": "1.0.0",
  "description": "Open today's journal note, creating it from a template the first time.",
  "api": 1,
  "tier": "declarative",
  "capabilities": ["commands", "vault.write:Journal/*", "ui.style"],
  "commands": [
    {
      "id": "today",
      "title": "Daily note: open today",
      "folder": "Journal",
      "filename": "{{date}}",
      "template": "# {{date}}\n\n## Notes\n\n\n## Links\n\n"
    }
  ],
  "style": "plugin.css"
}
"##;

const EXAMPLE_STYLE: &str = r#"/* Daily note: a quieter, warmer h3 so sections read as chapters. */
.cm-lp-h3 {
  color: var(--accent-2);
  letter-spacing: 0.01em;
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs() {
        assert!(glob_matches("Journal/*", "Journal/2026-11-27.md"));
        assert!(!glob_matches("Journal/*", "Private/x.md"));
        assert!(glob_matches("*", "any/thing.md"));
        assert!(glob_matches("*.md", "a/b.md"));
        assert!(glob_matches("a?c", "abc"));
        assert!(!glob_matches("a?c", "abbc"));
        assert!(glob_matches("a*c", "abbbc"));
    }

    #[test]
    fn ids_and_versions() {
        assert!(valid_id("com.helio.daily-note"));
        assert!(!valid_id("Bad ID"));
        assert!(!valid_id("a"));
        assert!(valid_version("1.0.0"));
        assert!(!valid_version("1.0"));
        assert!(!valid_version("1.0.x"));
    }

    #[test]
    fn stylesheet_safety() {
        assert!(css_is_safe(".cm-lp-h3 { color: var(--accent-2); }"));
        assert!(!css_is_safe("@import url(https://example.com/x.css);"));
        assert!(!css_is_safe(
            "body { background: url(https://example.com/x); }"
        ));
        assert!(!css_is_safe(
            ".x { background: u\\72l(https://example.com/x); }"
        ));
        assert!(!css_is_safe(".x { behavior: url(x.htc); }"));
    }

    #[test]
    fn capabilities() {
        assert!(valid_capability("vault.read"));
        assert!(valid_capability("vault.write:Journal/*"));
        assert!(valid_capability("net:api.example.com"));
        assert!(!valid_capability("vault.write:"));
        assert!(!valid_capability("net:"));
        assert!(!valid_capability("filesystem"));
    }
}
