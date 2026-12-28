//! How many children a generic client has, by which NVDA classes it.

use super::{ObjectSays, OfObject};
use crate::platform::{Apis, Call};
use crate::values::Msaa;
use verbatim_model::property::props;

/// The child count of a generic client, which NVDA classes as content of
/// unknown role when it has none (`ContentGenericClient`,
/// `NVDAObjects/IAccessible/__init__.py` 760 to 777): read only of a client
/// object whose MSAA role is client, its role read first, and none of any
/// other, so no other object pays the call.
impl OfObject for props::ClientChildCount {
    const SAYS: ObjectSays = ObjectSays {
        calls_the_object: true,
        can_miss: true,
    };

    fn read<P: Apis>(from: &mut Msaa<'_, P>) -> Call<Option<u32>> {
        /// `ROLE_SYSTEM_CLIENT`.
        const ROLE_CLIENT: i32 = 10;
        // The role first: a read of the focus has read it already.
        if from.role_field()? != Some(ROLE_CLIENT) || !from.is_client()? {
            return Ok(None);
        }
        let count = from.platform.object_child_count(from.object)?;
        // NVDA's `max(accChildCount, 0)` (1191).
        Ok(Some(count.max(0).unsigned_abs()))
    }
}

#[cfg(test)]
mod tests;
