//! The default handlers: NVDA's `NVDAObject` event handlers
//! (`NVDAObjects/__init__.py` 1238 to 1424), each an ordinary entry of its
//! kind's list that answers `Pass`, as NVDA's code after a `super()` call
//! always runs once that call returns. Only `gain_focus` can fail, when the
//! read of its focus's text has no answer; each other answers `Ok`, and its
//! `Result` is the shape of a list's handler.

use verbatim_model::Role;
use verbatim_model::property::props;

use super::presentation::presentable;
use super::{Reason, Said, speak, speak_focus};
use crate::machinery::commands_and_events::event_data::{
    Carried, ChangeOf, Changing, Entered, Gained, On, Selection, SelectionAdd, SelectionRemove,
    SelectionWithin, StateChange,
};
use crate::machinery::commands_and_events::event_names::ChangedProperty;
use crate::machinery::commands_and_events::events::{Ended, Verdict};
use crate::machinery::cx::Cx;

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
        speak(
            cx,
            on,
            change.presented(),
            Reason::Change,
            Said::Only(ChangedProperty::States),
        );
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

/// A kind of event that tells a change of a selection.
pub trait SelectionKind: Carried {}

impl SelectionKind for Selection {}
impl SelectionKind for SelectionAdd {}
impl SelectionKind for SelectionRemove {}
impl SelectionKind for SelectionWithin {}

/// `event_selection`, 1308 to 1339, and those of the other selection kinds
/// (`NVDAObjects/IAccessible/__init__.py` 2086 to 2093).
///
/// # Errors
///
/// The change of states'.
// TODO(port): the item selected in a list the focus controls (1314 to 1338),
// with `controllerFor`.
pub async fn selection<E: SelectionKind>(cx: &mut Cx, on: &On, _: &E) -> Result<Verdict, Ended> {
    as_state_change(cx, on).await
}

// Each kind's entry goes by its own name in the log.
pub use selection as selection_add;
pub use selection as selection_remove;
pub use selection as selection_within;

/// A property whose new value is all that its change says, where a change of
/// states says those gained and lost.
pub trait SaidAlone: Changing {}

impl SaidAlone for props::Name {}
impl SaidAlone for props::Value {}
impl SaidAlone for props::Description {}

/// `event_valueChange`, `event_nameChange` and `event_descriptionChange`, 1403
/// to 1419: the focus's new value, name or description.
#[expect(clippy::missing_errors_doc, reason = "it never fails")]
pub async fn value_change<P: SaidAlone>(
    cx: &mut Cx,
    on: &On,
    change: &ChangeOf<P>,
) -> Result<Verdict, Ended> {
    if matches!(on, On::Focus(_)) {
        let said = Said::Only(P::CHANGED);
        speak(cx, on, change.presented(), Reason::Change, said);
    }
    Ok(Verdict::Pass)
}

pub use value_change as name_change;
pub use value_change as description_change;
