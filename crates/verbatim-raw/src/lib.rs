//! The raw values a recording holds, apart from the recording itself, so
//! that the neutral parse of a call's answer, which runs on a reducer's
//! path, reads them with no file, thread or clock in reach
//! (`docs/design/recording.md`, section 3.1): a raw value, a string from
//! outside as its UTF-16 code units, and an object's recording id.

#![cfg_attr(
    test,
    allow(
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::unwrap_used
    )
)]

pub mod object;
pub mod raw;
pub mod utf16;

pub use object::ObjectId;
