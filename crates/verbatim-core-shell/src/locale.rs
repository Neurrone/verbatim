//! The interface language, read once as Core's shell starts, after the
//! settings and before speech and the GUI's menu are made, so that both are
//! in the user's language (`docs/design/live-focus.md`, step 7).

use std::path::Path;

use verbatim_i18n::FluentLanguageLoader;
use verbatim_log::{self as log, Category};
use verbatim_windows_calls::api::FilesApi;

/// What became of the `locale` setting.
#[derive(Debug, PartialEq, Eq)]
pub enum Locale {
    /// None is set: the embedded English stays.
    Unset,
    /// Its strings were loaded from the `locale` folder.
    Loaded,
    /// It is not a language tag: logged, and the embedded English stays.
    NotATag,
    /// The `locale` folder did not load: logged, and the embedded English
    /// stays.
    NotLoaded,
}

/// Loads into `loader` the strings of `locale`, the `locale` setting, from
/// the `locale` folder in `folder`, beside the executable; the embedded
/// English stays the fallback. The folder is read through `files`.
pub fn load<F: FilesApi<Blob: AsRef<[u8]>>>(
    loader: &FluentLanguageLoader,
    files: &mut F,
    folder: &Path,
    locale: Option<&str>,
) -> Locale {
    let Some(locale) = locale else {
        return Locale::Unset;
    };
    let Ok(requested) = locale.parse() else {
        log::warning!(
            Category::General,
            locale,
            "the configured locale is not a language tag"
        );
        return Locale::NotATag;
    };
    match verbatim_i18n::load_locale_dir_into(loader, files, &folder.join("locale"), &[requested]) {
        Ok(languages) => {
            log::info!(Category::General, ?languages, "locales loaded");
            Locale::Loaded
        }
        Err(error) => {
            log::warning!(
                Category::General,
                %error, "the locale folder did not load; embedded English is used"
            );
            Locale::NotLoaded
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use verbatim_recording::files::Disk;

    use super::{Locale, load};

    /// A folder of the test's own, with German strings for one message.
    fn folder(name: &str) -> std::path::PathBuf {
        let folder = std::env::temp_dir().join(format!(
            "verbatim-core-shell-locale-{name}-{}",
            std::process::id()
        ));
        let german = folder.join("locale").join("de");
        fs::create_dir_all(&german).expect("the test's folder is made");
        fs::write(
            german.join("verbatim.ftl"),
            "message-no-caret = Keine Einfügemarke\n",
        )
        .expect("the strings are written");
        folder
    }

    /// The setting's language is loaded from the folder beside the
    /// executable, and its strings are used.
    #[test]
    fn a_locale_with_a_folder_loads_its_strings() {
        let folder = folder("loads");
        let loader = verbatim_i18n::new_loader();
        assert_eq!(
            load(&loader, &mut Disk, &folder, Some("de")),
            Locale::Loaded
        );
        assert_eq!(loader.get("message-no-caret"), "Keine Einfügemarke");
        let _ = fs::remove_dir_all(folder);
    }

    /// No setting, a setting that is not a tag, and a folder that does not
    /// load each leave the embedded English.
    #[test]
    fn otherwise_the_embedded_english_stays() {
        let folder = folder("stays");
        let missing = folder.join("nowhere");
        for (locale, at, outcome) in [
            (None, &folder, Locale::Unset),
            (Some("not a tag!"), &folder, Locale::NotATag),
            (Some("de"), &missing, Locale::NotLoaded),
        ] {
            let loader = verbatim_i18n::new_loader();
            assert_eq!(load(&loader, &mut Disk, at, locale), outcome);
            assert_eq!(loader.get("message-no-caret"), "No caret");
        }
        let _ = fs::remove_dir_all(folder);
    }
}
