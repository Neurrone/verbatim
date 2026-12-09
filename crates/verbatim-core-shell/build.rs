//! Embeds the application manifest into `verbatim-core-rewrite.exe`, whose
//! main thread runs Verbatim's GUI.
//!
//! wxWidgets checks at startup that the process declares Common Controls v6
//! and puts up a modal warning dialog when it does not, before any window
//! exists, which hangs the GUI's start. The manifest also selects
//! per-monitor DPI awareness and the unelevated execution level, as the old
//! app's does.
//!
//! Done through the MSVC linker, as the old app's build script does, so the
//! workspace gains no build dependency and the ARM64 build works the same
//! way.

// A build script reports a failure by panicking, which fails the build
// (`docs/design/lints-and-unsafe.md`, section 1).
#![allow(clippy::expect_used)]

use std::env;
use std::path::PathBuf;

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let manifest = manifest_dir.join("verbatim-core-rewrite.exe.manifest");
    println!("cargo:rerun-if-changed=verbatim-core-rewrite.exe.manifest");
    if env::var("CARGO_CFG_TARGET_ENV").ok().as_deref() != Some("msvc") {
        return;
    }
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    println!(
        "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
        manifest.display()
    );
}
