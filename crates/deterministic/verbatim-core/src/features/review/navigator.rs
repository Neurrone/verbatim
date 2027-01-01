// A part of NonVisual Desktop Access (NVDA)
// This file is covered by the GNU General Public License.
// See the file COPYING for more details.
// Copyright (C) 2006-2026 NV Access Limited, Peter Vágner, Aleksey Sadovoy, Rui Batista, Joseph Lee,
// Leonard de Ruijter, Derek Riemer, Babbage B.V., Davy Kager, Ethan Holliger, Łukasz Golonka, Accessolutions,
// Julien Cochuyt, Jakub Lukowicz, Bill Dengler, Cyrille Bougot, Rob Meredith, Luke Davis,
// Burman's Computer and Education Ltd, Cary-rowen.

//! The commands of the navigator object, from the object navigation category of NVDA's
//! `globalCommands.py`.
//!
//! A navigator whose node is kept no more, as once its reader ended, is none to them.
// TODO(port): on the lock screen, where NVDA runs them (`getSafeScripts`,
// `utils/security.py` 71 to 124), with its check of each object (`objectBelowLockScreenAndWindowsIsLocked`).

use verbatim_model::Message;
#[cfg(test)]
use verbatim_settings::nvda::{Against, Nvda};

use crate::core::Core;
use crate::features::CommandName;
use crate::features::announcement::{SpokenAs, speak_object};
use crate::machinery::commands_and_events::commands::{Command, Flags, Pressed, Scope};
use crate::machinery::commands_and_events::speech::Span;
use crate::machinery::cx::Cx;
use crate::machinery::jobs::queue::Running;

/// The scripts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Script {
    /// `script_navigatorObject_current`.
    Current,
    /// `script_navigatorObject_toFocus`.
    ToFocus,
}

#[cfg(test)]
impl Script {
    /// NVDA's keys it is checked against.
    pub(crate) const fn nvda(self) -> Against {
        Against::Nvda(Nvda::same(match self {
            Self::Current => "GlobalCommands.script_navigatorObject_current",
            Self::ToFocus => "GlobalCommands.script_navigatorObject_toFocus",
        }))
    }
}

/// The commands.
pub const COMMANDS: &[Command] = &[
    Command::new(
        CommandName::Navigator(Script::Current),
        Scope::Global("report the navigator object", current),
        &["kb:numpad5+verbatim"],
        Flags::DEFAULT.speaks_on_demand(),
    )
    .by_layout(&[], &["kb:o+shift+verbatim"]),
    Command::new(
        CommandName::Navigator(Script::ToFocus),
        Scope::Global("move the navigator object to the focus", to_focus),
        &["kb:numpadminus+verbatim"],
        Flags::DEFAULT,
    )
    .by_layout(&[], &["kb:backspace+verbatim"]),
];

/// `script_navigatorObject_current` (`globalCommands.py` 1515 to 1575).
// TODO(port): the second press, which spells, and the third, which copies (1534 to 1565).
fn current(mut cx: Cx, _: Pressed) -> Running {
    Box::pin(async move {
        let Some(object) = cx.read(Core::navigator_object) else {
            no_navigator(&mut cx);
            return Ok(());
        };
        speak_object(&mut cx, object, SpokenAs::Query).await
    })
}

/// `script_navigatorObject_toFocus` (`globalCommands.py` 1668 to 1683). The review position
/// is left unset, which a review command reads as the caret's.
fn to_focus(mut cx: Cx, _: Pressed) -> Running {
    Box::pin(async move {
        cx.change(Core::navigate_to_focus);
        let Some(object) = cx.read(Core::navigator_object) else {
            no_navigator(&mut cx);
            return Ok(());
        };
        cx.say([Span::message(Message::MoveToFocus)]);
        speak_object(&mut cx, object, SpokenAs::Focus).await
    })
}

/// What each command says with no navigator object.
fn no_navigator(cx: &mut Cx) {
    cx.say([Span::message(Message::NoNavigatorObject)]);
}
