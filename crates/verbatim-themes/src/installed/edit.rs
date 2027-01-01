//! Writing one of the user's themes, for tests alone while no page of Verbatim's does:
//! one that does brings a disk that records.

use std::fs;
use std::path::{Path, PathBuf};

use verbatim_recording::replacing::{RealDisk, replace};

use crate::Theme;

use super::{MANIFEST, ThemeError, is_valid_theme_id, theme_to_toml};

/// Writes `theme`'s manifest to its directory in the themes folder,
/// creating the directory if need be, and returns the directory.
///
/// # Errors
///
/// Returns [`ThemeError::Builtin`] for the built-in default theme,
/// [`ThemeError::InvalidId`] for an id no theme can have, and
/// [`ThemeError::Io`] or [`ThemeError::Serialize`] when writing fails.
pub fn save_theme(themes_dir: &Path, theme: &Theme) -> Result<PathBuf, ThemeError> {
    if theme.is_builtin() {
        return Err(ThemeError::Builtin);
    }
    if !is_valid_theme_id(&theme.id) {
        return Err(ThemeError::InvalidId(theme.id.clone()));
    }
    let dir = themes_dir.join(&theme.id);
    fs::create_dir_all(&dir).map_err(|error| ThemeError::Io(dir.clone(), error))?;
    let text = theme_to_toml(theme).map_err(ThemeError::Serialize)?;
    replace(&mut RealDisk, &dir.join(MANIFEST), text.as_bytes())
        .map_err(|(path, error)| ThemeError::Io(path, error))?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LoadedTheme;
    use crate::installed::package::export_theme;
    use crate::installed::tests::{proofreading, temp_root};
    use verbatim_recording::files::Disk;

    /// The new manifest is whole beside the old one before it takes its place.
    #[test]
    fn a_manifest_is_replaced_by_a_rename() {
        let root = temp_root("replaced");
        let themes = root.join("themes");
        let dir = save_theme(&themes, &proofreading()).expect("saves");
        let manifest = dir.join(MANIFEST);
        let written = fs::read(&manifest).expect("reads");
        // No file can take the place of a folder.
        fs::remove_file(&manifest).expect("removes");
        fs::create_dir(&manifest).expect("a folder");
        let failed = save_theme(&themes, &proofreading());
        assert!(
            matches!(&failed, Err(ThemeError::Io(path, _)) if *path == manifest),
            "{failed:?}"
        );
        let beside = dir.join("theme.toml.tmp");
        assert_eq!(fs::read(beside).expect("reads"), written);
    }

    #[test]
    fn the_default_theme_is_never_written() {
        let root = temp_root("builtin");
        let saved = save_theme(&root.join("themes"), &Theme::builtin_default());
        assert!(matches!(saved, Err(ThemeError::Builtin)), "{saved:?}");
        let package = root.join("default.zip");
        let exported = export_theme(&mut Disk, &LoadedTheme::builtin(), &package);
        assert!(matches!(exported, Err(ThemeError::Builtin)), "{exported:?}");
    }
}
