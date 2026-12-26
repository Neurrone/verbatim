//! An item of a Win32 list view: NVDA's `ListItemWithoutColumnSupport`
//! (`NVDAObjects/IAccessible/sysListView32.py` 389 to 470).

use verbatim_model::State;

use crate::machinery::cx::Cx;
use crate::machinery::events::{Because, Ended, Verdict};
use crate::machinery::what::{On, StateChange};
use crate::objects::behaviours::Is;

/// `event_stateChange`, 468 to 470: a change of the states of an item without
/// the focused state is not said, so that one an arrow leaves does not say
/// "not selected".
#[expect(clippy::missing_errors_doc, reason = "it never fails")]
pub async fn state_change(_cx: &mut Cx, _on: &On, change: &StateChange) -> Result<Verdict, Ended> {
    Ok(if change.presented().states().contains(State::Focused) {
        Verdict::Pass
    } else {
        Verdict::stop(Because::Overridden(Is::ListViewItem))
    })
}
