//! What a process does by itself, shown in children: each test here runs this
//! executable again as its child, by the child test's name in this program.

// Tests may panic and expect freely.
#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    clippy::wildcard_enum_match_arm
)]

mod panics;
mod traced;
