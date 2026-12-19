//! SQLite-backed meeting knowledge base for Wisp.
//!
//! [`journal`] saves finalized segments as they arrive and renders Markdown at the end of a
//! meeting or during recovery. SQLite stores finished meetings and indexes them for full-text
//! search. Both use the same [`wisp_core`] domain types. The store is engine- and
//! shell-agnostic — the desktop app is one caller, a CLI or sync agent could be another.
//!
//! Full-text search is always on; semantic and hybrid search are optional, enabled by configuring
//! an [`Embedder`]. RAG builds on this later.

mod embed;
pub mod journal;
mod record;
pub mod recorder;
mod store;

pub use embed::Embedder;
pub use record::{Note, NoteSummary, SearchHit, Segment};
pub use store::Library;

/// An error from the meeting library.
#[derive(Debug, thiserror::Error)]
pub enum LibraryError {
    /// The underlying SQLite database returned an error.
    #[error("library database error: {0}")]
    Db(#[from] rusqlite::Error),
    /// An [`Embedder`] failed to produce vectors (model load or inference error).
    #[error("embedding error: {0}")]
    Embed(String),
}

/// Result of a library operation.
pub type Result<T> = std::result::Result<T, LibraryError>;
