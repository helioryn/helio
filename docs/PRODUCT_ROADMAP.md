# Product roadmap

Ordered by risk, not by excitement. Complexity is S (<1 week), M (1–4 weeks),
L (1–3 months) for one experienced engineer, including tests and docs. "Blocking"
means blocking a public 1.0 desktop release, not the current alpha.

## P0 — Correctness and data safety (do first)

| Item | Complexity | Depends on | User benefit | Blocking |
|---|---|---|---|---|
| Rename, move, and delete notes/folders in-app, with confirmation and undo where feasible | M | Core path APIs, watcher | Basic file management without leaving Helio; prevents orphaned links | Yes |
| Fix sync deletion and rename propagation | L | Loro doc lifecycle, tombstones, path mapping | Prevents resurrected notes and duplicate CRDT state; makes sync usable | Yes |
| Sync conflict/status UI and recovery path | M | Sync reporting, per-note state | Users can see what merged, what was refused, and how to recover | Yes |
| Crash-safety tests for save/index/sync (kill -9 mid-write) | M | Test harness | Proves atomic writes and resumable index, not just claims them | Yes |
| Backup/restore and "export Helio folder" command | S–M | None | A safety net before sync or migration; exit rights | Yes |
| Sync UI labelled experimental until P0 sync lands | S | None | Honest expectations; avoids data loss in normal use | Yes |
| Stronger CSP: nonces or hashes for scripts/styles; remove `unsafe-inline` where possible | M | Frontend bootstrap refactor | Reduces XSS impact inside the webview | No (1.0 hardening) |
| Frontend error boundary and global failure surface | S | None | A crash in one panel does not blank the app | No |
| Path/fuzz tests for parser and importer | M | Test harness | Confident handling of hostile Markdown and paths | No |

**Exit criterion:** a user can create, rename, move, delete, sync across two
devices, and recover a backup without leaving the app or risking silent loss.

## P1 — Core product excellence

| Item | Complexity | Depends on | User benefit | Blocking |
|---|---|---|---|---|
| Tabs and split view with restored session | M | Document model | Working across several notes is the norm, not the exception | Yes |
| Properties/frontmatter editor with validation and type-aware display | M | Parse metadata, UI | Structured notes without raw YAML; enables views later | Yes |
| Task-list checkbox interaction and rendering | S | Editor decorations | Notes become usable checklists | No |
| Attachment preview/render (images, PDFs, audio) and drag-drop insert | M | Vault asset handling, CSP | Notes stop being text-only; real research use | Yes |
| Search upgrades: folder/tag scoping, history, saved searches, boolean help | M | FTS query builder | Fast search becomes a retrieval tool | Yes |
| Command palette: every action, discoverable shortcuts, recent commands | S–M | Command registry | Keyboard-first workflow becomes real | No |
| Editor polish: table editing, paste-as-Markdown, link autocomplete, reliable undo across saves | M–L | CodeMirror extensions | Writing quality and trust | Yes |
| Onboarding: open existing vault, import, sample, keyboard tour | S–M | Import/export | Reduces first-run abandonment | Yes |
| Accessibility pass: focus order, labels, contrast, reduced motion, screen-reader check | M | UI audit | Usable by more people; catches structural UI debt | Yes |
| Visual consistency pass with real screenshots at 3 window sizes and mobile | M | Design tokens | Cohesive, professional feel | Yes |
| Frontend modularisation and component tests | M | None | Maintainability; fewer UI regressions | No |
| Windows and Linux runtime verification in CI/manual matrix | M | CI runners | Credible cross-platform claim | Yes |
| Signed in-app updates (signed manifest, staged rollout, manual fallback) | M | Platform signing, release pipeline | Security fixes and improvements without reinstalling | Yes |
| Exercise the update path end to end on macOS, Windows, Linux AppImage and Android | M | A published release, platform signing | Proves updates install and restart, not just check | Yes |

**Exit criterion:** a reviewer can use Helio for a week without opening another
editor for routine work.

## P2 — Differentiation

| Item | Complexity | Depends on | User benefit | Blocking |
|---|---|---|---|---|
| Import from Obsidian (settings, attachments, daily-note config), Notion, Evernote, Apple Notes | L | Import pipeline, fixtures | Removes switching cost; acquisition funnel | No |
| Export to Markdown/HTML/PDF/JSON graph with verification | M | Render pipeline | Exit rights; trust | No |
| Block-level references and transclusion | L | Stable block IDs, editor model | Deep linking and reuse; a real PKM feature | No |
| Saved views / smart collections over frontmatter | L | Properties, query layer | Structure without a database schema | No |
| Local semantic search (on-device embeddings, sqlite-vec) | L | Stable chunking, index versioning | "Find by meaning" offline | No |
| Source-linked Q&A over notes (local model / BYO key) | L | Retrieval, citations UI | Useful AI without uploading the vault | No |
| Plugin SDK crate, docs, test harness, 3 first-party examples | M–L | Stable host ABI | An ecosystem can actually start | No |
| WASM plugin signing and revocation list | M | Plugin registry design | Safe distribution beyond manual install | No |
| Publish/static export | M | Export | Personal sites and documentation from notes | No |

**Exit criterion:** at least one capability a reviewer would switch for, not just
parity.

## P3 — Ecosystem and platform expansion

| Item | Complexity | Depends on | User benefit | Blocking |
|---|---|---|---|---|
| Plugin registry (curated first, not a marketplace) | M–L | SDK, signing, review process | Discoverability without a trust free-for-all | No |
| Native Android shell (Kotlin/Compose) over the core via UniFFI | L | Stable core API, sync | Real mobile performance and capture | No |
| iOS shell (SwiftUI) | L | Android learnings, UniFFI | Platform coverage | No |
| Share-sheet and widget capture | M | Mobile shells | Capture before the app finishes loading | No |
| Self-hosted sync relay docs and packaging | L | Sync protocol, E2EE | Privacy-constrained users and teams | No |
| Real-time collaboration over the relay | L | Relay, auth, presence | Shared editing without conflict copies | No |

**Exit criterion:** a second platform feels like the same product, not a port.

## P4 — Commercial services

| Item | Complexity | Depends on | User benefit | Blocking |
|---|---|---|---|---|
| Hosted encrypted sync with billing | L | Relay, E2EE, auth, ops | Convenience without losing ownership | No |
| Version history retention tiers | M–L | Sync storage format | Recovery and audit over months | No |
| Team workspaces, roles, shared compendia | L | Auth, ACLs, relay | Small-team collaboration | No |
| Hosted AI (BYO key first, metered later) | M–L | Retrieval, cost controls | AI without local GPU | No |
| Publishing/hosting | M | Export pipeline | Public knowledge bases | No |
| Support and migration services | S | Docs, processes | Revenue with near-zero infra cost | No |

**Do not start P4 until:** P0 is complete, sync has run for real users for at
least a quarter without data loss, and unit economics are modelled from measured
storage/bandwidth, not guesses.

## Suggested sequence

1. **Reliability release (P0):** file operations, sync deletion/rename, backup,
   honest labelling. No new surface area.
2. **Daily-driver release (P1):** tabs/splits, properties, attachments, search
   depth, accessibility, cross-platform verification.
3. **Switch release (P2):** import/export, block references, local semantic
   retrieval, plugin SDK.
4. **Platform release (P3):** native mobile capture, registry, self-host relay.
5. **Services (P4):** only with validated demand and measured costs.

Each stage ends with a written report: what changed, tests run, residual risks,
and a stop for review.
