//! The default handlers: NVDA's `NVDAObject` event handlers
//! (`NVDAObjects/__init__.py` 1238 to 1424), each an ordinary entry of its
//! kind's list that answers `Pass`, as NVDA's code after a `super()` call
//! always runs once that call returns. Only `gain_focus` can fail, when the
//! read of its focus's text has no answer; each other answers `Ok`, and its
//! `Result` is the shape of a list's handler.

use verbatim_model::Role;

use super::presentation::presentable;
use super::{Reason, Said, speak, speak_focus};
use crate::machinery::cx::Cx;
use crate::machinery::events::{Ended, Verdict};
use crate::machinery::what::{
    DescriptionChange, Entered, Gained, NameChange, On, StateChange, ValueChange,
};

/// `event_gainFocus` and `reportFocus`, 1365 to 1370 and 1204 to 1206.
///
/// # Errors
///
/// [`speak_focus`]'s.
pub async fn gain_focus(cx: &mut Cx, on: &On, focus: &Gained) -> Result<Verdict, Ended> {
    speak_focus(cx, on, focus).await?;
    Ok(Verdict::Pass)
}

/// `event_focusEntered`, 1358 to 1363: a menu bar, popup menu or menu item
/// entered cuts speech and says nothing; any other ancestor is said when
/// it is presentable, for the reason of a focus entered.
#[expect(clippy::missing_errors_doc, reason = "it never fails")]
pub async fn focus_entered(cx: &mut Cx, on: &On, ancestor: &Entered) -> Result<Verdict, Ended> {
    let presented = ancestor.presented();
    if matches!(
        presented.role(),
        Some(Role::MenuBar | Role::Menu | Role::MenuItem)
    ) {
        cx.stop_all_speech();
        return Ok(Verdict::Pass);
    }
    if presentable(presented, ancestor.shape()) {
        speak(cx, on, presented, Reason::FocusEntered, Said::Object);
    }
    Ok(Verdict::Pass)
}

/// Whether `on` is the focus or one of its ancestors, NVDA's
/// `self is api.getFocusObject()` and `api.getFocusAncestors()`.
const fn in_focus(on: &On) -> bool {
    matches!(on, On::Focus(_) | On::Ancestor(_))
}

/// `event_stateChange`, 1341 to 1356: the states changed of the focus or an
/// ancestor.
#[expect(clippy::missing_errors_doc, reason = "it never fails")]
pub async fn state_change(cx: &mut Cx, on: &On, change: &StateChange) -> Result<Verdict, Ended> {
    if in_focus(on) {
        speak(cx, on, change.presented(), Reason::Change, Said::States);
    }
    Ok(Verdict::Pass)
}

/// `event_valueChange`, 1403 to 1407: the focus's new value.
#[expect(clippy::missing_errors_doc, reason = "it never fails")]
pub async fn value_change(cx: &mut Cx, on: &On, change: &ValueChange) -> Result<Verdict, Ended> {
    if matches!(on, On::Focus(_)) {
        speak(cx, on, change.presented(), Reason::Change, Said::Value);
    }
    Ok(Verdict::Pass)
}

/// `event_nameChange`, 1409 to 1413: the focus's new name.
#[expect(clippy::missing_errors_doc, reason = "it never fails")]
pub async fn name_change(cx: &mut Cx, on: &On, change: &NameChange) -> Result<Verdict, Ended> {
    if matches!(on, On::Focus(_)) {
        speak(cx, on, change.presented(), Reason::Change, Said::Name);
    }
    Ok(Verdict::Pass)
}

/// `event_descriptionChange`, 1415 to 1419: the focus's new description.
#[expect(clippy::missing_errors_doc, reason = "it never fails")]
pub async fn description_change(
    cx: &mut Cx,
    on: &On,
    change: &DescriptionChange,
) -> Result<Verdict, Ended> {
    if matches!(on, On::Focus(_)) {
        speak(
            cx,
            on,
            change.presented(),
            Reason::Change,
            Said::Description,
        );
    }
    Ok(Verdict::Pass)
}
