//! Filesystem watching for the vault.
//!
//! The watcher's job is small on purpose: report which Markdown paths changed,
//! coalesced into a batch. Deciding what to do with them is the index's job, so
//! an editor can save through `Index::save_note` and get an immediate update
//! while external edits (iCloud, git, another editor) arrive here.
//!
//! Everything the index writes lives in `.helio/`, which is filtered out before a
//! batch is ever reported — otherwise indexing would wake its own watcher.

use crate::error::{Error, Result};
use crate::vault::Vault;
use notify::{RecursiveMode, Watcher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct WatchOptions {
    /// Quiet period after the last event before a batch is reported. Editors
    /// write in several syscalls; 300 ms turns that into one index pass.
    pub debounce: Duration,
    /// Upper bound on how long a steady stream of events can delay a batch.
    pub max_batch_delay: Duration,
}

impl Default for WatchOptions {
    fn default() -> Self {
        Self {
            debounce: Duration::from_millis(300),
            max_batch_delay: Duration::from_secs(2),
        }
    }
}

/// A running watcher. Dropping it stops the thread and releases the OS handle.
pub struct VaultWatcher {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl VaultWatcher {
    /// Starts watching `vault` and calls `on_batch` with vault-relative paths.
    ///
    /// Returns only once the OS watch is established, so a caller cannot race a
    /// write against the start of watching.
    pub fn spawn<F>(vault: &Vault, options: WatchOptions, mut on_batch: F) -> Result<Self>
    where
        F: FnMut(Vec<String>) + Send + 'static,
    {
        let root = vault.root().to_path_buf();
        let filter = vault.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);

        let (raw_tx, raw_rx) = mpsc::channel::<notify::Result<notify::Event>>();
        let (ready_tx, ready_rx) = mpsc::channel::<std::result::Result<(), String>>();

        let handle = std::thread::Builder::new()
            .name("helio-watch".into())
            .spawn(move || {
                let mut watcher = match notify::recommended_watcher(move |event| {
                    let _ = raw_tx.send(event);
                }) {
                    Ok(w) => w,
                    Err(e) => {
                        let _ = ready_tx.send(Err(e.to_string()));
                        return;
                    }
                };
                if let Err(e) = watcher.watch(&root, RecursiveMode::Recursive) {
                    let _ = ready_tx.send(Err(e.to_string()));
                    return;
                }
                let _ = ready_tx.send(Ok(()));

                let mut pending: Vec<String> = Vec::new();
                let mut first_event: Option<Instant> = None;
                while !thread_stop.load(Ordering::Relaxed) {
                    match raw_rx.recv_timeout(options.debounce) {
                        Ok(Ok(event)) => {
                            for path in event.paths {
                                let Some(rel) = filter.rel_from_path(&path) else {
                                    continue;
                                };
                                if filter.is_watched_rel(&rel) && !pending.contains(&rel) {
                                    pending.push(rel);
                                }
                            }
                            if !pending.is_empty() && first_event.is_none() {
                                first_event = Some(Instant::now());
                            }
                            let overdue = first_event
                                .map(|t| t.elapsed() >= options.max_batch_delay)
                                .unwrap_or(false);
                            if overdue && !pending.is_empty() {
                                on_batch(std::mem::take(&mut pending));
                                first_event = None;
                            }
                        }
                        Ok(Err(_)) => {
                            // Watcher errors for individual paths are not fatal;
                            // the periodic full sync still reconciles the vault.
                        }
                        Err(RecvTimeoutError::Timeout) => {
                            if !pending.is_empty() {
                                on_batch(std::mem::take(&mut pending));
                                first_event = None;
                            }
                        }
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                }
            })
            .map_err(|e| Error::Watch(e.to_string()))?;

        match ready_rx.recv_timeout(Duration::from_secs(10)) {
            Ok(Ok(())) => Ok(Self {
                stop,
                handle: Some(handle),
            }),
            Ok(Err(e)) => {
                stop.store(true, Ordering::Relaxed);
                let _ = handle.join();
                Err(Error::Watch(e))
            }
            Err(e) => {
                stop.store(true, Ordering::Relaxed);
                let _ = handle.join();
                Err(Error::Watch(format!("watcher did not start: {e}")))
            }
        }
    }

    /// Stops the watcher and waits for the thread to finish.
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for VaultWatcher {
    fn drop(&mut self) {
        self.shutdown();
    }
}
