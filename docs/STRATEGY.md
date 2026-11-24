# Helio — strategy and architecture

What would it take to be better than Obsidian, rather than a cheaper copy of it?
This document is the answer: the weaknesses worth attacking, the architecture that
makes them attackable, and the order to build in.

Researched November 2026 from Obsidian's own documentation, their forum, security
advisories, and independent benchmarks (links inline).

---

## 1. What Obsidian is actually weak at

Not opinions — the failures are documented and repeated.

**Mobile is the oldest, loudest complaint.** A Pixel 9 with 3,632 notes took
**5.5 seconds just to read files** and ~9 seconds total with a sync plugin enabled
([forum instrumentation](https://forum.obsidian.md/t/slow-app-load-time-on-android-clearing-workspace-mobile-json-fixes-it/118220)).
Roughly **30% of desktop plugins have no mobile equivalent**
([Code Culture](https://codeculture.store/blogs/developer-culture/obsidian-mobile-problems-2025)).
Obsidian's own answer, Quick Capture, launched iPhone-only.

**Large vaults hit a memory wall.** An 11,000-note vault crashed on every launch;
the renderer climbed to **4.4 GB in three seconds** and died. The trigger was not
file size but *structure* — a handful of notes with tens of thousands of list
items and links
([forum](https://forum.obsidian.md/t/improve-support-for-very-large-notes-markdown-files-greater-than-1-mb/114238)).
Index caches get stuck, new notes stop appearing in search, and "Rebuild" sometimes
does nothing until force-quit.

**Plugins have no security boundary, by admission.** Obsidian's help page states it
"cannot reliably restrict plugins to specific permissions," so plugins inherit the
app's full access: **any file on disk, the network, and installing programs**
([plugin security](https://help.obsidian.md/plugin-security)). That is not
hypothetical: a CVSS 8.6 RCE in the Tasks plugin was reachable from ordinary
Markdown ([ZeroQuarry](https://zeroquarry.com/research/obsidian-tasks-rce)), and a
path-traversal bug in the Local REST API allowed arbitrary host file read/write
([advisory](https://github.com/coddingtonbear/obsidian-local-rest-api/security/advisories/GHSA-62gx-5q78-wrvx)).
Plugins are reviewed once, then updated without review.

**Sync is a tax and a support burden.** $4–5/month for 1 GB and a 5 MB file cap,
$8–10/month for Publish. Users who refuse it wire up iCloud or Syncthing and get
conflicts, lost notes, and 9-second starts. Shared vaults are **not** real-time:
"you will not see another collaborator's cursor."

**Setup is a hobby.** The most common reason people quit is not a missing feature —
it is that maintaining the vault became a second job.

**And the bar keeps moving:** Obsidian shipped Bases (native database views) in
2025, so table views are now table stakes, not a differentiator.

## 2. The thesis

> **Obsidian, with the brakes fixed.**
> Same plain files. Same reach. But it opens instantly at 50,000 notes, plugins
> can't read your SSH keys, sync is honest and cheap, and two people can edit the
> same note at the same time.

Every wedge below attacks one of the documented failures. Nothing here is a
"wouldn't it be nice" feature.

## 3. The six wedges, ranked by leverage

### W1 — Performance as a feature (highest leverage, lowest ambiguity)

Obsidian's ceiling comes from parsing and rendering everything in one JavaScript
process. Helio splits the work:

- **Rust core** for scanning, parsing, indexing, and link resolution.
- **Incremental, resumable indexing.** A crash mid-index resumes; never a blank
  window and a 4 GB spike.
- **Streaming render.** Only the viewport is laid out. A 40 MB note with 100k
  blocks costs the same as a paragraph, because blocks are windowed.
- **Hard memory ceiling**, enforced in CI: a 20 MB note must render under 150 MB.

Targets, measured on the benchmark harness, not vibes:

| Metric | Obsidian (reported) | Helio target |
|---|---|---|
| Cold start, 10k notes | 2–10 s | **< 400 ms** |
| Cold start, 50k notes | often crashes | **< 800 ms** |
| Search, 50k notes | seconds, index can stall | **< 50 ms p95** |
| Idle memory | 150–400 MB | **< 120 MB** |
| Installer | 80–200 MB | **< 15 MB** |
| 20 MB single note | OOM risk | **stable** |

### W2 — Mobile that isn't the junior sibling

The technical answer is **not** a webview on a phone. It is the Rust core compiled
for ARM, with native shells:

- **iOS/macOS:** SwiftUI, the same shell language you already ship.
- **Android:** Kotlin + Compose, likewise.
- **Windows/Linux:** Tauri 2.

One core, four shells, no Electron on mobile. That also fixes plugin parity:
plugins are **headless by default** and declare UI surfaces, so a plugin that works
on desktop either works on mobile or degrades to its command, instead of vanishing.

Plus **instant capture**: share sheet, lock-screen widget, and a "new note" that
writes before any vault index finishes loading. Obsidian took until 2026 to do this,
and only on iPhone.

### W3 — Capability-based plugins (the trust moat)

Obsidian cannot fix this without a rewrite, which is exactly why it is a wedge.

- **Manifest declares capabilities**: `vault.read`, `vault.write:<path>`,
  `net:api.example.com`, `ui.panel`, `commands`, `background`.
- **Per-vault, per-plugin grants**, revocable, with a visible audit log of what each
  plugin touched.
- **Untrusted code runs in WASM** (wasmtime) with host functions that check the
  capability on every call. Filesystem access is not "the app's access" — it is a
  token scoped to files the plugin was granted.
- **No silent updates.** A plugin update that adds a capability requires re-consent.
- **Signed, reproducible releases**, with a published revocation list.

This is the thing Obsidian's users are quietly worried about, and the thing a new
app can promise without an asterisk.

### W4 — Sync you don't have to apologize for

Files stay the source of truth, so iCloud/Dropbox/git still work. But the paid path
should be genuinely better, not a tax:

- **CRDT merge at block level** (Automerge or Loro in Rust), so two devices editing
  the same paragraph converge instead of producing `note (conflicted copy 2).md`.
- **End-to-end encryption**: X25519 per-vault key, per-device wrap; the relay stores
  ciphertext and cannot read notes.
- **Real-time collaboration** over the same relay — Obsidian's shared vaults are
  async-only.
- **Self-hosting** a first-class option, not an enterprise upsell.
- **Version history** measured in months, not 1 GB.

Pricing sketch: free for your own sync; **$3/month** hosted with 10 GB and 90-day
history; **$8/user** for teams with ACLs; **$99/year** self-host license. Undercut
Obsidian on price while beating it on capability.

### W5 — Local-first AI that cites its sources

Users want "ask my notes." They do not want their journal uploaded.

- **On-device embeddings** (ONNX/fastembed) stored in `sqlite-vec`, built
  incrementally alongside the text index.
- **Hybrid retrieval**: BM25 + vectors + link graph, re-ranked.
- **Answers cite notes and passages**, every time. No uncited synthesis.
- **No model vendor by default**; bring your own key if you want a hosted model, and
  a per-vault switch that says exactly what would leave the device.

### W6 — Interop as the acquisition funnel

The fastest way to win an Obsidian user is to open their vault unchanged.

- Read `.md` + YAML frontmatter + `[[wikilinks]]` + `![[embeds]]` natively.
- Import `.obsidian/` settings: hotkeys, themes (mapped), attachments, daily notes.
- Import tools for Notion, Evernote, Apple Notes, Bear.
- **Export everything** — Markdown, HTML, PDF, JSON graph — in one click.

Switching cost near zero is a feature Obsidian cannot reciprocate.

## 4. Architecture

```
┌──────────────────────────────────────────────────────────────┐
│ shells                                                       │
│  macOS · Windows · Linux   Tauri 2  (TypeScript UI)          │
│  iOS  SwiftUI    ·    Android  Compose        (phase 2)       │
└───────────────┬──────────────────────────┬───────────────────┘
                │  Tauri IPC               │  UniFFI
┌───────────────▼──────────────────────────▼───────────────────┐
│ helio-core  (Rust, no UI)                                    │
│  vault · watcher · parser · link graph · index · search      │
│  sync (CRDT) · plugins (wasm) · crypto                       │
└──────────────────────────────────────────────────────────────┘
```

**Why Tauri for all three desktops, and native only on mobile?**
Three native desktop UIs is not a solo-developer project. Tauri ships one
TypeScript UI to macOS, Windows, and Linux, with installers at 3–10 MB versus
80–200 MB for Electron and roughly half the idle memory on macOS
([benchmarks](https://betterstack.com/community/guides/scaling-nodejs/tauri-vs-electron-vs-deno-vs-electrobun)).
The macOS webview penalty is small for a text app; the cost of maintaining Swift,
WinUI, and GTK front-ends is not.

Mobile is different. Shipping a webview on a phone reproduces Obsidian's worst
complaint, so iOS and Android get native shells over the same Rust core through
UniFFI when we get there. The document model, index, and sync live in the core;
only the text widget is per-platform.

**Why UniFFI?** It generates Swift and Kotlin bindings from Rust, so the parser,
index, and sync logic exist once and are tested once. It is Mozilla's production
path and does not require writing FFI by hand.

### Storage

```
MyVault/
  note.md                ← the truth, plain Markdown
  Projects/plan.md
  .helio/
    index.sqlite         ← disposable: FTS5 + graph + vectors
    sync/                ← CRDT state, per-note, encrypted at rest if enabled
    plugins/             ← installed plugins + manifests
    cache/               ← thumbnails, previews
```

- Delete `.helio/` and the vault still opens; the index rebuilds.
- Never write proprietary syntax into `.md`.
- Attachments by relative path, with a configurable folder.

### Indexing pipeline

1. `notify` watcher → debounced batch of changed paths.
2. Parse with a Markdown AST (comrak or pulldown-cmark) **plus** tree-sitter for
   block boundaries and stable block IDs.
3. Write rows in one transaction: note metadata, headings, links, tags, frontmatter,
   FTS segments.
4. Embed changed chunks only (queue, rate-limited, resumable).
5. Resolve links incrementally; unresolved `[[links]]` are kept as ghost nodes for
   autocomplete and the graph.

**Block IDs** deserve emphasis. `note.md#^a1b2c3` (content hash + ordinal) gives
stable anchors for transclusion, CRDT merge, comments, and deep links — things
Obsidian approximates but does not guarantee.

### Sync

- CRDT per note (Automerge Rust has a C API and history; Loro is a strong
  alternative). Markdown is serialized on commit, so files remain portable.
- State-vector exchange, not full-file shipping.
- Relay: dumb, encrypted blob store + WebSocket fanout. No plaintext.
- Conflict UX: inline diff with accept/keep-both, never a mystery copy.
- File-sync coexistence: detect external edits and merge against the last known
  hash; if it cannot merge, produce a visible conflict note with both versions.

### Plugins

The ecosystem is a product surface, not an afterthought. Three plugin tiers, in
order of capability:

1. **Declarative** — JSON only: commands, keybindings, templates, CSS themes, panel
   layouts. No code, no permissions dialog, works on every platform including
   mobile.
2. **WASM** — logic compiled to a WebAssembly component, run by `wasmtime` in the
   core. The default for anything that reads or transforms notes. Fast, sandboxed,
   deterministic, and the same binary on all five platforms.
3. **JS/TS in a worker** — the compatibility tier for the Obsidian-shaped
   ecosystem. Runs in a dedicated worker with a capability-checked host API, no
   `require`, no `process`, no filesystem beyond its grants.

Host API, checked on **every** call:

```
vault.read · vault.write:<glob> · vault.watch · index.query
net:<host> · ui.panel · ui.command · statusbar · editor.decorate
timer · clipboard · secrets:<key> · settings
```

- **Per-vault, per-plugin grants**, surfaced before install and re-confirmed when
  an update adds a capability. No silent expansion.
- **Audit log**: what each plugin read, wrote, and fetched, visible to the user.
- **Registry**: signed releases, automated scanning, human review on capability
  changes, version revocation with a kill switch, and reproducible builds so the
  published artifact matches the source.
- **Stability promise**: `@helio/sdk` follows semver, deprecations announced one
  minor version ahead, and a compatibility test suite plugins can run in CI.
- **Built-in core workflows** — tasks, tables/database views, templates, calendar,
  daily notes, canvas — ship in the free app. Plugins are the escape hatch, not
  the entry fee; if a user has to install ten plugins to have a working system,
  the app has failed.

Paid plugins are allowed with an 85/15 split after payment fees; free plugins are
unlimited and never reviewed for price. The SDK is Apache-2.0 regardless of the
app's licence, because a restrictive SDK licence kills an ecosystem before it
starts.


### Editor

> **Superseded for desktop (Nov 2026):** the locked decision is one Tauri app
> with a TypeScript UI on macOS, Windows and Linux, so all three use CodeMirror 6.
> Native text now applies only to the future iOS shell.

- macOS/iOS: native text with attributed styling for v1; a CodeMirror-class live
  preview is a later upgrade if native can't match.
- Android: Compose text field with the same block model.
- Windows/Linux: CodeMirror 6 in Tauri.

The rule: **the document model is shared; the text widget is not.** That is what
makes four shells tractable for one developer.

## 5. Licensing and money, decided early

Paid feature tiers and GPL are incompatible in one direction: a GPL binary must
ship the features it contains, so any client-side gate can be rebuilt away by
anyone. If tiers are the model, the licence has to allow that gating.

**Recommendation: Functional Source License (FSL-1.1), converting to Apache-2.0
after two years.**

| | GPL-3.0 | FSL-1.1 | Closed source |
|---|---|---|---|
| Paid feature gates | ✗ legally broken | ✓ | ✓ |
| Code visible to contributors | ✓ | ✓ | ✗ |
| Community contributions | ✓ | ✓ | limited |
| Stops a commercial clone | ✓ (copyleft) | ✓ (no competing use) | ✓ |
| Becomes open source | already | after 2 years | never |
| Contributor goodwill | highest | good | lowest |

FSL is source-available, not OSI-open: anyone can read, modify, and use Helio
privately, but not ship a competing product. Two years later each release becomes
Apache-2.0 automatically. That preserves almost everything people like about open
source — auditability, contributions, no lock-in — while making the business
legal.

Everything else stays open:

- **`helio-core`** — Apache-2.0. The parser, index, and sync protocol are a public
  good; third parties can build on them.
- **Plugin SDK & themes** — Apache-2.0, deliberately, because an ecosystem dies
  behind a restrictive licence.
- **Sync/publish/teams server** — proprietary.
- **Trademark** — reserved; forks rename.

If you would rather keep the app GPL, the alternative is to sell only services
(sync, publish, teams, support) and give every feature away. That is Obsidian's
model, and it works — it just means tiers cannot exist.

### The tiers

The rule that keeps the ecosystem alive: **never gate the editor, files, search,
the graph, or plugin installation.** Gate what costs money to run, or what only a
small fraction of users need.

| | **Free** | **Pro — $4/mo or $39/yr** | **Team — $8/user/mo** |
|---|---|---|---|
| Notes, vaults, files | unlimited | unlimited | unlimited |
| Editor, preview, search, graph, backlinks | ✓ | ✓ | ✓ |
| Plugins, themes | ✓ | ✓ | ✓ |
| Import / export | ✓ | ✓ | ✓ |
| Sync across devices | own cloud only | **hosted, E2EE** | hosted |
| Version history | — | 12 months | unlimited |
| Publish a vault as a site | — | 1 site included | 5 sites |
| Real-time collaboration | — | 1 guest per vault | full |
| On-device AI search | ✓ (local) | ✓ | ✓ |
| Hosted AI / larger models | — | ✓ (or bring your own key) | ✓ |
| Shared vaults, roles, audit log | — | — | ✓ |
| Self-host sync server | free, up to 3 users | free, up to 3 users | $99/yr per server |

Two deliberate choices:

- **A lifetime "Founder" licence at $79.** Subscription fatigue is real, and
  early adopters who pay once become the first plugin authors and advocates.
- **Self-hosting is not an enterprise upsell.** Privacy-first users are the core
  audience; charging them for the privilege of not trusting you is backwards. Cap
  it at three users and charge only for teams.

### Plugin revenue

Free plugins are free forever, unlimited. Paid plugins are allowed, with Helio
taking 15% after payment fees — later, once the registry has volume. Do **not**
take a cut of donations or external licences.

### What makes money, in order of realism

1. **Hosted sync** — the thing users already pay Obsidian $4–5/month for.
2. **Publish** — $5/site undercuts Obsidian's $8–10.
3. **Team seats** — shared vaults, ACLs, audit.
4. **Hosted AI** — the only feature with real marginal cost; meter it.
5. **Services** — migration from Obsidian/Notion, custom plugins, support.

The free tier has to be good enough that recommending Helio doesn't feel like a
sales pitch, and the paid tier has to be obviously worth $39 a year. Sync and
history do that; a locked graph view does not.


## 6. Build order

**Weeks 1–2 — Core and benchmarks first.**
Rust workspace with vault scan, Markdown AST, FTS5, backlinks, and a benchmark
harness that generates 1k / 10k / 50k note vaults plus adversarial notes (100k
blocks, 20 MB, 5k links). CI fails on regressions. No UI yet.

**Weeks 3–6 — Tauri desktop.**
Rust commands, TypeScript UI, three-pane window, editor with live preview, quick
open, backlinks, graph canvas, command palette. macOS first, then Windows and
Linux builds in CI. Ship something you use daily.

**Weeks 7–9 — Sync alpha.**
CRDT layer, encrypted relay, conflict UI. Two machines editing one note without a
conflict copy. This is the proof point.

**Weeks 10–12 — Plugin host and SDK, deliberately early.**
The ecosystem needs lead time more than polish does. Ship the capability model,
WASM runtime, TypeScript SDK, three sample plugins, and a local registry. Publish
the API-stability promise before asking anyone to depend on it.

**Weeks 13–16 — Capture, import, public alpha.**
Obsidian vault importer, share-sheet capture on macOS, export, landing page, docs.

**Then:** iOS and Android native shells over the same core, hosted sync billing,
local AI, marketplace.

**Gate to continue past week 6:** 50k-note vault opens in under 800 ms, search under
50 ms, memory under 150 MB, and you would rather use Helio than Obsidian for a
week. If that gate fails, the thesis is wrong and the plan changes.

## 7. Risks, named

- **Solo-developer breadth.** Four shells is too much at once; the order above is
  deliberately one shell at a time.
- **Plugin cold start.** No ecosystem until there are users. Mitigation: ship the 20
  workflows people install plugins for (tasks, tables/Bases, templates, calendar)
  as **core features**, and make the plugin API the escape hatch, not the entry fee.
- **Sync is operations.** Servers go down at 2 a.m. Start with a managed relay
  (Cloudflare Workers + R2) rather than a VPS.
- **CRDT + Markdown fidelity.** Round-tripping must be tested adversarially
  (tables, embeds, frontmatter, line endings). This is the highest technical risk in
  the plan.
- **Mobile performance is a different beast.** The core must be benchmarked on
  device, not just desktops.

## 8. Positioning

Not "Obsidian killer." The line that tests well with this audience:

> **Your notes. Your files. No trust required.**
> Faster than what you use now, safe enough to install a plugin, and sync that
> doesn't cost more than your storage.

The comparison table that matters, on the landing page, is honest:

| | Obsidian | Helio |
|---|---|---|
| Plain Markdown files | ✅ | ✅ |
| Free for personal use | ✅ | ✅ |
| Source available | ❌ | ✅ FSL, Apache after 2 years |
| Plugin permissions | none (documented) | per-vault capabilities |
| Real-time collaboration | ❌ | ✅ |
| On-device search/AI | partial | ✅ |
| Mobile startup, 10k notes | seconds | target < 400 ms |
| Sync price | $4–5/mo | $3–4/mo, self-host free |

That table is the product brief.
