//! The locale folder, read through a `FilesApi`: its languages and files
//! come from the folder's lists and reads, a folder that cannot be listed
//! is an error naming it, and a read a replay's recording lacks fails the
//! load.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::path::{Path, PathBuf};

use unic_langid::LanguageIdentifier;
use verbatim_recording::start::FileRead;
use verbatim_recording::utf16::Utf16;
use verbatim_windows_calls::api::{
    EntryKind, FilesApi, FolderEntry, FolderRead, Missed, Objects, Replayed, Unrecorded,
};

use crate::{Language, LocaleError, new_loader};

/// Folders and files as their lists and reads answer; a path it holds
/// neither as a folder nor as a file is a read a replay's recording lacks.
#[derive(Default)]
pub(crate) struct Folders {
    lists: BTreeMap<PathBuf, FolderRead>,
    reads: BTreeMap<PathBuf, FileRead<Vec<u8>>>,
}

impl Folders {
    /// A locale folder `base` holding one language, `language`, whose one
    /// file holds `ftl`.
    pub(crate) fn one_language(base: &Path, language: &str, ftl: &str) -> Self {
        Self::default()
            .folder(base, &[(language, EntryKind::Folder)])
            .folder(&base.join(language), &[("verbatim.ftl", EntryKind::File)])
            .file(
                &base.join(language).join("verbatim.ftl"),
                FileRead::Blob(ftl.as_bytes().to_vec()),
            )
    }

    pub(crate) fn folder(mut self, path: &Path, entries: &[(&str, EntryKind)]) -> Self {
        let entries = entries
            .iter()
            .map(|(name, kind)| FolderEntry {
                name: Utf16::from(*name),
                kind: *kind,
            })
            .collect();
        self.lists
            .insert(path.to_path_buf(), FolderRead::Entries(entries));
        self
    }

    pub(crate) fn file(mut self, path: &Path, read: FileRead<Vec<u8>>) -> Self {
        self.reads.insert(path.to_path_buf(), read);
        self
    }
}

impl Objects for Folders {
    type Element = Infallible;
    type Range = Infallible;
    type Object = Infallible;
    type Ia2 = Infallible;
    type Process = Infallible;
    type Request = Infallible;
    type Walker = Infallible;
    type Condition = Infallible;
    type Pattern = Infallible;
    type Ending = Infallible;
    type Blob = Vec<u8>;
    type Miss = Missed;
}

impl FilesApi for Folders {
    fn read(&mut self, path: &Utf16) -> Result<FileRead<Vec<u8>>, Missed> {
        self.reads
            .get(&path.path().ok_or_else(|| missed(path))?)
            .cloned()
            .ok_or_else(|| missed(path))
    }

    fn list(&mut self, folder: &Utf16) -> Result<FolderRead, Missed> {
        self.lists
            .get(&folder.path().ok_or_else(|| missed(folder))?)
            .cloned()
            .ok_or_else(|| missed(folder))
    }
}

/// A miss, as a replay of no recording gives it: only a replay makes one.
fn missed(path: &Utf16) -> Missed {
    Replayed::new(Unrecorded)
        .list(path)
        .expect_err("a replay of no recording answers no read")
}

fn tag(tag: &str) -> LanguageIdentifier {
    tag.parse().expect("a language tag")
}

fn german(base: &Path) -> Folders {
    Folders::default()
        .folder(
            base,
            &[("de", EntryKind::Folder), ("notes.txt", EntryKind::File)],
        )
        .folder(&base.join("de"), &[("verbatim.ftl", EntryKind::File)])
        .file(
            &base.join("de").join("verbatim.ftl"),
            FileRead::Blob(b"message-no-caret = Keine Einf\xc3\xbcgemarke\n".to_vec()),
        )
}

#[test]
fn a_language_is_found_by_the_folders_lists_and_loaded_from_its_read() {
    let base = Path::new("locale");
    let loader = new_loader();
    let languages = Language::read(&mut german(base), base, "de")
        .and_then(|language| language.load_into(&loader))
        .expect("German loads");
    assert_eq!(languages, [tag("de"), tag("en")]);
    assert_eq!(loader.get("message-no-caret"), "Keine Einfügemarke");
}

#[test]
fn a_locale_folder_that_cannot_be_listed_is_an_error_naming_it() {
    let base = Path::new("locale.txt");
    // ERROR_DIRECTORY, as Windows gives for a list of a file.
    let mut files = Folders::default();
    files
        .lists
        .insert(base.to_path_buf(), FolderRead::Code(267));
    let error = Language::read(&mut files, base, "de").expect_err("not listed");
    assert_eq!(
        error.to_string(),
        format!(
            "locale folder locale.txt cannot be listed: {}",
            std::io::Error::from_raw_os_error(267)
        )
    );
    assert!(std::error::Error::source(&error).is_none());
}

#[test]
fn a_read_the_recording_lacks_fails_the_load_naming_it() {
    let base = Path::new("locale");
    let mut files = german(base);
    let file = base.join("de").join("verbatim.ftl");
    files.reads.remove(&file);
    let loader = new_loader();
    let error = Language::read(&mut files, base, "de")
        .and_then(|language| language.load_into(&loader))
        .expect_err("missed");
    assert!(
        matches!(&error, LocaleError::Missed(path, _) if *path == file),
        "{error:?}"
    );
    assert_eq!(loader.get("message-no-caret"), "No caret");
}

#[test]
fn a_listed_file_that_cannot_be_read_is_left_out() {
    let base = Path::new("locale");
    // ERROR_ACCESS_DENIED.
    let mut files = german(base).file(&base.join("de").join("verbatim.ftl"), FileRead::Code(5));
    let loader = new_loader();
    let languages = Language::read(&mut files, base, "de")
        .and_then(|language| language.load_into(&loader))
        .expect("English loads");
    assert_eq!(languages, [tag("en")]);
    assert_eq!(loader.get("message-no-caret"), "No caret");
}
