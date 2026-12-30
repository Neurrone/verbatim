//! The replay of committed recordings, as they are and changed by the test, and the
//! program over one the test writes.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::wildcard_enum_match_arm
)]

mod broken;
mod debugging;
mod exit_keys;
mod idle;
mod past_core;
mod program;
