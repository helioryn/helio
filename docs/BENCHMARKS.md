# Benchmarks and the gate

The strategy puts a gate before any UI work: **50,000 notes open in under
800 ms, search in under 50 ms p95, and memory under 150 MB.** This document
records how those numbers are produced, the current results, and the parts they
do not prove.

Everything below is reproducible from a clean checkout with one command per
stage. Generated vaults are not committed.

## Definitions

These matter more than the raw numbers, because "open" and "memory" are elastic.

| Metric | Definition |
|---|---|
| **Open (warm)** | A fresh process calls `Index::open` → `sync` → `note_list`. The index exists and matches the vault, so no note is re-parsed. This is the daily case: launch the app on a vault you already have. Includes walking and stat-ing every file. |
| **Open (first)** | Same call with `.helio/` deleted. Reported separately; never used for the gate. Also called "index full" below. |
| **Search p95** | 18 queries from the vault manifest (common words, rare words, phrases, prefix queries, a title). Each query runs once unwarmed, then 5 times; the per-query median is taken, and p95 is the 95th percentile across the 18 medians. Uses the same connection a UI would keep open. |
| **Search first** | The very first execution of a query after open, no warm-up. Reported per query because that is what a user feels on their first keystroke. |
| **Memory** | Peak RSS (`getrusage(RUSAGE_SELF).ru_maxrss`) of the warm-open process. Peak, not settled: a transient spike fails the gate. |
| **Incremental** | Append one line to one ordinary note, then `sync`. Dominated by re-walking the vault (69 ms of the 84 ms at 50k). |
| **Save** | `Index::save_note`: atomic write, reindex that one note, return. Measured around the whole call including a verifying search. |
| **External edit** | Write the file directly (as iCloud/git would), wait for the watcher batch, `sync_paths`, then search for the new token. Includes the 100 ms debounce. |

The gate runs each measurement in a **child process**, so an earlier stage's
allocations cannot inflate the memory number. `helio-bench gate` builds the
index once, then spawns `open` and `search` children and takes medians.

## The vaults

`helio-bench gen` writes a deterministic vault. Seed 42 always produces the same
bytes, so numbers stay comparable across months.

| Notes | Markdown on disk | Links | Blocks | Shape |
|---|---|---|---|---|
| 1,000 | 32.1 MB | 4,312 | 14,654 | + 29 MB adversarial |
| 10,000 | 46.9 MB | 43,222 | 143,797 | + 29 MB adversarial |
| 50,000 | 111.2 MB | 211,440 | 705,533 | + 29 MB adversarial |

Note sizes follow a long tail: median ~1.5 KB, 9% between 4 and 10 KB, 1% at
15–40 KB. 30% carry frontmatter; 15% contain lists, 4% code, 3% tables, 4%
embeds; links are Zipf-distributed so a small set of hub notes absorbs most
inbound links, and ~8% point at notes that do not exist. 2% use CRLF.

Adversarial notes are always generated, in addition to the N notes:

| Note | Size | Why |
|---|---|---|
| `100k-blocks.md` | 2.7 MB | 100,000 list items — block-table stress |
| `20mb-note.md` | 20 MiB | the memory-ceiling case |
| `5k-links.md` | 260 KB | 5,000 links from one note |
| `structural-50k-items.md` | 2.8 MB | 50,000 items **and** 5,000 links — the shape reported to crash Obsidian |
| `one-5mb-line.md` | 5 MiB | one line, no block boundaries |
| `unicode.md`, `crlf.md`, `empty.md`, deep 20-level folders | tiny | parser edges |

Plus 200 attachment stubs and an `.obsidian/` directory, to prove they are
ignored rather than slowing discovery down.

## Results

macOS 27.2, Apple silicon (arm64), 10 cores, Rust 1.96.1, release profile
(`lto = "thin"`, `codegen-units = 1`). APFS, warm OS page cache. Measured
2026-11-23.

| | 1k | 10k | 50k |
|---|---|---|---|
| Discover (walk + stat) | 2.4 ms | 14.5 ms | 69.5 ms |
| Parse all (no index) | 766 ms · 42 MB/s | 879 ms · 53 MB/s | 1,437 ms · 77 MB/s |
| **Index full** (first open) | 1.45 s | 2.25 s | **8.71 s** |
| — discover | 2.1 ms | 15.1 ms | 82.5 ms |
| — read + parse | 754 ms | 236 ms | 1,175 ms |
| — write (SQLite + FTS) | 608 ms | 1,836 ms | 7,006 ms |
| — resolve links | 79 ms | 154 ms | 427 ms |
| **Open warm** | **2.9 ms** | **22.9 ms** | **111.4 ms** |
| **Search p50 / p95** | 2.3 / 5.6 ms | 3.2 / 5.7 ms | 10.6 / 17.0 ms |
| Search first query | 3.2 ms | 5.6 ms | 17.0 ms |
| Incremental (1 note) | 3.3 ms | 18.0 ms | 84.0 ms |
| Index size | 69 MB | 101 MB | 258 MB |
| Peak RSS (warm open) | — | — | **60 MB** |
| Peak RSS (index build) | — | — | 303 MB |

The 10k "read + parse" row is lower than 1k because it runs after the standalone
parse-all stage and benefits from the page cache; treat the standalone
`parse all` row as the throughput number and the four sub-rows as where the
build's time goes.

Gate output on the 50k vault:

```
build  9077 ms · 257.6 MB db · 303187 links · peak RSS 303.4 MB (informational)
  open, 50000 notes, warm         111.2 ms   limit 800.0   PASS
  search p95                       16.8 ms   limit  50.0   PASS
  peak RSS, warm open              60.3 MB   limit 150.0   PASS
  open spread                     120.9 ms   (worst single open)
  search p95 spread                17.3 ms   (worst child process)
```

Each of the three gated metrics is measured in fresh child processes; the
reported search p95 is the median of the children and the spread is printed
next to it. A single run before this change produced 28.4 ms, which is why the
gate reports the spread rather than hiding it.

### Adversarial notes

Read + parse, one file at a time, in a process that has just indexed the vault:

| Note | Parse | Throughput | Blocks |
|---|---|---|---|
| `20mb-note.md` (20 MiB) | 733–763 ms | 26–27 MB/s | 229,954 |
| `100k-blocks.md` (2.7 MB) | 28 ms | 92 MB/s | 100,000 |
| `structural-50k-items.md` (2.8 MB) | 34 ms | 76 MB/s | 50,000 |
| `5k-links.md` (260 KB) | 4.2 ms | 59 MB/s | 5,000 |
| `one-5mb-line.md` (5 MiB) | 13.9 ms | 360 MB/s | 1 |

The 20 MB note costs ~750 ms to parse into 230k blocks. That is a *first-index*
cost, paid once and resumably; it does not affect open, search, or incremental
edits. Holding its parse result plus the write buffers is also why the build
process peaks at ~303 MB while a warm open sits at 60 MB.

## What these numbers do not prove

1. **One machine, one filesystem.** All figures are Apple silicon + APFS with a
   warm page cache. Windows/NTFS `stat` behaviour and Linux CI runners differ;
   the gate accepts `--multiplier` so CI can allow for noisy shared hardware.
2. **A synthetic vault.** Notes are generated prose with realistic structure,
   not a real user's vault. Real vaults have more attachments, more YAML
   variety, and messier Markdown. The generator is deliberately adversarial in
   *structure*, not in prose.
3. **Warm cache.** "Open warm" assumes the OS has the vault's metadata cached,
   which is true on second launch and after any recent use. A cold boot is
   slower; measuring that reliably needs root-level cache flushing, which the
   harness deliberately avoids.
4. **Index build memory exceeds the 150 MB ceiling.** ~303 MB is the price of
   indexing a 20 MB note in one piece today. The gate's 150 MB is about the
   running app, matching Obsidian's 150–400 MB idle figure. Streaming parse
   (bounded blocks per note) is the fix if build memory ever becomes the
   constraint; it is not needed for the gate.
5. **Snippet quality is traded for latency.** `snippet()` rescans the matched
   row, so a common word matching a 20 MB note cost seconds. Notes above 16 KB
   now return a stored 320-character preview rather than a match-centred
   excerpt. Small notes — the overwhelming majority — still highlight. Moving
   FTS to block granularity would give match-centred snippets everywhere and
   passage-level citations, at the cost of more rows; that is the planned
   follow-up, not a reason to loosen the gate.
6. **Search is single-connection, single-process.** No concurrency, no
   cancellation, no query planner tuning beyond FTS5 defaults. A UI needs the
   former; none of it changes the p95 materially at these sizes.

## Edit latency

The gate is about opening and searching; this is the loop a user lives in.

| Path | p50 | p95 | Notes |
|---|---|---|---|
| In-app save → searchable (50k) | **5.5 ms** | 15.2 ms | atomic write + fsync + one-note reindex + search |
| In-app save → searchable (1k) | 4.4 ms | 6.8 ms | |
| External edit → searchable (50k) | 110 ms | 122 ms | 100 ms is the watcher debounce; index work is ~4 ms |
| External edit → searchable (1k) | 110.6 ms | 120.2 ms | |

The watcher's debounce is configurable and dominates the external path by
design: coalescing an editor's multi-syscall save into one index pass is worth
100 ms. The direct save path does not wait for the watcher at all — the watcher
event that follows is a no-op because size, mtime and content hash already
match.

Both paths are exercised by `helio-bench edit-latency`, which also asserts that
each new token becomes searchable exactly once, so a pass cannot come from
stale data.

### Raw reports for this run

The JSON behind the tables above is committed, so the numbers can be checked
without regenerating 200 MB of fixtures:

- `docs/reports/1k-suite.json`, `10k-suite.json`, `50k-suite.json`
- `docs/reports/50k-gate.json`
- `docs/reports/50k-edit.json`

Each file includes the machine string, every per-query latency, every open run,
and the manifest that produced it.

## Reproducing

```sh
cargo build --release -p helio-bench

./target/release/helio-bench gen --out bench/vaults/50k --notes 50000 --seed 42
./target/release/helio-bench suite --vault bench/vaults/50k --repeat 5 \
  --json bench/out/50k-suite.json
./target/release/helio-bench gate --vault bench/vaults/50k --repeat 3 \
  --json bench/out/50k-gate.json
```

`gen --force` regenerates an existing vault from scratch. `suite` deletes and
rebuilds `.helio/`, so it always reports a real first-index time before the warm
opens.

On a shared CI runner, pass `--multiplier 2` to the gate and compare the JSON
over time rather than trusting a single run.

## Notes on the graph size

The 50k vault's manifest has 211k links, but the index reports ~303k: the
adversarial notes add ~90k links, most of them unresolved ghosts. That is
intentional — it keeps the resolver honest at a scale a normal vault would not
reach, and it is why the index is ~258 MB for 111 MB of Markdown. The blocks
table is larger still (1.07M rows) because one 20 MB file contributes 230k
blocks on its own.

The largest single write cost is one statement per block and link inside a
512-note transaction. Multi-row `INSERT` batches are the obvious next
optimisation if first-index time needs to come down; it does not affect the
gate.
