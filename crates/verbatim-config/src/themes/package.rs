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

    const CALM: &[u8] = b"id = \"calm\"\nname = \"Calm\"\n";
    const NOTHING: [&str; 0] = [];

    /// Imports a package of `packed`, each a name and its contents, into the themes of
    /// `root`.
    fn import(root: &Path, packed: &[(&str, &[u8])]) -> Result<LoadedTheme, ThemeError> {
        let package = root.join("package.zip");
        let packed: Vec<_> = packed
            .iter()
            .map(|(name, contents)| ((*name).to_owned(), contents.to_vec()))
            .collect();
        package::write(&package, &packed).expect("writes");
        import_theme(&mut Disk, &package, &root.join("themes"))
    }

    /// The names of what `folder` holds, in order.
    fn names_in(folder: &Path) -> Vec<String> {
        let entries = fs::read_dir(folder).expect("a folder");
        let mut names: Vec<String> = entries
            .map(|entry| entry.expect("entry").file_name().into_string())
            .collect::<Result<_, _>>()
            .expect("names");
        names.sort();
        names
    }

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

        let again = import_theme(&mut Disk, &package, &themes);
        assert!(
            matches!(&again, Err(ThemeError::AlreadyExists(id)) if id == "proofreading"),
            "{again:?}"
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
        let manifest: &[u8] = b"id = \"odd\"\nname = \"\xFF\"\n";
        let imported = import(&root, &[(MANIFEST, manifest)]);
        assert!(
            matches!(&imported, Err(ThemeError::Package(_, why)) if why.contains("utf-8")),
            "{imported:?}"
        );
        assert_eq!(names_in(&root.join("themes")), NOTHING);
    }

    /// A theme's id names its folder, so one with a path in it, or too long for a
    /// name, installs nothing.
    #[test]
    fn a_package_installs_only_under_an_id_a_theme_can_have() {
        let root = temp_root("import-id");
        let longest = "a".repeat(64);
        let import = |id: &str| {
            let manifest = format!("id = \"{id}\"\nname = \"Odd\"\n");
            import(&root, &[(MANIFEST, manifest.as_bytes())])
        };
        for id in ["", "../odd", "Odd", &format!("{longest}a")] {
            let imported = import(id);
            assert!(
                matches!(&imported, Err(ThemeError::InvalidId(refused)) if refused == id),
                "{imported:?}"
            );
        }
        import(&longest).expect("the longest id is taken");
        assert_eq!(names_in(&root.join("themes")), [longest]);
    }

    /// A sound whose name is too long for a file fails the import once the manifest
    /// is written.
    #[test]
    fn an_import_that_fails_part_way_leaves_nothing() {
        let root = temp_root("import-part-way");
        let long = format!("{}.wav", "s".repeat(300));
        let imported = import(&root, &[(MANIFEST, CALM), (&long, b"soft")]);
        assert!(matches!(imported, Err(ThemeError::Io(..))), "{imported:?}");
        assert_eq!(names_in(&root.join("themes")), NOTHING);
    }

    /// A path with a slash leads into another folder, and one with backslashes out of
    /// the themes folder; Windows takes both.
    #[test]
    fn a_package_zipped_as_a_folder_imports_and_stray_paths_are_left_out() {
        let root = temp_root("import-folder");
        let imported = import(
            &root,
            &[
                ("calm/theme.toml", CALM),
                ("calm/soft.wav", b"soft"),
                ("calm/readme.txt", b"not a theme file"),
                ("calm/nested/deep.wav", b"deep"),
                ("calm/..\\..\\escape.wav", b"escape"),
            ],
        )
        .expect("imports");
        assert_eq!(imported.theme.name, "Calm");
        let themes = root.join("themes");
        assert_eq!(names_in(&themes), ["calm"]);
        assert_eq!(names_in(&themes.join("calm")), ["soft.wav", "theme.toml"]);
        assert!(!root.join("escape.wav").exists());
    }

    #[test]
    fn a_package_with_no_manifest_installs_nothing() {
        let root = temp_root("import-empty");
        let imported = import(&root, &[]);
        assert!(
            matches!(imported, Err(ThemeError::Package(..))),
            "{imported:?}"
        );
        assert_eq!(names_in(&root.join("themes")), NOTHING);
    }
}
