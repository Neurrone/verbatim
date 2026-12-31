//! Writing one of the user's themes, for tests alone while no page of Verbatim's does:
//! one that does brings a disk that records (`settings_disk`).

use std::fs;
use std::path::{Path, PathBuf};

use crate::{RealDisk, Theme};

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
    crate::store::write_atomic(&mut RealDisk, &dir.join(MANIFEST), text.as_bytes())
        .map_err(|(path, error)| ThemeError::Io(path, error))?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::themes::LoadedTheme;
    use crate::themes::package::export_theme;
    use crate::themes::tests::temp_root;
    use verbatim_recording::files::Disk;

    #[test]
    fn the_default_theme_is_never_written() {
        const BUILTIN: &str = "the built-in default theme cannot be changed";
        let root = temp_root("builtin");
        let themes = root.join("themes");
        assert_eq!(
            (save_theme(&themes, &Theme::builtin_default()))
                .err()
                .map(|error| error.to_string()),
            Some(BUILTIN.to_owned())
        );
        assert_eq!(
            (export_theme(
                &mut Disk,
                &LoadedTheme::builtin(),
                &root.join("default.zip")
            ))
            .err()
            .map(|error| error.to_string()),
            Some(BUILTIN.to_owned())
        );
    }
}
