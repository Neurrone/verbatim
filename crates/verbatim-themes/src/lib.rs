//! Themes: how each thing Verbatim can report is reported, as speech, a sound, both or
//! nothing, and the theme files beside the executable that say so.
//!
//! A [`Theme`] says it. [`find_theme`] and [`list_themes`] read the installed ones
//! through a `FilesApi`, so that each read Core makes is an input its recording holds.
//!
//! Tier: vocabulary. It has no thread. Start reading at `theme.rs`, then `installed.rs`.
//!
//! - Nothing of the product writes a theme yet: `save_theme`, `import_theme` and `export_theme` are built for tests alone, behind the `fixtures` feature, until the Theme page of the settings dialog uses them (`docs/roadmap/own-windows.md`, "The Theme page"). A manifest is written by `verbatim-recording`'s `replacing::replace`, as the settings file is, so that no failure loses the one there.
//! - An installed theme's id has one source, its directory's name; a package's id is its manifest's, which `export_theme` writes from the directory's name.
//! - A theme stores only where it differs from the built-in default, which cannot be changed; what loading a theme finds wrong is listed as [`ThemeProblem`]s, never refused, and an indication whose sound is unavailable is spoken instead.
//! - `import_theme` takes only the manifest and WAV files with plain names, within fixed limits, unpacks into a staging directory beside the themes and renames it into place, so a failure installs nothing.

#![forbid(unsafe_code)]
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::todo,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]

mod files;
mod installed;
#[cfg(any(test, feature = "fixtures"))]
mod package;
mod theme;

pub use installed::*;
pub use theme::*;

/// Folder name of the user's themes folder next to the executable: one
/// directory per theme, named by its id.
pub const THEMES_DIR: &str = "themes";
/// Folder name of the shared sounds next to the executable, which the
/// built-in default theme plays and any theme may name.
pub const SOUNDS_DIR: &str = "sounds";
