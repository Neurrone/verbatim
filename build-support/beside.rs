//! Puts a top-level folder of files that Verbatim reads as it runs beside the
//! executables in the cargo target directory, where Core looks for it beside
//! itself and where the end-to-end staging copies it from, as eSpeak NG's data
//! is. Included with `#[path]` by the build script of `verbatim-core-shell`,
//! whose Core reads them: `sounds`, the built-in default theme's, and
//! `extensions`, the built-in modules.

use std::path::Path;

use crate::{artifact_dir, copied_folder};

/// Makes the folder `name` beside the executables the same as `source`
/// ([`copied_folder::make_same`]).
pub fn put_beside(source: &Path, name: &str) {
    // Cargo looks at everything below a folder.
    println!("cargo:rerun-if-changed={}", source.display());
    let destination = artifact_dir::artifact_dir().join(name);
    copied_folder::make_same(source, &destination).unwrap_or_else(|error| {
        panic!(
            "copy {} to {}: {error}",
            source.display(),
            destination.display()
        )
    });
}
