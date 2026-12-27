//! Infrastructure: SQLite persistence and local filesystem storage. Implements the
//! application ports; nothing above this crate knows SQL or paths.

pub mod files;
pub mod sqlite;

pub use files::FsFiles;
pub use sqlite::SqliteStore;
