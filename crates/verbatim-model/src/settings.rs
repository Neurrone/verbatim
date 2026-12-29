//! The reader settings Core's reducer reads: typing echo, whether the review
//! cursor follows the caret, and say-all's reading unit. They are NVDA's
//! settings with NVDA's defaults; `verbatim-config` gives them their place in
//! the settings file, and Core's `machinery/settings.rs` holds, reads and
//! changes them. The terminal settings are here too: whether new output is
//! reported, and the flood policy's two limits. The keyboard's settings,
//! which the hook reads, are here too, so the configuration and the hook
//! share one declaration of each, and so is the output device, which the
//! configuration and the audio thread share.

use serde::{Deserialize, Serialize};

/// The keys that act as the Verbatim modifier: at least one of the three, as
/// NVDA's setting of its modifier keys takes (`nvda/source/config/configSpec.py`
/// 201), since with none no command of Verbatim's could be given.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct ModifierKeys {
    caps_lock: bool,
    insert: bool,
    numpad_insert: bool,
}

impl ModifierKeys {
    /// Those of Caps Lock, the Insert key apart from the numpad and the numpad's
    /// that are given as `true`: none where no key is.
    #[must_use]
    pub const fn new(caps_lock: bool, insert: bool, numpad_insert: bool) -> Option<Self> {
        if caps_lock || insert || numpad_insert {
            Some(Self {
                caps_lock,
                insert,
                numpad_insert,
            })
        } else {
            None
        }
    }

    /// The default ones of `layout`: both Insert keys, NVDA's default, and Caps
    /// Lock too in the laptop layout (`docs/parity/input.md`, "Spoken vocabulary
    /// and key layouts").
    #[must_use]
    pub const fn of_layout(layout: KeyboardLayout) -> Self {
        Self {
            caps_lock: matches!(layout, KeyboardLayout::Laptop),
            insert: true,
            numpad_insert: true,
        }
    }

    /// Whether Caps Lock is one.
    #[must_use]
    pub const fn caps_lock(self) -> bool {
        self.caps_lock
    }

    /// Whether the Insert key apart from the numpad, an extended key, is one.
    #[must_use]
    pub const fn insert(self) -> bool {
        self.insert
    }

    /// Whether the numpad's Insert key is one.
    #[must_use]
    pub const fn numpad_insert(self) -> bool {
        self.numpad_insert
    }
}

/// The audio device that speech and sounds are played on, written as NVDA's
/// `outputDevice` (`nvda/source/config/configSpec.py` 63): `default`, or the ID
/// Windows gives an audio endpoint. An ID that names no device is no error: the
/// default device is played on for as long as it names none.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum OutputDevice {
    /// Whichever device is Windows' default one, now and once that changes.
    #[default]
    Default,
    /// The one of this ID, wherever it is there.
    Chosen(String),
}

impl OutputDevice {
    /// How the file writes the default device.
    const DEFAULT: &str = "default";
}

impl From<String> for OutputDevice {
    fn from(written: String) -> Self {
        if written == Self::DEFAULT {
            Self::Default
        } else {
            Self::Chosen(written)
        }
    }
}

impl From<OutputDevice> for String {
    fn from(device: OutputDevice) -> Self {
        match device {
            OutputDevice::Default => OutputDevice::DEFAULT.to_owned(),
            OutputDevice::Chosen(id) => id,
        }
    }
}

/// Which keyboard layout's gesture bindings are active: NVDA's desktop
/// (numpad-based) and laptop (no numpad assumed, shift and control chords
/// on the main key block instead) layouts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeyboardLayout {
    /// The numpad-based layout, and the default.
    #[default]
    Desktop,
    /// The layout for keyboards without a numpad.
    Laptop,
}

/// When typed characters or words are echoed: NVDA's "Speak typed
/// characters" and "Speak typed words" choices.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TypingEcho {
    /// Never.
    Off,
    /// Only in edit controls and other places text can be typed.
    EditControls,
    /// Always.
    Always,
}

impl TypingEcho {
    /// The next choice in the order NVDA's toggle key cycles through them:
    /// off, only in edit controls, always, then off again.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Off => Self::EditControls,
            Self::EditControls => Self::Always,
            Self::Always => Self::Off,
        }
    }
}

/// The unit say-all reads by: NVDA's "Say all reads by" setting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SayAllUnit {
    /// Sentence by sentence where the text can be split into sentences, and
    /// line by line otherwise (UIA text, terminals). The default.
    #[default]
    Sentence,
    /// Paragraph by paragraph, line by line where there are no paragraphs.
    Paragraph,
    /// Line by line.
    Line,
}

/// The settings of `[reader]`, in the file's order, given to the macro named: once
/// each, for all that is made of them. A row is a setting's docs, its key for Core's
/// profile stack, its field, type and default, and how it stands to NVDA's, an
/// expression that `verbatim-settings` alone reads
/// (`verbatim_settings::nvda::Against`). What is written in braces after the macro's
/// name goes before the rows.
#[macro_export]
macro_rules! reader_settings {
    ($with:ident $({ $($before:tt)* })?) => {
        $with! { $($($before)*)? reader {
            /// Speak typed characters, by default only in edit controls.
            SpeakTypedCharacters, speak_typed_characters: $crate::TypingEcho
                = TypingEcho::EditControls,
                Against::Nvda(Nvda::matched("keyboard.speakTypedCharacters", TYPING_ECHO));
            /// Speak typed words, by default never.
            SpeakTypedWords, speak_typed_words: $crate::TypingEcho = TypingEcho::Off,
                Against::Nvda(Nvda::matched("keyboard.speakTypedWords", TYPING_ECHO));
            /// The review cursor follows the caret ("caret moves review cursor").
            FollowCaret, follow_caret: bool = true,
                same("reviewCursor.followCaret");
            /// Describe a character after a pause as the caret moves by one: "b", then
            /// "Bravo" (NVDA's "Delayed descriptions for characters on cursor
            /// movement").
            DelayedCharacterDescriptions, delayed_character_descriptions: bool = false,
                same("speech.delayedCharacterDescriptions");
            /// The unit say-all reads by, the sentence where possible, as NVDA's
            /// `DEFAULT` is.
            SayAllBy, say_all_unit: $crate::SayAllUnit = SayAllUnit::Sentence,
                Against::Nvda(Nvda::matched(
                    "speech.sayAllReadingUnit",
                    Values::Words(&[
                        ("sentence", "DEFAULT"),
                        ("sentence", "SENTENCE"),
                        ("paragraph", "PARAGRAPH"),
                        ("line", "LINE"),
                    ]),
                ));
            /// Keep the display on while say-all reads (NVDA's "Prevent display from
            /// turning off during say all").
            KeepDisplayOn, keep_display_on: bool = true,
                same("general.preventDisplayTurningOff");
            /// Speak characters typed into a terminal at once, before the terminal
            /// shows them (NVDA's "Speak passwords in all enhanced terminals"): when
            /// off, they wait until the terminal's text changes, so a password prompt
            /// that echoes nothing speaks nothing.
            SpeakTerminalPasswords, speak_terminal_passwords: bool = false,
                same("terminals.speakPasswords");
            /// Speak new output in terminals ("Report new output", toggled with
            /// Verbatim+5; `docs/parity/system.md`, "The terminal settings"). NVDA's
            /// nearest setting is "Report dynamic content changes"; this one covers
            /// terminals until live regions arrive.
            ReportTerminalOutput, report_terminal_output: bool = true,
                same("presentation.reportDynamicContentChanges");
            /// "Lines spoken in full": up to this many lines of terminal output
            /// waiting to be spoken are all spoken.
            TerminalFullLines, terminal_full_lines: $crate::TerminalLines
                = TerminalLines::new(DEFAULT_TERMINAL_LINES.into()),
                Against::Own;
            /// "Last lines to speak": when more terminal output is waiting than
            /// `terminal_full_lines`, the older lines are replaced by "skipped N
            /// lines" and this many of the newest are kept.
            TerminalLastLines, terminal_last_lines: $crate::TerminalLines
                = TerminalLines::new(DEFAULT_TERMINAL_LINES.into()),
                Against::Own;
            /// Indicate a progress bar in a background window as well as one in the
            /// foreground (`nvda/source/config/configSpec.py` 147, and
            /// `nvda/source/NVDAObjects/behaviors.py` 60 to 61,
            /// `ProgressBar.event_valueChange`). Core alone reads it: no reader is
            /// told it.
            ReportBackgroundProgressBars, report_background_progress_bars: bool = false,
                same("presentation.progressBarUpdates.reportBackgroundProgressBars");
        } }
    };
}

macro_rules! declare {
    (reader { $(
        $(#[$doc:meta])*
        $key:ident, $field:ident: $type:ty = $default:expr, $stands:expr;
    )* }) => {
        /// The reader settings the reducer reads, with NVDA's defaults.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(default)]
        pub struct ReaderSettings {
            $( $(#[$doc])* pub $field: $type, )*
        }

        impl Default for ReaderSettings {
            fn default() -> Self {
                Self { $( $field: $default, )* }
            }
        }
    };
}

reader_settings!(declare);

/// The most lines either terminal limit may be set to, and so the most an
/// outpost reads for one change: more than either terminal's history holds
/// (9,031 lines in Windows Terminal, scrollback and screen; 9,001 in the
/// console host), so "Lines spoken in full" may reach past it, as decided
/// on 2026-10-07 and again in the coherence review of 2026-10-09; Core's
/// 10 MB bound on output waiting protects memory.
pub const MAX_TERMINAL_LINES: i16 = 10_000;

/// The default of both terminal limits ("30 and 30", `docs/parity/terminals.md`,
/// "The backlog"): a screenful or more keeps ordinary command output whole
/// and still bounds a flood.
pub const DEFAULT_TERMINAL_LINES: u16 = 30;

/// A terminal line limit.
pub type TerminalLines = Bounded<1, MAX_TERMINAL_LINES>;

/// A number setting read within `LEAST` and `MOST` however it was written. It
/// holds the number as written, so that saving the settings file for another
/// setting's change keeps what the user wrote.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Bounded<const LEAST: i16, const MOST: i16>(i64);

impl<const LEAST: i16, const MOST: i16> Bounded<LEAST, MOST> {
    /// The least it can be.
    pub const LEAST: i16 = LEAST;
    /// The most it can be.
    pub const MOST: i16 = MOST;

    /// The setting written as `number`.
    #[must_use]
    pub const fn new(number: i64) -> Self {
        Self(number)
    }

    /// Its value: the number written, or the nearer bound when it is beyond.
    #[must_use]
    pub fn get(self) -> i16 {
        // One too large for an `i16` is beyond the bound on its side.
        let beyond = if self.0 < 0 { LEAST } else { MOST };
        i16::try_from(self.0).map_or(beyond, |number| number.max(LEAST).min(MOST))
    }

    /// The number written, where it is beyond the bounds.
    #[must_use]
    pub fn beyond(self) -> Option<i64> {
        (i64::from(self.get()) != self.0).then_some(self.0)
    }
}

impl ReaderSettings {
    /// "Lines spoken in full".
    #[must_use]
    pub fn full_lines(&self) -> usize {
        usize::from(self.terminal_full_lines.get().unsigned_abs())
    }

    /// "Last lines to speak".
    #[must_use]
    pub fn last_lines(&self) -> usize {
        usize::from(self.terminal_last_lines.get().unsigned_abs())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_are_nvdas() {
        let settings = ReaderSettings::default();
        assert_eq!(settings.speak_typed_characters, TypingEcho::EditControls);
        assert_eq!(settings.speak_typed_words, TypingEcho::Off);
        assert!(settings.follow_caret);
        assert_eq!(settings.say_all_unit, SayAllUnit::Sentence);
        assert!(settings.keep_display_on);
        assert!(!settings.speak_terminal_passwords);
        assert!(settings.report_terminal_output);
        assert_eq!(settings.full_lines(), 30);
        assert_eq!(settings.last_lines(), 30);
    }

    /// A bound below zero is read as the others are.
    #[test]
    fn a_setting_bounded_below_zero_is_read_within_its_bounds() {
        for (written, read) in [
            (i64::MIN, -100),
            (-101, -100),
            (-100, -100),
            (-1, -1),
            (0, 0),
            (101, 100),
            (i64::MAX, 100),
        ] {
            let change = Bounded::<-100, 100>::new(written);
            assert_eq!(i64::from(change.get()), read);
            assert_eq!(change.beyond(), (read != written).then_some(written));
        }
    }

    /// Limits out of range in a file are read within it, and written back as
    /// they were.
    #[test]
    fn bounded_settings_are_read_within_their_bounds() {
        for (written, read) in [
            (i64::MIN, 1),
            (0, 1),
            (1, 1),
            (10_000, 10_000),
            (10_001, 10_000),
            (i64::MAX, 10_000),
        ] {
            let lines: TerminalLines = serde_json::from_str(&written.to_string()).unwrap();
            assert_eq!(lines.get(), read);
            let beyond = i64::from(read) != written;
            assert_eq!(lines.beyond(), beyond.then_some(written));
            assert_eq!(serde_json::to_string(&lines).unwrap(), written.to_string());
        }
        let settings: ReaderSettings =
            serde_json::from_str(r#"{"terminal_full_lines": 0, "terminal_last_lines": 20000}"#)
                .unwrap();
        assert_eq!(settings.full_lines(), 1);
        assert_eq!(
            settings.last_lines(),
            usize::from(MAX_TERMINAL_LINES.unsigned_abs())
        );
    }

    #[test]
    fn the_echo_toggle_cycles_through_all_three() {
        assert_eq!(TypingEcho::Off.next(), TypingEcho::EditControls);
        assert_eq!(TypingEcho::EditControls.next(), TypingEcho::Always);
        assert_eq!(TypingEcho::Always.next(), TypingEcho::Off);
    }
}
