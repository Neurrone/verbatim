//! Verbatim's calls into Windows and applications
//! (`books/dev/src/reference/crates/verbatim-windows-calls.md`): the API
//! traits at that boundary, recorded and replayed by construction
//! ([`api`]), and the values the calls carry and a recording keeps of them:
//! raw values ([`raw`]), strings from outside ([`utf16`]), an object's
//! recording id ([`object`]), blobs ([`blob`]), an answer's JSON text
//! ([`json`]), why a call has no answer ([`failure`]) and a process's start ([`start`]). Split out of
//! `verbatim-protocol` so that a change to the messages does not rebuild
//! what only makes calls. It holds no Windows code: the wrapper crates
//! implement its traits.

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
        clippy::unwrap_used
    )
)]

pub mod api;
pub mod blob;
pub mod failure;
pub mod gone;
pub mod json;
pub mod object;
pub mod raw;
pub mod start;
pub mod utf16;
