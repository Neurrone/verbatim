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
    DescriptionChange, Entered, Gained, NameChange, On, Selection, SelectionAdd, SelectionRemove,
    SelectionWithin, StateChange, ValueChange,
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

/// A change of a selection, handled as a change of states: the direct call
/// `self.event_stateChange()` of each selection kind's handler. One not of the
/// focus or of an ancestor makes no read, since nothing of it is said.
async fn as_state_change(cx: &mut Cx, on: &On) -> Result<Verdict, Ended> {
    if in_focus(on) {
        cx.run_control_handlers::<StateChange>(on).await?;
    }
    Ok(Verdict::Pass)
}

/// `event_selection`, 1308 to 1339.
///
/// # Errors
///
/// The change of states', as for each of the three below.
// TODO(port): the item selected in a list the focus controls (1314 to 1338),
// with `controllerFor`.
pub async fn selection(cx: &mut Cx, on: &On, _: &Selection) -> Result<Verdict, Ended> {
    as_state_change(cx, on).await
}

/// `event_selectionAdd` (`NVDAObjects/IAccessible/__init__.py` 2086 to 2087).
#[expect(clippy::missing_errors_doc, reason = "as `selection`")]
pub async fn selection_add(cx: &mut Cx, on: &On, _: &SelectionAdd) -> Result<Verdict, Ended> {
    as_state_change(cx, on).await
}

/// `event_selectionRemove` (2089 to 2090).
#[expect(clippy::missing_errors_doc, reason = "as `selection`")]
pub async fn selection_remove(cx: &mut Cx, on: &On, _: &SelectionRemove) -> Result<Verdict, Ended> {
    as_state_change(cx, on).await
}

/// `event_selectionWithIn` (2092 to 2093).
#[expect(clippy::missing_errors_doc, reason = "as `selection`")]
pub async fn selection_within(cx: &mut Cx, on: &On, _: &SelectionWithin) -> Result<Verdict, Ended> {
    as_state_change(cx, on).await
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
