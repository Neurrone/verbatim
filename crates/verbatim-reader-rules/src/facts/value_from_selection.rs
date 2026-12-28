//! Whether an object's value is its first selected item's name.

use super::role::ROLE;
use super::{OfCache, Reads};
use crate::platform::{Call, CallbackApis};
use crate::values::{Cached, text_of, uia};
use verbatim_model::Role;
use verbatim_model::property::props;
use verbatim_windows_calls::api::Witnessed;

/// A combo box's control type with no `Value` pattern, or a list whose class name
/// holds `LoopingSelector`.
impl OfCache for props::ValueFromSelection {
    const READS: Reads = Reads {
        ids: &[
            uia::CONTROL_TYPE,
            uia::CLASS_NAME,
            uia::IS_VALUE_PATTERN_AVAILABLE,
        ],
        also: ROLE,
    };

    fn read<A: CallbackApis + Witnessed>(from: &mut Cached<'_, A>) -> Call<Option<bool>> {
        let class = text_of(from.ask(uia::CLASS_NAME).or_fail()?);
        let looping = class.contains("LoopingSelector");
        let role = from.role()?;
        Ok(Some(
            (role == Role::ComboBox || (role == Role::List && looping))
                && from.lacks_value_pattern()?,
        ))
    }
}

#[cfg(test)]
mod tests;
