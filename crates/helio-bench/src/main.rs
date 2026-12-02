mod edit;
mod metrics;
mod rng;
mod vaultgen;

use clap::{Parser, Subcommand};
use helio_core::{Index, IndexOptions, SearchQuery, SyncStats, Vault};
use metrics::{machine, median, ms, peak_rss_mb, percentile};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;
use std::time::Instant;
use vaultgen::{GenOptions, Manifest};

const GATE_OPEN_MS: f64 = 800.0;
const GATE_SEARCH_P95_MS: f64 = 50.0;
const GATE_RSS_MB: f64 = 150.0;

#[derive(Parser)]
#[command(
    name = "helio-bench",
    about = "Deterministic vault generator, benchmark harness and gate for helio-core"
)]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Generate a deterministic vault of N notes, plus adversarial notes.
    Gen {
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value_t = 1_000)]
        notes: usize,
        #[arg(long, default_value_t = 42)]
        seed: u64,
        /// Skip the adversarial notes (100k blocks, 20 MB, 5k links, ...).
        #[arg(long)]
        no_adversarial: bool,
        /// Delete and regenerate an existing vault.
        #[arg(long)]
        force: bool,
    },
    /// Build the index from scratch (delete .helio first). JSON on stdout.
    Index {
        #[arg(long)]
        vault: PathBuf,
    },
    /// Open an already-built index and report timings. JSON on stdout.
    Open {
        #[arg(long)]
        vault: PathBuf,
        #[arg(long, default_value_t = 5)]
        repeat: usize,
    },
    /// Run the manifest's query set. JSON on stdout.
    Search {
        #[arg(long)]
        vault: PathBuf,
        #[arg(long, default_value_t = 5)]
        repeat: usize,
    },
    /// Measure write → watcher → index → searchable, and the direct save path.
    EditLatency {
        #[arg(long)]
        vault: PathBuf,
        #[arg(long, default_value_t = 20)]
        rounds: usize,
        #[arg(long, default_value_t = 100)]
        debounce_ms: u64,
        #[arg(long)]
        json: Option<PathBuf>,
    },
    /// Everything, in one process, as a human-readable table.
    Suite {
        #[arg(long)]
        vault: PathBuf,
        #[arg(long, default_value_t = 5)]
        repeat: usize,
        #[arg(long)]
        json: Option<PathBuf>,
    },
    /// The strategy gate: 50k open < 800 ms, search p95 < 50 ms, RSS < 150 MB.
    Gate {
        #[arg(long)]
        vault: PathBuf,
        #[arg(long, default_value_t = 5)]
        repeat: usize,
        /// Relax every limit (CI runners are noisy; 2.0 is the usual multiplier).
        #[arg(long, default_value_t = 1.0)]
        multiplier: f64,
        #[arg(long)]
        json: Option<PathBuf>,
    },
}

fn main() {
    let cli = Cli::parse();
    if let Err(e) = run(cli) {
        eprintln!("helio-bench: {e}");
        std::process::exit(2);
    }
}

fn run(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    match cli.command {
        Cmd::Gen {
            out,
            notes,
            seed,
            no_adversarial,
            force,
        } => cmd_gen(&out, notes, seed, !no_adversarial, force),
        Cmd::Index { vault } => cmd_index(&vault),
        Cmd::Open { vault, repeat } => cmd_open(&vault, repeat),
        Cmd::Search { vault, repeat } => cmd_search(&vault, repeat),
        Cmd::EditLatency {
            vault,
            rounds,
            debounce_ms,
            json,
        } => cmd_edit_latency(&vault, rounds, debounce_ms, json.as_deref()),
        Cmd::Suite {
            vault,
            repeat,
            json,
        } => cmd_suite(&vault, repeat, json.as_deref()),
        Cmd::Gate {
            vault,
            repeat,
            multiplier,
            json,
        } => cmd_gate(&vault, repeat, multiplier, json.as_deref()),
    }
}

fn cmd_gen(
    out: &Path,
    notes: usize,
    seed: u64,
    adversarial: bool,
    force: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let options = GenOptions {
        out: out.to_path_buf(),
        notes,
        seed,
        adversarial,
        force,
    };
    let m = vaultgen::generate(&options)?;
    println!(
        "generated {} notes ({} files, {:.1} MB, {} links, {} blocks) in {:.0} ms",
        m.notes,
        m.files,
        m.bytes as f64 / (1024.0 * 1024.0),
        m.links,
        m.blocks,
        m.generated_ms
    );
    if !m.adversarial.is_empty() {
        println!("adversarial notes:");
        for a in &m.adversarial {
            println!("  {:40} {:>10} bytes  {}", a.path, a.bytes, a.shape);
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StageTimings {
    discover_ms: f64,
    parse_ms: f64,
    write_ms: f64,
    resolve_ms: f64,
}

impl From<&SyncStats> for StageTimings {
    fn from(s: &SyncStats) -> Self {
        Self {
            discover_ms: s.timings.discover_ms,
            parse_ms: s.timings.parse_ms,
            write_ms: s.timings.write_ms,
            resolve_ms: s.timings.resolve_ms,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct OpenReport {
    open_ms: f64,
    note_list_ms: f64,
    notes: u64,
    notes_parsed: u64,
    notes_unchanged: u64,
    notes_renamed: u64,
    notes_deleted: u64,
    bytes_read: u64,
    errors: u64,
    timings: StageTimings,
    rss_peak_mb: f64,
    machine: String,
    vault: String,
}

fn open_options() -> IndexOptions {
    IndexOptions::default()
}

/// One warm open: open the index, reconcile the vault, load the note list.
fn open_once(vault: &Path) -> Result<OpenReport, Box<dyn std::error::Error>> {
    let started = Instant::now();
    let mut index = Index::open(vault, open_options())?;
    let stats = index.sync(|_| {})?;
    let t_list = Instant::now();
    let list = index.note_list()?;
    let note_list_ms = ms(t_list.elapsed());
    Ok(OpenReport {
        open_ms: ms(started.elapsed()),
        note_list_ms,
        notes: list.len() as u64,
        notes_parsed: stats.notes_parsed,
        notes_unchanged: stats.notes_unchanged,
        notes_renamed: stats.notes_renamed,
        notes_deleted: stats.notes_deleted,
        bytes_read: stats.bytes_read,
        errors: stats.errors,
        timings: StageTimings::from(&stats),
        rss_peak_mb: peak_rss_mb(),
        machine: machine(),
        vault: vault.display().to_string(),
    })
}

fn cmd_index(vault: &Path) -> Result<(), Box<dyn std::error::Error>> {
    Index::reset(vault)?;
    let started = Instant::now();
    let mut index = Index::open(vault, open_options())?;
    let stats = index.sync(|_| {})?;
    let elapsed = ms(started.elapsed());
    let list = index.note_list()?;
    let idx_stats = index.stats()?;
    let report = IndexReport {
        index_ms: elapsed,
        notes: list.len() as u64,
        notes_parsed: stats.notes_parsed,
        bytes_read: stats.bytes_read,
        errors: stats.errors,
        timings: StageTimings::from(&stats),
        links: idx_stats.links,
        unresolved_links: idx_stats.unresolved_links,
        blocks: idx_stats.blocks,
        db_mb: idx_stats.db_bytes as f64 / (1024.0 * 1024.0),
        rss_peak_mb: peak_rss_mb(),
        machine: machine(),
        vault: vault.display().to_string(),
    };
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct IndexReport {
    index_ms: f64,
    notes: u64,
    notes_parsed: u64,
    bytes_read: u64,
    errors: u64,
    timings: StageTimings,
    links: u64,
    unresolved_links: u64,
    blocks: u64,
    db_mb: f64,
    rss_peak_mb: f64,
    machine: String,
    vault: String,
}

fn cmd_open(vault: &Path, repeat: usize) -> Result<(), Box<dyn std::error::Error>> {
    // Warm-up so a missing or stale index does not masquerade as a slow open.
    open_once(vault)?;
    let mut runs = Vec::with_capacity(repeat);
    for _ in 0..repeat.max(1) {
        runs.push(open_once(vault)?);
    }
    let open_times: Vec<f64> = runs.iter().map(|r| r.open_ms).collect();
    let report = OpenSummary {
        repeat: runs.len(),
        open_ms_median: median(&open_times),
        open_ms_min: open_times.iter().cloned().fold(f64::MAX, f64::min),
        open_ms_max: open_times.iter().cloned().fold(0.0, f64::max),
        runs,
        rss_peak_mb: peak_rss_mb(),
    };
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct OpenSummary {
    repeat: usize,
    open_ms_median: f64,
    open_ms_min: f64,
    open_ms_max: f64,
    runs: Vec<OpenReport>,
    rss_peak_mb: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct QueryResult {
    q: String,
    kind: String,
    hits: usize,
    /// First execution after opening the index, no warm-up: what a user feels
    /// on their first keystroke.
    first_ms: f64,
    p50_ms: f64,
    p95_ms: f64,
    max_ms: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SearchReport {
    queries: Vec<QueryResult>,
    p50_ms: f64,
    p95_ms: f64,
    max_ms: f64,
    rss_peak_mb: f64,
    vault: String,
}

fn search_bench(
    index: &Index,
    manifest: &Manifest,
    repeat: usize,
) -> Result<SearchReport, Box<dyn std::error::Error>> {
    let repeat = repeat.max(1);
    let mut results = Vec::with_capacity(manifest.queries.len());
    for spec in &manifest.queries {
        let query = SearchQuery {
            text: spec.q.clone(),
            limit: 50,
            tag: None,
            folder: None,
        };
        let t_first = Instant::now();
        let first_hits = index.search(&query)?;
        let first_ms = ms(t_first.elapsed());
        let mut times = Vec::with_capacity(repeat);
        let mut hits = 0;
        for _ in 0..repeat {
            let t = Instant::now();
            hits = index.search(&query)?.len();
            times.push(ms(t.elapsed()));
        }
        results.push(QueryResult {
            q: spec.q.clone(),
            kind: spec.kind.clone(),
            hits: hits.max(first_hits.len()),
            first_ms,
            p50_ms: median(&times),
            p95_ms: percentile(&times, 95.0),
            max_ms: times.iter().cloned().fold(0.0, f64::max),
        });
    }
    let p50s: Vec<f64> = results.iter().map(|r| r.p50_ms).collect();
    let p95s: Vec<f64> = results.iter().map(|r| r.p95_ms).collect();
    let maxs: Vec<f64> = results.iter().map(|r| r.max_ms).collect();
    Ok(SearchReport {
        p50_ms: median(&p50s),
        p95_ms: percentile(&p95s, 95.0),
        max_ms: maxs.iter().cloned().fold(0.0, f64::max),
        queries: results,
        rss_peak_mb: peak_rss_mb(),
        vault: index.vault().root().display().to_string(),
    })
}

fn cmd_search(vault: &Path, repeat: usize) -> Result<(), Box<dyn std::error::Error>> {
    let manifest = vaultgen::read_manifest(vault)?;
    let mut index = Index::open(vault, open_options())?;
    index.sync(|_| {})?;
    let report = search_bench(&index, &manifest, repeat)?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SuiteReport {
    manifest: Manifest,
    machine: String,
    discover_ms: f64,
    parse_all_ms: f64,
    parse_all_mb_s: f64,
    index: IndexReport,
    open: OpenSummary,
    search: SearchReport,
    incremental_ms: f64,
    notes: u64,
    db_mb: f64,
    adversarial: Vec<AdversarialTiming>,
    rss_peak_mb: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AdversarialTiming {
    path: String,
    shape: String,
    bytes: u64,
    parse_ms: f64,
    mb_s: f64,
    blocks: usize,
}

fn cmd_edit_latency(
    vault: &Path,
    rounds: usize,
    debounce_ms: u64,
    json: Option<&Path>,
) -> Result<(), Box<dyn std::error::Error>> {
    let report = edit::run(vault, rounds, debounce_ms)?;
    println!("vault        {}", report.vault);
    println!(
        "rounds       {} edits across {} notes, {} ms debounce",
        report.rounds, report.notes_available, report.debounce_ms
    );
    println!();
    println!("external edit (write → watcher → index → searchable)");
    println!(
        "  watch      {:>7.1} ms p50   {:>7.1} ms p95",
        report.watch_p50_ms, report.watch_p95_ms
    );
    println!(
        "  total      {:>7.1} ms p50   {:>7.1} ms p95",
        report.external_total_p50_ms, report.external_total_p95_ms
    );
    println!("in-app save (Index::save_note → searchable)");
    println!(
        "  total      {:>7.1} ms p50   {:>7.1} ms p95",
        report.direct_p50_ms, report.direct_p95_ms
    );
    println!(
        "search       {:>7.1} ms p50   {:>7.1} ms p95   (verification queries)",
        report.search_p50_ms, report.search_p95_ms
    );

    if let Some(path) = json {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(&report)?)?;
        println!("\njson written to {}", path.display());
    }
    Ok(())
}

fn cmd_suite(
    vault: &Path,
    repeat: usize,
    json: Option<&Path>,
) -> Result<(), Box<dyn std::error::Error>> {
    let manifest = vaultgen::read_manifest(vault)?;
    println!("vault  {} ", vault.display());
    println!(
        "shape  {} notes · {:.1} MB · {} links · {} blocks · seed {}",
        manifest.notes,
        manifest.bytes as f64 / (1024.0 * 1024.0),
        manifest.links,
        manifest.blocks,
        manifest.seed
    );
    println!("host   {}\n", machine());

    // 1. Discovery only (stat every file).
    let vault_ref = Vault::open(vault)?;
    let mut discover_runs = Vec::new();
    for _ in 0..3 {
        let t = Instant::now();
        let files = vault_ref.discover()?;
        discover_runs.push(ms(t.elapsed()));
        debug_assert!(!files.is_empty());
    }
    let discover_ms = median(&discover_runs);

    // 2. Read + parse every note, without the index. This is the core's raw
    //    Markdown throughput and the number that must stay linear.
    let files = vault_ref.discover()?;
    let t = Instant::now();
    let parsed = files
        .par_iter()
        .map(|f| {
            let text = std::fs::read_to_string(&f.path).unwrap_or_default();
            let n = helio_core::parse::parse(&f.rel, &text);
            (n.word_count as u64, n.blocks.len())
        })
        .collect::<Vec<_>>();
    let parse_all_ms = ms(t.elapsed());
    let words: u64 = parsed.iter().map(|p| p.0).sum();
    let parse_all_mb_s = (manifest.bytes as f64 / (1024.0 * 1024.0)) / (parse_all_ms / 1000.0);

    // 3. Full index build from an empty .helio.
    Index::reset(vault)?;
    let t = Instant::now();
    let mut index = Index::open(vault, open_options())?;
    let build_stats = index.sync(|_| {})?;
    let index_ms = ms(t.elapsed());
    let idx_stats = index.stats()?;
    let index_report = IndexReport {
        index_ms,
        notes: index.note_count()?,
        notes_parsed: build_stats.notes_parsed,
        bytes_read: build_stats.bytes_read,
        errors: build_stats.errors,
        timings: StageTimings::from(&build_stats),
        links: idx_stats.links,
        unresolved_links: idx_stats.unresolved_links,
        blocks: idx_stats.blocks,
        db_mb: idx_stats.db_bytes as f64 / (1024.0 * 1024.0),
        rss_peak_mb: peak_rss_mb(),
        machine: machine(),
        vault: vault.display().to_string(),
    };

    // 4. Warm opens.
    let mut open_runs = Vec::new();
    for _ in 0..repeat.max(1) {
        open_runs.push(open_once(vault)?);
    }
    let open_times: Vec<f64> = open_runs.iter().map(|r| r.open_ms).collect();
    let open_summary = OpenSummary {
        repeat: open_runs.len(),
        open_ms_median: median(&open_times),
        open_ms_min: open_times.iter().cloned().fold(f64::MAX, f64::min),
        open_ms_max: open_times.iter().cloned().fold(0.0, f64::max),
        runs: open_runs,
        rss_peak_mb: peak_rss_mb(),
    };

    // 5. Search.
    let search = search_bench(&index, &manifest, repeat)?;

    // 6. Incremental: edit one ordinary note and rebuild the delta.
    let victim = index
        .note_list()?
        .into_iter()
        .find(|n| !n.path.starts_with('_'))
        .map(|n| n.path);
    let incremental_ms = if let Some(rel) = victim {
        let path = vault.join(&rel);
        let mut text = std::fs::read_to_string(&path).unwrap_or_default();
        text.push_str("\n\nincremental probe 4711\n");
        std::fs::write(&path, text)?;
        let t = Instant::now();
        let stats = index.sync(|_| {})?;
        debug_assert_eq!(stats.notes_parsed, 1, "only the edited note is re-parsed");
        ms(t.elapsed())
    } else {
        0.0
    };

    // 7. Adversarial notes, one at a time, untimed by anything else.
    let mut adversarial = Vec::new();
    for a in &manifest.adversarial {
        let path = vault.join(&a.path);
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let t = Instant::now();
        let parsed = helio_core::parse::parse(&a.path, &text);
        let took = ms(t.elapsed());
        adversarial.push(AdversarialTiming {
            path: a.path.clone(),
            shape: a.shape.clone(),
            bytes: a.bytes,
            parse_ms: took,
            mb_s: (a.bytes as f64 / (1024.0 * 1024.0)) / (took / 1000.0).max(1e-9),
            blocks: parsed.blocks.len(),
        });
        // Do not hold the giant note in memory while measuring the next one.
        drop(text);
        drop(parsed);
    }

    let rss_peak_mb = peak_rss_mb();
    let report = SuiteReport {
        manifest: manifest.clone(),
        machine: machine(),
        discover_ms,
        parse_all_ms,
        parse_all_mb_s,
        index: index_report.clone(),
        open: open_summary.clone(),
        search: search.clone(),
        incremental_ms,
        notes: index.note_count()?,
        db_mb: idx_stats.db_bytes as f64 / (1024.0 * 1024.0),
        adversarial: adversarial.clone(),
        rss_peak_mb,
    };

    println!("discover        {:>9.1} ms   (median of 3)", discover_ms);
    println!(
        "parse all       {:>9.1} ms   {:.0} MB/s · {} words",
        parse_all_ms, parse_all_mb_s, words
    );
    println!("index full      {:>9.1} ms", index_report.index_ms);
    println!(
        "  discover      {:>9.1} ms\n  parse         {:>9.1} ms\n  write         {:>9.1} ms\n  resolve       {:>9.1} ms",
        index_report.timings.discover_ms,
        index_report.timings.parse_ms,
        index_report.timings.write_ms,
        index_report.timings.resolve_ms
    );
    println!(
        "open warm       {:>9.1} ms   median of {} · min {:.1} · max {:.1}",
        open_summary.open_ms_median,
        open_summary.repeat,
        open_summary.open_ms_min,
        open_summary.open_ms_max
    );
    let first_max = search
        .queries
        .iter()
        .map(|q| q.first_ms)
        .fold(0.0, f64::max);
    println!(
        "search          p50 {:>6.1} ms   p95 {:>6.1} ms   max {:>6.1} ms   first {:>6.1} ms  ({} queries)",
        search.p50_ms,
        search.p95_ms,
        search.max_ms,
        first_max,
        search.queries.len()
    );
    for q in &search.queries {
        println!(
            "  {:<12} {:>7.1} / {:>7.1} ms  first {:>5.1}  {:>5} hits  {}",
            q.kind, q.p50_ms, q.p95_ms, q.first_ms, q.hits, q.q
        );
    }
    println!(
        "incremental     {:>9.1} ms   (one note edited)",
        incremental_ms
    );
    println!(
        "index db        {:>9.1} MB   {} links, {} unresolved, {} blocks",
        index_report.db_mb, index_report.links, index_report.unresolved_links, index_report.blocks
    );
    println!(
        "peak RSS        {:>9.1} MB   (whole suite process)",
        rss_peak_mb
    );
    println!("\nadversarial notes:");
    for a in &adversarial {
        println!(
            "  {:<40} {:>8.1} ms {:>7.0} MB/s {:>8} blocks  {}",
            a.path, a.parse_ms, a.mb_s, a.blocks, a.shape
        );
    }

    if let Some(path) = json {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(&report)?)?;
        println!("\njson written to {}", path.display());
    }
    Ok(())
}

fn cmd_gate(
    vault: &Path,
    repeat: usize,
    multiplier: f64,
    json: Option<&Path>,
) -> Result<(), Box<dyn std::error::Error>> {
    let manifest = vaultgen::read_manifest(vault)?;
    let exe = std::env::current_exe()?;
    let v = vault.display().to_string();

    println!("gate   {}", vault.display());
    println!(
        "shape  {} notes · {:.1} MB · seed {}",
        manifest.notes,
        manifest.bytes as f64 / (1024.0 * 1024.0),
        manifest.seed
    );
    println!("host   {} · multiplier {multiplier}\n", machine());

    // Build once, untimed, in a child process so its peak RSS is not counted
    // against the warm-open ceiling.
    let index_report: IndexReport = run_child_json(&exe, &["index", "--vault", &v])?;
    println!(
        "build  {:.0} ms · {:.1} MB db · {} links · peak RSS {:.1} MB (informational)",
        index_report.index_ms, index_report.db_mb, index_report.links, index_report.rss_peak_mb
    );

    let open_reports: Vec<OpenSummary> = (0..repeat.max(1))
        .map(|_| run_child_json(&exe, &["open", "--vault", &v, "--repeat", "5"]))
        .collect::<Result<Vec<_>, _>>()?;
    let open_median = median(
        &open_reports
            .iter()
            .map(|r| r.open_ms_median)
            .collect::<Vec<_>>(),
    );
    let open_max = open_reports
        .iter()
        .map(|r| r.open_ms_max)
        .fold(0.0, f64::max);
    let open_rss = open_reports
        .iter()
        .map(|r| r.rss_peak_mb)
        .fold(0.0, f64::max);

    let search_reports: Vec<SearchReport> = (0..repeat.max(1))
        .map(|_| run_child_json(&exe, &["search", "--vault", &v, "--repeat", "5"]))
        .collect::<Result<Vec<_>, _>>()?;
    // Median across child processes: one thermally-unlucky process should not
    // define the gate. The worst run is still reported.
    let search_p95s: Vec<f64> = search_reports.iter().map(|r| r.p95_ms).collect();
    let search_p95 = median(&search_p95s);
    let search_p95_max = search_p95s.iter().cloned().fold(0.0, f64::max);
    let search_rss = search_reports
        .iter()
        .map(|r| r.rss_peak_mb)
        .fold(0.0, f64::max);
    let rss = open_rss.max(search_rss);

    let mut checks = Vec::new();
    checks.push(Check {
        name: format!("open, {} notes, warm", manifest.notes),
        value: open_median,
        limit: GATE_OPEN_MS * multiplier,
        unit: "ms".into(),
        pass: open_median <= GATE_OPEN_MS * multiplier,
    });
    checks.push(Check {
        name: "search p95".into(),
        value: search_p95,
        limit: GATE_SEARCH_P95_MS * multiplier,
        unit: "ms".into(),
        pass: search_p95 <= GATE_SEARCH_P95_MS * multiplier,
    });
    checks.push(Check {
        name: "peak RSS, warm open".into(),
        value: rss,
        limit: GATE_RSS_MB * multiplier,
        unit: "MB".into(),
        pass: rss <= GATE_RSS_MB * multiplier,
    });

    for c in &checks {
        println!(
            "  {:<28} {:>9.1} {}   limit {:>6.1}   {}",
            c.name,
            c.value,
            c.unit,
            c.limit,
            if c.pass { "PASS" } else { "FAIL" }
        );
    }
    println!(
        "  {:<28} {:>9.1} ms   (worst single open)",
        "open spread", open_max
    );
    println!(
        "  {:<28} {:>9.1} ms   (worst child process)",
        "search p95 spread", search_p95_max
    );
    let all_pass = checks.iter().all(|c| c.pass);
    println!(
        "\n{}",
        if all_pass {
            "GATE PASS"
        } else {
            "GATE FAIL — the thesis needs adjusting before UI work"
        }
    );

    if let Some(path) = json {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let report = GateReport {
            vault: vault.display().to_string(),
            machine: machine(),
            multiplier,
            notes: manifest.notes,
            manifest_bytes: manifest.bytes,
            open_ms_median: open_median,
            open_ms_max: open_max,
            search_p95_ms: search_p95,
            search_p95_max_ms: search_p95_max,
            rss_mb: rss,
            index_ms: index_report.index_ms,
            db_mb: index_report.db_mb,
            links: index_report.links,
            blocks: index_report.blocks,
            pass: all_pass,
            checks,
            open: open_reports,
            search: search_reports,
        };
        std::fs::write(path, serde_json::to_string_pretty(&report)?)?;
    }

    if all_pass {
        Ok(())
    } else {
        std::process::exit(1);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Check {
    name: String,
    value: f64,
    limit: f64,
    unit: String,
    pass: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct GateReport {
    vault: String,
    machine: String,
    multiplier: f64,
    notes: usize,
    manifest_bytes: u64,
    open_ms_median: f64,
    open_ms_max: f64,
    search_p95_ms: f64,
    search_p95_max_ms: f64,
    rss_mb: f64,
    index_ms: f64,
    db_mb: f64,
    links: u64,
    blocks: u64,
    pass: bool,
    checks: Vec<Check>,
    open: Vec<OpenSummary>,
    search: Vec<SearchReport>,
}

fn run_child_json<T: for<'de> Deserialize<'de>>(
    exe: &Path,
    args: &[&str],
) -> Result<T, Box<dyn std::error::Error>> {
    let out = ProcessCommand::new(exe).args(args).output()?;
    if !out.status.success() {
        return Err(format!(
            "{} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr)
        )
        .into());
    }
    Ok(serde_json::from_slice(&out.stdout)?)
}
