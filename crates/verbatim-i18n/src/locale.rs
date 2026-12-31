//! The message loader: English compiled in, and a locale folder's languages over
//! it.

use std::borrow::Cow;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use i18n_embed::fluent::{FluentLanguageLoader, fluent_language_loader};
use i18n_embed::{AssetsMultiplexor, I18nAssets, I18nEmbedError, LanguageLoader};
use rust_embed::RustEmbed;
use serde::{Deserialize, Serialize};
use unic_langid::LanguageIdentifier;
use verbatim_recording::utf16::{Utf16, under};
use verbatim_windows_calls::api::{EntryKind, FilesApi, FolderRead, Missed};
use verbatim_windows_calls::start::FileRead;

/// English Fluent resources compiled into the binary.
#[derive(RustEmbed)]
#[folder = "i18n/"]
struct EmbeddedLocalizations;

/// The process-wide language loader.
///
/// Starts with embedded English loaded as the fallback; a
/// [`Language`] is loaded into it during startup.
pub fn loader() -> &'static FluentLanguageLoader {
    static LOADER: OnceLock<FluentLanguageLoader> = OnceLock::new();
    LOADER.get_or_init(new_loader)
}

/// Creates a fresh loader with embedded English loaded as the fallback.
///
/// Production code uses the shared [`loader`]; this exists so tests can
/// exercise locale loading without mutating process-wide state.
///
/// # Panics
///
/// Panics when the embedded English resources fail to load — that means the
/// binary itself is broken (a bad `.ftl` was compiled in), so there is no
/// sensible recovery.
#[expect(
    clippy::expect_used,
    reason = "the embedded English resources are fixed; a_language_is_found_by_the_folders_lists_and_loaded_from_its_read loads them"
)]
#[must_use]
pub fn new_loader() -> FluentLanguageLoader {
    let loader = fluent_language_loader!();
    loader
        .load_fallback_language(&EmbeddedLocalizations)
        .expect("embedded English localization must load");
    // Fluent wraps interpolated arguments in Unicode bidi isolation marks
    // (U+2068 and U+2069) by default, which protects visual rendering of
    // mixed-direction text. Verbatim's Fluent output is primarily *spoken*:
    // invisible marks embedded in speech text would leak into dictionary
    // and symbol processing, character navigation, and braille, so they are
    // disabled globally.
    loader.set_use_isolating(false);
    loader
}

/// A language the user asked for, with a locale folder's files as they were
/// read once, to load into each loader that speaks it: the process's own, and
/// that of Core's words, which its thread shares with no other.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Language {
    /// The language's tag, as the setting gives it.
    requested: String,
    files: LocaleDirAssets,
}

impl Language {
    /// `requested`, with the files of the folder `locale_dir`, read through
    /// `files`, and what of that folder is not used, for the caller to log.
    ///
    /// # Errors
    ///
    /// Returns an error when `requested` is no language tag, the folder cannot
    /// be listed, or a replay's recording lacks one of the reads.
    pub fn read<F: FilesApi<Blob: AsRef<[u8]>>>(
        files: &mut F,
        locale_dir: &Path,
        requested: &str,
    ) -> Result<(Self, Vec<LeftOut>), LocaleError> {
        tag(requested)?;
        let (files, left_out) = LocaleDirAssets::read(files, locale_dir)?;
        let requested = requested.to_owned();
        Ok((Self { requested, files }, left_out))
    }

    /// The language asked for, for the log, when it is not among `loaded`, the
    /// languages a loader has.
    #[must_use]
    pub fn unless_among(&self, loaded: &[LanguageIdentifier]) -> Option<LeftOut> {
        let among = tag(&self.requested).is_ok_and(|asked| loaded.contains(&asked));
        (!among).then(|| LeftOut {
            name: self.requested.clone(),
            why: Why::NotLoaded(loaded.to_vec()),
        })
    }

    /// Loads it into `loader`, embedded English staying the fallback for
    /// missing messages.
    ///
    /// The languages actually loaded are negotiated against what the folder
    /// provides, so requesting a language with no translations quietly resolves
    /// to the fallback rather than failing. Returns the negotiated list, most
    /// preferred first.
    ///
    /// # Errors
    ///
    /// Returns an error when a negotiated language's resources fail to load or
    /// parse.
    pub fn load_into(
        &self,
        loader: &FluentLanguageLoader,
    ) -> Result<Vec<LanguageIdentifier>, LocaleError> {
        // Highest priority first: a translation in the locale folder wins, and
        // the embedded resources keep the fallback language available (the
        // loader refuses to load without it).
        let from_dir: Box<dyn I18nAssets + Send + Sync> = Box::new(self.files.clone());
        let assets = AssetsMultiplexor::new([from_dir, Box::new(EmbeddedLocalizations)]);
        let requested = [tag(&self.requested)?];
        let selected =
            i18n_embed::select(loader, &assets, &requested).map_err(LocaleError::Load)?;
        // The languages just loaded come with Fluent's bidi isolation on again;
        // it stays off for every language, as `new_loader` explains.
        loader.set_use_isolating(false);
        Ok(selected)
    }
}

fn tag(requested: &str) -> Result<LanguageIdentifier, LocaleError> {
    requested
        .parse()
        .map_err(|_unparsed| LocaleError::NotATag(requested.to_owned()))
}

/// Error from reading or loading a [`Language`].
#[derive(Debug)]
pub enum LocaleError {
    /// The language asked for is no language tag.
    NotATag(String),
    /// The locale folder's path is not text on this host.
    NotText(PathBuf),
    /// The locale folder could not be listed: it does not exist, is not a
    /// folder, or its list failed, with the system's error.
    NotListed(PathBuf, String),
    /// A replay's recording does not answer the read of this path; never
    /// live, since it holds a [`Missed`].
    Missed(PathBuf, Missed),
    /// Loading or parsing localization resources failed.
    Load(I18nEmbedError),
}

impl fmt::Display for LocaleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotATag(asked) => write!(f, "{asked} is not a language tag"),
            Self::NotText(path) => {
                write!(
                    f,
                    "locale folder {} is not a path this system reads",
                    path.display()
                )
            }
            Self::NotListed(path, error) => {
                write!(
                    f,
                    "locale folder {} cannot be listed: {error}",
                    path.display()
                )
            }
            Self::Missed(path, _) => {
                write!(
                    f,
                    "the recording does not answer the read of {}",
                    path.display()
                )
            }
            Self::Load(error) => write!(f, "failed to load localizations: {error}"),
        }
    }
}

impl std::error::Error for LocaleError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::NotATag(_) | Self::NotText(_) | Self::NotListed(..) | Self::Missed(..) => None,
            Self::Load(error) => Some(error),
        }
    }
}

/// A locale folder's files: one subfolder per language, each holding that
/// language's Fluent resources — for example `locale/de/verbatim.ftl` —
/// read whole through a [`FilesApi`] as the load starts.
///
/// Every language's files are read, not only the negotiated languages':
/// the loader's callbacks return no error, and a negotiated language whose
/// file then failed would leave the loader with no bundle for it, which
/// i18n-embed 0.16 panics at. Verbatim ships no translations, so the folder
/// is the user's and small.
///
/// A folder is named by a language tag in any spelling, such as `pt-BR`,
/// NVDA's `pt_BR` or `PT-br`; one whose name is no tag is left out. Its files
/// are kept under the tag's own spelling, because i18n-embed finds a language
/// by parsing a kept folder's name, and asks for the language's file under the
/// parsed tag's spelling. A folder is left out too when its tag's spelling is
/// read as another tag ([`kept_name`]). So each language it finds has the file
/// it asks for.
///
/// When several folders name one tag, a file that more than one of them holds
/// is taken from the folder spelled as the tag is, or else from the first by
/// name (Claude, 2026-12-28): the choice does not depend on the order Windows
/// lists them in, and a folder without the file hides no other's.
///
/// Deliberately not `i18n_embed::FileSystemAssets`: that type's
/// `filenames_iter` yields bare file names without the language folder
/// (i18n-embed 0.16), so language negotiation can never discover a language
/// from it. This implementation yields `language/file` paths, the layout the
/// loader expects.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct LocaleDirAssets {
    /// Each file read, as `language/file` with the language in its tag's own
    /// spelling, each path once, with its text. A file that is not used
    /// ([`LeftOut`]) is absent, as if it were not in the folder.
    files: Vec<(String, String)>,
}

impl LocaleDirAssets {
    fn read<F: FilesApi<Blob: AsRef<[u8]>>>(
        files: &mut F,
        base_dir: &Path,
    ) -> Result<(Self, Vec<LeftOut>), LocaleError> {
        let missed =
            |path: &Path, miss: F::Miss| LocaleError::Missed(path.to_path_buf(), miss.into());
        let units =
            Utf16::of_path(base_dir).ok_or_else(|| LocaleError::NotText(base_dir.to_path_buf()))?;
        let languages = match files.list(&units).map_err(|miss| missed(base_dir, miss))? {
            FolderRead::Entries(entries) => entries,
            FolderRead::Code(code) => {
                let error = std::io::Error::from_raw_os_error(code).to_string();
                return Err(LocaleError::NotListed(base_dir.to_path_buf(), error));
            }
            FolderRead::Text(text) => {
                return Err(LocaleError::NotListed(base_dir.to_path_buf(), text.lossy()));
            }
        };
        // Each folder that names a language, with its tag's own spelling, in
        // the order its files are taken.
        let mut left_out = Vec::new();
        let mut folders: Vec<(String, String)> = Vec::new();
        for entry in languages.iter().filter(|it| it.kind == EntryKind::Folder) {
            match text(&entry.name)
                .ok_or(Why::NoTag)
                .and_then(|name| Ok((kept_name(&name)?, name)))
            {
                Ok(folder) => folders.push(folder),
                Err(why) => left_out.push(LeftOut {
                    name: entry.name.lossy(),
                    why,
                }),
            }
        }
        folders.sort_by_cached_key(|(language, name)| {
            (language.clone(), name != language, name.clone())
        });
        let mut read: Vec<(String, String)> = Vec::new();
        for (language, name) in folders {
            let folder = under(base_dir, &name);
            let mut unlisted = |error: String| {
                left_out.push(LeftOut {
                    name: name.clone(),
                    why: Why::Unread(error),
                });
            };
            let Some(units) = Utf16::of_path(&folder) else {
                unlisted(NOT_TEXT.to_owned());
                continue;
            };
            let entries = match files.list(&units).map_err(|miss| missed(&folder, miss))? {
                FolderRead::Entries(entries) => entries,
                FolderRead::Code(code) => {
                    unlisted(std::io::Error::from_raw_os_error(code).to_string());
                    continue;
                }
                FolderRead::Text(text) => {
                    unlisted(text.lossy());
                    continue;
                }
            };
            for file in entries.iter().filter(|entry| entry.kind == EntryKind::File) {
                let kept = format!("{language}/{}", file.name.lossy());
                if read.iter().any(|(path, _)| *path == kept) {
                    continue;
                }
                let path = text(&file.name).map(|name| under(&folder, &name));
                let units = path.as_deref().and_then(Utf16::of_path);
                let held = match path.zip(units) {
                    Some((path, units)) => {
                        fluent_text(&files.read(&units).map_err(|miss| missed(&path, miss))?)
                    }
                    None => Err(Why::Unread(NOT_TEXT.to_owned())),
                };
                match held {
                    Ok(text) => read.push((kept, text)),
                    Err(why) => left_out.push(LeftOut {
                        name: format!("{name}/{}", file.name.lossy()),
                        why,
                    }),
                }
            }
        }
        Ok((Self { files: read }, left_out))
    }
}

/// Why a path that is not text is not read.
const NOT_TEXT: &str = "its name is not text";

/// Something of a locale folder that is not used, or the language asked for
/// when it was not loaded, and why, for the log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftOut {
    /// The folder's name, the file's after its folder's, or the language as
    /// the setting gives it.
    name: String,
    why: Why,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Why {
    /// A folder whose name is no language tag.
    NoTag,
    /// A folder whose tag's own spelling, which this is, is not read as the
    /// same tag ([`kept_name`]).
    OtherTag(String),
    /// A folder or a file that could not be read, with the error.
    Unread(String),
    /// A file that is not UTF-8.
    NotUtf8,
    /// A file that ends the process in Fluent's parser ([`panics_fluent`]).
    PanicsFluent,
    /// The language asked for is not among those loaded, which these are.
    NotLoaded(Vec<LanguageIdentifier>),
}

impl fmt::Display for LeftOut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: ", self.name)?;
        match &self.why {
            Why::NoTag => f.write_str("its name is not a language tag"),
            Why::OtherTag(spelling) => {
                write!(
                    f,
                    "its language tag is written {spelling}, which is not read as the same tag"
                )
            }
            Why::Unread(error) => write!(f, "it cannot be read: {error}"),
            Why::NotUtf8 => f.write_str("it is not UTF-8"),
            Why::PanicsFluent => f.write_str(
                "a \\u or \\U escape in it is cut short by a character that is not ASCII",
            ),
            Why::NotLoaded(loaded) => {
                f.write_str("no translation of this language is loaded, only")?;
                for (at, language) in loaded.iter().enumerate() {
                    write!(f, "{} {language}", if at == 0 { "" } else { "," })?;
                }
                Ok(())
            }
        }
    }
}

/// The name the files of the folder `name` are kept under, its tag's own
/// spelling, or why it has none: `name` is no tag, or that spelling is not read
/// as the same tag. unic-langid writes a tag's variants in order, and reads
/// four letters after the language as a script: the variants of
/// `de-saved-copy` are written `de-copy-saved`, which is read with the script
/// `Copy`.
fn kept_name(name: &str) -> Result<String, Why> {
    let named = tag(name).map_err(|_no_tag| Why::NoTag)?;
    let spelling = named.to_string();
    if tag(&spelling).is_ok_and(|read| read == named) {
        Ok(spelling)
    } else {
        Err(Why::OtherTag(spelling))
    }
}

/// The text of a file as `read` gave it, or why Fluent is not given it.
fn fluent_text(read: &FileRead<impl AsRef<[u8]>>) -> Result<String, Why> {
    let bytes = read
        .read()
        .map_err(|error| Why::Unread(error.to_string()))?;
    let text = String::from_utf8(bytes).map_err(|_not_utf8| Why::NotUtf8)?;
    if panics_fluent(&text) {
        return Err(Why::PanicsFluent);
    }
    Ok(text)
}

/// Whether `text` holds what fluent-syntax 0.12, the newest release, panics at:
/// a string literal's `\u` or `\U` escape with fewer than its four or six
/// hexdigits, cut short by a character that is not ASCII, as in `"\u20é"`. Its
/// `skip_unicode_escape_sequence` quotes the escape in its error up to one byte
/// past the digits, which is inside that character.
///
/// Every such file is found. A string literal lies on one line, and backslashes
/// pair within it as they do here. So no more of the grammar is read, a line of
/// a message's plain text that has a quotation mark before such an escape is
/// found too, which nobody needs to write.
fn panics_fluent(text: &str) -> bool {
    text.split('\n')
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('"'))
        .any(|(_, rest)| {
            let mut rest = rest.chars().peekable();
            while let Some(character) = rest.next() {
                if character != '\\' {
                    continue;
                }
                let length = match rest.next() {
                    Some('u') => 4,
                    Some('U') => 6,
                    _ => continue,
                };
                let digits = (0..length)
                    .map_while(|_| rest.next_if(char::is_ascii_hexdigit))
                    .count();
                if digits < length && rest.peek().is_some_and(|next| !next.is_ascii()) {
                    return true;
                }
            }
            false
        })
}

/// A name as Rust text, none when it is not text: the loader names its
/// files by text.
pub(super) fn text(name: &Utf16) -> Option<String> {
    String::from_utf16(name.units()).ok()
}

impl I18nAssets for LocaleDirAssets {
    fn get_files(&self, file_path: &str) -> Vec<Cow<'_, [u8]>> {
        self.files
            .iter()
            .filter(|(path, _)| path == file_path)
            .map(|(_, text)| Cow::from(text.as_bytes()))
            .collect()
    }

    fn filenames_iter(&self) -> Box<dyn Iterator<Item = String> + '_> {
        Box::new(self.files.iter().map(|(path, _)| path.clone()))
    }
}
