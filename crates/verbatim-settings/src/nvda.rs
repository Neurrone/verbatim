//! How each setting of the file stands to NVDA's settings, which a test of
//! Core's (`tests::nvda` of `verbatim-core-rewrite`) checks against NVDA's
//! list at the pinned commit, `docs/porting/port-list/items.tsv`.

/// How a setting or a command of Verbatim's stands to NVDA's.
#[derive(Clone, Copy, Debug)]
pub enum Against {
    /// It is Verbatim's own: NVDA has none like it.
    Own,
    /// It is NVDA's, and is compared with it.
    Nvda(Nvda),
}

/// NVDA's setting or command that one of Verbatim's is.
#[derive(Clone, Copy, Debug)]
pub struct Nvda {
    /// Its name in the port list: a setting's sections and key, or the part of
    /// a gesture's name before its colon.
    pub name: &'static str,
    /// How a setting's values are matched with NVDA's.
    pub values: Values,
    /// How the two differ: none where they do not.
    pub differs: Option<Differs>,
}

/// How a setting or a command of Verbatim's differs from NVDA's.
#[derive(Clone, Copy, Debug)]
pub struct Differs {
    /// The parity entry that records it, as `docs/parity/<file>.md#<anchor>`.
    pub entry: &'static str,
    /// Everything that differs, as Verbatim has it: any other difference fails
    /// the check, and so does one here that is not there.
    pub ours: &'static [Ours],
}

/// What Verbatim has where NVDA's differs.
#[derive(Clone, Copy, Debug)]
pub enum Ours {
    /// A setting's default, as Verbatim's file writes it; for settings that are
    /// bits of one number of NVDA's, that number.
    Default(&'static str),
    /// The default in the laptop layout, where the keyboard layout decides one.
    LaptopDefault(&'static str),
    /// The least and the most a setting takes, as NVDA writes it.
    Range(i64, i64),
    /// A command's gestures, written as the command's own are.
    Keys(&'static [&'static str]),
}

/// How a setting's values are matched with NVDA's.
#[derive(Clone, Copy, Debug)]
pub enum Values {
    /// Both write a value the same, letter case aside.
    Same,
    /// Each value as Verbatim's file writes it, `null` for a key left out, with
    /// NVDA's for it, and again for each other of NVDA's that means the same.
    Words(&'static [(&'static str, &'static str)]),
    /// A checkbox that is this bit of NVDA's number, which others of
    /// Verbatim's settings hold the rest of.
    Bit(i64),
}

impl Nvda {
    /// NVDA's `name`, which does not differ and writes its values the same.
    #[must_use]
    pub const fn same(name: &'static str) -> Self {
        Self::matched(name, Values::Same)
    }

    /// NVDA's `name`, which does not differ, its values matched by `values`.
    #[must_use]
    pub const fn matched(name: &'static str, values: Values) -> Self {
        Self {
            name,
            values,
            differs: None,
        }
    }

    /// The same, where Verbatim has `ours` instead, as the parity entry `entry`
    /// records.
    #[must_use]
    pub const fn differs(self, entry: &'static str, ours: &'static [Ours]) -> Self {
        Self {
            differs: Some(Differs { entry, ours }),
            ..self
        }
    }
}

/// Verbatim's setting `path` at `value`, as its file writes it, as NVDA's own:
/// the setting's sections and key with dots between, and the value.
/// `speech.spelling.espeak.capital_pitch_change` is of the synthesizer the path
/// names.
///
/// # Errors
///
/// NVDA has no such setting or no such value, or its setting is one number that
/// several of Verbatim's make up.
pub fn given(path: &str, value: &str) -> Result<(String, String), String> {
    let none = || format!("NVDA has no setting that is Verbatim's {path}");
    let named = |pattern: &str| {
        let (mut names, mut many) = (path.split('.'), None);
        let same = pattern.split('.').all(|part| match names.next() {
            Some(name) if part == MANY => {
                many = Some(name);
                true
            }
            name => name == Some(part),
        });
        (same && names.next().is_none()).then_some(many)
    };
    let mut settings = SETTINGS.iter();
    let (many, against) = settings
        .find_map(|(pattern, against)| Some((named(pattern)?, against)))
        .ok_or_else(none)?;
    let Against::Nvda(nvda) = against else {
        return Err(none());
    };
    let value = match nvda.values {
        Values::Same => value,
        Values::Words(words) => words
            .iter()
            .find_map(|(ours, theirs)| (*ours == value).then_some(*theirs))
            .ok_or_else(|| format!("NVDA has no {path} that is Verbatim's {value}"))?,
        Values::Bit(_) => {
            return Err(format!(
                "NVDA's {} is one number, which {path} is a part of",
                nvda.name
            ));
        }
    };
    let name = nvda.name.replace(MANY, many.unwrap_or(MANY));
    Ok((name, value.to_owned()))
}

/// Stands in a path for a synthesizer's name, as in NVDA's own list.
const MANY: &str = "__many__";

/// NVDA's "Speak typed characters" and "Speak typed words" choices
/// (`TypingEcho`, `nvda/source/config/configFlags.py` 55 to 65).
const TYPING_ECHO: Values = Values::Words(&[("off", "0"), ("edit_controls", "1"), ("always", "2")]);

/// One of NVDA's modifier keys (`NVDAKey`, `nvda/source/config/configFlags.py`
/// 29 to 40). By default Caps Lock is one too in the laptop layout.
const fn modifier(bit: i64) -> Against {
    Against::Nvda(
        Nvda::matched("keyboard.NVDAModifierKeys", Values::Bit(bit)).differs(
            "docs/parity/input.md#spoken-vocabulary-and-key-layouts",
            &[Ours::LaptopDefault("7")],
        ),
    )
}

/// A setting that is NVDA's `name`, value for value.
const fn same(name: &'static str) -> Against {
    Against::Nvda(Nvda::same(name))
}

/// Every key of the settings file, in its order, and how it stands to NVDA's.
/// The check fails on a key left out of it.
pub const SETTINGS: &[(&str, Against)] = &[
    (
        "locale",
        // Verbatim's words are English until one is chosen.
        Against::Nvda(
            Nvda::matched("general.language", Values::Words(&[("null", "en")])).differs(
                "docs/parity/system.md#the-language-before-one-is-chosen",
                &[Ours::Default("null")],
            ),
        ),
    ),
    (
        "log_level",
        Against::Nvda(Nvda::matched(
            "general.loggingLevel",
            Values::Words(&[
                ("disabled", "OFF"),
                ("info", "INFO"),
                ("debug_warning", "DEBUGWARNING"),
                ("input_output", "IO"),
                ("debug", "DEBUG"),
            ]),
        )),
    ),
    ("windows_crash_dumps", Against::Own),
    ("verbatim_keys.caps_lock", modifier(1)),
    ("verbatim_keys.insert", modifier(4)),
    ("verbatim_keys.numpad_insert", modifier(2)),
    ("verbatim_keys.share_modifier", Against::Own),
    ("keyboard.layout", same("keyboard.keyboardLayout")),
    (
        "keyboard.speech_interrupt_for_characters",
        same("keyboard.speechInterruptForCharacters"),
    ),
    (
        "keyboard.speech_interrupt_for_enter",
        same("keyboard.speechInterruptForEnter"),
    ),
    ("uia.remote_operations", Against::Own),
    (
        "speech.synthesizer",
        // Core tries eSpeak NG first until one is chosen.
        Against::Nvda(
            Nvda::matched("speech.synth", Values::Words(&[("null", "espeak")])).differs(
                "docs/parity/speech-audio.md#the-synthesizer-before-one-is-chosen",
                &[Ours::Default("null")],
            ),
        ),
    ),
    (
        "speech.drop_stale_focus_speech",
        // NVDA's 0 is its default, which cancels.
        Against::Nvda(Nvda::matched(
            "featureFlag.cancelExpiredFocusSpeech",
            Values::Words(&[("true", "0"), ("true", "1"), ("false", "2")]),
        )),
    ),
    (
        "speech.trim_leading_silence",
        same("speech.trimLeadingSilence"),
    ),
    // What a synthesizer's own settings are is the synthesizer's to say, not
    // this file's, so the check does not reach them.
    ("speech.synth_settings", Against::Own),
    // The check gives the file a synthesizer of NVDA's name for each one.
    (
        "speech.spelling.__many__.capital_pitch_change",
        same("speech.__many__.capPitchChange"),
    ),
    (
        "speech.spelling.__many__.say_cap_for_capitals",
        same("speech.__many__.sayCapForCapitals"),
    ),
    (
        "speech.spelling.__many__.use_spelling_functionality",
        same("speech.__many__.useSpellingFunctionality"),
    ),
    ("audio.output_device", same("audio.outputDevice")),
    ("audio.sound_volume", same("audio.soundVolume")),
    (
        "audio.sound_volume_follows_voice",
        same("audio.soundVolumeFollowsVoice"),
    ),
    ("audio.awake_seconds", same("audio.audioAwakeTime")),
    ("audio.white_noise_volume", same("audio.whiteNoiseVolume")),
    (
        "reader.speak_typed_characters",
        Against::Nvda(Nvda::matched("keyboard.speakTypedCharacters", TYPING_ECHO)),
    ),
    (
        "reader.speak_typed_words",
        Against::Nvda(Nvda::matched("keyboard.speakTypedWords", TYPING_ECHO)),
    ),
    ("reader.follow_caret", same("reviewCursor.followCaret")),
    (
        "reader.delayed_character_descriptions",
        same("speech.delayedCharacterDescriptions"),
    ),
    (
        "reader.say_all_unit",
        // NVDA's `DEFAULT` is the sentence.
        Against::Nvda(Nvda::matched(
            "speech.sayAllReadingUnit",
            Values::Words(&[
                ("sentence", "DEFAULT"),
                ("sentence", "SENTENCE"),
                ("paragraph", "PARAGRAPH"),
                ("line", "LINE"),
            ]),
        )),
    ),
    (
        "reader.keep_display_on",
        same("general.preventDisplayTurningOff"),
    ),
    (
        "reader.speak_terminal_passwords",
        same("terminals.speakPasswords"),
    ),
    // For terminals alone until live regions arrive.
    (
        "reader.report_terminal_output",
        same("presentation.reportDynamicContentChanges"),
    ),
    ("reader.terminal_full_lines", Against::Own),
    ("reader.terminal_last_lines", Against::Own),
    (
        "reader.report_background_progress_bars",
        same("presentation.progressBarUpdates.reportBackgroundProgressBars"),
    ),
    ("theme.id", Against::Own),
    ("theme.sounds_during_say_all", Against::Own),
    ("theme.speak_sounded_indications", Against::Own),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// A setting and its value are given to NVDA by its own names, and what it
    /// has none of is refused.
    #[test]
    fn a_setting_is_given_to_nvda_by_its_own_name_and_value() {
        for (path, value, name, theirs) in [
            (
                "reader.delayed_character_descriptions",
                "true",
                "speech.delayedCharacterDescriptions",
                "true",
            ),
            (
                "speech.spelling.espeak.capital_pitch_change",
                "-20",
                "speech.espeak.capPitchChange",
                "-20",
            ),
            (
                "reader.speak_typed_words",
                "always",
                "keyboard.speakTypedWords",
                "2",
            ),
        ] {
            let given = given(path, value).expect(path);
            assert_eq!(given, (name.to_owned(), theirs.to_owned()));
        }
        for (path, value, why) in [
            (
                "reader.terminal_full_lines",
                "3",
                "NVDA has no setting that is Verbatim's reader.terminal_full_lines",
            ),
            (
                "reader.follow",
                "true",
                "NVDA has no setting that is Verbatim's reader.follow",
            ),
            (
                "reader.speak_typed_words",
                "seldom",
                "NVDA has no reader.speak_typed_words that is Verbatim's seldom",
            ),
            (
                "verbatim_keys.insert",
                "false",
                "NVDA's keyboard.NVDAModifierKeys is one number, which verbatim_keys.insert is a part of",
            ),
        ] {
            assert_eq!(given(path, value), Err(why.to_owned()), "{path}");
        }
    }
}
