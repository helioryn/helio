# Competitive analysis

Prices and plan details were checked against vendor pages and dated price
trackers in November 2026. They change; confirm before quoting them. Capability
notes distinguish documented behaviour from our inference.

## The market in one table

| Product | Model | Free tier | Paid entry | Storage model | Standout | Structural weakness |
|---|---|---|---|---|---|---|
| **Obsidian** | Local Markdown + optional services | Full app, no account | Sync $4/user/mo annual ($5 monthly); Publish $8/site/mo annual; Commercial $50/user/yr optional | Local files | Plugin ecosystem, file ownership, breadth | Plugin security, large-vault performance, sync price/limits |
| **Notion** | Cloud workspace | Limited blocks for 2+ members, 512 MB | Plus $10/seat/mo annual ($12 monthly); Business $20 ($24) | Vendor cloud | Databases, collaboration, templates | Offline, lock-in, block limits, AI gated to Business |
| **Anytype** | Encrypted local-first objects | 100 MB remote storage | Plus $4/mo annual ($5), Pro $8 ($10), Ultra $16 ($20) | Encrypted P2P/backup | Privacy, typed objects, local-first | Smaller ecosystem, storage-metered, learning curve |
| **Logseq** | Local outliner / local DB (2.0 beta) | Full app, open source | Sync ~$5/mo via backing; free DIY | Files (OG) or local DB (2.0) | Outliner, block refs, open source | Mid-transition beta, mobile/sync alpha, bullets for prose |
| **Joplin** | Open-source Markdown + sync backends | Full app, open source | Cloud Basic €2.99/mo, Pro €5.99/mo, Teams €7.99/user/mo | Local + user-chosen sync | Open source, E2EE, web clipper, cheap sync | Plain UX, no live co-editing, no databases |
| **Capacities** | Cloud typed objects | Generous free tier | Pro $9.99/mo annual ($11.99 monthly) | Vendor cloud | Typed objects, daily notes, polish | Cloud-only, single-player, export flattens structure |
| **Tana** | Cloud outliner | 500 AI credits/mo | Outliner Plus $8/mo, Pro $14/mo | Vendor cloud | Supertags, live queries, AI/meetings | Cloud-only, learning curve, credit metering |
| **AFFiNE** | Local-first docs + whiteboard + DB | 10 GB cloud, 3 members | Pro $6.75/mo annual; Team $10/seat/mo | Local + cloud | Docs/whiteboard/database in one canvas | Breadth over depth; MCP/AI still maturing |

Obsidian: [pricing](https://obsidian.md/pricing), [Sync](https://obsidian.md/sync).
Notion: [pricing](https://www.notion.com/pricing). Anytype:
[pricing](https://anytype.io/pricing/). Logseq/Capacities/Tana: vendor pages as
reported in the dated comparisons below. Joplin: [plans](https://joplinapp.org/plans).
AFFiNE: [pricing](https://affine.pro/pricing?type=cloud).

## What users consistently value

- **Ownership and portability** — Markdown files, no account, works offline
  (Obsidian, Logseq, Joplin, Anytype). This is the strongest retention driver in
  the category.
- **Linking and backlinks** — the core reason people choose a "second brain" over
  a folder of documents.
- **Speed on a normal laptop** — users notice launch time and search latency more
  than feature checklists.
- **Templates and daily notes** — low-effort structure that makes the tool a habit.
- **Extensibility** — Obsidian's ecosystem is its moat, even though it is also its
  largest security liability.
- **A calm writing surface** — the products users keep are the ones that do not
  interrupt writing.

## What users consistently complain about

- **Large vaults slow down or crash.** Obsidian's documented failures include a
  5.5 s file read on a 3,632-note vault and an 11,000-note vault that crashed with
  a 4.4 GB renderer spike, triggered by structural notes rather than raw size
  ([forum instrumentation](https://forum.obsidian.md/t/slow-app-load-time-on-android-clearing-workspace-mobile-json-fixes-it/118220),
  [large-note report](https://forum.obsidian.md/t/improve-support-for-very-large-notes-markdown-files-greater-than-1-mb/114238)).
- **Plugin trust.** Obsidian states it cannot reliably restrict plugins to
  specific permissions ([plugin security](https://help.obsidian.md/plugin-security)).
  A CVSS 8.6 RCE in the Tasks plugin and a path-traversal in Local REST API were
  both reachable through ordinary content
  ([research](https://zeroquarry.com/research/obsidian-tasks-rce),
  [advisory](https://github.com/coddingtonbear/obsidian-local-rest-api/security/advisories/GHSA-62gx-5q78-wrvx)).
- **Sync cost and limits.** $4–8/month, 1–10 GB, 5–200 MB file caps, and no
  real-time cursor collaboration. Users route around it with iCloud/Syncthing and
  get conflicts.
- **Mobile is the junior product.** Slow starts, missing plugin parity, capture
  lag. Obsidian's Quick Capture launched iPhone-only.
- **Cloud lock-in and offline degradation** (Notion, Capacities, Tana). Export
  flattens structure or loses relationships.
- **Setup as a hobby.** Maintaining plugins, themes, sync, and folder conventions
  becomes a second job. The most common reason people quit is fatigue, not a
  missing feature.
- **AI that is either absent, cloud-only, or not source-linked.** Users want
  answers over their own notes, with citations, without uploading the vault.

## Where Helio can win

1. **Performance as a credible, measured claim.** 50k notes warm-open in 111 ms,
   search p95 17 ms, 60 MB RSS on this machine. Competitors rarely publish
   reproducible methodology; Helio does. This is the cleanest wedge because it is
   verifiable and hard to copy in JavaScript.
2. **Plugin capability security.** Obsidian cannot retrofit a permission model
   without breaking its ecosystem. Helio starts with one: declarative plugins,
   WASM isolation, per-compendium grants, re-consent, audit log. The developer
   experience is not yet good enough to exploit this — that is a solvable gap.
3. **Migration without loss.** Opening an Obsidian vault unchanged already works.
   Importing settings, attachments, and Notion/Evernote exports would lower the
   switching cost below Obsidian's ability to reciprocate.
4. **Sync that does not lose data.** CRDT merge plus explicit refusal on
   ambiguous state is a better story than "conflicted copy 2". But today's
   shared-folder transport is not yet that story; it must be finished or clearly
   labelled experimental.
5. **Local-first AI with citations.** The category is moving to AI, but most
   implementations are cloud-only or uncited. On-device embeddings plus
   keyword/graph retrieval, with every answer linked to notes, is a defensible
   privacy position. Do not build it before retrieval is reliable.
6. **A quiet, professional interface.** Most competitors are either crowded
   (Notion), idiosyncratic (Tana), or dated (Joplin). A dense, fast, keyboard-first
   desktop app is a real differentiator if executed with restraint.

## Where Helio is currently behind

- No tabs, split view, rename/move/delete, properties UI, task rendering, or
  attachment preview. These are table stakes for daily use.
- Search has no scoping, history, saved searches, or boolean UI.
- No import/export, no mobile capture, no collaboration, no publishing.
- Sync is alpha: no deletion/rename propagation, attachments, relay, or E2EE.
- Plugins have no SDK, registry, or third-party examples beyond one.
- Android is a webview preview; iOS does not exist.
- No Windows/Linux runtime verification, signing, notarization, or updater.
- No 100k-note benchmark, no editor-render benchmark, no fuzzing, no audit.

## Features users pay for (and whether Helio should)

| Paid capability | Evidence | Helio position |
|---|---|---|
| Hosted sync | Obsidian Sync, Joplin Cloud, Anytype storage | Yes, later; E2EE and self-host first |
| Version history | Sync tiers, Notion page history | Yes, as a paid retention feature |
| Publishing | Obsidian Publish, Notion sites | Yes, low-cost static export first |
| Team collaboration | Notion Business, Anytype Business, AFFiNE Team | Yes, only after single-user sync is solid |
| AI | Notion Business, Tana credits, AFFiNE add-on | Local free; hosted bring-your-own-key |
| Storage | Anytype, AFFiNE, Joplin | Meter only hosted storage; local unmetered |
| Support/priority | Obsidian, Joplin | Later; do not fake an SLA |

## Differentiation strategy

**Do not compete on breadth.** Notion and AFFiNE will always have more surface
area. Compete on the three things they cannot easily copy:

1. **Time-to-open and time-to-search on a real vault** — published, reproducible,
   regression-gated.
2. **A permission model for extensibility** — "install a plugin without trusting
   it with your disk" is a sentence no incumbent can say today.
3. **Exit rights** — open files, documented formats, one-click export, and a
   tested migration path from Obsidian.

Then earn the right to charge for services that have predictable marginal cost:
encrypted sync, version history, publishing. Never gate the editor, files, local
search, graph, or local plugins.

## Sources and dates

- Obsidian pricing and Sync limits: vendor pages, checked November 2026;
  third-party cross-checks dated 2026-11-01 to 2026-11-30.
- Notion plans and block limits: notion.com/pricing and help centre, November
  2026; block-limit changes reported 2026-11-25.
- Anytype tiers and storage: anytype.io/pricing and docs, checked 2026-11-01.
- Logseq and Tana: dated comparisons from Capacities (2026-11-19), dexi.net
  (2026-11-07), and pithlab (2026-11-08).
- Capacities: vendor comparison and third-party pricing pages, 2026-11.
- Joplin: joplinapp.org/plans, checked 2026-11-12 (EUR list prices).
- AFFiNE: affine.pro/pricing, checked 2026-11 (annual USD).
- Obsidian performance and plugin incidents: forum threads and advisories linked
  inline; originally researched for `STRATEGY.md`.

All competitor weaknesses above are documented or directly observable from
their published limits. None of this assumes Helio has solved them: the audit
lists our own gaps explicitly.
