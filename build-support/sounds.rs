//! Copies the top-level `sounds` folder (the built-in default theme's
//! sounds, `sounds/readme.md`) next to the executables in the cargo target
//! directory, where the reader looks for it beside itself and where the
//! end-to-end staging copies it from, as eSpeak NG's data is. Included
//! with `#[path]` by the build scripts of `verbatim-app` and
//! `verbatim-core-shell`, each of whose readers plays them.

use std::fs;
use std::path::Path;

use crate::artifact_dir;

/// Copies every file of `sounds` into a `sounds` folder next to the
/// executables, replacing only files whose contents differ, so a Verbatim
/// started from the target directory meanwhile never finds a sound
/// missing.
pub fn copy_sounds(sounds: &Path) {
    println!("cargo:rerun-if-changed={}", sounds.display());
    let destination = artifact_dir::artifact_dir().join("sounds");
    let copy = || -> std::io::Result<()> {
        fs::create_dir_all(&destination)?;
        for entry in fs::read_dir(sounds)? {
            let entry = entry?;
            if !entry.file_type()?.is_file() {
                continue;
            }
            let source = entry.path();
            println!("cargo:rerun-if-changed={}", source.display());
            let target = destination.join(entry.file_name());
            let contents = fs::read(&source)?;
            if fs::read(&target).ok().as_deref() != Some(contents.as_slice()) {
                fs::write(&target, contents)?;
            }
        }
        Ok(())
    };
    copy().unwrap_or_else(|error| {
        panic!(
            "copy the sounds from {} to {}: {error}",
            sounds.display(),
            destination.display()
        )
    });
}
