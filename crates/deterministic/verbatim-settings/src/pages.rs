//! The settings dialog's pages as data: each control with its setting, its
//! words and its kind. The GUI builds its windows from them and holds no list
//! of its own.
//!
//! A line of a page is a call of a plain function, which names the setting by
//! its path. The tests hold that each key of [`settings`](crate::nvda::settings)
//! is on exactly one page, in [`NO_CONTROL`] or [`unread`], and that the settings take
//! every value a control gives and none beyond a number's ends. That something reads
//! a setting without the mark of one that nothing does is for the review.
// TODO(port): the other kinds of control, a paragraph of a group's own, and the text of
// one check box of a list or of a name with its button, each with the first page that has
// one (docs/roadmap/gui.md).

use std::borrow::Cow;

use verbatim_log::Level;
use verbatim_model::KeyboardLayout;
use verbatim_model::synth::SynthId;

use crate::declare::Section as _;
use crate::dialog::{Choice, Owner, PageId, SettingAt, Words};
use crate::{AwakeSeconds, ConfigValue, MultiPressMs, PitchChange, SoundVolume, Written};

/// A page of the settings dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    /// Whose it is, and its name.
    pub id: PageId,
    /// What it is called in the list of pages.
    pub title: Words,
    /// A paragraph that introduces it, shown first and said once as the user
    /// enters the page.
    pub about: Option<Words>,
    /// What it holds, in the order Tab reaches it.
    pub parts: Vec<Part>,
}

/// What stands at one place of a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    /// Controls one after another.
    Controls(Vec<Control>),
    /// A box around controls that belong together.
    Group {
        /// Its title.
        title: Words,
        /// Its controls, in the order Tab reaches them.
        controls: Vec<Control>,
    },
    /// One list whose items are check boxes.
    CheckList(CheckList),
    /// The settings of its own that the running synthesizer describes
    /// ([`Shown::synthesizer`](crate::dialog::Shown::synthesizer)), each tried as it
    /// is changed.
    OfSynthesizer,
}

/// A list of check boxes, each of a setting of its own. They are one choice to the
/// user, so a change of any is sent with the others as they are shown, and Core
/// judges them together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckList {
    /// The list's label, with its mnemonic.
    pub label: Words,
    /// What choosing among them does, shown after it and said as the focus enters it.
    pub explains: Option<Words>,
    /// Its check boxes, in their order. What one [`explains`](Control::explains) is
    /// neither shown nor said.
    pub checks: Vec<Control>,
    /// The rule the user is told where Core does not allow what is checked.
    pub rule: Words,
}

impl Page {
    /// Every control it names itself, in the order Tab reaches them.
    pub fn controls(&self) -> impl Iterator<Item = &Control> {
        self.parts.iter().flat_map(Part::controls)
    }
}

impl Part {
    /// The controls it names itself, in the order Tab or the arrows reach them.
    #[must_use]
    pub fn controls(&self) -> &[Control] {
        match self {
            Self::Controls(controls)
            | Self::Group { controls, .. }
            | Self::CheckList(CheckList {
                checks: controls, ..
            }) => controls,
            Self::OfSynthesizer => &[],
        }
    }
}

/// A control of a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Control {
    /// The setting it shows and changes.
    pub setting: SettingAt,
    /// Its label, with its mnemonic.
    pub label: Words,
    /// What changing it does, shown after it and said with it. That of a
    /// [`Named`](Kind::Named) is neither.
    pub explains: Option<Words>,
    /// The check box that makes it unavailable while it is checked, as NVDA's
    /// volume of sounds is while they follow the voice
    /// (`nvda/source/gui/settingsDialogs.py`, `AudioPanel._onSoundVolChange`).
    pub off_while: Option<SettingAt>,
    /// What the user is asked before some of its values are kept.
    pub asks: Option<Question>,
    /// What it is.
    pub kind: Kind,
}

/// What the user is asked, in a box with Yes and No, before one of `before` that
/// is not the setting's value yet is kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    /// The values that are asked about.
    pub before: Vec<ConfigValue>,
    /// The box's title.
    pub title: Words,
    /// Its text, which ends in the question.
    pub text: Words,
}

/// The kind of a control, by which its value is one of them, on or off, or a
/// number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A check box.
    Check,
    /// The check box that leaves out the effects of the audio device, shown only while
    /// the one that the page's [`AudioDevices`](Self::AudioDevices) is at can do so.
    /// What it holds is kept while it is not shown.
    SkipEffects,
    /// One of these.
    Choice(Vec<Choice>),
    /// One of a list that only Core knows, which it shows
    /// ([`Shown::choices`](crate::dialog::Shown::choices)).
    ListOfCore,
    /// One of the audio output devices, which the window asks the system for once its
    /// page is shown. A chosen one that is not among them is shown as the first and
    /// becomes that, as in NVDA (`nvda/source/gui/settingsDialogs.py`,
    /// `AudioPanel.makeSettings`).
    AudioDevices {
        /// What the system's default device is called, the first to choose from.
        default: Words,
        /// What the page's paragraph says beside its own words where the system gives
        /// no list, while the control is unavailable.
        not_listed: Words,
    },
    /// The one chosen of a list that only Core knows, by its label, which cannot be
    /// changed here: Enter on it, or the button beside it, opens a page that can.
    Named {
        /// The button's label, with its mnemonic.
        change: Words,
        /// The page it opens.
        enter: PageId,
    },
    /// A number from the least to the most, on a slider.
    Number {
        /// The least.
        least: i32,
        /// The most.
        most: i32,
        /// How far an arrow key moves it.
        step: i32,
        /// How far Page Up and Page Down move it.
        large_step: i32,
    },
    /// A number from the least to the most, in a field it is typed in.
    Typed {
        /// The least.
        least: i32,
        /// The most.
        most: i32,
    },
}

impl PageId {
    /// Verbatim's own page `name`.
    #[must_use]
    pub fn own(name: impl Into<String>) -> Self {
        Self {
            owner: Owner::Verbatim,
            name: name.into(),
        }
    }

    /// The settings dialog with no page asked for, which its menu item opens: the
    /// focus is on the list of pages, as NVDA's is
    /// (`nvda/source/gui/settingsDialogs.py`,
    /// `MultiCategorySettingsDialog.makeSettings`). No page has this name.
    #[must_use]
    pub fn settings() -> Self {
        Self::own("settings")
    }

    /// The General page.
    #[must_use]
    pub fn general() -> Self {
        Self::own("general")
    }

    /// The Speech page.
    #[must_use]
    pub fn speech() -> Self {
        Self::own("speech")
    }

    /// The Audio page.
    #[must_use]
    pub fn audio() -> Self {
        Self::own("audio")
    }

    /// The Keyboard page.
    #[must_use]
    pub fn keyboard() -> Self {
        Self::own("keyboard")
    }

    /// Select Synthesizer, which is a window of its own.
    #[must_use]
    pub fn synthesizer() -> Self {
        Self::own("synthesizer")
    }
}

const fn message(id: &'static str) -> Words {
    Words::Message(Cow::Borrowed(id))
}

impl Control {
    fn new(setting: &str, label: &'static str, kind: Kind) -> Self {
        Self {
            setting: SettingAt::own(setting),
            label: message(label),
            explains: None,
            off_while: None,
            asks: None,
            kind,
        }
    }

    fn explained(self, explains: &'static str) -> Self {
        Self {
            explains: Some(message(explains)),
            ..self
        }
    }

    fn off_while(self, setting: &str) -> Self {
        Self {
            off_while: Some(SettingAt::own(setting)),
            ..self
        }
    }

    fn asking(self, question: Question) -> Self {
        Self {
            asks: Some(question),
            ..self
        }
    }
}

fn check(setting: &str, label: &'static str) -> Control {
    Control::new(setting, label, Kind::Check)
}

/// A choice of one of `all`, every one that its type has, each by its word in the
/// file, `name`, and its label.
fn choice<T: Copy>(
    setting: &str,
    label: &'static str,
    all: &[T],
    name: impl Fn(T) -> &'static str,
    label_of: impl Fn(T) -> &'static str,
) -> Control {
    let options = all.iter().map(|&one| Choice {
        value: name(one).to_owned(),
        label: message(label_of(one)),
    });
    Control::new(setting, label, Kind::Choice(options.collect()))
}

/// A number between the ends of its setting's type, moved as NVDA's sliders are that
/// name no steps of their own.
fn number(setting: &str, label: &'static str, (least, most): (i16, i16)) -> Control {
    let (least, most) = (least.into(), most.into());
    Control::new(
        setting,
        label,
        Kind::Number {
            least,
            most,
            step: 1,
            large_step: 10,
        },
    )
}

/// The Speech page, whose controls and their order are NVDA's
/// (`nvda/source/gui/settingsDialogs.py`, `SpeechSettingsPanel.makeSettings` and
/// `VoiceSettingsPanel.makeSettings`), but for the label of delayed descriptions and the
/// texts that explain. How characters are spelled is a setting of each synthesizer's, here
/// of `running`.
fn speech(SynthId(running): &SynthId) -> Page {
    let synthesizer = Control::new(
        "speech.synthesizer",
        "speech-synthesizer-group",
        Kind::Named {
            change: message("speech-change-synth"),
            enter: PageId::synthesizer(),
        },
    );
    let spelling = |end: &str| format!("speech.spelling.{running}.{end}");
    let pitch = Kind::Typed {
        least: PitchChange::LEAST.into(),
        most: PitchChange::MOST.into(),
    };
    let controls = vec![
        check(
            "reader.delayed_character_descriptions",
            "speech-delayed-descriptions",
        )
        .explained("speech-delayed-descriptions-explained"),
        Control::new(
            &spelling("capital_pitch_change"),
            "speech-capital-pitch-change",
            pitch,
        )
        .explained("speech-capital-pitch-change-explained"),
        check(&spelling("say_cap_for_capitals"), "speech-say-cap"),
        check(
            &spelling("use_spelling_functionality"),
            "speech-use-spelling",
        )
        .explained("speech-use-spelling-explained"),
    ];
    let parts = vec![
        Part::Group {
            title: message("speech-synthesizer-group"),
            controls: vec![synthesizer],
        },
        Part::OfSynthesizer,
        Part::Controls(controls),
    ];
    Page {
        id: PageId::speech(),
        title: message("settings-category-speech"),
        about: Some(message("speech-about")),
        parts,
    }
}

/// A keyboard layout's label.
const fn layout(layout: KeyboardLayout) -> &'static str {
    match layout {
        KeyboardLayout::Desktop => "keyboard-layout-desktop",
        KeyboardLayout::Laptop => "keyboard-layout-laptop",
    }
}

/// The Keyboard page, whose controls, their order and their words are NVDA's
/// (`nvda/source/gui/settingsDialogs.py`, `KeyboardSettingsPanel`), but for sharing
/// the Verbatim key and the texts that explain, which NVDA does not have. The layout's is
/// there since only in Verbatim do the keys checked by default depend on it. NVDA's other controls there
/// come with their features: typed characters and words, the lowercase beep, command
/// keys, the sound for spelling errors, skim reading and keys from other applications
/// (`docs/roadmap/keys.md`).
fn keyboard() -> Page {
    let layout = choice(
        "keyboard.layout",
        "keyboard-layout",
        &KeyboardLayout::ALL,
        KeyboardLayout::name,
        layout,
    )
    .explained("keyboard-layout-explained");
    let verbatim_keys = CheckList {
        label: message("keyboard-verbatim-keys"),
        explains: Some(message("keyboard-verbatim-keys-explained")),
        checks: vec![
            check("verbatim_keys.caps_lock", "keyboard-key-caps-lock"),
            check("verbatim_keys.numpad_insert", "keyboard-key-numpad-insert"),
            check("verbatim_keys.insert", "keyboard-key-insert"),
        ],
        rule: message("keyboard-no-verbatim-key"),
    };
    let rest = vec![
        check(
            "verbatim_keys.share_modifier",
            "keyboard-share-verbatim-key",
        )
        .explained("keyboard-share-verbatim-key-explained"),
        check(
            "keyboard.speech_interrupt_for_characters",
            "keyboard-interrupt-for-characters",
        )
        .explained("keyboard-interrupt-for-characters-explained"),
        check(
            "keyboard.speech_interrupt_for_enter",
            "keyboard-interrupt-for-enter",
        ),
        Control::new(
            "keyboard.multi_press_timeout_ms",
            "keyboard-multi-press-timeout",
            Kind::Typed {
                least: MultiPressMs::LEAST.into(),
                most: MultiPressMs::MOST.into(),
            },
        )
        .explained("keyboard-multi-press-timeout-explained"),
    ];
    Page {
        id: PageId::keyboard(),
        title: message("settings-category-keyboard"),
        about: None,
        parts: vec![
            Part::Controls(vec![layout]),
            Part::CheckList(verbatim_keys),
            Part::Controls(rest),
        ],
    }
}

/// A log level's label, in NVDA's words
/// (`nvda/source/config/configFlags.py`, `LoggingLevel`).
const fn level(level: Level) -> &'static str {
    match level {
        Level::Disabled => "log-level-disabled",
        Level::Info => "log-level-info",
        Level::DebugWarning => "log-level-debug-warning",
        Level::InputOutput => "log-level-input-output",
        Level::Debug => "log-level-debug",
    }
}

/// Whether a level is asked about before it is kept, as each that writes more than
/// info is, since the log may then hold what the user types and hears
/// (`nvda/source/gui/settingsDialogs.py`, `PrivacyAndSecuritySettingsPanel.onSave`
/// and `_confirmLogLevelChange`).
const fn may_write_what_is_private(level: Level) -> bool {
    match level {
        Level::Disabled | Level::Info => false,
        Level::DebugWarning | Level::InputOutput | Level::Debug => true,
    }
}

/// The question before a more detailed log level.
fn more_detailed_levels() -> Question {
    let levels = Level::ALL.into_iter();
    let asked = levels.filter(|&level| may_write_what_is_private(level));
    Question {
        before: asked
            .map(|level| ConfigValue::Text(level.name().to_owned()))
            .collect(),
        title: message("general-log-level-question-title"),
        text: message("general-log-level-question"),
    }
}

/// The pages of the settings dialog, in the order of its list, while `running` is the
/// synthesizer in use.
#[must_use]
pub fn pages(running: &SynthId) -> Vec<Page> {
    vec![
        Page {
            id: PageId::general(),
            title: message("settings-category-general"),
            about: None,
            parts: vec![Part::Controls(vec![
                check(
                    "general.play_start_and_exit_sounds",
                    "general-start-and-exit-sounds",
                ),
                choice(
                    "log_level",
                    "general-log-level",
                    &Level::ALL,
                    Level::name,
                    level,
                )
                .explained("general-log-level-explained")
                .asking(more_detailed_levels()),
            ])],
        },
        speech(running),
        Page {
            id: PageId::audio(),
            title: message("settings-category-audio"),
            about: Some(message("audio-about")),
            parts: vec![Part::Controls(vec![
                Control::new(
                    "audio.output_device",
                    "audio-output-device",
                    Kind::AudioDevices {
                        default: message("audio-output-device-default"),
                        not_listed: message("audio-output-devices-not-listed"),
                    },
                ),
                check(FOLLOWS_VOICE, "audio-sound-volume-follows-voice")
                    .explained("audio-sound-volume-follows-voice-explained"),
                number(
                    "audio.sound_volume",
                    "audio-sound-volume",
                    (SoundVolume::LEAST, SoundVolume::MOST),
                )
                .off_while(FOLLOWS_VOICE),
                Control::new(
                    "audio.awake_seconds",
                    "audio-awake-seconds",
                    Kind::Typed {
                        least: AwakeSeconds::LEAST.into(),
                        most: AwakeSeconds::MOST.into(),
                    },
                )
                .explained("audio-awake-seconds-explained"),
                Control::new(
                    "audio.skip_audio_effects",
                    "audio-skip-effects",
                    Kind::SkipEffects,
                )
                .explained("audio-skip-effects-explained"),
            ])],
        },
        keyboard(),
    ]
}

/// Select Synthesizer, a window of its own with one list
/// (`nvda/source/gui/settingsDialogs.py`, `SynthesizerSelectionDialog`).
#[must_use]
pub fn select_synthesizer() -> Page {
    let list = Control::new("speech.synthesizer", "select-synth-label", Kind::ListOfCore);
    Page {
        id: PageId::synthesizer(),
        title: message("select-synth-title"),
        about: None,
        parts: vec![Part::Controls(vec![list])],
    }
}

/// Every window made of pages, whose controls are all that shows a setting: the
/// settings dialog's [`pages`] while `running` is the synthesizer in use, then
/// [`select_synthesizer`].
#[must_use]
pub fn windows(running: &SynthId) -> Vec<Page> {
    let mut windows = pages(running);
    windows.push(select_synthesizer());
    windows
}

const FOLLOWS_VOICE: &str = "audio.sound_volume_follows_voice";

/// Why a setting is on no page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Without {
    /// It is read, and its control comes with this, a page or other work.
    Until(&'static str),
    /// It has none for good, because of this.
    Always(&'static str),
}

/// The settings that nothing reads, each by its key as
/// [`settings`](crate::nvda::settings) has it, with the work that will read it, as the
/// mark of its row says. One has neither a control nor a line in [`NO_CONTROL`].
#[must_use]
pub fn unread() -> Vec<(String, &'static str)> {
    let keys = Written::keys("").into_iter();
    keys.filter_map(|key| Some((key.name, key.until?)))
        .collect()
}

/// The settings that are read and on no page, each by its key as
/// [`settings`](crate::nvda::settings) has it.
pub const NO_CONTROL: &[(&str, Without)] = {
    use Without::{Always, Until};
    const EVERYDAY: Without = Until("the everyday settings (docs/roadmap/own-windows.md)");
    const DEVELOPERS: Without = Always("it is for developers");
    &[
        ("locale", Until("localization")),
        ("windows_crash_dumps", DEVELOPERS),
        ("uia.remote_operations", DEVELOPERS),
        ("speech.drop_stale_focus_speech", EVERYDAY),
        ("speech.trim_leading_silence", EVERYDAY),
        (
            "speech.synth_settings",
            Always("the Speech page shows them as the running synthesizer describes them"),
        ),
        (
            "audio.white_noise_volume",
            Always("NVDA's settings dialog does not show it either"),
        ),
        ("reader.follow_caret", EVERYDAY),
        ("reader.simple_review_mode", EVERYDAY),
        ("reader.follow_focus", EVERYDAY),
        ("reader.report_background_progress_bars", EVERYDAY),
        ("theme.id", EVERYDAY),
        ("theme.sounds_during_say_all", EVERYDAY),
        ("theme.speak_sounded_indications", EVERYDAY),
    ]
};

#[cfg(test)]
mod tests;
