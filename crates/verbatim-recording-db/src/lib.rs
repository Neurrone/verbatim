//! A sealed run recording: the
//! SQLite database `recording.sqlite` that sealing writes from a folder's
//! finalized logs, and its reader, which reads it back into the same
//! [`Folder`] the live loader gives.
//!
//! The database is normalized: a call, an answer and a payload that repeat
//! are each stored once, in a table of distinct values, and each row that
//! uses one names it. The view `lines` joins them back, a line whole in
//! each row, in the merged order of section 3.12.
//!
//! Only [`seal_folder`] writes a database, in the recording process's
//! finish or the finalize command; nothing writes one while Verbatim runs.
//!
//! Tier: vocabulary, of original code, depending on `rusqlite` with SQLite compiled in. Only the recording process and the tools that read a sealed recording link it, so Core, the readers and the guardian carry no SQLite. Start reading at `seal_folder` and `load`.
//!
//! - `seal_folder` seals only a folder whose logs are all finalized, and refuses one holding `markers.jsonl`, for which the database has no table. It writes `recording.sqlite.part` in one transaction, closes the connection, renames it, and only then deletes the logs' segments, `video.jsonl` and the `blobs` folder; a seal that fails keeps every file but the part file.
//! - The files that stay beside the database, crash dumps and the video's (`verbatim_recording::extra`), are listed in its table `file` with what each is, whose, when it was made and its size, as the folder held them at the seal; so whatever makes one ends before the seal. `print_files` says which are missing, changed or not listed. `load` never reads the table, so a database shared alone loads.
//! - `load` rebuilds the same `verbatim_recording::load::Folder` the live loader gives, checking each log by the loader's own rules, so the replay replays alike from either.

// Unit tests may panic, index, cast and compute freely.
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::unwrap_used
    )
)]
#![forbid(unsafe_code)]

mod files;
mod read;
mod schema;
mod write;

pub use files::{Beside, Files, ListedFile, files, print_files};
pub use read::{LoadDbError, load, print_lines};
pub use write::{SealFolderError, seal_folder};

use std::path::Path;

use verbatim_recording::video::{Video, load_video};

/// The sealed recording's name in its folder.
pub const DATABASE: &str = "recording.sqlite";

/// The recording process's account of the folder, which it writes last, once
/// the database is sealed, so no database lists it.
const ACCOUNT: &str = "recorder.jsonl";

/// The name a database is written under until it is whole.
pub const DATABASE_PART: &str = "recording.sqlite.part";

/// Why a folder's video could not be read.
#[derive(Debug)]
pub enum VideoReadError {
    /// The sealed database could not be read.
    Database(LoadDbError),
    /// `video.jsonl` could not be read.
    File(std::io::Error),
    /// `video.jsonl` holds a line that is no video line.
    Line(verbatim_recording::video::VideoError),
}

impl std::fmt::Display for VideoReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Database(error) => error.fmt(f),
            Self::File(error) => write!(f, "video.jsonl: {error}"),
            Self::Line(error) => write!(f, "video.jsonl: {} at line {}", error.why, error.place),
        }
    }
}

impl std::error::Error for VideoReadError {}

/// A folder's video lines, wherever they are: the database's `video`
/// table once the folder is sealed, `video.jsonl` while it is not, since a
/// failed seal keeps every file; none when the folder holds neither, a
/// recording with no video.
///
/// # Errors
///
/// The database or the file holds the lines and cannot be read.
pub fn video_of(folder: &Path) -> Result<Option<Video>, VideoReadError> {
    let database = folder.join(DATABASE);
    if database.exists() {
        return read::video(&database).map_err(VideoReadError::Database);
    }
    match std::fs::read(folder.join("video.jsonl")) {
        Ok(bytes) => load_video(&bytes).map(Some).map_err(VideoReadError::Line),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(VideoReadError::File(error)),
    }
}

#[cfg(test)]
mod tests;
