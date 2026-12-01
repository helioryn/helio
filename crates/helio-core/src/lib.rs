//! Helio's UI-free core.
//!
//! Shells (Tauri today, UniFFI-bound Swift/Kotlin later) own presentation. This
//! crate owns the vault: discovery, parsing, the SQLite/FTS5 index, the link
//! graph and search. It never opens a window and never touches the network.

pub mod backup;
pub mod error;
pub mod graph;
pub mod index;
pub mod parse;
pub mod plugins;
pub mod search;
pub mod sync;
pub mod vault;
pub mod watch;

pub use backup::{BackupFile, BackupManifest, BackupReport};
pub use error::{Error, Result};
pub use graph::{Graph, GraphEdge, GraphNode};
pub use index::{Index, IndexOptions, IndexStats, NoteRow, Progress, Stage, SyncStats, Timings};
pub use parse::{Block, BlockKind, Frontmatter, Heading, LinkKind, LinkRef, ParsedNote};
pub use search::{SearchHit, SearchQuery};
pub use vault::{DiscoveredFile, TrashedNote, Vault, VaultConfig};
pub use watch::{VaultWatcher, WatchOptions};
