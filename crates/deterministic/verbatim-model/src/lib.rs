//! Normalized accessibility model.
//!
//! Verbatim's own vocabulary — roles, states, properties, the ids objects
//! are known by, events, structured utterances, and gesture
//! identifiers — defined as a superset that every backend (UIA, MSAA/IA2,
//! later JAB) maps into. The reducer, browse mode, extensions, and all tests
//! speak this model only. This crate has no I/O dependencies by design;
//! serde derives exist so the same types travel over the Core-outpost pipe,
//! the control plane, and recordings unchanged.
//!
//! Tier: vocabulary. It has no I/O and no thread; serde derives let the same types travel over the Core and reader pipes and the control plane unchanged. Start reading at `lib.rs`'s module list; `limits`, `responder` and `core_thread` hold the rules every process shares.
//!
//! - A number a window or a process is named by is parsed once into a type that refuses 0 (`Pid::known`), and `property::Number` refuses a value that is not finite, so no later code checks either.
//! - Of Windows' own numbers it holds only those that Core reads, which `core_windows_numbers!` lists. How an API is asked, and its numbers, are the readers' and `verbatim-windows-calls`'; only review keeps them out of here, since the tiers' check reads dependencies.
//! - `TraceId` has one text form, which serde writes too, so one search finds a trace in every log, message and recording.
//! - A limit a slow application is waited for by lives in `limits`, each longer than everything inside it plus a margin, with a compile-time assertion for each nesting; the readers keep no deadline of their own.
//! - A request answered in process is a `Responder`, whose drop answers "gone", so no request is lost; across processes a killed child runs no drop, so Core's request table answers.
//! - What Core and speech tell each other of synthesizers is `synth`'s, since neither's crate can hold it for the other: Core keeps no Windows or audio dependency, and speech depends on Core. For a like reason `gui_end` holds what the recorded call that waits for the GUI's end answers, which `verbatim-windows-calls` and `verbatim-settings`' `gui` both name.
//! - A length of time a person reads is shown through `Tenths`; data keeps its microseconds.

#![forbid(unsafe_code)]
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
        clippy::todo,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]

pub mod act;
pub mod class;
mod core_thread;
mod event;
mod format;
mod gesture;
mod gui_end;
mod key_seq;
mod limits;
mod names;
pub mod objects;
pub mod pids;
pub mod property;
pub mod required;
pub mod responder;
mod settings;
mod speech;
pub mod steps;
pub mod stroke;
pub mod synth;
mod tenths;
mod terminal;
mod text;
mod trace;
mod tree;
mod version;
pub mod window;
pub mod windows_numbers;

pub use core_thread::*;
pub use event::*;
pub use format::*;
pub use gesture::*;
pub use gui_end::*;
pub use key_seq::*;
pub use limits::*;
pub use settings::*;
pub use speech::*;
pub use tenths::*;
pub use terminal::*;
pub use text::*;
pub use trace::*;
pub use tree::*;
pub use version::*;

/// The title of `verbatim-gui`'s hidden main frame, the window a new
/// instance finds to replace a running one. Not localized, so a Verbatim
/// in any language finds one in any other.
pub const HIDDEN_FRAME_TITLE: &str = "Verbatim";
