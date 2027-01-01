//! Verbatim's recording of its own runs, the run recording:
//! the line types
//! and their format ([`line`], [`raw`], [`ids`], [`utf16`]), the stamps
//! hand-offs carry and the recorder neutral code appends through
//! ([`recorder`]), a process's ring for its trace ([`ring`]) and its copy in
//! files ([`copying`]), a dump's
//! names, record and pruning ([`dump`]), the files that stay beside a
//! recording's database ([`extra`]), the loader
//! ([`load`]), what a loaded log's threads ended with, for tests of real
//! runs ([`closes`]), finalizing the logs once their processes ended ([`finalize`]),
//! what they may say of each other ([`pairs`]), the scenario
//! runner's markers ([`markers`]), the video's own file ([`video`]), and the
//! calendar date of a time ([`date`]).
//!
//! Tier: vocabulary, of original code; it builds on every host. Start reading at `Recorder`, then `load`, `finalize` and `pairs`.
//!
//! - Every process of a recorded run writes its own log through its one recorder, which its start installs (`recorder::install`) and hands to every writer as a `&'static Recorder`; the installed one is read without being handed by `recorder::quit`, at a deliberate end, by `recorder::panicked`, and by `before::recorder`, for a call made before the start installs any or in a process that never does. A process that does not record installs `recorder::install_off`'s, and a test is handed `recorder::unrecorded()`, behind `test-support`; both write nothing.
//! - A recorder's life is recording, then stopped, never left. Every stop writes a `stopped` line with why, into the ring, which no disk stops.
//! - Lines are numbered in their process's log from 1; every line, written or lost, takes the next number. Lost lines are counted in a `gap` line, at which a recording ends. No writer waits for room.
//! - An item crossing between threads is a `Stamped<T>` (`verbatim-windows-calls`), made as its `send` or `receive` line is written, by a thread's `Turn` or by a `recorder::Carrier` of the closed list in that crate's `api::carrier`; the recorder's own writes are private, so nothing else writes a hand-off, an input or an observation. A test writes one through `recorder::testing`, behind `test-support`. With recording off the stamp is `Stamp::Off`, and a recording receiver that takes an item stamped `Off` writes its content, so no item is taken unrecorded.
//! - Raw values keep the type they came as; a float is its IEEE 754 bits; a string from outside is `Utf16`, whose unpaired surrogates a buffered value would refuse, so no kind's content is decoded through one. A hand-off's item is the JSON text its own `Serialize` wrote (`line::Json`), never a `serde_json::Value`.
//! - The loader owns the rules for what a log, a blob and a folder may hold: a blob is good when its bytes hash to its name; and each thread's lines keep to its spans, an input, its calls and their callbacks, and its loop's end (`reading/load/spans.rs`, `books/dev/src/explanation/design/replay.md`, "Spans"). A thread whose loop has no `over` line loads, since a process may end at any line; a `due` or `refused` line out of its place is the replay's to list. It refuses once, so a replay sees only loaded types.
//! - A recorder hands its sink each line with its number and whether it is an input line, and keeps the place of the thread's last input line in the thread's entry, so a `panic` line names it and a ring copies it into a panic slot. A ring's frames carry the recorder's numbers, so `load::load_dump` checks its own numbering against them. `ring::words` is the crate's one module of hand-written concurrency, the ring's seqlock and panic slots (Dickson, 2026-12-20); nothing else touches a ring's words.
//! - A ring is copied to files by `copying`, which is how every process of a recorded run records: a copier reads it through a `ring::RingReader`, which can reach no lock a writer takes, so no writer waits for it; and `load::load_frames` takes a log so copied for whole only where its frames run unbroken by the ring's own numbers to a quit's `stopped` line or to the end its parent's rest gives, never by a file's length.
//! - Where a log begins is one value, `load::Log::lacks`: a log that lacks its process's start, a wrapped ring's or one whose copying began in mid-run, says which lines it lacks. A replay of it starts only at a root part of `load::start_points`, and `load::startless` says that it holds none. A take of a line from before the copying began makes a checkpoint due (`Recorder::begin`).
//! - A log is read in one way, its frames forward and one at a time, each blob and line given on as it is read: `load::LogReader` gives them to the recording process, which follows the files as they grow and keeps none, and the loaders hold them and then check them. So a log's frames, header and process are checked as it is read, and the rules for its lines, and `pairs::check_pairs` for the messages between processes, wherever a recording is loaded.
//! - Finalizing changes no file. A process that `finalize::Told` finds named by another's log and that has none is not recorded, which the account says, as it does of a log that ends early.
//! - Limits: calls `verbatim-ia2` and `verbatim-win32` make below the Windows platform's own methods are not written, each method being one `call` with the facts it read; and the extension kinds (`guest`, `import`, `limit`, `guest_end`) come with the extensions phase's hosts.

// Unit tests may panic, index, cast and compute freely.
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]
#![forbid(unsafe_code)]

/// What a recording's folder holds beside its logs, and what is said of it.
mod folder {
    pub mod account;
    pub mod dump;
    pub mod extra;
    pub mod markers;
    pub mod video;
}
/// What is written loaded again, and its logs finalized and checked.
mod reading {
    pub mod closes;
    pub mod finalize;
    pub mod load;
    #[cfg(any(test, feature = "test-support"))]
    pub mod memory;
    pub mod pairs;
}
/// A process's own writing of its log: its recorder, its ring and the copy in files.
mod writing {
    pub mod copying;
    pub mod recorder;
    pub mod ring;
}
pub use folder::account;

/// What a process does before it has a recorder, or that has none for its life, as the
/// recording process has not.
pub mod before {
    use crate::recorder::{self, Recorder};

    /// The recorder to make such a call by, asked for at each call and never kept: one
    /// asked for before the process's start installs any writes nothing for its life,
    /// and one asked for after it is the one installed.
    #[must_use]
    pub fn recorder() -> &'static Recorder {
        recorder::get()
    }
}
pub use reading::closes;
pub use verbatim_windows_calls::blob;
pub use writing::copying;
pub mod date;
pub use folder::dump;
pub use folder::extra;
pub mod files;
pub use reading::finalize;
pub mod hash;
pub use folder::markers;
pub use reading::load;
#[cfg(any(test, feature = "test-support"))]
pub use reading::memory;
pub use reading::pairs;
pub use verbatim_recording_line::ids;
pub use verbatim_recording_line::line;
pub use verbatim_recording_line::threads;
pub mod replacing;
pub use folder::video;
pub use verbatim_windows_calls::raw;
pub use verbatim_windows_calls::start;
pub use verbatim_windows_calls::utf16;
pub use writing::recorder;
pub use writing::ring;

#[cfg(test)]
mod api_tests;
#[cfg(test)]
mod blob_tests;
#[cfg(test)]
mod tests;
