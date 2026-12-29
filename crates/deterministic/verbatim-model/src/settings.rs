//! The types of the settings' values that crates below the settings file's need:
//! the keyboard's, which the hook reads, the output device, which the audio thread
//! has too, typing echo, say-all's unit, and [`Bounded`], a number with a range.
//! The settings themselves, with their defaults, are `verbatim-settings`'.

use serde::{Deserialize, Serialize};

/// Declares a setting that is one of a few, each with the word the settings file has
/// for it. A control that offers them takes them all, in this order, from `ALL`.
#[macro_export]
macro_rules! choices {
    ($(#[$meta:meta])* pub enum $choice:ident {
        $($(#[$doc:meta])* $one:ident = $word:literal,)+
    }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
        pub enum $choice {
            $($(#[$doc])* #[serde(rename = $word)] $one,)+
        }

        impl $choice {
            /// Every one, in the order they are offered in.
            pub const ALL: [Self; [$($word),+].len()] = [$(Self::$one),+];

            /// Its word in `settings.toml`.
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self { $(Self::$one => $word),+ }
            }
        }
    };
}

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

choices! {
    /// Which keyboard layout's gesture bindings are active: NVDA's desktop
    /// (numpad-based) and laptop (no numpad assumed, shift and control chords
    /// on the main key block instead) layouts.
    #[derive(Default)]
    pub enum KeyboardLayout {
        /// The numpad-based layout, and the default.
        #[default]
        Desktop = "desktop",
        /// The layout for keyboards without a numpad.
        Laptop = "laptop",
    }
}

choices! {
    /// When typed characters or words are echoed: NVDA's "Speak typed
    /// characters" and "Speak typed words" choices.
    #[derive(Hash)]
    pub enum TypingEcho {
        /// Never.
        Off = "off",
        /// Only in edit controls and other places text can be typed.
        EditControls = "edit_controls",
        /// Always.
        Always = "always",
    }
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

choices! {
    /// The unit say-all reads by: NVDA's "Say all reads by" setting.
    #[derive(Default, Hash)]
    pub enum SayAllUnit {
        /// Sentence by sentence where the text can be split into sentences, and
        /// line by line otherwise (UIA text, terminals). The default.
        #[default]
        Sentence = "sentence",
        /// Paragraph by paragraph, line by line where there are no paragraphs.
        Paragraph = "paragraph",
        /// Line by line.
        Line = "line",
    }
}

/// The most lines either terminal limit may be set to, and so the most an
/// outpost reads for one change: more than either terminal's history holds
/// (9,031 lines in Windows Terminal, scrollback and screen; 9,001 in the
/// console host), so "Lines spoken in full" may reach past it, as decided
/// on 2026-10-07 and again in the coherence review of 2026-10-09; Core's
/// 10 MB bound on output waiting protects memory.
pub const MAX_TERMINAL_LINES: i16 = 10_000;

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

#[cfg(test)]
mod tests {
    use super::*;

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
    }

    #[test]
    fn the_echo_toggle_cycles_through_all_three() {
        assert_eq!(TypingEcho::Off.next(), TypingEcho::EditControls);
        assert_eq!(TypingEcho::EditControls.next(), TypingEcho::Always);
        assert_eq!(TypingEcho::Always.next(), TypingEcho::Off);
    }
}
