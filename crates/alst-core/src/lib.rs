//! Alstroemeria core: database, migrations, HLC, change-capturing write layer.

mod bulk;
pub mod db;
pub mod hlc;
pub mod media;
mod rekey;
pub mod srs;
pub mod store;
pub mod sync;
pub mod timing;
pub mod update;

pub use store::{MarkLog, MarkedBatch, NewWord, DictionaryRow, EventRow, ExtPackageRow, ExtStateRow, LibraryPart, LibraryPartInfo, LibraryWork, MediaRow, NewPart, NewWork, PackRow, Part, PartInfo, Place, ReadingPosition, RecordingRow, STATUSES, SeedCounts, SeedTerm, Store, Term, TermPatch, TermRef, TermStateRow, TranscriptPart, Work, WorkDeletion, WorkPack};
pub use timing::TimingChange;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("database: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("file: {0}")]
    Io(std::io::Error),
    #[error("{0}")]
    Invalid(String),
}

pub type Result<T> = std::result::Result<T, Error>;
