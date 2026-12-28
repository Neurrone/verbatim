//! The rules' format through the crate's public API: every load check, the
//! committed rules, and when a rule is judged.

#![allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used,
    clippy::wildcard_enum_match_arm
)]

mod advice;
mod cases;
mod checks;
mod evaluate;
mod files;
mod moments;
mod sent;
mod support;
mod supported;
