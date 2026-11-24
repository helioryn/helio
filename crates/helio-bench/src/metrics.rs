//! Measurement primitives. No timers here beyond `Instant`; the interesting
//! part is process memory, which Rust's allocator cannot report portably.

/// Peak resident set size of this process, in bytes.
///
/// `getrusage` reports the high-water mark, which is exactly what a memory
/// ceiling is about: a transient 4 GB spike fails the gate even if the process
/// would have settled back down.
pub fn peak_rss_bytes() -> u64 {
    #[cfg(unix)]
    {
        // SAFETY: `getrusage` writes into a fully owned, properly sized struct.
        unsafe {
            let mut usage: libc::rusage = std::mem::zeroed();
            if libc::getrusage(libc::RUSAGE_SELF, &mut usage) == 0 {
                #[cfg(target_os = "macos")]
                {
                    return usage.ru_maxrss as u64;
                }
                #[cfg(not(target_os = "macos"))]
                {
                    return (usage.ru_maxrss as u64) * 1024;
                }
            }
            0
        }
    }
    #[cfg(not(unix))]
    {
        0
    }
}

pub fn peak_rss_mb() -> f64 {
    peak_rss_bytes() as f64 / (1024.0 * 1024.0)
}

pub fn machine() -> String {
    format!(
        "{} {} · {} cores",
        std::env::consts::OS,
        std::env::consts::ARCH,
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(0)
    )
}

/// Nearest-rank percentile. `p` is 0..=100.
pub fn percentile(values: &[f64], p: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let rank = ((p / 100.0) * sorted.len() as f64).ceil() as usize;
    let idx = rank.saturating_sub(1).min(sorted.len() - 1);
    sorted[idx]
}

pub fn median(values: &[f64]) -> f64 {
    percentile(values, 50.0)
}

pub fn ms(d: std::time::Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}
