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

use verbatim_model::{Earcon, Message};
use verbatim_protocol::peer::walk::StepMove;
#[cfg(test)]
use verbatim_settings::nvda::{Against, Nvda};

use crate::core::Core;
use crate::features::CommandName;
use crate::features::announcement::{SpokenAs, speak_object, speak_seen};
use crate::machinery::commands_and_events::commands::{Command, Flags, Pressed, Scope};
use crate::machinery::commands_and_events::speech::Span;
use crate::machinery::cx::Cx;
use crate::machinery::jobs::failure::GaveUp;
use crate::machinery::jobs::queue::Running;
use crate::machinery::navigator::{Moved, moved};
use crate::machinery::settings_apps_and_rules::settings::{FollowFocus, SimpleReviewMode};

/// The scripts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Script {
    /// `script_toggleSimpleReviewMode`.
    ToggleSimpleReviewMode,
    /// `script_toggleFocusMovesNavigatorObject`.
    ToggleFocusMovesNavigator,
    /// `script_navigatorObject_current`.
    Current,
    /// `script_navigatorObject_toFocus`.
    ToFocus,
    /// `script_navigatorObject_parent`.
    Parent,
    /// `script_navigatorObject_next`.
    Next,
    /// `script_navigatorObject_previous`.
    Previous,
    /// `script_navigatorObject_firstChild`.
    FirstChild,
}

#[cfg(test)]
impl Script {
    /// NVDA's keys it is checked against.
    pub(crate) const fn nvda(self) -> Against {
        Against::Nvda(Nvda::same(match self {
            Self::ToggleSimpleReviewMode => "GlobalCommands.script_toggleSimpleReviewMode",
            Self::ToggleFocusMovesNavigator => {
                "GlobalCommands.script_toggleFocusMovesNavigatorObject"
            }
            Self::Current => "GlobalCommands.script_navigatorObject_current",
            Self::ToFocus => "GlobalCommands.script_navigatorObject_toFocus",
            Self::Parent => "GlobalCommands.script_navigatorObject_parent",
            Self::Next => "GlobalCommands.script_navigatorObject_next",
            Self::Previous => "GlobalCommands.script_navigatorObject_previous",
            Self::FirstChild => "GlobalCommands.script_navigatorObject_firstChild",
        }))
    }
}

/// The commands. That of simple review has no key, as in NVDA.
pub const COMMANDS: &[Command] = &[
    Command::new(
        CommandName::Navigator(Script::ToggleSimpleReviewMode),
        Scope::Global("toggle simple review mode", toggle_simple_review_mode),
        &[],
        Flags::DEFAULT,
    ),
    Command::new(
        CommandName::Navigator(Script::ToggleFocusMovesNavigator),
        Scope::Global(
            "toggle whether the focus moves the navigator object",
            toggle_focus_moves_navigator,
        ),
        &["kb:7+verbatim"],
        Flags::DEFAULT,
    ),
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
    Command::new(
        CommandName::Navigator(Script::Parent),
        Scope::Global(
            "move the navigator object to the object containing it",
            parent,
        ),
        &["kb:numpad8+verbatim"],
        Flags::DEFAULT,
    )
    .by_layout(&[], &["kb:shift+uparrow+verbatim"]),
    Command::new(
        CommandName::Navigator(Script::Next),
        Scope::Global("move the navigator object to the next object", next),
        &["kb:numpad6+verbatim"],
        Flags::DEFAULT,
    )
    .by_layout(&[], &["kb:rightarrow+shift+verbatim"]),
    Command::new(
        CommandName::Navigator(Script::Previous),
        Scope::Global("move the navigator object to the previous object", previous),
        &["kb:numpad4+verbatim"],
        Flags::DEFAULT,
    )
    .by_layout(&[], &["kb:leftarrow+shift+verbatim"]),
    Command::new(
        CommandName::Navigator(Script::FirstChild),
        Scope::Global(
            "move the navigator object to the first object inside it",
            first_child,
        ),
        &["kb:numpad2+verbatim"],
        Flags::DEFAULT,
    )
    .by_layout(&[], &["kb:downarrow+shift+verbatim"]),
];

/// `script_toggleSimpleReviewMode` (`globalCommands.py` 1488 to 1502).
fn toggle_simple_review_mode(mut cx: Cx, press: Pressed) -> Running {
    Box::pin(async move {
        let on = !cx.read(Core::setting::<SimpleReviewMode>);
        cx.set_setting::<SimpleReviewMode>(on, &press);
        cx.say([Span::message(if on {
            Message::SimpleReviewModeOn
        } else {
            Message::SimpleReviewModeOff
        })]);
        Ok(())
    })
}

/// `script_toggleFocusMovesNavigatorObject` (`globalCommands.py` 3402 to 3418).
fn toggle_focus_moves_navigator(mut cx: Cx, press: Pressed) -> Running {
    Box::pin(async move {
        let on = !cx.read(Core::setting::<FollowFocus>);
        cx.set_setting::<FollowFocus>(on, &press);
        cx.say([Span::message(if on {
            Message::FocusMovesNavigatorOn
        } else {
            Message::FocusMovesNavigatorOff
        })]);
        Ok(())
    })
}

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

/// `script_navigatorObject_parent` (`globalCommands.py` 1738 to 1761).
fn parent(cx: Cx, _: Pressed) -> Running {
    Box::pin(goes(cx, StepMove::Parent, Message::NoContainingObject))
}

/// `script_navigatorObject_next` (`globalCommands.py` 1769 to 1792).
fn next(cx: Cx, _: Pressed) -> Running {
    Box::pin(goes(cx, StepMove::Next, Message::NoNextObject))
}

/// `script_navigatorObject_previous` (`globalCommands.py` 1799 to 1821).
fn previous(cx: Cx, _: Pressed) -> Running {
    Box::pin(goes(cx, StepMove::Previous, Message::NoPreviousObject))
}

/// `script_navigatorObject_firstChild` (`globalCommands.py` 1828 to 1852).
fn first_child(cx: Cx, _: Pressed) -> Running {
    Box::pin(goes(cx, StepMove::FirstChild, Message::NoObjectsInside))
}

/// The navigator goes by `step` and says the object there as a focus, or `edge` where
/// there is none. A program that does not respond is indicated in place of either.
async fn goes(mut cx: Cx, step: StepMove, edge: Message) -> Result<(), GaveUp> {
    let Some(from) = cx.read(Core::navigator_object) else {
        no_navigator(&mut cx);
        return Ok(());
    };
    match moved(&mut cx, from, step).await? {
        Moved::To(object, seen) => speak_seen(&mut cx, object, SpokenAs::Focus, *seen).await,
        Moved::Edge => {
            cx.say([Span::message(edge)]);
            Ok(())
        }
        Moved::NotResponding => {
            cx.indicate(Earcon::AppNotResponding);
            Ok(())
        }
    }
}

/// What each command says with no navigator object.
fn no_navigator(cx: &mut Cx) {
    cx.say([Span::message(Message::NoNavigatorObject)]);
}
