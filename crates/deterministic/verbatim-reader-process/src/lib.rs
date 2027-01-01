//! How a reader's process lives: the jobs it gives its workers, a stuck or panicked worker,
//! the elements it keeps, the messages waiting to be sent, its hooks and its
//! registrations (ADR 0007, "The rewrite", "The processes"). What a worker reads is
//! `verbatim-reading`'s.
//!
//! Tier: logic. It runs on the listener's and the outposts' threads in their processes and in the replay, and has no thread of its own; the workers that make calls are started by `verbatim-reader-shell`. Start reading at `reader.rs`.
//!
//! - A reader is a pure reducer plus workers that make calls: the reducer answers `step(input, now)` with effects, gives each worker one job at a time, and is stepped with what the job gave.
//! - `Crew` is the one owner of where a batch at a worker is, and a worker's id is never used twice; an abandoned worker is given no job again, and only the crew sees its outcome, so the roles see only completed workers.
//! - `Reader::retire` is the one transition that retires a worker, keyed by the worker and acting only on one a post holds now: a panic in its job (`Retired::Panicked`, uncounted, its request answered `Ended`) or a foreground stop (`Retired::Stuck`, counted in the abandonment limit); the crew's transition and the loss of the worker's ids happen together.
//! - What a worker does with a message is `job::Serving::take`, and what the main thread does with a worker is `shell::workers`, each the one body of the live reader and of its replay; `job::ToWorker` declares what a worker is sent. What the registration thread registers is what the protocol's `tell::event_source` says is heard, and what it does with what its root asks is `registration::Serving::take`, an event sink's body is `callbacks`', the listener's hooks are set by `win_event::set_hooks`, and a root's start is `shell::begin`, each likewise the one body of both. A reader's places on its pipe to Core are one count, `shell::SentPlaces`, which only the shell's neutral half steps as it sends, live and replayed.
//! - An event's element is kept by the reducer and lent to whichever worker reads it, so no worker's end loses it, and a kept element's id is recorded only by sending the message that tells it, so no element is kept for a message not sent.
//! - The outbox sends messages in order, a bounded number beyond what Core has stepped, and a newer event replaces an older one it merges with, by the kinds' table.
//! - A root is saved only through `quiet::Saves`, which a root's `quiet::Quiets` gives: it asks the root's own `quiet` for the `quiet::Quiet` token, which `Crew::quiet` gives only when no post holds a job, and opens the one scope the root's form is written in. The registration part is `Registrar::save`, and a worker's is `verbatim-reading`'s. The live shell asks a root for its part through `quiet::Saves`, from `shell::Waits::between`, which the replay never runs; a reader's root part's state is `quiet::RootPart`.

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

#[cfg(feature = "replay")]
pub mod bench;
pub mod callbacks;
pub mod crew;
pub mod heard;
pub mod ids;
pub mod job;
pub mod outbox;
pub mod quiet;
pub mod reader;
pub mod registration;
#[cfg(feature = "rig")]
pub mod rig;
pub mod role;
pub mod shell;
pub mod win_event;
