//! What a recording holds, apart from the recorder that writes it, so that
//! the code on a reducer's path that names a recording's values, the
//! readers' deciding layer over the API traits included, has no file,
//! thread or clock in reach (`docs/design/recording.md`, section 3.1, and
//! "The replay build's amendment"): a raw value, a string from outside as
//! its UTF-16 code units, an object's recording id, the ids and lines of a
//! recording, and the API traits with their typed calls.

#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::unwrap_in_result,
        clippy::unwrap_used
    )
)]

pub mod api;
pub mod blob;
pub mod ids;
pub mod line;
pub mod object;
pub mod raw;
pub mod start;
pub mod utf16;

pub use object::ObjectId;
