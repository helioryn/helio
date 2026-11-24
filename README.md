# Helio

A local-first notebook that opens instantly at 50,000 notes.

Plain Markdown files in a folder you own, a Rust core that does the scanning,
parsing, indexing and searching, and — later — Tauri on desktop and native shells
on mobile. `docs/STRATEGY.md` is the research and the locked decisions; this
README is the state of the build.

## Status

**Phase 1: Rust core + benchmark harness. No UI yet.** This is the gate the
strategy puts before any interface work, and it passes on this machine:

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

- **Vault scan** — parallel discovery, hidden/tooling directories skipped,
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
- **Benchmark harness** — deterministic 1k/10k/50k vault generator plus
  adversarial notes, timed stages, and the gate above.

Not built yet: Tauri shell, editor, sync/CRDT, plugins, mobile.

## Layout

```
crates/
  helio-core/       Rust core: vault, parse, index, search. Apache-2.0.
  helio-bench/      Vault generator, suite runner, gate. Apache-2.0.
docs/
  STRATEGY.md       Research, wedges, architecture, licensing, build order.
  BENCHMARKS.md     How the numbers are produced and what they do not prove.
prototype/
  macos-swiftui/    Pre-Tauri SwiftUI prototype, kept as a design reference.
```

The prototype is not part of the Cargo workspace and is not extended. Build it
explicitly with `cd prototype/macos-swiftui && swift build` if you want to see
the interaction model.

## Quick start

Requires Rust 1.96 (pinned by `rust-toolchain.toml`).

```sh
cargo test                       # parser, index, search, link graph
cargo run -p helio-core --example inspect -- ~/Notes
```

`inspect` builds `.helio/index.sqlite` for any vault and prints what it found.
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

## Licensing

- `helio-core`, the plugin SDK and themes: **Apache-2.0** (`LICENSE-APACHE`).
- The application: **FSL-1.1-ALv2** (`LICENSE-FSL-1.1-ALv2.md`), converting to
  Apache-2.0 two years after each release.
- The sync/publish server: proprietary, not in this repository.
