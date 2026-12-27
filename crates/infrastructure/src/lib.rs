//! Infrastructure: SQLite persistence, local filesystem storage and the language model
//! gateway. Implements the application ports; nothing above this crate knows SQL, paths
//! or a model service's protocol.

pub mod files;
pub mod llm;
pub mod sqlite;
pub mod telemetry;

pub use files::FsFiles;
pub use llm::LlmGateway;
pub use sqlite::SqliteStore;
pub use telemetry::Telemetry;
