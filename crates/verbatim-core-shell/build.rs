//! Embeds the application manifest into `verbatim-core.exe`, whose
//! main thread runs Verbatim's GUI.
//!
//! wxWidgets checks at startup that the process declares Common Controls v6
//! and puts up a modal warning dialog when it does not, before any window
//! exists, which hangs the GUI's start. The manifest also selects
//! per-monitor DPI awareness and the unelevated execution level.
//!
//! Done through the linker, so the workspace gains no build dependency and
//! the ARM64 build works the same way.
//!
//! It puts the shared sounds and the built-in modules beside the executables
//! too, since Core's shell reads both from its folder, and records the commit
//! Core is built from, which its recording's header names.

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

#[path = "../../build-support/artifact_dir.rs"]
mod artifact_dir;
#[path = "../../build-support/beside.rs"]
mod beside;
#[path = "../../build-support/copied_folder.rs"]
mod copied_folder;
#[path = "../../build-support/source_commit.rs"]
mod source_commit;

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
    beside::put_beside(&manifest_dir.join("../../sounds"), "sounds");
    beside::put_beside(&manifest_dir.join("../../extensions"), "extensions");
    source_commit::source_commit(&manifest_dir);
    let manifest = manifest_dir.join("verbatim-core.exe.manifest");
    println!("cargo:rerun-if-changed=verbatim-core.exe.manifest");
    if env::var("CARGO_CFG_TARGET_ENV").ok().as_deref() != Some("msvc") {
        return;
    }
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    println!(
        "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
        manifest.display()
    );
}
