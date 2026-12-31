//! Records the commit the guardian is built from, which its recording's
//! header names.

#![allow(
    clippy::disallowed_methods,
    reason = "a build script is no part of the program, whose calls are recorded"
)]
// A build script reports a failure by panicking, which fails the build.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::panic,
    clippy::string_slice
)]

use std::env;
use std::path::PathBuf;

#[path = "../../build-support/source_commit.rs"]
mod source_commit;

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
    source_commit::source_commit(&manifest_dir);
}
