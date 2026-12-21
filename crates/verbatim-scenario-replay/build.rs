//! Records the commit the replay is built from, since a recording is kept only
//! by the build that made it.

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
