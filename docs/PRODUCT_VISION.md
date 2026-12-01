# Product vision

## Identity

Helio is a local-first knowledge workspace for people who intend to keep their
notes for decades. It is a folder of Markdown files on your disk, a fast native
core, and an interface built for reading, writing, and connecting ideas — not for
capturing attention or selling storage.

It is not "Obsidian but cheaper", and it is not a project-management suite. The
promise is narrower and harder: **the speed of a native application, the
durability of plain files, and the trust of a security model you can inspect.**

## Audience

**Primary — the deliberate knowledge worker.** Researchers, writers, engineers,
analysts, students, and consultants with 2,000–100,000 notes. They have already
tried a notes app, often several. They care about owning the files, working
offline, and finding things years later. They are willing to learn a tool but not
to maintain a second job.

**Secondary — the privacy-constrained professional.** Clinicians, lawyers,
journalists, security staff, and public-sector workers who cannot put client
material in a US-hosted SaaS. They need local storage, auditable behaviour, and a
credible answer to "where does this data go?"

**Tertiary — the team with a shared body of knowledge.** Small research groups,
studios, and consultancies that want a shared workspace without migrating their
thinking into a proprietary block database.

**Explicit non-audience:** users who want an all-in-one operating system for
their company, a task manager with a notes tab, or a chatbot that writes for
them. Serving those users would compromise the focus.

## Core philosophy

1. **Your files are the product.** Markdown in a folder you choose. No import
   step, no export hostage, no proprietary block store. If Helio disappears, the
   notes still open in any editor. Every feature must survive that test.
2. **Local is the default, not the fallback.** Reading, writing, searching,
   linking, graphing, and plugins work with the network off. Cloud services are
   additive and optional.
3. **Speed is a feature, not a benchmark.** Opening a large compendium, searching,
   and switching notes should feel instantaneous. Performance regressions are
   product regressions and are gated in CI.
4. **Trust is earned by constraint.** Plugins declare capabilities; the app
   enforces them. No telemetry. No account required. Security claims are limited
   to what has been tested.
5. **Structure without a schema tax.** Links, tags, frontmatter, and saved views
   should be available when wanted and invisible when not. The user should never
   have to design a database before writing a sentence.
6. **The interface disappears.** One clear workspace, predictable keyboard
   behaviour, no dashboard, no gamification, no decorative animation.

## Differentiation

| Wedge | Why it matters | What Helio does |
|---|---|---|
| **Performance at scale** | Large vaults make competitors slow or crash | Rust core, incremental resumable index, measured 50k-note gate |
| **Plugin safety** | Community plugins currently run with full app access | Declarative + WASM plugins, per-compendium capabilities, audit log |
| **File fidelity** | Users fear lock-in and lost formatting | Plain Markdown, frontmatter, wiki links, atomic writes |
| **Honest sync** | Sync is where notes are lost | CRDT merge, explicit refusals, no silent overwrite (still alpha) |
| **Local-first AI** | Users want "ask my notes" without uploading their journal | Planned: local embeddings and source-linked answers |
| **Interop** | Switching cost is the biggest barrier | Open any Markdown folder; import/export planned |

The moat is not a feature list. It is the combination of a native-speed core, a
capability security model, and file-level portability — three things that are
expensive for an Electron app with an unrestricted plugin API to retrofit.

## Product experience

The intended feel is a professional writing tool: quiet, dense but breathable,
keyboard-first, consistent. Three stable regions — navigation, document, context —
with panels that overlay rather than rearrange the workspace. One command
surface. One settings surface. Empty states that explain the next action. Errors
that say what failed and what was preserved.

The editor is Markdown, with in-place preview for readability and a raw mode for
control. It must never silently rewrite a user's syntax or reorder their file.
Undo, save, and external-change handling are treated as correctness features.

## Long-term vision

Helio becomes the dependable local hub for a person's knowledge:

- A desktop app that is fast enough to leave open all day.
- A mobile capture surface that writes before it syncs.
- A sync service that is end-to-end encrypted by design and self-hostable.
- A plugin ecosystem where installing a plugin does not mean trusting it with
  your whole disk.
- A retrieval layer — keyword, graph, and local semantic — that cites its
  sources.
- A commercial business funded by optional services, never by gating the user's
  own files.

Success is not the largest feature count. It is a user who trusts Helio with
their thinking, recommends it without caveats, and can leave with their files
intact at any time.
