//! The locale folder, read through a `FilesApi`: its languages and files
//! come from the folder's lists and reads, a folder that cannot be listed
//! is an error naming it, and a read a replay's recording lacks fails the
//! load.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use unic_langid::LanguageIdentifier;
use verbatim_recording::start::FileRead;
use verbatim_recording::utf16::Utf16;
use verbatim_windows_calls::api::{
    EntryKind, FilesApi, FilesObjects, FolderEntry, FolderRead, Missed, Misses, Replayed,
    Unrecorded,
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

impl Misses for Folders {
    type Miss = Missed;
}

impl FilesObjects for Folders {
    type Blob = Vec<u8>;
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
        .and_then(|(language, _)| language.load_into(&loader))
        .expect("German loads");
    assert_eq!(languages, [tag("de"), tag("en")]);
    assert_eq!(loader.get("message-no-caret"), "Keine Einfügemarke");
    assert_eq!(loader.get("menu-exit"), "E&xit", "which German lacks");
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
        .and_then(|(language, _)| language.load_into(&loader))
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
        .and_then(|(language, _)| language.load_into(&loader))
        .expect("English loads");
    assert_eq!(languages, [tag("en")]);
    assert_eq!(loader.get("message-no-caret"), "No caret");
}

/// Loads `asked` from `files`' folder `locale`, giving the languages loaded
/// and what the message of no caret then says.
fn load(files: &mut Folders, asked: &str) -> (Vec<LanguageIdentifier>, String) {
    let loader = new_loader();
    let languages = Language::read(files, Path::new("locale"), asked)
        .and_then(|(language, _)| language.load_into(&loader))
        .expect("it loads");
    (languages, loader.get("message-no-caret"))
}

/// A folder's name is a tag in any spelling, NVDA's with an underscore and
/// one of another case among them, and so is what the setting asks for.
#[test]
fn a_folder_spelled_otherwise_than_its_tag_is_loaded() {
    let base = Path::new("locale");
    for (folder, asked, loaded) in [
        ("pt_BR", "pt-BR", "pt-BR"),
        ("pt_BR", "pt_BR", "pt-BR"),
        ("PT-br", "pt-BR", "pt-BR"),
        ("DE", "de", "de"),
        ("de_CH", "de", "de-CH"),
        ("zh_hant_tw", "zh-Hant-TW", "zh-Hant-TW"),
        ("de-1996-1901", "de-1901-1996", "de-1901-1996"),
    ] {
        let mut files = Folders::one_language(base, folder, "message-no-caret = Translated\n");
        assert_eq!(
            load(&mut files, asked),
            (vec![tag(loaded), tag("en")], "Translated".to_owned()),
            "{asked} from {folder}"
        );
    }
}

/// A folder whose name is no tag is left out, and the languages beside it
/// load.
#[test]
fn a_folder_whose_name_is_no_tag_is_left_out() {
    let base = Path::new("locale");
    let mut files = german(base)
        .folder(
            base,
            &[
                ("backup of de", EntryKind::Folder),
                ("de", EntryKind::Folder),
            ],
        )
        .folder(
            &base.join("backup of de"),
            &[("verbatim.ftl", EntryKind::File)],
        )
        .file(
            &base.join("backup of de").join("verbatim.ftl"),
            FileRead::Blob(b"message-no-caret = Backup\n".to_vec()),
        );
    assert_eq!(
        load(&mut files, "de"),
        (vec![tag("de"), tag("en")], "Keine Einfügemarke".to_owned())
    );
}

/// A language's folder without Verbatim's file, empty or holding others, is
/// no translation, so English speaks.
#[test]
fn a_folder_without_verbatims_file_loads_nothing() {
    let base = Path::new("locale");
    for held in [&[][..], &[("nvda.ftl", EntryKind::File)]] {
        let mut files = Folders::default()
            .folder(base, &[("pt_BR", EntryKind::Folder)])
            .folder(&base.join("pt_BR"), held)
            .file(
                &base.join("pt_BR").join("nvda.ftl"),
                FileRead::Blob(b"message-no-caret = Other\n".to_vec()),
            );
        assert_eq!(
            load(&mut files, "pt-BR"),
            (vec![tag("en")], "No caret".to_owned())
        );
    }
}

/// Of several folders of one tag, the one spelled as the tag is wins, or else
/// the first by name, whichever order they are listed in; one without the
/// file hides no other's.
#[test]
fn one_folder_of_several_of_one_tag_is_chosen() {
    let base = Path::new("locale");
    for (folders, without, chosen) in [
        (&["PT-BR", "pt-BR", "pt_BR"][..], None, "pt-BR"),
        (&["pt_BR", "pt-BR", "PT-BR"], None, "pt-BR"),
        (&["pt_br", "PT_BR"], None, "PT_BR"),
        (&["pt-BR", "pt_BR"], Some("pt-BR"), "pt_BR"),
    ] {
        let listed: Vec<_> = folders
            .iter()
            .map(|name| (*name, EntryKind::Folder))
            .collect();
        let mut files = Folders::default().folder(base, &listed);
        for name in folders {
            let folder = base.join(name);
            files = if without == Some(*name) {
                files.folder(&folder, &[])
            } else {
                files
                    .folder(&folder, &[("verbatim.ftl", EntryKind::File)])
                    .file(
                        &folder.join("verbatim.ftl"),
                        FileRead::Blob(format!("message-no-caret = {name}\n").into_bytes()),
                    )
            };
        }
        assert_eq!(
            load(&mut files, "pt-BR"),
            (vec![tag("pt-BR"), tag("en")], chosen.to_owned()),
            "{folders:?}"
        );
    }
}

/// What English says where no translation was loaded.
fn english() -> (Vec<LanguageIdentifier>, String) {
    (vec![tag("en")], "No caret".to_owned())
}

/// What [`german`] says.
fn keine() -> (Vec<LanguageIdentifier>, String) {
    (vec![tag("de"), tag("en")], "Keine Einfügemarke".to_owned())
}

/// A folder's name can be a tag whose own spelling is read as another tag, or
/// as none: the variants of `de-saved-copy` are written in order, and `copy`
/// is then a script. No such folder is a language, whether the good one
/// beside it, one missing or the folder itself is asked for.
#[test]
fn a_folder_whose_tags_spelling_is_another_tag_is_left_out() {
    let base = Path::new("locale");
    let entries = |name| [("de", EntryKind::Folder), (name, EntryKind::Folder)];
    for bad in ["de-saved-copy", "de_Saved_Copy", "en-saved-copy"] {
        let alone = || Folders::one_language(base, bad, "message-no-caret = Copy\n");
        let beside = || {
            let mut files = german(base);
            let copy = alone();
            files.lists.extend(copy.lists);
            files.reads.extend(copy.reads);
            files.folder(base, &entries(bad))
        };
        for asked in ["de", bad] {
            assert_eq!(load(&mut alone(), asked), english(), "{asked} from {bad}");
        }
        assert_eq!(load(&mut beside(), "de"), keine(), "de beside {bad}");
        let asked = if bad.starts_with("de") {
            keine()
        } else {
            english()
        };
        assert_eq!(load(&mut beside(), bad), asked, "{bad} beside de");
    }
}

/// A file whose text would end the process in Fluent's parser is left out,
/// whichever language is asked for.
#[test]
fn a_file_fluents_parser_panics_at_is_left_out() {
    let base = Path::new("locale");
    for escape in [
        r"\u20é",
        r"\ué",
        r"\U01F60é",
        r"\\\u20é",
        r#"\"\{\u00e9\u20é"#,
    ] {
        let ftl = format!("menu-exit = Ende\nmessage-no-caret = {{ \"{escape}\" }}\n");
        assert_eq!(
            load(&mut Folders::one_language(base, "de", &ftl), "de"),
            english(),
            "{escape}"
        );
        let mut beside = Folders::one_language(base, "de-CH", &ftl);
        let good = german(base);
        beside.lists.extend(good.lists);
        beside.reads.extend(good.reads);
        let mut beside = beside.folder(
            base,
            &[("de", EntryKind::Folder), ("de-CH", EntryKind::Folder)],
        );
        for asked in ["de", "de-CH"] {
            assert_eq!(load(&mut beside, asked), keine(), "{asked}: {escape}");
        }
    }
}

/// Text near that fault, which Fluent reads or refuses without a panic, is
/// loaded.
#[test]
fn a_file_fluents_parser_survives_is_loaded() {
    let base = Path::new("locale");
    for near in [
        // Escapes that are whole, before a character that is not ASCII.
        r#"menu-exit = { "\u20ACé" }{ "\U01F60Aé" }"#,
        // An escaped backslash, then text.
        r#"menu-exit = { "\\u20é" }"#,
        // Short before an ASCII character, or at the end: an error, no panic.
        r#"menu-exit = { "\u20" }é"#,
        r#"menu-exit = { "\u20"#,
        // Outside a string literal, a backslash is text.
        r"menu-exit = C:\u20é",
        r#"# "\u20é""#,
    ] {
        let ftl = format!("message-no-caret = Translated\n{near}\n");
        assert_eq!(
            load(&mut Folders::one_language(base, "de", &ftl), "de"),
            (vec![tag("de"), tag("en")], "Translated".to_owned()),
            "{near}"
        );
    }
}

/// What is not used is told of by its own name, with the reason, and so is a
/// language asked for that is not loaded; a file the loader has no use for is
/// not.
#[test]
fn what_is_left_out_is_named() {
    let base = Path::new("locale");
    let de = base.join("de");
    let folders = [
        ("backup of de", EntryKind::Folder),
        ("de", EntryKind::Folder),
        ("de-saved-copy", EntryKind::Folder),
        ("fr", EntryKind::Folder),
        ("notes.txt", EntryKind::File),
    ];
    let mut files = Folders::default()
        .folder(base, &folders)
        .folder(
            &de,
            &["busy.ftl", "latin.ftl", "short.ftl", "verbatim.ftl"]
                .map(|name| (name, EntryKind::File)),
        )
        // ERROR_SHARING_VIOLATION and ERROR_ACCESS_DENIED.
        .file(&de.join("busy.ftl"), FileRead::Code(32))
        .file(
            &de.join("latin.ftl"),
            FileRead::Blob(b"a = \xfc\n".to_vec()),
        )
        .file(
            &de.join("short.ftl"),
            FileRead::Blob("a = { \"\\u20é\" }\n".as_bytes().to_vec()),
        )
        .file(
            &de.join("verbatim.ftl"),
            FileRead::Blob(b"message-no-caret = Kein\n".to_vec()),
        );
    files.lists.insert(base.join("fr"), FolderRead::Code(5));
    let (language, left_out) = Language::read(&mut files, base, "fr").expect("it is read");
    let error = std::io::Error::from_raw_os_error;
    let said: Vec<_> = left_out.iter().map(ToString::to_string).collect();
    assert_eq!(
        said,
        [
            "backup of de: its name is not a language tag".to_owned(),
            "de-saved-copy: its language tag is written de-copy-saved, which is not read as the same tag".to_owned(),
            format!("de/busy.ftl: it cannot be read: {}", error(32)),
            "de/latin.ftl: it is not UTF-8".to_owned(),
            "de/short.ftl: a \\u or \\U escape in it is cut short by a character that is not ASCII".to_owned(),
            format!("fr: it cannot be read: {}", error(5)),
        ]
    );
    let loaded = language.load_into(&new_loader()).expect("English loads");
    assert_eq!(
        language
            .unless_among(&loaded)
            .expect("not loaded")
            .to_string(),
        "fr: no translation of this language is loaded, only en"
    );
    let (language, left_out) = Language::read(&mut german(base), base, "DE").expect("it is read");
    let loaded = language.load_into(&new_loader()).expect("German loads");
    assert_eq!((left_out, language.unless_among(&loaded)), (vec![], None));
}
