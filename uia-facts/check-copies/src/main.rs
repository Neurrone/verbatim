//! Checks the copies uia-facts keeps of the main workspace's settings
//! (`uia-facts/readme.md`, "The workspace"). Cargo cannot inherit
//! `[workspace.dependencies]`, `[workspace.lints]` or a profile across
//! workspaces, so uia-facts copies them; a copy that drifts would build a
//! second `windows` into the shared target directory, or fail to reuse the
//! main build. It fails when any of these differ:
//!
//! - the windows-family entries of `[workspace.dependencies]` (version,
//!   `default-features` and features);
//! - `[workspace.lints]`;
//! - `[profile.dev]`, less the main root's overrides for single packages;
//! - a package of uia-facts' lock that the main lock holds at no such
//!   version and source, when the main lock names it or it is a
//!   third-party package;
//! - the top-level `env` blocks of `.github/workflows/ci.yml` and
//!   `.github/workflows/uia-facts.yml`, whose `CARGO*`, `RUST*`, `CC*`,
//!   `CFLAGS`, `CXX*` and `CMAKE*` variables are part of the build cache's
//!   key (`.github/actions/cargo-cache/action.yml`).
//!
//! Run from `uia-facts/` by `build.ps1`, after it derives the lock; the
//! comparison is `copies.rs`, whose table and workflow part `cargo xtask
//! ci` also runs.

// A developer tool, never shipped, which may panic as test code does
// (`docs/design/lints-and-unsafe.md`, section 1).
#![allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::exit,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::map_err_ignore,
    clippy::panic,
    clippy::panic_in_result_fn,
    clippy::string_slice,
    clippy::unreachable,
    clippy::unwrap_in_result,
    clippy::unwrap_used
)]

mod copies;

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let here = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let main_root = here.join("..");
    let mut failures = Vec::new();
    let checked = copies::tables(&here, &main_root, &mut failures)
        .and_then(|()| copies::lock(&here, &main_root, &mut failures));
    match checked {
        Ok(()) if failures.is_empty() => {
            println!("check-copies: the copies match the main workspace");
            ExitCode::SUCCESS
        }
        Ok(()) => {
            for failure in &failures {
                eprintln!("check-copies: {failure}");
            }
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("check-copies: {error}");
            ExitCode::FAILURE
        }
    }
}
