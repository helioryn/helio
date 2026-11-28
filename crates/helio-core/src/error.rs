use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("vault not found: {0}")]
    MissingVault(PathBuf),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("index error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("index schema v{found} is newer than this build (supports v{supported}); delete .helio/ or upgrade")]
    SchemaTooNew { found: i64, supported: i64 },

    #[error("query error: {0}")]
    Query(String),

    #[error("watcher error: {0}")]
    Watch(String),

    #[error("invalid vault path: {0}")]
    InvalidPath(String),

    #[error("plugin error: {0}")]
    Plugin(String),

    #[error("sync error: {0}")]
    Sync(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
