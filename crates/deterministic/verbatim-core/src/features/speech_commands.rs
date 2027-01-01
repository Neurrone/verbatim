// A part of NonVisual Desktop Access (NVDA)
// This file is covered by the GNU General Public License.
// See the file COPYING for more details.
// Copyright (C) 2006-2026 NV Access Limited, Peter Vágner, Aleksey Sadovoy, Rui Batista, Joseph Lee,
// Leonard de Ruijter, Derek Riemer, Babbage B.V., Davy Kager, Ethan Holliger, Łukasz Golonka, Accessolutions,
// Julien Cochuyt, Jakub Lukowicz, Bill Dengler, Cyrille Bougot, Rob Meredith, Luke Davis,
// Burman's Computer and Education Ltd, Cary-rowen.

//! The commands that change how Core has text said, from the speech category of
//! NVDA's `globalCommands.py`.

use verbatim_input::KeyUse;
use verbatim_model::Message;
#[cfg(test)]
use verbatim_settings::nvda::{Against, Nvda};

use super::CommandName;
use crate::core::Core;
use crate::machinery::commands_and_events::commands::{Command, Flags, Pressed, Scope};
use crate::machinery::commands_and_events::speech::Span;
use crate::machinery::cx::Cx;
use crate::machinery::jobs::queue::Running;
use crate::machinery::settings_apps_and_rules::settings::DelayedCharacterDescriptions;

/// The scripts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Script {
    /// `script_toggleDelayedCharacterDescriptions`.
    ToggleDelayedCharacterDescriptions,
}

#[cfg(test)]
impl Script {
    /// NVDA's keys it is checked against.
    pub(crate) const fn nvda(self) -> Against {
        Against::Nvda(Nvda::same(match self {
            Self::ToggleDelayedCharacterDescriptions => {
                "GlobalCommands.script_toggleDelayedCharacterDescriptions"
            }
        }))
    }
}

/// The commands. The one there is has no key, as in NVDA.
pub const COMMANDS: &[Command] = &[Command::new(
    CommandName::Speech(Script::ToggleDelayedCharacterDescriptions),
    Scope::Global("toggle delayed character descriptions", toggle_descriptions),
    (&[], KeyUse::Swallowed),
    Flags::DEFAULT,
)];

/// `script_toggleDelayedCharacterDescriptions` (`globalCommands.py` 1363 to
/// 1377).
fn toggle_descriptions(mut cx: Cx, press: Pressed) -> Running {
    Box::pin(async move {
        let on = !cx.read(Core::setting::<DelayedCharacterDescriptions>);
        cx.set_setting::<DelayedCharacterDescriptions>(on, &press);
        cx.say([Span::message(if on {
            Message::DelayedCharacterDescriptionsOn
        } else {
            Message::DelayedCharacterDescriptionsOff
        })]);
        Ok(())
    })
}
