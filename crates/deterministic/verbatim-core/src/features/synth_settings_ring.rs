// A part of NonVisual Desktop Access (NVDA)
// This file is covered by the GNU General Public License.
// See the file COPYING for more details.
// Copyright (C) 2006-2024 NV Access Limited

//! The synthesizer settings ring: NVDA's `synthSettingsRing.py` and its
//! commands (`globalCommands.py` 505 to 619), which step through the running
//! synthesizer's settings and change the one they are at.
//!
//! A command asks for the new value first and says it after, so the words are
//! heard with it. What the settings are, and what is asked of them, is
//! [`Core::ring_settings`](crate::Core::ring_settings)'s; the ring holds only
//! which one it is at.

use verbatim_input::KeyUse;
use verbatim_model::synth::{Setting, SettingId};
use verbatim_model::{Message, Phrase};
#[cfg(test)]
use verbatim_settings::nvda::{Against, Nvda};

use super::CommandName;
use crate::core::NotSend;
use crate::machinery::commands_and_events::commands::{self, Command, Flags, Pressed, Scope};
use crate::machinery::commands_and_events::speech::Span;
use crate::machinery::cx::Cx;
use crate::machinery::jobs::queue::Running;

/// The scripts of the ring.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Script {
    /// `script_firstValueSynthRing`.
    FirstValue,
    /// `script_lastValueSynthRing`.
    LastValue,
    /// `script_increaseSynthSetting`.
    Increase,
    /// `script_increaseLargeSynthSetting`.
    IncreaseLarge,
    /// `script_decreaseSynthSetting`.
    Decrease,
    /// `script_decreaseLargeSynthSetting`.
    DecreaseLarge,
    /// `script_nextSynthSetting`.
    Next,
    /// `script_previousSynthSetting`.
    Previous,
}

#[cfg(test)]
impl Script {
    /// NVDA's keys it is checked against.
    pub(crate) const fn nvda(self) -> Against {
        Against::Nvda(Nvda::same(match self {
            Self::FirstValue => "GlobalCommands.script_firstValueSynthRing",
            Self::LastValue => "GlobalCommands.script_lastValueSynthRing",
            Self::Increase => "GlobalCommands.script_increaseSynthSetting",
            Self::IncreaseLarge => "GlobalCommands.script_increaseLargeSynthSetting",
            Self::Decrease => "GlobalCommands.script_decreaseSynthSetting",
            Self::DecreaseLarge => "GlobalCommands.script_decreaseLargeSynthSetting",
            Self::Next => "GlobalCommands.script_nextSynthSetting",
            Self::Previous => "GlobalCommands.script_previousSynthSetting",
        }))
    }
}

/// The command of `script`, whose keys differ by the keyboard layout, as all
/// the ring's do.
const fn command(
    script: Script,
    (called, runs): (&'static str, commands::Script),
    desktop: &'static [&'static str],
    laptop: &'static [&'static str],
) -> Command {
    Command::new(
        CommandName::SynthSettingsRing(script),
        Scope::Global(called, runs),
        (&[], KeyUse::Swallowed),
        Flags::DEFAULT,
    )
    .by_layout(desktop, laptop)
}

/// The ring's commands. The first and last value have no keys, as in NVDA.
pub const COMMANDS: &[Command] = &[
    command(
        Script::FirstValue,
        ("first synth setting value", |cx, press| {
            change(cx, press, To::First)
        }),
        &[],
        &[],
    ),
    command(
        Script::LastValue,
        ("last synth setting value", |cx, press| {
            change(cx, press, To::Last)
        }),
        &[],
        &[],
    ),
    command(
        Script::Increase,
        ("increase synth setting", |cx, press| {
            change(cx, press, To::Up(Step::Normal))
        }),
        &["kb:control+uparrow+verbatim"],
        &["kb:control+shift+uparrow+verbatim"],
    ),
    command(
        Script::IncreaseLarge,
        ("increase synth setting, larger step", |cx, press| {
            change(cx, press, To::Up(Step::Larger))
        }),
        &["kb:control+pageup+verbatim"],
        &["kb:control+pageup+shift+verbatim"],
    ),
    command(
        Script::Decrease,
        ("decrease synth setting", |cx, press| {
            change(cx, press, To::Down(Step::Normal))
        }),
        &["kb:control+downarrow+verbatim"],
        &["kb:control+downarrow+shift+verbatim"],
    ),
    command(
        Script::DecreaseLarge,
        ("decrease synth setting, larger step", |cx, press| {
            change(cx, press, To::Down(Step::Larger))
        }),
        &["kb:control+pagedown+verbatim"],
        &["kb:control+pagedown+shift+verbatim"],
    ),
    command(
        Script::Next,
        ("next synth setting", |cx, _press| {
            turn(cx, |at, count| (at + 1) % count)
        }),
        &["kb:control+rightarrow+verbatim"],
        &["kb:control+rightarrow+shift+verbatim"],
    ),
    command(
        Script::Previous,
        ("previous synth setting", |cx, _press| {
            turn(cx, |at, count| (at + count - 1) % count)
        }),
        &["kb:control+leftarrow+verbatim"],
        &["kb:control+leftarrow+shift+verbatim"],
    ),
];

/// The ring's record: which setting it is at, one of those the synthesizer that
/// runs has, if it has any.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct SynthSettingsRing {
    at: SettingId,
    _not_send: NotSend,
}

impl Default for SynthSettingsRing {
    fn default() -> Self {
        Self {
            at: rate(),
            _not_send: NotSend::default(),
        }
    }
}

fn rate() -> SettingId {
    SettingId::new("rate")
}

impl SynthSettingsRing {
    /// The synthesizer that runs has `settings` from now on. The ring stays at its
    /// setting, or goes to the start where that is none of them: the rate, or else
    /// the first (`updateSupportedSettings`, `synthSettingsRing.py` 197 to 242;
    /// `_get_initialSettingsRingSetting`, `synthDriverHandler.py` 417 to 430). It
    /// does not go back once a later synthesizer has the setting it left.
    ///
    /// NVDA says the new place where a script made the change. None of Verbatim's
    /// does: the ring's change only the setting it is at, and no answer to a
    /// change says that this one is gone.
    pub(crate) fn runs_with(&mut self, settings: &[Setting]) {
        if self.place(settings).is_none() {
            let has = |id: &SettingId| settings.iter().any(|setting| setting.which() == id);
            let first = settings.first().map(|setting| setting.which().clone());
            let start = Some(rate()).filter(has).or(first);
            self.at = start.unwrap_or_else(rate);
        }
    }

    /// Its place among `settings`, those of the synthesizer that runs; none where
    /// there are none.
    fn place(&self, settings: &[Setting]) -> Option<usize> {
        let mut settings = settings.iter();
        settings.position(|setting| *setting.which() == self.at)
    }
}

/// The setting the ring is at, as last asked.
fn at(cx: &Cx) -> At {
    cx.read(|core| {
        let Some(settings) = core.ring_settings() else {
            return At::Loading;
        };
        let place = core.features.synth_settings_ring.place(&settings);
        let at = place.and_then(|place| settings.into_iter().nth(place));
        at.map_or(At::NoSettings, At::Setting)
    })
}

/// Where the ring is.
#[derive(Debug)]
enum At {
    /// No synthesizer runs yet. A command says and does nothing then; NVDA's
    /// waits for the load (`docs/parity/speech-audio.md`).
    Loading,
    /// The one that runs has no settings.
    NoSettings,
    Setting(Setting),
}

/// How a command changes the setting.
#[derive(Clone, Copy, Debug)]
enum To {
    First,
    Last,
    Up(Step),
    Down(Step),
}

#[derive(Clone, Copy, Debug)]
enum Step {
    Normal,
    /// Twice a number's large step, or 20 places of a list.
    Larger,
}

impl To {
    /// `setting` where the command takes it: `SynthSetting`'s methods
    /// (`synthSettingsRing.py` 28 to 61). A list moves by places, 1 or twice
    /// 10 (24 and 25), and a switch is a list of off and on.
    fn takes(self, mut setting: Setting) -> Setting {
        match &mut setting {
            Setting::Number {
                min,
                max,
                normal_step,
                large_step,
                value,
                ..
            } => {
                let by = |size| match size {
                    Step::Normal => *normal_step,
                    Step::Larger => large_step.saturating_mul(2),
                };
                *value = match self {
                    Self::First => *min,
                    Self::Last => *max,
                    Self::Up(size) => value.saturating_add(by(size)).min(*max),
                    Self::Down(size) => value.saturating_sub(by(size)).max(*min),
                };
            }
            Setting::Choice { options, at, .. } => {
                let last = options.len().saturating_sub(1);
                let by = |size| match size {
                    Step::Normal => 1,
                    Step::Larger => 20,
                };
                *at = match self {
                    Self::First => 0,
                    Self::Last => last,
                    Self::Up(size) => at.saturating_add(by(size)).min(last),
                    Self::Down(size) => at.saturating_sub(by(size)),
                };
            }
            Setting::Toggle { on, .. } => {
                *on = match self {
                    Self::First | Self::Down(_) => false,
                    Self::Last | Self::Up(_) => true,
                };
            }
        }
        setting
    }
}

/// Changes the setting the ring is at, and says it. One already at the
/// end of its range is asked for and said again.
fn change(mut cx: Cx, press: Pressed, to: To) -> Running {
    Box::pin(async move {
        let changed = match at(&cx) {
            At::Setting(setting) => At::Setting(to.takes(setting)),
            unchanged @ (At::Loading | At::NoSettings) => unchanged,
        };
        if let At::Setting(setting) = &changed {
            cx.ask_speech_setting(setting.which(), &setting.value(), &press);
        }
        say(&mut cx, &changed);
        Ok(())
    })
}

/// Goes to the setting at the place `to` gives for the ring's own and how many
/// there are, and says it.
fn turn(mut cx: Cx, to: fn(usize, usize) -> usize) -> Running {
    Box::pin(async move {
        cx.change(move |core| {
            let settings = core.ring_settings().unwrap_or_default();
            let ring = &mut core.features.synth_settings_ring;
            let to = |at| to(at, settings.len());
            if let Some(setting) = ring.place(&settings).and_then(|at| settings.get(to(at))) {
                ring.at = setting.which().clone();
            }
        });
        let at = at(&cx);
        say(&mut cx, &at);
        Ok(())
    })
}

/// Says a setting with its value, or that there is none.
fn say(cx: &mut Cx, at: &At) {
    cx.say(vec![match at {
        At::Loading => return,
        At::NoSettings => Span::message(Message::NoSettings),
        At::Setting(setting) => Span::phrase(Phrase::SynthSetting {
            id: setting.which().clone(),
            value: setting.shown(),
        }),
    }]);
}
