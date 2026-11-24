//! Edit-latency measurement: the loop a user actually feels.
//!
//! Two paths are measured:
//!   external  write the file behind the app's back → watcher batch → index → search
//!   direct    `Index::save_note` → search
//!
//! The first is how iCloud, git and other editors arrive. The second is how an
//! in-app save should behave.

use helio_core::search::SearchQuery;
use helio_core::{Index, IndexOptions, Vault, VaultWatcher, WatchOptions};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EditReport {
    pub vault: String,
    pub rounds: usize,
    pub notes_available: usize,
    pub debounce_ms: u64,
    pub watch_p50_ms: f64,
    pub watch_p95_ms: f64,
    pub external_total_p50_ms: f64,
    pub external_total_p95_ms: f64,
    pub direct_p50_ms: f64,
    pub direct_p95_ms: f64,
    pub search_p50_ms: f64,
    pub search_p95_ms: f64,
}

pub fn run(
    vault_path: &Path,
    rounds: usize,
    debounce_ms: u64,
) -> Result<EditReport, Box<dyn std::error::Error>> {
    let rounds = rounds.max(1);
    let mut index = Index::open(vault_path, IndexOptions::default())?;
    index.sync(|_| {})?;

    let notes: Vec<String> = index
        .note_list()?
        .into_iter()
        .filter(|n| !n.path.starts_with('_'))
        .map(|n| n.path)
        .take(500)
        .collect();
    if notes.is_empty() {
        return Err("vault has no ordinary notes to edit".into());
    }
    let notes_available = notes.len();

    let vault = Vault::open(vault_path)?;
    let (tx, rx) = mpsc::channel();
    let watcher = VaultWatcher::spawn(
        &vault,
        WatchOptions {
            debounce: Duration::from_millis(debounce_ms),
            ..Default::default()
        },
        move |paths| {
            let _ = tx.send(paths);
        },
    )?;

    let mut watch_ms = Vec::with_capacity(rounds);
    let mut external = Vec::with_capacity(rounds);
    let mut direct = Vec::with_capacity(rounds);
    let mut search_ms = Vec::with_capacity(rounds * 2);

    for round in 0..rounds {
        let rel = &notes[round % notes.len()];
        let path = vault_path.join(rel);
        let mut text = std::fs::read_to_string(&path).unwrap_or_default();

        // Drop events from the previous round's writes so each measurement
        // starts from a quiet watcher.
        while rx.try_recv().is_ok() {}

        let token = format!("helioprobe{round}x{}", std::process::id());
        text.push_str(&format!("\n\n{token}\n"));

        let t0 = Instant::now();
        std::fs::write(&path, &text)?;
        let batch = rx
            .recv_timeout(Duration::from_secs(10))
            .map_err(|e| format!("no watcher event in round {round}: {e}"))?;
        let t_watch = Instant::now();

        index.sync_paths(&batch)?;

        let t_search = Instant::now();
        let hits = index.search(&SearchQuery::new(&token))?;
        search_ms.push(ms(t_search.elapsed()));
        if hits.len() != 1 {
            return Err(format!(
                "round {round}: expected the new token exactly once, got {}",
                hits.len()
            )
            .into());
        }
        let t_done = Instant::now();

        watch_ms.push(ms(t_watch - t0));
        external.push(ms(t_done - t0));

        // The direct save path, as an in-app editor would use it.
        let token2 = format!("heliosave{round}x{}", std::process::id());
        text.push_str(&format!("\n\n{token2}\n"));
        let d0 = Instant::now();
        index.save_note(rel, &text)?;
        let hits = index.search(&SearchQuery::new(&token2))?;
        search_ms.push(ms(d0.elapsed()));
        if hits.len() != 1 {
            return Err(format!("save round {round}: token not searchable").into());
        }
        direct.push(ms(d0.elapsed()));
    }

    watcher.stop();

    Ok(EditReport {
        vault: vault_path.display().to_string(),
        rounds,
        notes_available,
        debounce_ms,
        watch_p50_ms: p50(&watch_ms),
        watch_p95_ms: p95(&watch_ms),
        external_total_p50_ms: p50(&external),
        external_total_p95_ms: p95(&external),
        direct_p50_ms: p50(&direct),
        direct_p95_ms: p95(&direct),
        search_p50_ms: p50(&search_ms),
        search_p95_ms: p95(&search_ms),
    })
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn p50(v: &[f64]) -> f64 {
    percentile(v, 50.0)
}

fn p95(v: &[f64]) -> f64 {
    percentile(v, 95.0)
}

fn percentile(values: &[f64], p: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let rank = ((p / 100.0) * sorted.len() as f64).ceil() as usize;
    sorted[rank.saturating_sub(1).min(sorted.len() - 1)]
}
