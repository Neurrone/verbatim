//! What the rewrite's readers share: the calls they make
//! ([`platform::Platform`]), the step executor over them, the workers that
//! run it, and the rules of their messages to Core
//! (ADR 0007, "The rewrite", "The processes").
//!
//! Tier: logic. It runs on the listener's and the outposts' threads in their processes and in the replay, and has no thread of its own; the workers that make calls are started by `verbatim-reader-live`. Start reading at `reader.rs`, then the `platform` and `execute` modules.
//!
//! - A reader is a pure reducer plus workers that make calls: the reducer answers `step(input, now)` with effects, gives each worker one job at a time, and is stepped with what the job gave.
//! - `Crew` is the one owner of where a batch at a worker is, and a worker's id is never used twice; an abandoned worker is given no job again, and only the crew sees its outcome, so the roles see only completed workers.
//! - `Reader::retire` is the one transition that retires a worker, keyed by the worker and acting only on one a post holds now: a panic in its job (`Retired::Panicked`, uncounted, its request answered `Ended`) or a foreground stop (`Retired::Stuck`, counted in the abandonment limit); the crew's transition and the loss of the worker's ids happen together.
//! - What a worker does with a message is `job::Serving::take`, and what the main thread does with a worker is `shell::workers`, each the one body of the live reader and of its replay; `job::ToWorker` declares what a worker is sent. What the registration thread registers is what the protocol's `tell::event_source` says is heard, and what it does with what its root asks is `registration::Serving::take`, an event sink's body is `callbacks`', the listener's hooks are set by `win_event::set_hooks`, and a root's start is `shell::begin`, each likewise the one body of both. A reader's places on its pipe to Core are one count, `shell::SentPlaces`, which only the shell's neutral half steps as it sends, live and replayed.
//! - An event's element is kept by the reducer and lent to whichever worker reads it, so no worker's end loses it, and a kept element's id is recorded only by sending the message that tells it, so no element is kept for a message not sent.
//! - A property's read is said in `verbatim_windows_calls::property_rows` where it is plain, and otherwise is a rule in the property's own file under `facts`, which holds its reads for every API and its tests; the line that declares it says of each API how the property is read, or that it is not.
//! - The outbox sends messages in order, a bounded number beyond what Core has stepped, and a newer event replaces an older one it merges with, by the kinds' table.
//! - A handler that takes every failure alike takes a replay's `CallError::Missed` as a failure too, so the replay's judge lists each miss and fails it.
//! - A root is saved only through `quiet::Saves`, which a root's `quiet::Quiets` gives: it asks the root's own `quiet` for the `quiet::Quiet` token, which `Crew::quiet` gives only when no post holds a job, and opens the one scope the root's form is written in. A worker's part (`Worker::checkpoint`) holds its arena and its call caches, and the registration part is `Registrar::save`. The live shell asks a root for its part through `quiet::Saves`, from `shell::Waits::between`, which the replay never runs; a reader's root part's state is `quiet::RootPart`. Each element in a saved form is its recording id, and a type whose making is guarded is restored only inside `saved::restore` (`saved`'s docs).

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

pub mod answers;
pub mod api_reads;
pub mod arena;
#[cfg(feature = "replay")]
pub mod bench;
pub mod callbacks;
pub mod crew;
mod edit;
pub mod event;
pub mod execute;
pub mod facts;
pub mod heard;
pub mod ids;
pub mod job;
mod node;
pub mod outbox;
pub mod platform;
pub mod programs;
pub mod quiet;
pub mod reader;
pub mod registration;
#[cfg(feature = "rig")]
pub mod rig;
pub mod role;
pub mod run;
pub mod saved;
#[cfg(test)]
mod scripted;
mod selection;
pub mod shell;
mod text;
pub mod values;
pub mod win_event;
pub mod worker;

pub use node::nearest_window;
