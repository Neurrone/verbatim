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
    reason = "the embedded English resources are fixed; locale_dir_overrides_language_and_keeps_fallback loads them"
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
    /// `files`.
    ///
    /// # Errors
    ///
    /// Returns an error when `requested` is no language tag, the folder cannot
    /// be listed, or a replay's recording lacks one of the reads.
    pub fn read<F: FilesApi<Blob: AsRef<[u8]>>>(
        files: &mut F,
        locale_dir: &Path,
        requested: &str,
    ) -> Result<Self, LocaleError> {
        tag(requested)?;
        Ok(Self {
            requested: requested.to_owned(),
            files: LocaleDirAssets::read(files, locale_dir)?,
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
    /// spelling, each path once, with its text. A file whose list or read
    /// failed, that is not UTF-8 or that ends the process in Fluent's parser
    /// ([`panics_fluent`]) is left out, as if it were not there.
    files: Vec<(String, String)>,
}

impl LocaleDirAssets {
    fn read<F: FilesApi<Blob: AsRef<[u8]>>>(
        files: &mut F,
        base_dir: &Path,
    ) -> Result<Self, LocaleError> {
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
        let mut folders: Vec<(String, String)> = languages
            .iter()
            .filter(|entry| entry.kind == EntryKind::Folder)
            .filter_map(|entry| {
                let name = text(&entry.name)?;
                Some((kept_name(&name)?, name))
            })
            .collect();
        folders.sort_by_cached_key(|(language, name)| {
            (language.clone(), name != language, name.clone())
        });
        let mut read: Vec<(String, String)> = Vec::new();
        for (language, folder) in folders {
            let folder = under(base_dir, &folder);
            let Some(units) = Utf16::of_path(&folder) else {
                continue;
            };
            let FolderRead::Entries(entries) =
                files.list(&units).map_err(|miss| missed(&folder, miss))?
            else {
                continue;
            };
            for file in entries.iter().filter(|entry| entry.kind == EntryKind::File) {
                let Some(name) = text(&file.name) else {
                    continue;
                };
                let kept = format!("{language}/{name}");
                if read.iter().any(|(path, _)| *path == kept) {
                    continue;
                }
                let path = under(&folder, &name);
                let Some(units) = Utf16::of_path(&path) else {
                    continue;
                };
                let bytes = files
                    .read(&units)
                    .map_err(|miss| missed(&path, miss))?
                    .read();
                if let Some(text) = bytes.ok().and_then(|bytes| String::from_utf8(bytes).ok())
                    && !panics_fluent(&text)
                {
                    read.push((kept, text));
                }
            }
        }
        Ok(Self { files: read })
    }
}

/// The name the files of the folder `name` are kept under, its tag's own
/// spelling; none when `name` is no tag, or when that spelling is not read as
/// the same tag. unic-langid writes a tag's variants in order, and reads four
/// letters after the language as a script: the variants of `de-saved-copy` are
/// written `de-copy-saved`, which is read with the script `Copy`.
fn kept_name(name: &str) -> Option<String> {
    let named = tag(name).ok()?;
    let spelling = named.to_string();
    tag(&spelling)
        .is_ok_and(|read| read == named)
        .then_some(spelling)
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
