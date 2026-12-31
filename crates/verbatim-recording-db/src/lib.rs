//! A sealed run recording: the
//! SQLite database `recording.sqlite` that sealing writes from a folder's
//! finalized logs, and its reader, which reads it back into the same
//! [`Folder`] the live loader gives.
//!
//! Each table is declared once, by its row (`schema`), and nothing else writes a
//! statement over one but the four views, `lines`, `calls`, `unanswered` and `events`, which are
//! for people. A line's content is a text, stored once unless the writer had let go of
//! it, exactly as the line held it.
//!
//! Only the recording process and the finalize command write one: a part from
//! [`Unsealed::begin`] on, while Verbatim runs too, which is nobody's to read
//! until [`Unsealed::seal`] names it.
//!
//! Tier: vocabulary, of original code, depending on `rusqlite` with SQLite compiled in. Only the recording process and the tools that read a sealed recording link it, so Core, the readers and the guardian carry no SQLite. Start reading at `FolderState`, `Unsealed::seal` and `load`.
//!
//! - Whether a folder is sealed is one value, `FolderState`, read from whether it holds `recording.sqlite`: only its `Unsealed` is finalized, joined and sealed, and only its `SealedFolder` has the files its database holds deleted, so a folder whose deletion ended midway is never read as logs with a hole.
//! - A folder is sealed as its logs are read: `Unsealed::begin` makes `recording.sqlite.part`, a `Sealing` writes each piece of a log given to it, holding only the next few lines' rows, and `Unsealed::seal` finishes it, only where every log has its `end`. It holds the values it wrote, to store each once, up to a bound.
//! - A log's frames, process and header are checked as it is sealed; the rules of its lines and the pairing of messages between processes (`verbatim_recording::pairs`) are `load`'s, which refuses a recording that breaks one though it was sealed.
//! - The runner's `markers.jsonl`, where a scenario made the recording, goes into the table `marker`, each marker placed on the run's clock by the header; a line of it that does not parse or cannot be placed refuses the seal. The part file is one transaction, closed and renamed; a seal that fails deletes it and keeps every file. `SealedFolder::delete_sealed` then deletes the `logs` folder, `markers.jsonl` and `video.jsonl`, and answers what it could not.
//! - The table `lacks` holds, for each log that does not begin at its process's start, the first line it lacks and how many, so that a row gone from the lines is never taken for a line never copied.
//! - The files that stay beside the database, crash dumps and the video's (`verbatim_recording::extra`), are listed in its table `file` with what each is, whose, when it was made and its size, as the folder held them at the seal; so whatever makes one ends before the seal. `print_files` says which are missing, changed or not listed, and which files the database holds are left over. `load` never reads the table, so a database shared alone loads.
//! - `open`, which every reader goes through, refuses a file that does not say it is a recording, then one of another version, before it reads any table. Every id that names no row, a line gone and a kind no line has are refused by the row's name, as `load` reads them.
//! - `print_batches` lists the batches of UI Automation calls that a remote program would have shortened most, by a rule whose measurements it cites.
//! - `print_focus` lists the focus events and foreground changes that the listener told Core of, in words.
//! - `print_events_by_program` counts the events of each program, by the view `events`.
//! - `print_lines` writes the runner's markers among the lines by time; the view `lines` holds the logs' lines alone.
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
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]
#![forbid(unsafe_code)]

mod batches;
mod events;
mod files;
mod focus;
mod read;
mod schema;
mod state;
mod table;
mod write;

pub use batches::print_batches;
pub use events::print_events_by_program;
pub use files::{Beside, Files, ListedFile, files, print_files};
pub use focus::print_focus;
pub use read::{LoadDbError, load, markers, print_lines};
pub use state::{FolderState, SealedFolder, Unsealed};
pub use write::{SealFolderError, Sealing};

use std::path::Path;

use verbatim_recording::video::Video;

pub use verbatim_recording::load::DATABASE;

/// The name a database is written under until it is whole.
pub const DATABASE_PART: &str = "recording.sqlite.part";

/// Why a folder's video could not be read.
#[derive(Debug)]
pub enum VideoReadError {
    /// Whether the folder is sealed could not be read.
    Folder(std::io::Error),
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
            Self::Folder(error) => write!(f, "whether the folder is sealed: {error}"),
            Self::Database(error) => error.fmt(f),
            Self::File(error) => write!(f, "video.jsonl: {error}"),
            Self::Line(error) => write!(f, "video.jsonl: {} at line {}", error.why, error.place),
        }
    }
}

impl std::error::Error for VideoReadError {}

/// The video lines of `folder`, in whichever state it is
/// ([`FolderState::video`]).
///
/// # Errors
///
/// Whether the folder is sealed cannot be read, or the database or the file
/// holds the lines and cannot be read.
pub fn video_of(folder: &Path) -> Result<Option<Video>, VideoReadError> {
    FolderState::of(folder)
        .map_err(VideoReadError::Folder)?
        .video()
}

#[cfg(test)]
mod tests;
