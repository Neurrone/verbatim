//! Whether something inside an object has the keyboard focus.

use super::{ObjectSays, OfObject};
use crate::platform::{Apis, Call};
use crate::values::Msaa;
use verbatim_model::objects::CHILDID_SELF;
use verbatim_model::property::props;

/// Whether `accFocus` names something but the object itself; false for a simple
/// child, which holds nothing, with no call.
impl OfObject for props::FocusInside {
    const SAYS: ObjectSays = ObjectSays {
        calls_the_object: true,
        can_miss: false,
    };

    fn read<P: Apis>(from: &mut Msaa<'_, P>) -> Call<Option<bool>> {
        let whole = from.platform.object_ids(from.object)?.held_child == CHILDID_SELF;
        Ok(Some(
            whole && from.platform.object_focus_inside(from.object)?,
        ))
    }
}

#[cfg(test)]
mod tests;
