//! The rules' format through the crate's public API: every load check, the
//! committed rules, and when a rule is judged.

#![allow(clippy::panic, clippy::unwrap_used, clippy::wildcard_enum_match_arm)]

mod cases;
mod checks;
mod files;
mod moments;
mod supported;
