//! An item of a Win32 tree view: NVDA's `TreeViewItem`
//! (`NVDAObjects/IAccessible/sysTreeView32.py` 46 to 226).

use verbatim_model::peer::property_set;
use verbatim_model::peer::props;
use verbatim_model::peer::step::Read;
use verbatim_model::{Phrase, Role, State};

use super::announcement::Presented;
use crate::machinery::cx::Cx;
use crate::machinery::events::{Ended, Verdict};
use crate::machinery::failure::OrEmpty as _;
use crate::machinery::speech::Span;
use crate::machinery::what::{On, StateChange};

property_set! {
    /// How many children an item holds.
    pub struct ChildCount, ChildCountFields { child_count: props::ChildCount }
}

/// `_get_role` and `_get_value`, 47 to 48 and 84 to 85: an item is a tree
/// view item, with no value, whatever MSAA says.
// TODO(port): its check states, by `TVM_GETITEMSTATE` (66 to 82).
// TODO(port): `_get_positionInfo`, its level and place among its siblings
// (`NVDAObjects/IAccessible/sysTreeView32.py` 189 onwards;
// `docs/parity/focus-announcement.md`, "The place and level of an MSAA item").
pub fn present(presented: &mut Presented) {
    presented.set_role(Some(Role::TreeItem));
    presented.set_value(None);
}

/// `event_stateChange`, 216 to 226, written after the default: when the
/// focused item has just expanded, say how many items it holds. `gained` is
/// against what was said before this event, as NVDA tests its cache before
/// calling the default.
///
/// # Errors
///
/// The count's read failing.
pub async fn say_item_count(cx: &mut Cx, on: &On, change: &StateChange) -> Result<Verdict, Ended> {
    let On::Focus(item) = on else {
        return Ok(Verdict::Pass);
    };
    if !change.gained().contains(State::Expanded) {
        return Ok(Verdict::Pass);
    }
    // A focus its program does not report focused has no node to ask.
    let Some(node) = item.node() else {
        return Ok(Verdict::Pass);
    };
    let mut plan = node.plan();
    let read = plan.about(Read::<ChildCount>::of);
    let counted = cx.ask_focus(plan).await?.get(read)?;
    // The reader counts only a `SysTreeView32` item's children.
    if let Some(count) = counted.child_count().or_empty() {
        cx.say(vec![Span::phrase(Phrase::Items(*count))]);
    }
    Ok(Verdict::Pass)
}
