//! Changing the user's themes: saved, named, renamed and removed, and a sound
//! added to one.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::{RealDisk, Theme, files, is_plain_file_name};
use verbatim_windows_calls::api::FilesApi;

use super::package::sound_files;
use super::{
    LoadedTheme, MANIFEST, MAX_ID_LEN, ThemeError, find_theme, is_valid_theme_id, load_theme,
    theme_to_toml,
};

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

/// An id for a new theme named `name`: the name in lowercase with anything
/// but letters and digits made a hyphen, numbered when a theme already has
/// it.
pub fn theme_id_for_name<F: FilesApi>(files: &mut F, themes_dir: &Path, name: &str) -> String {
    let mut base = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            base.push(c);
        } else if !base.ends_with('-') && !base.is_empty() {
            base.push('-');
        }
    }
    let mut base = base.trim_end_matches('-').to_owned();
    base.truncate(MAX_ID_LEN - 4);
    if base.is_empty() {
        "theme".clone_into(&mut base);
    }
    let installed = files::folders(files, themes_dir);
    let taken = |id: &str| {
        id == Theme::DEFAULT_ID || installed.iter().any(|name| name.eq_ignore_ascii_case(id))
    };
    if !taken(&base) {
        return base;
    }
    let mut number = 2_u32;
    loop {
        let id = format!("{base}-{number}");
        if !taken(&id) {
            return id;
        }
        number = number.saturating_add(1);
    }
}

/// Makes a new theme named `name` based on `base`: a copy of its
/// settings, voice styles, gain, and description, and of the sound files in
/// its directory; a theme based on the built-in default theme starts with
/// no differences from it. Returns the new theme as loaded.
///
/// # Errors
///
/// Returns [`ThemeError::Io`] or [`ThemeError::Serialize`] when writing
/// fails, and [`ThemeError::AlreadyExists`] when a folder has the new theme's
/// id after all, as where the themes folder could not be listed.
pub fn new_theme<F: FilesApi<Blob: AsRef<[u8]>>>(
    files: &mut F,
    themes_dir: &Path,
    base: &LoadedTheme,
    name: &str,
) -> Result<LoadedTheme, ThemeError> {
    let id = theme_id_for_name(files, themes_dir, name);
    let made = themes_dir.join(&id);
    fs::create_dir_all(themes_dir)
        .map_err(|error| ThemeError::Io(themes_dir.to_path_buf(), error))?;
    fs::create_dir(&made).map_err(|error| {
        if error.kind() == io::ErrorKind::AlreadyExists {
            ThemeError::AlreadyExists(id.clone())
        } else {
            ThemeError::Io(made, error)
        }
    })?;
    let mut theme = Theme::new(id, name);
    theme.description.clone_from(&base.theme.description);
    theme.gain = base.theme.gain;
    theme.voice_styles.clone_from(&base.theme.voice_styles);
    if !base.theme.is_builtin() {
        theme.indications.clone_from(&base.theme.indications);
    }
    let dir = save_theme(themes_dir, &theme)?;
    if let Some(base_dir) = &base.dir {
        for file in sound_files(&theme) {
            let source = base_dir.join(&file);
            let sound =
                files::read(files, &source).map_err(|error| ThemeError::Io(source, error))?;
            if let Some(sound) = sound {
                let target = dir.join(&file);
                fs::write(&target, sound).map_err(|error| ThemeError::Io(target, error))?;
            }
        }
    }
    load_theme(files, themes_dir, &theme.id)
}

/// Gives the theme `id` a new name; its id, and so every reference to it,
/// stays.
///
/// # Errors
///
/// As [`find_theme`] and [`save_theme`].
pub fn rename_theme<F: FilesApi<Blob: AsRef<[u8]>>>(
    files: &mut F,
    themes_dir: &Path,
    id: &str,
    name: &str,
) -> Result<LoadedTheme, ThemeError> {
    let mut loaded = find_theme(files, themes_dir, id)?;
    if loaded.theme.is_builtin() {
        return Err(ThemeError::Builtin);
    }
    name.clone_into(&mut loaded.theme.name);
    save_theme(themes_dir, &loaded.theme)?;
    Ok(loaded)
}

/// Removes the theme `id` and its sounds. Whether a profile still uses it
/// is the caller's to check.
///
/// # Errors
///
/// Returns [`ThemeError::Builtin`] for the built-in default theme,
/// [`ThemeError::NotFound`] when it is not installed, and
/// [`ThemeError::Io`] when removing fails.
pub fn remove_theme<F: FilesApi<Blob: AsRef<[u8]>>>(
    files: &mut F,
    themes_dir: &Path,
    id: &str,
) -> Result<(), ThemeError> {
    if id == Theme::DEFAULT_ID {
        return Err(ThemeError::Builtin);
    }
    if !is_valid_theme_id(id) {
        return Err(ThemeError::InvalidId(id.to_owned()));
    }
    let dir = themes_dir.join(id);
    installed(files, themes_dir, id)?;
    fs::remove_dir_all(&dir).map_err(|error| ThemeError::Io(dir, error))
}

/// That the theme `id` has a manifest in the themes folder, or
/// [`ThemeError::NotFound`].
fn installed<F: FilesApi<Blob: AsRef<[u8]>>>(
    files: &mut F,
    themes_dir: &Path,
    id: &str,
) -> Result<(), ThemeError> {
    let manifest = themes_dir.join(id).join(MANIFEST);
    match files::read(files, &manifest) {
        Ok(Some(_)) => Ok(()),
        Ok(None) => Err(ThemeError::NotFound(id.to_owned())),
        Err(error) => Err(ThemeError::Io(manifest, error)),
    }
}

/// Copies the WAV file at `file` into the theme `id`'s directory and
/// returns the name the theme can use it by: its own name, or that name
/// numbered when the theme already has a different file by it.
///
/// # Errors
///
/// Returns [`ThemeError::NotAWav`] for a file not named `.wav`,
/// [`ThemeError::Builtin`] for the built-in default theme,
/// [`ThemeError::NotFound`] when the theme is not installed, and
/// [`ThemeError::Io`] when copying fails.
pub fn add_sound<F: FilesApi<Blob: AsRef<[u8]>>>(
    files: &mut F,
    themes_dir: &Path,
    id: &str,
    file: &Path,
) -> Result<String, ThemeError> {
    if id == Theme::DEFAULT_ID {
        return Err(ThemeError::Builtin);
    }
    let not_a_wav = || ThemeError::NotAWav(file.to_path_buf());
    let name = file
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| is_plain_file_name(name))
        .ok_or_else(not_a_wav)?;
    let (stem, extension) = name.rsplit_once('.').ok_or_else(not_a_wav)?;
    if !extension.eq_ignore_ascii_case("wav") {
        return Err(not_a_wav());
    }
    if !is_valid_theme_id(id) {
        return Err(ThemeError::NotFound(id.to_owned()));
    }
    installed(files, themes_dir, id)?;
    let dir = themes_dir.join(id);
    let contents = files::read(files, file)
        .and_then(|read| read.ok_or_else(|| io::ErrorKind::NotFound.into()))
        .map_err(|error| ThemeError::Io(file.to_path_buf(), error))?;
    // A name the theme does not have, or has for this same sound. One that
    // cannot be read is some other sound's, and is not written over.
    let mut free = |candidate: &str| {
        let path = dir.join(candidate);
        match files::read(files, &path) {
            Ok(existing) => Ok(existing.is_none_or(|existing| existing == contents)),
            Err(error) => Err(ThemeError::Io(path, error)),
        }
    };
    let mut chosen = name.to_owned();
    let mut number = 2_u32;
    while !free(&chosen)? {
        chosen = format!("{stem}-{number}.{extension}");
        number = number.saturating_add(1);
    }
    let target = dir.join(&chosen);
    fs::write(&target, &contents).map_err(|error| ThemeError::Io(target, error))?;
    Ok(chosen)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::themes::package::export_theme;
    use crate::themes::tests::{proofreading, temp_root};
    use verbatim_recording::files::Disk;
    use verbatim_windows_calls::api::{FilesObjects, FolderRead, Misses};
    use verbatim_windows_calls::start::FileRead;
    use verbatim_windows_calls::utf16::Utf16;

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
            (remove_theme(&mut Disk, &themes, "default"))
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

    #[test]
    fn a_new_theme_copies_its_base_and_its_sounds() {
        let root = temp_root("new");
        let themes = root.join("themes");
        let dir = save_theme(&themes, &proofreading()).expect("saves");
        fs::write(dir.join("ding.wav"), b"ding").expect("a sound");
        let base = find_theme(&mut Disk, &themes, "proofreading").expect("loads");

        let copy = new_theme(&mut Disk, &themes, &base, "Proofreading at night").expect("made");
        assert_eq!(copy.theme.id, "proofreading-at-night");
        assert_eq!(copy.theme.name, "Proofreading at night");
        assert_eq!(copy.theme.indications, base.theme.indications);
        assert_eq!(copy.problems, Vec::new());
        assert_eq!(
            fs::read(themes.join("proofreading-at-night").join("ding.wav")).expect("copied"),
            b"ding"
        );

        let from_default =
            new_theme(&mut Disk, &themes, &LoadedTheme::builtin(), "Proofreading").expect("made");
        assert_eq!(
            from_default.theme.id, "proofreading-2",
            "the id is numbered"
        );
        assert!(from_default.theme.indications.is_empty());

        let renamed = rename_theme(&mut Disk, &themes, "proofreading-2", "Plain").expect("renamed");
        assert_eq!(renamed.theme.id, "proofreading-2");
        assert_eq!(
            find_theme(&mut Disk, &themes, "proofreading-2")
                .expect("loads")
                .theme
                .name,
            "Plain"
        );
        remove_theme(&mut Disk, &themes, "proofreading-2").expect("removed");
        assert!(!themes.join("proofreading-2").exists());
    }

    /// Files whose folders cannot be listed, nor one file read.
    struct Refusing;

    impl Misses for Refusing {
        type Miss = <Disk as Misses>::Miss;
    }

    impl FilesObjects for Refusing {
        type Blob = <Disk as FilesObjects>::Blob;
    }

    impl FilesApi for Refusing {
        fn read(&mut self, path: &Utf16) -> Result<FileRead<Self::Blob>, Self::Miss> {
            if String::from_utf16_lossy(path.units()).ends_with("held.wav")
                && String::from_utf16_lossy(path.units()).contains("proofreading")
            {
                return Ok(FileRead::of(Err(io::ErrorKind::PermissionDenied.into())));
            }
            Disk.read(path)
        }

        fn list(&mut self, _folder: &Utf16) -> Result<FolderRead, Self::Miss> {
            Ok(FolderRead::Text(Utf16::from("refused")))
        }
    }

    /// A theme and a sound that are there are never written over because
    /// looking for them failed.
    #[test]
    fn what_could_not_be_looked_for_is_not_written_over() {
        let root = temp_root("refused");
        let themes = root.join("themes");
        let dir = save_theme(&themes, &proofreading()).expect("saves");
        let manifest = fs::read(dir.join(MANIFEST)).expect("reads");
        let made = new_theme(
            &mut Refusing,
            &themes,
            &LoadedTheme::builtin(),
            "Proofreading",
        );
        assert!(
            matches!(&made, Err(ThemeError::AlreadyExists(id)) if id == "proofreading"),
            "{made:?}"
        );
        assert_eq!(fs::read(dir.join(MANIFEST)).expect("reads"), manifest);

        fs::write(dir.join("held.wav"), b"its own").expect("a sound");
        let other = root.join("held.wav");
        fs::write(&other, b"another").expect("a sound");
        let added = add_sound(&mut Refusing, &themes, "proofreading", &other);
        assert!(matches!(added, Err(ThemeError::Io(..))), "{added:?}");
        assert_eq!(fs::read(dir.join("held.wav")).expect("reads"), b"its own");
    }

    #[test]
    fn a_sound_is_added_under_a_free_name() {
        let root = temp_root("add-sound");
        let themes = root.join("themes");
        save_theme(&themes, &proofreading()).expect("saves");
        let first = root.join("ding.wav");
        fs::write(&first, b"one").expect("write");
        assert_eq!(
            add_sound(&mut Disk, &themes, "proofreading", &first).expect("adds"),
            "ding.wav"
        );
        assert_eq!(
            add_sound(&mut Disk, &themes, "proofreading", &first).expect("adds"),
            "ding.wav",
            "the same file again is the same sound"
        );
        let other = root.join("other").join("ding.wav");
        fs::create_dir_all(other.parent().expect("parent")).expect("dir");
        fs::write(&other, b"two").expect("write");
        assert_eq!(
            add_sound(&mut Disk, &themes, "proofreading", &other).expect("adds"),
            "ding-2.wav"
        );
        let text = root.join("notes.txt");
        fs::write(&text, b"text").expect("write");
        assert_eq!(
            (add_sound(&mut Disk, &themes, "proofreading", &text))
                .err()
                .map(|error| error.to_string()),
            Some(format!("{} is not a WAV file", text.display()))
        );
    }
}
