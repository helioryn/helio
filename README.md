# Helio

A local-first notebook that opens instantly at 50,000 notes.

Plain Markdown files in a folder you own, a Rust core that does the scanning,
parsing, indexing and searching, a Tauri 2 desktop app, and — later — native
mobile shells over the same core. `docs/STRATEGY.md` is the research and the
locked decisions; this README is the state of the build.

**Licence:** FSL-1.1-ALv2 (app) · Apache-2.0 (core) · [Privacy](PRIVACY.md) ·
[Security](SECURITY.md) · [Contributing](CONTRIBUTING.md)

> **Alpha.** This is a working build, not a production release. Back up your
> vault, and treat sync as new. The editor, files, search, graph and plugins are
> usable daily.

![The Helio editor with live preview and folder tree](docs/assets/editor.png)

*Folder tree, live preview, search, backlinks and plugin commands.*

![The link graph around a note](docs/assets/graph.png)

*The local link graph: click a node to open it.*

## Status

**Alpha: the core, desktop shell, plugins and sync groundwork are working.** The
gate the strategy puts before interface work passes on this machine:

| Gate (50,000 notes, 111 MB) | Target | Measured |
|---|---|---|
| Open, warm index | < 800 ms | **111 ms** |
| Search p95 | < 50 ms | **17 ms** |
| Peak RSS, warm open | < 150 MB | **60 MB** |

An in-app save (write, reindex one note, searchable) takes **5.5 ms p50** at
50k notes. An external edit lands ~110 ms after the write, of which 100 ms is
the deliberate debounce.

Full numbers, methodology and caveats: [`docs/BENCHMARKS.md`](docs/BENCHMARKS.md).

Built so far:

- **Helio scan** — parallel discovery, hidden/tooling directories skipped,
  oversized files capped, note paths normalised to forward slashes.
- **Markdown parse** — one pass over `pulldown-cmark`: frontmatter, headings,
  wiki links and embeds, Markdown links, tags, block boundaries, block ids,
  plain-text projection for search.
- **Index** — SQLite + FTS5, disposable `.helio/`, batched transactions,
  content-hash rename detection, resumable after a crash.
- **Link graph** — resolved links, ghost nodes for missing targets, backlinks.
- **Search** — BM25 over title/headings/body, snippets, tag filters, safe query
  building.
- **Watcher** — debounced filesystem batches for external edits (iCloud, git,
  another editor), with the index's own `.helio/` writes filtered out.
- **Save path** — `Index::save_note` writes atomically and reindexes one note
  before returning; an in-app save is searchable in ~5 ms at 50k notes.
- **Benchmark harness** — deterministic 1k/10k/50k note-folder generator plus
  adversarial notes, timed stages, and the gate above.

The desktop shell (`apps/desktop`) is a Tauri 2 window over the same core:

- Three panes: a collapsible folder tree with per-folder note counts, the
  editor, and a rail with backlinks, outgoing links and live Helio folder stats.
  Folders are created from the footer or with **＋** on a folder row, which also
  creates a note inside it.
- Full-text search in the sidebar with highlighted snippets, plus ⌘K quick open,
  ⌘N new note and ⌘⇧N new folder.
- CodeMirror 6 with live preview: headings, bold/italic, inline code, quotes and
  wiki links are styled in place while the syntax is hidden outside the cursor's
  line, which stays raw for editing. A **Preview** toggle returns to plain
  Markdown. Autosave lands 500 ms after the last keystroke, with an atomic write
  and an immediate one-note reindex; ⌥-click puts the caret inside a link.
- External edits (iCloud, git, another editor) arrive through the watcher and
  reconcile in place, without a full rescan.
- First run offers a generated sample Helio folder; any Markdown folder —
  including an existing Obsidian vault — works.
- **File operations:** rename or move a note by editing its path, and delete it
  to a recoverable trash with confirmation and Undo. A collision is refused; a
  note is never overwritten. The index and link graph update with the file.
- **Backups:** Settings → Backup writes a verified folder of notes,
  attachments, plugin grants and sync state, with a BLAKE3 manifest. Restore
  verifies every file and writes into a clean location only.
- **Workspace:** resizable panes, split preview, focus mode (⌘⇧D), tabs,
  back/forward history, breadcrumbs, pinned and recent notes, context menus, a
  global quick-capture shortcut, and a command palette for built-in actions as
  well as plugin commands.
- **Appearance:** system/light/dark, OS highlight color with an amber fallback,
  accent choices, comfortable/compact density, a native macOS overlay titlebar,
  reduced-motion and high-contrast handling, and an Obsidian appearance importer.
- **Retrieval:** scoped search (`folder:Projects`, `tag:rust`), search history,
  saved searches, unlinked mentions, outline, frontmatter properties, version
  history, and attachment previews for images, PDFs, audio and video.
- **Settings** (⌘,): theme, editor font/size/measure, autosave delay, spellcheck,
  line numbers, default new-note folder, restore-last-note, index rebuild with
  progress, and an About section. Preferences stay on this machine.
- **Sync alpha**: a Loro CRDT per note, state-vector merge, and a shared-folder
  transport driven by **Settings → Sync → Sync now**. Merged Markdown is written
  back to disk; there are no conflict copies. No relay or E2EE yet.
- **Plugins, two tiers**: declarative (commands, templates, CSS) and WASM
  (a sandboxed module with no WASI, a 64 MiB memory ceiling and a fuel budget).
  A plugin is inert until its capabilities are granted for the Helio folder;
  adding a capability forces re-consent; every read and write is checked
  against the granted capabilities and lands in an audit log. Install the
  example from Settings → Plugins, then run its command from quick open.

Clicking a wiki link opens the note; if it does not exist yet, Helio creates it
at the path the link names. Attachments are recognised but not previewed.

Not built yet: tabs, split view, a properties UI, attachment preview,
import/export, the hosted relay and E2EE, real-time collaboration, the JS plugin
tier, and native mobile shells. Sync is experimental: deletion, rename and
attachments are not synchronised.

**Updates:** desktop builds use the signed Tauri updater; the Android preview
checks GitHub Releases and opens the signed APK for install. See
[`docs/UPDATES.md`](docs/UPDATES.md).

## Layout

```
crates/
  helio-core/       Rust core: scan, parse, index, search, watcher. Apache-2.0.
  helio-bench/      Note-folder generator, suite runner, gate. Apache-2.0.
apps/
  desktop/          Tauri 2 shell: TypeScript UI, CodeMirror 6. FSL-1.1-ALv2.
    src/            Frontend (Vite, no framework).
    src-tauri/      Commands, watcher bridge, icons.
docs/
  STRATEGY.md       Research, wedges, architecture, licensing, build order.
  BENCHMARKS.md     How the numbers are produced and what they do not prove.
  TECHNICAL_AUDIT.md       What exists, what is measured, what is missing.
  SYNC_SAFETY.md           Sync guarantees, known failures, required design.
  UPDATES.md               Platform update mechanisms and release pipeline.
  LICENSING.md             Free/Pro boundary and offline licence generation.
  PRODUCT_VISION.md        Identity, audience, philosophy, differentiation.
  COMPETITIVE_ANALYSIS.md  Dated comparison with the major products.
  PRODUCT_ROADMAP.md       P0–P4, with dependencies and release blockers.
  SECURITY_AND_PRIVACY.md  Threat model, plugin permissions, encryption design.
  COMMERCIAL_STRATEGY.md   Free/paid boundary, prices, unit economics.
  RELEASE_READINESS.md     Platform, testing, signing and go/no-go status.
  assets/           Screenshots.
prototype/
  macos-swiftui/    Pre-Tauri SwiftUI prototype, kept as a design reference.
```

The prototype is not part of the Cargo workspace and is not extended. Build it
explicitly with `cd prototype/macos-swiftui && swift build` if you want to see
the interaction model.

## Quick start

Requires Rust 1.96 (pinned by `rust-toolchain.toml`), Node 22, and — for the
desktop app — the platform toolchain Tauri needs (on macOS, Xcode command line
tools).

```sh
# Desktop app
cd apps/desktop
npm install
npm run tauri dev
```

First launch offers two ways in: **Create a sample Helio folder** (writes a linked
set of notes to `~/Documents/Helio`) or **Choose a Helio folder**, which accepts
any folder of Markdown — including an Obsidian vault. The last Helio folder
reopens on launch.

**Android preview:** the same app builds for Android as a development preview
(same webview UI and Rust core). Folder picking and the sync folder are
desktop-only for now; the sample Helio folder is the mobile starting point. See
[`docs/ANDROID.md`](docs/ANDROID.md). The long-term mobile plan remains a native
Kotlin/Compose shell over the shared core.

**Terminology:** Helio calls a folder of notes a **Helio folder**. Obsidian calls
the same thing a vault; the benchmark fixtures still use "vault" as a neutral
word for a directory of notes. Internally the core type is still `Vault` — that
rename is a separate, mechanical pass.

```sh
# Core on its own
cargo test --workspace           # parser, index, search, watcher, link graph
cargo run -p helio-core --example inspect -- ~/Notes
```

The desktop crate is excluded from the Cargo workspace: it has its own lockfile
and system dependencies, and `cargo test --workspace` should stay usable on a
headless Linux runner.

### Editor decision

`STRATEGY.md`'s editor section still says "macOS: native text", which was
written for the SwiftUI prototype. The locked decision is one Tauri app with a
TypeScript UI on all three desktops, so the editor is CodeMirror 6 everywhere.
The document model stays in the core; only the text widget is a web component.

`inspect` builds `.helio/index.sqlite` for any Helio folder and prints what it found.
Pass a query as a second argument to search:

```sh
cargo run -p helio-core --example inspect -- ~/Notes "meeting notes"
```

## Benchmarks

Generated vaults are never committed. Build them under `bench/vaults/`:

```sh
# 1k / 10k / 50k notes, fixed seed, plus adversarial notes
make gen-1k gen-10k gen-50k

# Everything, one process, human-readable
cargo run --release -p helio-bench -- suite --vault bench/vaults/50k --repeat 5

# The gate: exits non-zero if any threshold is missed
cargo run --release -p helio-bench -- gate --vault bench/vaults/50k --repeat 3

# Write → watcher → index → searchable, and the direct save path
cargo run --release -p helio-bench -- edit-latency --vault bench/vaults/50k
```

Every run reports stage timings (discover, parse, write, resolve), warm and
first-query search latency, index size, and peak RSS. `--json` writes the full
report for tracking over time.

Determinism is deliberate: the generator uses a fixed SplitMix64 stream, so
seed 42 produces byte-identical vaults today and in the future.

## Core design notes

- **The index is disposable.** Delete `.helio/` and the vault still opens. Never
  write proprietary syntax into `.md`.
- **Batched, resumable writes.** One transaction per 512 notes. A crash loses at
  most one batch; the next open reconciles by size + mtime and continues.
- **Block ids are content hashes.** `blake3(block text)`, first 8 hex chars, with
  a suffix only on duplicates inside one note. Editing one block cannot shift
  another block's anchor.
- **Renames keep identity.** A vanished path and a new path with the same
  content hash are the same note, so backlinks and block ids survive.
- **Ghost links are first-class.** `[[Missing]]` is stored unresolved and
  resolves the moment a note with that title (or alias, or path) appears.
- **Snippets are bounded.** FTS5's `snippet()` rescans the matched row; on a
  20 MB note that is 20 MB per hit. Notes above 16 KB return a stored preview
  instead. This is the one deliberate quality trade-off in search today; see
  `docs/BENCHMARKS.md`.

## Sync

Every note has a Loro CRDT holding its text. The state lives in
`.helio/sync/<hash>.loro` and is disposable in the same sense as the index: lose
it and the note re-initialises from the Markdown, without history. A per-vault
replica id distinguishes devices.

Settings → Sync lets you pick a shared folder (iCloud, Dropbox, a network drive)
and run **Sync now**. One pass reconciles local edits, pulls every other
replica's `state-<id>.json`, merges, writes the merged Markdown back, and
publishes this replica's snapshots. Full snapshots keep the alpha transport
simple and idempotent; delta vectors are already implemented at the per-note
level and are what the relay will use.

**Bootstrap rule:** a second device must sync before editing. Two replicas that
independently initialise from the same file have distinct operation histories,
and merging them would duplicate text. The first sync adopts the peer's
snapshots; edits made before that adoption are not merged.

Deletions and renames are not synchronised. Deleting a file locally is not
propagated (and no longer wipes peers); renaming changes the sync path, so the
old CRDT state is orphaned and the new path starts fresh. Attachment content is
not synchronised either. If a device edited a note before its first sync, the
merge refuses to overwrite it and reports an error rather than losing the edit.

## Plugins

A plugin is a directory in `.helio/plugins/<id>/` with a `plugin.json`:

```json
{
  "id": "com.example.daily-note",
  "name": "Daily note",
  "version": "1.0.0",
  "api": 1,
  "tier": "declarative",
  "capabilities": ["commands", "vault.write:Journal/*", "ui.style"],
  "commands": [{
    "id": "today",
    "title": "Daily note: open today",
    "folder": "Journal",
    "filename": "{{date}}",
    "template": "# {{date}}\n\n## Notes\n\n"
  }],
  "style": "plugin.css"
}
```

Templates expand `{{title}}`, `{{date}}`, `{{time}}` and `{{datetime}}`. The
declarative tier creates a note from a template and can add CSS; it runs no
code. That covers the workflows people install plugins for (daily notes,
templates) and works on every platform unchanged.

A WASM plugin is a `plugin.wasm` with `"tier": "wasm"`. It runs in wasmtime
with **no WASI**: there is no filesystem or socket to grant, only three host
imports, each checked on every call:

```wat
(import "helio" "log"        (func (param i32 i32)))
(import "helio" "read_note"  (func (param i32 i32 i32 i32) (result i32)))
(import "helio" "write_note" (func (param i32 i32 i32 i32) (result i32)))
```

The module must export `memory`, `alloc(len) -> ptr` and
`run(cmd_ptr, cmd_len) -> i32`. `read_note` requires `vault.read`; `write_note`
requires a matching `vault.write` glob. Stores are capped at 64 MiB of memory
and 30 million fuel units, so an infinite loop traps instead of hanging the
app. Writes go through a separate SQLite connection and are reconciled into the
session immediately after the call.

The model matters more than the tier: grants are per Helio folder and stored in
`.helio/plugins/grants.json`; a plugin whose manifest adds a capability becomes
"needs permission" and cannot run until granted again. Reads, writes and
denials are appended to `.helio/plugins/audit.log`. The JS tier will use the
same grants and audit path.

## Privacy and security

No account, no telemetry, no analytics, no background network traffic. Sync
writes only to a folder you choose; plugins are inert until you grant
capabilities for a Helio folder, and their checks and denials are audited. The
full policy is [`PRIVACY.md`](PRIVACY.md); report vulnerabilities privately per
[`SECURITY.md`](SECURITY.md).

## Licensing

- `crates/helio-core`, `crates/helio-bench` and the future plugin SDK:
  **Apache-2.0** (`LICENSE-APACHE`).
- The application (`apps/desktop`): **FSL-1.1-ALv2** (`LICENSE`), converting to
  Apache-2.0 two years after each release.
- The sync/publish/teams server: proprietary, not in this repository.
- The Helio name, logo and icon are reserved; forks rename.

[`LICENSING.md`](LICENSING.md) has the per-directory table and the contribution
terms.
