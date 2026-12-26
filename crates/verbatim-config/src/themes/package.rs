//! A theme's package: imported, and exported.

use std::fs;
use std::io;
use std::path::Path;

use crate::{SoundSource, Theme, files, is_plain_file_name};
use verbatim_windows_calls::api::FilesApi;

use super::{LoadedTheme, MANIFEST, ThemeError, is_valid_theme_id, load_theme, parse_theme};
use crate::package;

/// Installs the theme package at `package` into the themes folder: its
/// manifest and the WAV files beside it, nothing else, in a directory
/// named by the manifest's id, the one id a package carries, which
/// [`export_theme`] writes from the exported theme's directory. Returns the
/// theme as loaded.
///
/// # Errors
///
/// Returns [`ThemeError::Package`] when the package cannot be read or has
/// no manifest, [`ThemeError::Parse`] when the manifest is not one,
/// [`ThemeError::InvalidId`] or [`ThemeError::AlreadyExists`] when its id
/// is unusable or taken (the built-in default theme's included), and
/// [`ThemeError::Io`] when installing fails; nothing is left installed
/// then.
pub fn import_theme<F: FilesApi<Blob: AsRef<[u8]>>>(
    files: &mut F,
    package: &Path,
    themes_dir: &Path,
) -> Result<LoadedTheme, ThemeError> {
    let packed = package::read(package, MANIFEST, |name| {
        name == MANIFEST
            || name
                .rsplit_once('.')
                .is_some_and(|(_, extension)| extension.eq_ignore_ascii_case("wav"))
    })
    .map_err(|error| ThemeError::Package(package.to_path_buf(), error))?;
    let unusable = |why| ThemeError::Package(package.to_path_buf(), why);
    let manifest = packed
        .iter()
        .find(|(name, _)| name == MANIFEST)
        .map(|(_, contents)| str::from_utf8(contents))
        .ok_or_else(|| unusable(format!("no {MANIFEST}")))?
        .map_err(|error| unusable(format!("{MANIFEST}: {error}")))?;
    let (theme, _) =
        parse_theme(manifest).map_err(|error| ThemeError::Parse(package.join(MANIFEST), error))?;
    if !is_valid_theme_id(&theme.id) {
        return Err(ThemeError::InvalidId(theme.id));
    }
    let dir = themes_dir.join(&theme.id);
    if theme.is_builtin()
        || files::folders(files, themes_dir)
            .iter()
            .any(|name| name.eq_ignore_ascii_case(&theme.id))
    {
        return Err(ThemeError::AlreadyExists(theme.id));
    }
    // Unpacked beside its place and moved there whole, so a failure part
    // way leaves nothing installed.
    let staging = themes_dir.join(format!(".{}.import", theme.id));
    let _ = fs::remove_dir_all(&staging);
    let installed = fs::create_dir_all(&staging)
        .map_err(|error| ThemeError::Io(staging.clone(), error))
        .and_then(|()| {
            for (name, contents) in &packed {
                let path = staging.join(name);
                fs::write(&path, contents).map_err(|error| ThemeError::Io(path, error))?;
            }
            fs::rename(&staging, &dir).map_err(|error| ThemeError::Io(dir.clone(), error))
        });
    if let Err(error) = installed {
        let _ = fs::remove_dir_all(&staging);
        return Err(error);
    }
    load_theme(files, themes_dir, &theme.id)
}

/// Writes `theme` as a theme package at `package`: its manifest, with the
/// id the theme was loaded by (its directory's name) in place of whatever
/// id the file holds, so [`import_theme`] installs it under that id; and
/// the sound files its directory holds that it uses. Only the id changes:
/// the rest of the manifest, its comments, key order and any indication
/// this version does not know, is kept as written. Sounds it takes from
/// the shared sounds are not included, since every installation has them.
///
/// # Errors
///
/// Returns [`ThemeError::Builtin`] for the built-in default theme,
/// [`ThemeError::Io`] when a file cannot be read, and
/// [`ThemeError::Package`] when the manifest is not TOML or writing the
/// package fails.
pub fn export_theme<F: FilesApi<Blob: AsRef<[u8]>>>(
    files: &mut F,
    theme: &LoadedTheme,
    package: &Path,
) -> Result<(), ThemeError> {
    let Some(dir) = &theme.dir else {
        return Err(ThemeError::Builtin);
    };
    let path = dir.join(MANIFEST);
    let text = files::text(files, &path)
        .and_then(|text| text.ok_or_else(|| io::ErrorKind::NotFound.into()))
        .map_err(|error| ThemeError::Io(path.clone(), error))?;
    let mut manifest: toml_edit::DocumentMut = text
        .parse()
        .map_err(|error| ThemeError::Package(path, format!("{error}")))?;
    manifest.insert("id", toml_edit::value(theme.theme.id.as_str()));
    let mut packed = vec![(MANIFEST.to_owned(), manifest.to_string().into_bytes())];
    for file in sound_files(&theme.theme) {
        let path = dir.join(&file);
        let contents = files::read(files, &path).map_err(|error| ThemeError::Io(path, error))?;
        packed.extend(contents.map(|contents| (file, contents)));
    }
    package::write(package, &packed)
        .map_err(|error| ThemeError::Package(package.to_path_buf(), error))
}

/// The plain file names of the sounds `theme` names, each once.
pub(super) fn sound_files(theme: &Theme) -> Vec<String> {
    let mut files: Vec<String> = theme
        .indications
        .values()
        .filter_map(|setting| match &setting.sound {
            Some(SoundSource::File(file)) if is_plain_file_name(file) => Some(file.clone()),
            _ => None,
        })
        .collect();
    files.sort();
    files.dedup();
    files
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::themes::edit::save_theme;
    use crate::themes::find_theme;
    use crate::themes::tests::{proofreading, temp_root};
    use verbatim_recording::files::Disk;

    #[test]
    fn a_theme_exported_and_imported_is_the_same_theme() {
        let root = temp_root("export-import");
        let themes = root.join("themes");
        let dir = save_theme(&themes, &proofreading()).expect("saves");
        fs::write(dir.join("ding.wav"), b"ding").expect("a sound");
        fs::write(dir.join("unused.wav"), b"unused").expect("a sound it does not use");
        let original = find_theme(&mut Disk, &themes, "proofreading").expect("loads");
        let package = root.join("proofreading.zip");
        export_theme(&mut Disk, &original, &package).expect("exports");

        assert_eq!(
            (import_theme(&mut Disk, &package, &themes))
                .err()
                .map(|error| error.to_string()),
            Some("a theme with the id `proofreading` is installed".to_owned())
        );
        let elsewhere = root.join("elsewhere");
        fs::create_dir_all(&elsewhere).expect("dir");
        let imported = import_theme(&mut Disk, &package, &elsewhere).expect("imports");
        assert_eq!(imported.theme, original.theme);
        assert_eq!(imported.problems, Vec::new());
        let installed = elsewhere.join("proofreading");
        assert_eq!(
            fs::read(installed.join("ding.wav")).expect("unpacked"),
            b"ding"
        );
        assert!(!installed.join("unused.wav").exists());
    }

    /// A theme folder copied and renamed by hand keeps its old id in its
    /// manifest; its id is the folder's name, and export carries that id,
    /// so import installs it under the same id. Only the id changes: the
    /// author's comments and key order are kept.
    #[test]
    fn a_theme_exports_and_imports_under_its_directory_name() {
        let root = temp_root("export-renamed");
        let themes = root.join("themes");
        let dir = themes.join("copied");
        fs::create_dir_all(&dir).expect("dir");
        fs::write(
            dir.join(MANIFEST),
            "# Proofreading, by sound.\nname = \"Proofreading\"\nid = \"proofreading\"\n\n\
             [indications.spelling-error] # the one that matters\n\
             report = \"sound\"\nsound = \"ding.wav\"\n",
        )
        .expect("a manifest copied by hand");
        fs::write(dir.join("ding.wav"), b"ding").expect("a sound");
        let copied = find_theme(&mut Disk, &themes, "copied").expect("loads");
        assert_eq!(copied.theme.id, "copied");
        let package = root.join("copied.zip");
        export_theme(&mut Disk, &copied, &package).expect("exports");
        let files = package::read(&package, MANIFEST, |name| name == MANIFEST).expect("reads");
        let manifests: Vec<(&str, &str)> = files
            .iter()
            .map(|(name, contents)| {
                (
                    name.as_str(),
                    std::str::from_utf8(contents).expect("the manifest is text"),
                )
            })
            .collect();
        assert_eq!(
            manifests,
            [(
                MANIFEST,
                "# Proofreading, by sound.\nname = \"Proofreading\"\nid = \"copied\"\n\n\
                 [indications.spelling-error] # the one that matters\n\
                 report = \"sound\"\nsound = \"ding.wav\"\n"
            )]
        );

        let elsewhere = root.join("elsewhere");
        fs::create_dir_all(&elsewhere).expect("dir");
        let imported = import_theme(&mut Disk, &package, &elsewhere).expect("imports");
        assert_eq!(imported.theme, copied.theme);
        assert_eq!(
            fs::read(elsewhere.join("copied").join("ding.wav")).expect("unpacked"),
            b"ding"
        );
        assert!(!elsewhere.join("proofreading").exists());
    }

    /// A manifest that is not UTF-8, which no installed theme's is read from,
    /// installs nothing.
    #[test]
    fn a_package_whose_manifest_is_not_text_installs_nothing() {
        let root = temp_root("import-not-text");
        let themes = root.join("themes");
        let package = root.join("odd.zip");
        let manifest = b"id = \"odd\"\nname = \"\xFF\"\n".to_vec();
        package::write(&package, &[(MANIFEST.to_owned(), manifest)]).expect("writes");
        let imported = import_theme(&mut Disk, &package, &themes);
        assert!(
            matches!(&imported, Err(ThemeError::Package(_, why)) if why.contains("utf-8")),
            "{imported:?}"
        );
        assert!(!themes.join("odd").exists());
    }

    #[test]
    fn a_package_zipped_as_a_folder_imports_and_stray_paths_are_left_out() {
        use std::io::Write as _;
        let root = temp_root("import-folder");
        let themes = root.join("themes");
        let package = root.join("calm.zip");
        {
            let file = fs::File::create(&package).expect("create");
            let mut zip = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();
            for (name, contents) in [
                ("calm/theme.toml", "id = \"calm\"\nname = \"Calm\"\n"),
                ("calm/soft.wav", "soft"),
                ("calm/readme.txt", "not a theme file"),
                ("calm/nested/deep.wav", "deep"),
            ] {
                zip.start_file(name, options).expect("start");
                zip.write_all(contents.as_bytes()).expect("write");
            }
            zip.finish().expect("finish");
        }
        let imported = import_theme(&mut Disk, &package, &themes).expect("imports");
        assert_eq!(imported.theme.name, "Calm");
        let dir = themes.join("calm");
        let mut names: Vec<String> = fs::read_dir(&dir)
            .expect("installed")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .into_string()
                    .expect("name")
            })
            .collect();
        names.sort();
        assert_eq!(names, ["soft.wav", "theme.toml"]);
        assert!(!themes.join(".calm.import").exists());

        let empty = root.join("empty.zip");
        zip::ZipWriter::new(fs::File::create(&empty).expect("create"))
            .finish()
            .expect("finish");
        assert_eq!(
            (import_theme(&mut Disk, &empty, &themes))
                .err()
                .map(|error| error.to_string()),
            Some(format!("theme package {}: no theme.toml", empty.display()))
        );
    }
}
