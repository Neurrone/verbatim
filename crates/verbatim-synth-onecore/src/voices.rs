//! Which of the voices Windows lists can speak.
//!
//! `OneCore` may list a voice that was uninstalled or is broken: it keeps a copy
//! of the registry's voices for each assistive program, with the languages that
//! program has used, and goes on listing them once they are gone. Ported from
//! `_getAvailableVoices`, `_isVoiceValid` and `_getDefaultVoice` of NVDA's driver
//! (`nvda/source/synthDrivers/oneCore.py` 518 to 639, NVDA issue 13732),
//! copyright (C) 2016-2026 Tyler Spivey, NV Access Limited, James Teh, Leonard de
//! Ruijter; GPL 2 or later.

use std::fmt::Display;
use std::path::Path;

use verbatim_log::{self as log, Category};
use windows::Media::SpeechSynthesis::VoiceInformation;
use windows::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW,
};
use windows::core::{HSTRING, PCWSTR, w};

/// One selectable voice, read once when the driver starts.
pub(crate) struct VoiceEntry {
    pub(crate) info: VoiceInformation,
    /// The registry key that describes the voice, by its full name.
    pub(crate) id: String,
    pub(crate) display_name: String,
    /// BCP 47 tag of the voice's language, for the SSML `xml:lang`.
    pub(crate) language: String,
}

impl VoiceEntry {
    /// The voice Windows gave, or why it is left out: its details cannot be read,
    /// or it is not installed.
    pub(crate) fn read(info: windows::core::Result<VoiceInformation>) -> Result<Self, String> {
        let unread = |error: windows::core::Error| format!("its details: {error}");
        let info = info.map_err(unread)?;
        let id = info.Id().map_err(unread)?.to_string();
        installed(&id).map_err(|reason| format!("{id}: {reason}"))?;
        Ok(Self {
            display_name: info.DisplayName().map_err(unread)?.to_string(),
            language: info.Language().map_err(unread)?.to_string(),
            info,
            id,
        })
    }
}

/// The voices that can speak, each other one logged.
pub(crate) fn kept<T, E: Display>(read: impl Iterator<Item = Result<T, E>>) -> Vec<T> {
    read.filter_map(|voice| {
        voice
            .inspect_err(|reason| {
                log::handled!(Category::Synthesizers, %reason, "a OneCore voice is left out");
            })
            .ok()
    })
    .collect()
}

/// Whether the voice `id` names is installed: its key is there, and so are the
/// two files that the key names.
fn installed(id: &str) -> Result<(), String> {
    let (root, key) = id.split_once('\\').ok_or("not a registry key")?;
    let root = match root {
        "HKEY_LOCAL_MACHINE" => HKEY_LOCAL_MACHINE,
        "HKEY_CURRENT_USER" => HKEY_CURRENT_USER,
        other => return Err(format!("no registry root {other}")),
    };
    let key = HSTRING::from(key);
    let language =
        text(root, &key, w!("langDataPath")).map_err(|error| format!("langDataPath: {error}"))?;
    let voice = text(root, &key, w!("voicePath")).map_err(|error| format!("voicePath: {error}"))?;
    files_present(&language, &voice)
}

/// Whether the language's data file and the voice's own, named without its
/// extension, are there.
fn files_present(language: &str, voice: &str) -> Result<(), String> {
    for file in [language.to_owned(), format!("{voice}.apm")] {
        if !Path::new(&file).is_file() {
            return Err(format!("no file {file}"));
        }
    }
    Ok(())
}

/// The text value `name` of `key`, with the environment variables in it
/// expanded, which Windows does.
fn text(root: HKEY, key: &HSTRING, name: PCWSTR) -> windows::core::Result<String> {
    let mut size = 0;
    // SAFETY: names that outlive the call, which writes only the size.
    unsafe {
        RegGetValueW(
            root,
            key,
            name,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&raw mut size),
        )
    }
    .ok()?;
    let mut text = vec![0_u16; usize::try_from(size).unwrap_or_default().div_ceil(2)];
    // SAFETY: as above, and a buffer of at least the size given.
    unsafe {
        RegGetValueW(
            root,
            key,
            name,
            RRF_RT_REG_SZ,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&raw mut size),
        )
    }
    .ok()?;
    let end = text.iter().position(|unit| *unit == 0);
    Ok(String::from_utf16_lossy(
        text.get(..end.unwrap_or(text.len())).unwrap_or_default(),
    ))
}

/// The voice to speak with until one is chosen, of `voices`' ids and languages:
/// the synthesizer's own default, and where that was left out, as NVDA chooses, a
/// voice of Windows' language and country, then of its language, then any.
/// `None` when there is no voice.
pub(crate) fn default_voice<'a>(
    voices: &(impl Iterator<Item = (&'a str, &'a str)> + Clone),
    own_default: Option<&str>,
    windows_language: &str,
) -> Option<&'a str> {
    let base = windows_language.split('-').next().unwrap_or_default();
    let find = |wanted: &dyn Fn(&str, &str) -> bool| {
        let mut voices = voices.clone();
        voices.find(|(id, language)| wanted(id, language))
    };
    find(&|id, _| Some(id) == own_default)
        .or_else(|| find(&|_, language| language == windows_language))
        .or_else(|| find(&|_, language| language.split('-').next() == Some(base)))
        .or_else(|| find(&|_, _| true))
        .map(|(id, _)| id)
}

/// The language the user has Windows in, such as `en-AU`; `en` when Windows does
/// not name it, as in NVDA (`nvda/source/languageHandler.py` 300 to 310).
pub(crate) fn windows_language() -> String {
    let mut name = [0_u16; 85];
    // SAFETY: takes nothing and cannot fail.
    let language = unsafe { GetUserDefaultUILanguage() };
    // SAFETY: a buffer of the longest name Windows gives.
    let length = unsafe { LCIDToLocaleName(u32::from(language), Some(&mut name), 0) };
    // The length counts the null.
    usize::try_from(length)
        .ok()
        .and_then(|length| name.get(..length.checked_sub(1)?))
        .map_or_else(|| "en".to_owned(), String::from_utf16_lossy)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_voice_that_cannot_be_read_is_logged_and_the_others_stay() {
        let read = [Ok("David"), Err("its name cannot be read"), Ok("Zira")];
        let (voices, lines) = verbatim_test_log::logged(|| kept(read.into_iter()));
        assert_eq!(voices, ["David", "Zira"]);
        assert_eq!(lines.len(), 1);
    }

    /// A voice of the machine that the tests run on is offered, and one whose key
    /// is gone is not.
    #[test]
    fn a_voice_is_installed_while_its_registry_key_is_there() {
        crate::ensure_com().expect("COM");
        let all = windows::Media::SpeechSynthesis::SpeechSynthesizer::AllVoices().expect("voices");
        let mut voices = 0;
        for info in &all {
            let id = info.Id().expect("an id").to_string();
            assert!(installed(&format!("{id}Gone")).is_err());
            voices += usize::from(installed(&id).is_ok());
        }
        assert!(voices > 0, "Windows has an installed OneCore voice");
        assert!(installed("David").is_err(), "no registry key");
    }

    #[test]
    fn a_voice_whose_files_are_gone_is_not_installed() {
        let folder = std::env::temp_dir().join(format!("verbatim-voices-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("a folder");
        let path = |name: &str| folder.join(name).display().to_string();
        std::fs::write(path("language.dat"), "").expect("a file");
        std::fs::write(path("voice.apm"), "").expect("a file");
        let whole = files_present(&path("language.dat"), &path("voice"));
        let no_language = files_present(&path("other.dat"), &path("voice"));
        let no_voice = files_present(&path("language.dat"), &path("other"));
        std::fs::remove_dir_all(&folder).expect("removed");
        assert_eq!(whole, Ok(()));
        assert!(no_language.is_err());
        assert!(no_voice.is_err());
    }

    #[test]
    fn a_default_voice_left_out_gives_way_to_one_of_windows_language() {
        let voices = [
            ("Hedda", "de-DE"),
            ("Zira", "en-US"),
            ("James", "en-AU"),
            ("Hazel", "en-GB"),
        ];
        let chosen = |own, language| default_voice(&voices.iter().copied(), own, language);
        assert_eq!(chosen(Some("Hazel"), "de-DE"), Some("Hazel"));
        assert_eq!(chosen(Some("Gone"), "en-AU"), Some("James"));
        assert_eq!(chosen(Some("Gone"), "en-NZ"), Some("Zira"));
        assert_eq!(chosen(None, "fr-FR"), Some("Hedda"));
        assert_eq!(default_voice(&std::iter::empty(), None, "en-US"), None);
    }
}
