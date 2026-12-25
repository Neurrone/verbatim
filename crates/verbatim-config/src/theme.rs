//! Themes: one model for verbosity, speech, and sounds.
//!
//! The indication catalogue names every kind of thing Verbatim can report,
//! each with a stable id and a category. A [`Theme`] says, for each
//! indication, how it is reported ([`Presentation`]: off, speech, sound, or
//! speech and sound), with the sound, gain, replacement words, and voice
//! style that go with it. The built-in default theme
//! ([`Theme::builtin_default`]) is complete; every other theme holds only
//! the indications where it differs, and anything it does not mention,
//! including indications later versions add, falls back to the default
//! ([`Theme::setting`]). There are no chains of themes built on themes.
//!
//! The reducer keeps putting every fact into utterances as typed spans
//! (decision D12); the presentation stage at the end of the speech pipeline
//! turns each span into words, a sound, both, or nothing, as the active
//! theme says ([`Indication::of_segment`] finds the span's indication). The
//! reducer consults the theme in one case, to choose the details each read
//! fetches ([`ReportedDetails`]), so a detail set to off is not read.

mod indication;
mod options;
mod presentation;

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use verbatim_model::property::{NodeDetail, NodeDetailSet};
use verbatim_model::{FormatAttribute, FormatSet};

pub use indication::{Indication, IndicationCategory};
pub use options::{ReportedDetails, SoundVolume, ThemeOptions, sound_gain};
use presentation::default_gain;
pub use presentation::{
    DEFAULT_GAIN, IndicationSetting, MAX_GAIN, Presentation, SoundSource, Tone, VoiceStyle,
};

/// A theme: how every indication of the catalogue is reported.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Theme {
    /// The id the settings and profiles refer to the theme by, which is
    /// also the name of its directory.
    pub id: String,
    /// Its name, as listed. The built-in default theme's is empty: it is
    /// listed by its localized name.
    pub name: String,
    /// Who made it.
    #[serde(default)]
    pub author: String,
    /// What it is for.
    #[serde(default)]
    pub description: String,
    /// Its version, as its author numbers it.
    #[serde(default)]
    pub version: String,
    /// Gain applied to all its sounds, in percent.
    #[serde(default = "default_gain")]
    pub gain: u16,
    /// Its voice styles, by name.
    #[serde(default)]
    pub voice_styles: BTreeMap<String, VoiceStyle>,
    /// The indications where it differs from the default theme (all of
    /// them, for the default theme itself).
    #[serde(default)]
    pub indications: BTreeMap<Indication, IndicationSetting>,
}

impl Theme {
    /// The id of the built-in default theme.
    pub const DEFAULT_ID: &'static str = "default";

    /// The built-in default theme, complete: every indication of the
    /// catalogue with its [`Indication::default_setting`]. It cannot be
    /// changed in place; editing it makes a new theme based on it.
    #[must_use]
    pub fn builtin_default() -> Self {
        Self {
            id: Self::DEFAULT_ID.to_owned(),
            name: String::new(),
            author: String::new(),
            description: String::new(),
            version: String::new(),
            gain: DEFAULT_GAIN,
            voice_styles: BTreeMap::new(),
            indications: Indication::catalogue()
                .into_iter()
                .map(|indication| (indication, indication.default_setting()))
                .collect(),
        }
    }

    /// A new, empty theme: no differences from the default.
    #[must_use]
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            author: String::new(),
            description: String::new(),
            version: String::new(),
            gain: DEFAULT_GAIN,
            voice_styles: BTreeMap::new(),
            indications: BTreeMap::new(),
        }
    }

    /// Whether this is the built-in default theme.
    #[must_use]
    pub fn is_builtin(&self) -> bool {
        self.id == Self::DEFAULT_ID
    }

    /// How the theme reports `indication`: its own setting when it has one,
    /// and the default theme's otherwise.
    #[must_use]
    pub fn setting(&self, indication: Indication) -> IndicationSetting {
        self.indications
            .get(&indication)
            .cloned()
            .unwrap_or_else(|| indication.default_setting())
    }

    /// Whether the theme reports `indication` differently from the default
    /// theme, which the theme panel marks "changed".
    #[must_use]
    pub fn differs(&self, indication: Indication) -> bool {
        self.indications
            .get(&indication)
            .is_some_and(|setting| *setting != indication.default_setting())
    }

    /// The details this theme reports, each unless its indication is off,
    /// from which Core chooses each read's details.
    #[must_use]
    pub fn reported(&self) -> ReportedDetails {
        let on = |indication| self.setting(indication).report != Presentation::Off;
        let node = NodeDetail::ALL
            .into_iter()
            .filter(|detail| {
                on(match detail {
                    NodeDetail::Description => Indication::Description,
                    NodeDetail::KeyboardShortcut => Indication::Shortcut,
                    NodeDetail::Position => Indication::Position,
                    NodeDetail::Level => Indication::Level,
                    NodeDetail::Cell => Indication::CellCoordinates,
                })
            })
            .collect::<Vec<_>>();
        let formats = FormatAttribute::ALL
            .into_iter()
            .filter(|attribute| {
                let indication = match attribute {
                    FormatAttribute::FontName => Indication::FontName,
                    FormatAttribute::FontSize => Indication::FontSize,
                    FormatAttribute::Color => Indication::Color,
                    FormatAttribute::BackgroundColor => Indication::BackgroundColor,
                    FormatAttribute::FontAttributes => Indication::FontAttributes,
                    FormatAttribute::Strikethrough => Indication::Strikethrough,
                    FormatAttribute::UnderlineStyle => Indication::UnderlineStyle,
                    FormatAttribute::BulletStyle => Indication::BulletStyle,
                    FormatAttribute::SpellingErrors => Indication::SpellingError,
                    FormatAttribute::GrammarErrors => Indication::GrammarError,
                    FormatAttribute::Links => Indication::Link,
                    // The theme has no switch for these yet, so each is as
                    // NVDA's setting is by default (`config/configSpec.py` 246
                    // to 280).
                    FormatAttribute::Headings
                    | FormatAttribute::Comments
                    | FormatAttribute::Revisions
                    | FormatAttribute::Bookmarks
                    | FormatAttribute::Highlight
                    | FormatAttribute::Pages
                    | FormatAttribute::Tables
                    | FormatAttribute::Lists
                    | FormatAttribute::Graphics => return true,
                    FormatAttribute::Position
                    | FormatAttribute::Indentation
                    | FormatAttribute::Alignment
                    | FormatAttribute::LineSpacing
                    | FormatAttribute::Style
                    | FormatAttribute::LineNumbers
                    | FormatAttribute::LayoutTables
                    | FormatAttribute::CellBorders => return false,
                };
                on(indication)
            })
            .collect::<Vec<_>>();
        ReportedDetails {
            node: NodeDetailSet::of(&node),
            text: FormatSet::of(&formats),
        }
    }

    /// The problems with this theme that can be found without reading its
    /// sound files: an indication reported by sound alone with no sound,
    /// a voice style that does not exist, a gain above [`MAX_GAIN`], and a
    /// sound file name that is not a plain file name. Sound files that are
    /// missing or cannot be read are found by whatever loads them.
    #[must_use]
    pub fn problems(&self) -> Vec<ThemeProblem> {
        let mut problems = Vec::new();
        if self.gain > MAX_GAIN {
            problems.push(ThemeProblem::GainTooHigh { indication: None });
        }
        for (indication, setting) in &self.indications {
            let indication = *indication;
            if setting.report == Presentation::Sound && setting.sound.is_none() {
                problems.push(ThemeProblem::SoundOnlyWithoutSound { indication });
            }
            if setting.gain > MAX_GAIN {
                problems.push(ThemeProblem::GainTooHigh {
                    indication: Some(indication),
                });
            }
            if let Some(style) = &setting.voice
                && !self.voice_styles.contains_key(style)
            {
                problems.push(ThemeProblem::UnknownVoiceStyle {
                    indication,
                    style: style.clone(),
                });
            }
            if let Some(SoundSource::File(file)) = &setting.sound
                && !is_plain_file_name(file)
            {
                problems.push(ThemeProblem::InvalidSoundName {
                    indication,
                    file: file.clone(),
                });
            }
        }
        problems
    }
}

/// Whether `name` names a file in a directory itself, with no directory
/// part: no separators, not `.` or `..`, and not empty.
#[must_use]
pub fn is_plain_file_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', ':'])
        && !name.chars().any(char::is_control)
}

/// Something wrong with a theme, found when it is loaded: listed in the
/// theme panel and the log. A theme with problems still loads; an
/// indication whose sound is unavailable is spoken instead.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeProblem {
    /// The theme names an indication this version does not know.
    UnknownIndication {
        /// The id it names.
        id: String,
    },
    /// An indication is reported by sound alone, with no sound set.
    SoundOnlyWithoutSound {
        /// The indication.
        indication: Indication,
    },
    /// A sound file is not in the theme or the shared sounds.
    MissingSound {
        /// The indication using it.
        indication: Indication,
        /// The file name.
        file: String,
    },
    /// A sound file could not be read or decoded.
    UnreadableSound {
        /// The indication using it.
        indication: Indication,
        /// The file name.
        file: String,
        /// Why.
        reason: String,
    },
    /// A sound file name has a directory in it.
    InvalidSoundName {
        /// The indication using it.
        indication: Indication,
        /// The file name.
        file: String,
    },
    /// An indication names a voice style the theme does not define.
    UnknownVoiceStyle {
        /// The indication.
        indication: Indication,
        /// The style it names.
        style: String,
    },
    /// A gain above [`MAX_GAIN`], used as that maximum: the theme's own when
    /// `indication` is `None`.
    GainTooHigh {
        /// The indication, or `None` for the theme's gain.
        indication: Option<Indication>,
    },
}

impl fmt::Display for ThemeProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownIndication { id } => write!(f, "unknown indication `{id}`"),
            Self::SoundOnlyWithoutSound { indication } => {
                write!(f, "{indication} is reported by sound with no sound set")
            }
            Self::MissingSound { indication, file } => {
                write!(f, "{indication}: sound file {file} is missing")
            }
            Self::UnreadableSound {
                indication,
                file,
                reason,
            } => write!(
                f,
                "{indication}: sound file {file} cannot be read: {reason}"
            ),
            Self::InvalidSoundName { indication, file } => {
                write!(f, "{indication}: `{file}` is not a plain file name")
            }
            Self::UnknownVoiceStyle { indication, style } => {
                write!(f, "{indication}: no voice style named `{style}`")
            }
            Self::GainTooHigh {
                indication: Some(indication),
            } => write!(f, "{indication}: gain above {MAX_GAIN} percent"),
            Self::GainTooHigh { indication: None } => {
                write!(f, "theme gain above {MAX_GAIN} percent")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use verbatim_model::Role;

    #[test]
    fn a_theme_falls_back_to_the_default_for_what_it_does_not_mention() {
        let mut theme = Theme::new("quiet", "Quiet");
        theme.indications.insert(
            Indication::Description,
            IndicationSetting {
                report: Presentation::Off,
                ..IndicationSetting::default()
            },
        );
        assert_eq!(
            theme.setting(Indication::Description).report,
            Presentation::Off
        );
        assert_eq!(
            theme.setting(Indication::SpellingError),
            Indication::SpellingError.default_setting()
        );
        assert!(theme.differs(Indication::Description));
        assert!(!theme.differs(Indication::Level));
        assert!(!theme.reported().node.contains(NodeDetail::Description));
        assert!(theme.reported().node.contains(NodeDetail::KeyboardShortcut));
    }

    #[test]
    fn the_default_theme_is_complete_and_without_problems() {
        let theme = Theme::builtin_default();
        assert!(theme.is_builtin());
        for indication in Indication::catalogue() {
            assert!(theme.indications.contains_key(&indication), "{indication}");
            assert!(!theme.differs(indication));
        }
        assert_eq!(theme.problems(), Vec::new());
        assert_eq!(
            theme.reported(),
            ReportedDetails {
                node: NodeDetailSet::ALL,
                // The theme's switches, and NVDA's defaults where it has none.
                text: FormatSet::of(&[
                    FormatAttribute::SpellingErrors,
                    FormatAttribute::GrammarErrors,
                    FormatAttribute::Links,
                    FormatAttribute::Headings,
                    FormatAttribute::Comments,
                    FormatAttribute::Revisions,
                    FormatAttribute::Bookmarks,
                    FormatAttribute::Highlight,
                    FormatAttribute::Pages,
                    FormatAttribute::Tables,
                    FormatAttribute::Lists,
                    FormatAttribute::Graphics,
                ]),
            }
        );
    }

    #[test]
    fn problems_are_found() {
        let mut theme = Theme::new("broken", "Broken");
        theme.indications.insert(
            Indication::Role(Role::Link),
            IndicationSetting {
                report: Presentation::Sound,
                voice: Some("whisper".to_owned()),
                ..IndicationSetting::default()
            },
        );
        theme.indications.insert(
            Indication::Blank,
            IndicationSetting {
                report: Presentation::Sound,
                sound: Some(SoundSource::File("../escape.wav".to_owned())),
                ..IndicationSetting::default()
            },
        );
        assert_eq!(
            theme.problems(),
            vec![
                ThemeProblem::SoundOnlyWithoutSound {
                    indication: Indication::Role(Role::Link)
                },
                ThemeProblem::UnknownVoiceStyle {
                    indication: Indication::Role(Role::Link),
                    style: "whisper".to_owned()
                },
                ThemeProblem::InvalidSoundName {
                    indication: Indication::Blank,
                    file: "../escape.wav".to_owned()
                },
            ]
        );
    }

    /// Each problem a theme can have, as the settings tell it.
    #[test]
    fn a_themes_problems_tell_the_indication_and_the_fault() {
        let blank = Indication::Blank;
        let problems = [
            ThemeProblem::UnknownIndication {
                id: "bleep".to_owned(),
            },
            ThemeProblem::SoundOnlyWithoutSound { indication: blank },
            ThemeProblem::MissingSound {
                indication: blank,
                file: "blank.wav".to_owned(),
            },
            ThemeProblem::UnreadableSound {
                indication: blank,
                file: "blank.wav".to_owned(),
                reason: "not a wave file".to_owned(),
            },
            ThemeProblem::InvalidSoundName {
                indication: blank,
                file: "../blank.wav".to_owned(),
            },
            ThemeProblem::UnknownVoiceStyle {
                indication: blank,
                style: "whisper".to_owned(),
            },
            ThemeProblem::GainTooHigh {
                indication: Some(blank),
            },
            ThemeProblem::GainTooHigh { indication: None },
        ];
        assert_eq!(
            problems.map(|problem| problem.to_string()),
            [
                "unknown indication `bleep`",
                "blank is reported by sound with no sound set",
                "blank: sound file blank.wav is missing",
                "blank: sound file blank.wav cannot be read: not a wave file",
                "blank: `../blank.wav` is not a plain file name",
                "blank: no voice style named `whisper`",
                "blank: gain above 400 percent",
                "theme gain above 400 percent",
            ]
        );
    }
}
