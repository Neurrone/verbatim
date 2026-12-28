//! The keyboard shortcut of a list, by which an entered one is said.

use super::role::ROLE;
use super::{ObjectSays, OfCache, OfObject, Reads};
use crate::platform::{Apis, Call, CallbackApis, Field};
use crate::values::{Cached, Msaa, uia};
use verbatim_model::Role;
use verbatim_model::property::props;
use verbatim_windows_calls::api::Witnessed;

impl OfCache for props::ListShortcut {
    const READS: Reads = Reads {
        ids: &[uia::ACCESS_KEY, uia::ACCELERATOR_KEY, uia::CONTROL_TYPE],
        also: ROLE,
    };

    fn read<A: CallbackApis + Witnessed>(from: &mut Cached<'_, A>) -> Call<Option<String>> {
        // An entered list's shortcut alone is said (`speech/speech.py`
        // 969 to 976), so no other role's is read.
        if from.role()? != Role::List {
            return Ok(None);
        }
        from.shortcut(uia::ACCESS_KEY, Some(uia::ACCELERATOR_KEY))
            .map(Some)
    }
}

impl OfObject for props::ListShortcut {
    const SAYS: ObjectSays = ObjectSays {
        calls_the_object: true,
        can_miss: true,
    };

    fn read<P: Apis>(from: &mut Msaa<'_, P>) -> Call<Option<String>> {
        // An entered list's shortcut alone is said (`speech/speech.py`
        // 969 to 976), so no other role's is read.
        if from.role()? != Role::List {
            return Ok(None);
        }
        from.text(Field::Shortcut)
    }
}

#[cfg(test)]
mod tests;
