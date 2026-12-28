//! How many children a tree view's item holds.

use super::{ObjectSays, OfObject};
use crate::platform::{Apis, Call, CallError, GoneBy, Windows as _};
use crate::values::Msaa;
use verbatim_model::property::props;
use verbatim_windows_calls::api::msaa::IntegerMessage;

/// Counted by the control's messages from the item's first child (`TVGN_CHILD`)
/// through each next sibling (`TVGN_NEXT`), as
/// `NVDAObjects/IAccessible/sysTreeView32.py` `_get_childCount`; absent for any
/// other object.
impl OfObject for props::ChildCount {
    const SAYS: ObjectSays = ObjectSays {
        calls_the_object: false,
        can_miss: true,
    };

    fn read<P: Apis>(from: &mut Msaa<'_, P>) -> Call<Option<u32>> {
        const NEXT: u64 = 1;
        const CHILD: u64 = 4;
        let Some(facts) = from.platform.window(from.window)? else {
            return Err(CallError::Gone(GoneBy::Check));
        };
        // NVDA asks by the child id of the event.
        if !facts
            .class
            .name()
            .is_some_and(verbatim_window_classes::is_tree_view)
            || from.child_id()? <= 0
        {
            return Ok(None);
        }
        let Some(item) = from.tree_item()? else {
            return Ok(None);
        };
        let mut next =
            from.platform
                .message(from.window, IntegerMessage::TreeViewNextItem, CHILD, item)?;
        let mut count: u32 = 0;
        while next != 0 {
            count = count.saturating_add(1);
            next =
                from.platform
                    .message(from.window, IntegerMessage::TreeViewNextItem, NEXT, next)?;
        }
        Ok(Some(count))
    }
}

#[cfg(test)]
mod tests;
