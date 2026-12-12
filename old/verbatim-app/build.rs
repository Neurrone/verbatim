//! Embeds the application manifest into `verbatim.exe`, puts the shared
//! sounds beside it, and records the commit it is built from for the
//! flight-recorder dump's header.
//!
//! wxWidgets checks at startup that the process declares Common Controls v6
//! and puts up a modal warning dialog when it does not — before any window
//! exists, which hangs GUI startup. The manifest also selects per-monitor
//! DPI awareness and the unelevated execution level.
//!
//! Done through the MSVC linker rather than a resource-compiler crate so the
//! workspace gains no build dependency and the ARM64 build works the
//! same way.
//!
//! The top-level `sounds` folder (the built-in default theme's sounds,
//! `sounds/readme.md`) is copied next to the executables in the
//! cargo target directory, where Verbatim looks for it beside itself and
//! where the end-to-end staging copies it from, as eSpeak NG's data is.

// A build script reports a failure by panicking, which fails the build
// (`docs/design/lints-and-unsafe.md`, section 1).
#![allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::exit,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::panic_in_result_fn,
    clippy::string_slice,
    clippy::unreachable,
    clippy::unwrap_in_result,
    clippy::unwrap_used
)]

use std::env;
use std::path::PathBuf;

#[path = "../../build-support/artifact_dir.rs"]
mod artifact_dir;
#[path = "../../build-support/sounds.rs"]
mod sounds;
#[path = "../../build-support/source_commit.rs"]
mod source_commit;

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
    sounds::copy_sounds(&manifest_dir.join("../../sounds"));
    source_commit::source_commit(&manifest_dir);

    // The one manifest, which the rewrite's Core embeds too.
    let manifest =
        manifest_dir.join("../../crates/verbatim-core-shell/verbatim-core-rewrite.exe.manifest");
    println!(
        "cargo:rerun-if-changed=../../crates/verbatim-core-shell/verbatim-core-rewrite.exe.manifest"
    );

    let target = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target != "msvc" {
        return;
    }
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    println!(
        "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
        manifest.display()
    );
}
