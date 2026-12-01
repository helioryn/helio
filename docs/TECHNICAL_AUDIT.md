# Technical audit

Date: 2026-11-30 · Branch: `docs/product-audit` · Baseline: `9210146`
Scope: every tracked file at that commit. This document records what is
implemented, measured, and missing. Planned work is never described as existing.

## 1. Repository facts

| | |
|---|---|
| Languages | Rust (core, bench, Tauri backend), TypeScript (shell), Kotlin/XML (generated Android project) |
| Hand-written source | 12,298 lines across `crates/`, `apps/desktop/src/`, `apps/desktop/src-tauri/src/` |
| Crates | `helio-core` (Apache-2.0), `helio-bench`, `helio-desktop` (FSL-1.1-ALv2, excluded from the workspace) |
| Tests | 76 passing (`cargo test --workspace`) |
| Lints | `cargo clippy --workspace --all-targets -- -D warnings` clean; `cargo fmt --check` clean |
| Dependency audit | `cargo audit`: 0 vulnerabilities, 19 warning-level advisories (`heapless` 0.7/0.8, `atomic-polyfill`) inside wasmtime/Loro internals |
| JS audit | `npm audit --omit=dev`: 0 |
| CI | fmt, clippy, tests on macOS + Linux, desktop `cargo check` + frontend build, 1k smoke suite, cargo-audit, nightly 50k gate |
| History | 29 commits, linear on `main`, no protected-branch workflow |

## 2. Architecture as built

```
Tauri shell (apps/desktop)
  TypeScript UI · CodeMirror 6 · no framework
  IPC: vault, notes, save, search, graph, plugins, sync, stats
        │
helio-core (Rust, no UI)
  vault discovery · pulldown-cmark parse · SQLite/FTS5 index
  link graph · watcher · plugins (declarative + wasmtime) · sync (Loro)
        │
SQLite .helio/index.sqlite · per-note Loro state .helio/sync/*.loro
```

The shell is deliberately thin. Backlinks, search, and graph are core queries,
not front-end scans. Plugin code never runs in the webview.

**One app, not one per platform.** Tauri 2 ships the same TypeScript UI to
macOS, Windows, and Linux. Mobile currently reuses that webview as a preview;
the recorded long-term plan is native Swift/Kotlin shells over the same core.

## 3. Implemented and verified

### Core

- **Compendium scan** — parallel stat/read, hidden and tooling directories
  skipped, 64 MiB per-file cap, deterministic sorted output, rename detection by
  content hash.
- **Markdown parse** — one pass over `pulldown-cmark`: YAML frontmatter, ATX/setext
  headings, wiki links and embeds, Markdown links, inline tags, block
  boundaries/ids, plain-text projection. A frontmatter line-number bug found in
  this audit is fixed with a regression test.
- **Index** — SQLite + FTS5 in `.helio/`, batched transactions, resumable after a
  crash, schema versioning that refuses to open a newer schema. The index is
  disposable: deleting `.helio/` loses no user data.
- **Search** — BM25 over title/headings/body, snippets, tag filters, phrase and
  prefix support, safe FTS query construction. No boolean operator UI, scoping,
  history, or saved searches yet.
- **Link graph** — resolved links, ghost nodes for missing targets, backlinks,
  outgoing links, local and whole-compendium graph views.
- **Watcher** — debounced external-change batches (iCloud, git, another editor),
  with `.helio/` writes filtered out. Watch failures are reported, not fatal.
- **Save path** — atomic temp-file + rename write outside the watched tree, then
  a one-note reindex before returning. In-app save is searchable in ~5 ms at 50k
  notes.
- **Benchmark harness** — deterministic 1k/10k/50k generator with adversarial
  notes, stage timings, child-process gate, JSON reports.

### Desktop shell

- Three panes: folder tree with counts, editor, and a rail with backlinks,
  outgoing links, and live compendium stats.
- CodeMirror 6 with in-place live preview (syntax hidden outside the cursor line),
  a raw-preview toggle, wiki-link following/creation, and autosave.
- Search with highlighted snippets; quick open; keyboard shortcuts for search,
  new note, new folder, settings.
- Settings: theme, font, size, measure, autosave delay, spellcheck, line numbers,
  default folder, restore-last-note, index rebuild with progress, About.
- Graph panel: local and whole-compendium views.
- Sync alpha: per-note Loro CRDT, state-vector merge, shared-folder transport,
  save-before-sync, and explicit refusals instead of silent overwrites.
- Plugins: declarative commands/templates/CSS and a WASM tier (no WASI, 64 MiB
  memory ceiling, fuel budget) with per-compendium capability grants,
  re-consent on new capabilities, and an audit log.

### Android

- Generated Tauri Android project; arm64 debug and signed release APKs build.
- Same webview UI with a drawer for narrow screens; sample compendium creation,
  editing, autosave, and restart verified on an arm64 Android 16 emulator.
- Release APK ~38 MB, start ~390 ms on the emulator. No Play Store listing, no
  SAF folder import, no sync-folder picker, and a local preview signing key.

## 4. Measured performance

macOS 27.2, Apple silicon, 10 cores, Rust 1.96.1, release profile. Full method and
caveats in [`BENCHMARKS.md`](BENCHMARKS.md).

| 50,000 notes, 111 MB | Result | Gate |
|---|---|---|
| Open, warm index | 111 ms | < 800 ms · PASS |
| Search p95 | 17 ms | < 50 ms · PASS |
| Peak RSS, warm open | 60 MB | < 150 MB · PASS |
| First index build | 8.7 s | not gated |
| Incremental external edit → searchable | ~84 ms + 100 ms debounce | not gated |
| In-app save → searchable | ~5.5 ms p50 | not gated |
| Index size | 258 MB | not gated |
| Peak RSS, index build | 303 MB | informational |

Adversarial inputs are covered: a 20 MiB note parses in ~750 ms, 100k-block and
50k-item notes in ~30 ms, a 5 MiB single line in ~14 ms, CRLF and Unicode notes,
and a 20-level folder tree.

**What these numbers do not prove:** they are one machine, warm page cache, core
library calls — not window paint, editor rendering, or memory inside the webview.
No Windows or Linux numbers exist. No 100k-note run exists. Editing a 20 MiB note
in CodeMirror has not been profiled.

## 5. Security posture

Implemented:

- Path confinement for every vault and plugin path: traversal, absolute paths,
  Windows drive prefixes, hidden/`.helio` paths, and symlink escapes are refused.
- Plugin reads/writes limited to granted, watched notes; audited.
- Plugin CSS sanitizer rejects `@import`, `url()`, scriptable constructs, and
  escape sequences, so a style grant cannot exfiltrate.
- Content-Security-Policy on the webview restricting scripts, objects, frames,
  forms, and connections.
- No telemetry, analytics, accounts, or network calls in the app.
- Secret scanning, push protection, private vulnerability reporting, Dependabot,
  and a cargo-audit CI job on the public repository.
- Sync imports sanitize peer paths, skip hidden/escaping paths, cap bundles at
  128 MB, and skip symlinked notes.

Gaps:

- CSP still allows `'unsafe-inline'` for scripts and styles (theme bootstrap,
  CodeMirror, injected plugin CSS). No untrusted HTML sink was found, but this is
  weaker than a nonce-based policy.
- WASM plugins are resource-limited but not formally verified; the host ABI is
  young.
- No third-party audit or fuzzing. The parser is tested adversarially, not
  exhaustively.
- SQLite is unencrypted at rest (as are the Markdown files). That is consistent
  with local-first plain files but must be stated, not implied.
- The Android preview uses a local signing key and is not a distributable build.
- No auto-update mechanism, so there is no signed-update attack surface yet —
  and no way to ship a security fix either.

## 6. Data integrity and sync

- Atomic writes, disposable index, schema-version refusal, and content-hash
  rename detection are implemented.
- Loro CRDT per note with state-vector export/import and merge. Local file
  deletions are not propagated; renames orphan the old path; attachments are not
  synced.
- A fresh replica refuses to overwrite local content that is absent from sync
  state. Sync saves the open editor first. A peer bundle is size-capped and
  path-sanitized.
- No relay, no end-to-end encryption, no authentication, no version history, no
  recovery UI, no backup/restore command. "Sync" today means a shared folder.
- No crash-recovery test that kills the process mid-write; atomic rename makes
  it unlikely but unproven.

## 7. Architectural assessment

**Sound and worth keeping**

- Rust core with no UI dependency: the reason the performance numbers and the
  future mobile shells are credible.
- Disposable SQLite index: recovery is "delete and rebuild", which removes a
  whole class of corruption bugs.
- Plain Markdown as truth: portability, import, and user trust.
- Capability-scoped plugins: a real differentiator Obsidian cannot retrofit.
- Thin shell: the UI can be replaced without touching the core.

**Questionable or incomplete**

- **Tauri desktop crate outside the workspace.** It keeps headless CI simple but
  means the shell's Rust is not covered by workspace tests or clippy in CI. It is
  checked only with `cargo check` on one runner. This is a coverage gap, not a
  design flaw; the workspace split should stay, the CI coverage should grow.
- **No document model in the core for editing.** The shell owns CodeMirror state
  and sends whole files. That is fine for a single-window editor; it will not
  support block references, collaborative cursors, or reliable undo across
  views. Loro already stores per-note state, but the editor does not edit through
  it.
- **Sync is a folder transport, not a product.** No identity, pairing, relay,
  queue, retry, or conflict UI. It is honest groundwork, not the wedge promised
  in `STRATEGY.md`.
- **Plugin host ABI is ad hoc.** No SDK crate, no version negotiation, no test
  harness for third-party authors. The security model is ahead of the developer
  experience.
- **Frontend is one 1,600-line `main.ts`.** It is readable and dependency-light,
  but it is now the largest single file and the main merge-conflict surface.

**Do not build yet**

- A marketplace, hosted relay, team permissions, or AI chat. Each needs identity,
  billing, and operational maturity the project does not have.
- A second editor (WYSIWYG) or a block database. Markdown fidelity is the moat;
  a rich-text model would fork the truth.
- Native mobile shells before sync is reliable. A second shell multiplies every
  sync bug.
- Kanban/calendar/goals. These are separate products; they would dilute the
  knowledge-workspace focus.

## 8. Technical debt register

| Debt | Impact | Effort |
|---|---|---|
| No tab or split view | Single-note workflow; blocks daily power use | M |
| No rename/move/delete UI | Users must leave the app for basic file management | S–M |
| No properties/frontmatter UI | Metadata is editable only as raw text | M |
| No task-list rendering or interaction | Markdown tasks are plain text | S |
| No attachment preview or embed rendering | Images/PDFs are links only | M |
| Search lacks scoping, history, saved searches, boolean UI | Search is fast but shallow | M |
| No import/export | Switching cost stays high | M–L |
| Frontend monolith | Maintenance and testability | M |
| No frontend tests | UI regressions are caught by hand | M |
| Sync lacks deletion/rename/attachments/E2EE | Not a dependable multi-device product | L |
| No updater or signed installers | No safe patch path for users | M |
| Android is a preview | Not a real mobile product | L |
| Plugin SDK/docs thin | No ecosystem can form | M |

## 9. Platform readiness

| Platform | State | Blocking gaps |
|---|---|---|
| macOS | Runs, CSP, local builds | Signing/notarization, updater, installer |
| Windows | Builds in principle, untested | No CI, no manual verification, no signing |
| Linux | CI `cargo check` only | No package, no runtime verification |
| Android | Signed preview APK, arm64 | SAF import, sync folder, Play signing, tablet QA |
| iOS | Not started | Everything |

## 10. Highest-leverage conclusions

1. **The foundation is real.** The performance gate, path safety, and plugin
   isolation are not demos; they are the parts competitors cannot copy cheaply.
2. **The product is not yet a daily driver.** Missing rename/move/delete, tabs,
   properties, and attachments are not polish — they are why a user would bounce.
3. **Sync is the largest credibility risk.** A knowledge app that advertises
   sync and cannot propagate deletion or rename will lose data in normal use.
   Either finish it or label it experimental in the UI, not only in the README.
4. **The next milestone should be "trustworthy single-user desktop", not more
   surface area.** Reliability and core UX before AI, collaboration, or a store.
5. **Do not claim zero bugs or production security.** State the tested surface
   and the untested one.

See [`PRODUCT_ROADMAP.md`](PRODUCT_ROADMAP.md) for the ordered plan.
