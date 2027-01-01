//! How a control is read: by which interface, in which order, with which remote program,
//! and what is kept of it for later (ADR 0007, "The rewrite", "The processes"). Its front
//! door is a worker ([`worker::Worker`]), which takes a batch and gives it back some steps
//! further on, and an event is read as its callback hears it ([`event::Arrived`]) and as
//! a worker checks it ([`event::EventCheck`]).
//!
//! Tier: logic. It runs on the workers' and the callbacks' threads in the readers' processes, and in the replay, and has no thread of its own. What gives a worker its jobs, and keeps what it found, is `verbatim-reader-process`, which depends on this crate and never the other way. Start reading at `worker.rs`, then the `platform` and `execute` modules.
//!
//! - A property's read is said in `verbatim_windows_calls::property_rows` where it is plain, and otherwise is a rule in the property's own file under `facts`, which holds its reads for every API and its tests; the line that declares it says of each API how the property is read, or that it is not.
//! - The window a control was read in is an [`arena::ReadIn`], which only this crate makes, where it reads: an element its root keeps is lent to a worker with one, by `arena::Lent::of_kept`, so that none is paired with a window nothing was read in.
//! - A UI Automation event's check reads the facts of its window once, judges by them and places the element by them, so the window that Core is told of and the one the element is in cannot differ ([`event::CheckedEvent`]).
//! - A window read whole is seven calls, so a read is handed on: the one that says by which API a window is read places what was reached in it, unless an application was asked since, when the window may have gone and its handle name another. The properties of one MSAA object are one read of it, so they share its window's read whatever they ask of the application between (`values::AskedWindow`), as they share its role.
//! - A handler that takes every failure alike takes a replay's `CallError::Missed` as a failure too, so the replay's judge lists each miss and fails it.
//! - A worker's part (`Worker::checkpoint`) holds its arena and its call caches. Each element in a saved form is its recording id, and a type whose making is guarded is restored only inside `saved::restore` or `saved::restore_part` (`saved`'s docs).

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
mod edit;
pub mod event;
pub mod execute;
pub mod facts;
mod node;
pub mod platform;
pub mod programs;
pub mod run;
pub mod saved;
#[cfg(test)]
mod scripted;
mod selection;
mod text;
pub mod values;
mod window_classes;
pub mod worker;
