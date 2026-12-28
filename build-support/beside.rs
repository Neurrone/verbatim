//! Puts a top-level folder of files that Verbatim reads as it runs beside the
//! executables in the cargo target directory, where Core looks for it beside
//! itself and where the end-to-end staging copies it from, as eSpeak NG's data
//! is. Included with `#[path]` by the build script of `verbatim-core-shell`,
//! whose Core reads them: `sounds`, the built-in default theme's, and
//! `extensions`, the built-in modules.

use std::fs;
use std::io;
use std::path::Path;

use crate::artifact_dir;

/// Makes the folder `name` beside the executables the same as `source`:
/// replaces only files whose contents differ, so a Verbatim started from the
/// target directory meanwhile never finds one missing, and removes what
/// `source` lacks, since Core would load a module that no longer ships.
pub fn put_beside(source: &Path, name: &str) {
    // Cargo looks at everything below a folder.
    println!("cargo:rerun-if-changed={}", source.display());
    let destination = artifact_dir::artifact_dir().join(name);
    same(source, &destination).unwrap_or_else(|error| {
        panic!(
            "copy {} to {}: {error}",
            source.display(),
            destination.display()
        )
    });
}

fn same(source: &Path, destination: &Path) -> io::Result<()> {
    fs::create_dir_all(destination)?;
    for entry in fs::read_dir(destination)? {
        let entry = entry?;
        let kept = source.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            if !kept.is_dir() {
                fs::remove_dir_all(entry.path())?;
            }
        } else if !kept.is_file() {
            fs::remove_file(entry.path())?;
        }
    }
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let target = destination.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            same(&entry.path(), &target)?;
            continue;
        }
        let contents = fs::read(entry.path())?;
        if fs::read(&target).ok().as_deref() != Some(contents.as_slice()) {
            fs::write(&target, contents)?;
        }
    }
    Ok(())
}
