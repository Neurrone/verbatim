//! How many items are selected in what manages an item's selection.

use super::{OfElement, Reads};
use crate::platform::{Apis, Call, Value};
use crate::values::{Told, Uia, alone, uia};
use verbatim_model::property::props;

/// How many items are selected in the element's selection container, by one call
/// on it; none for an element that names none, or whose container has no such
/// count (`NVDAObjects/UIA/__init__.py` 1718 to 1745). A program would take as
/// many: one to fill the element's cache, and itself (Claude, 2026-12-25).
impl OfElement for props::SelectedInContainer {
    const READS: Reads = Reads {
        ids: &[uia::SELECTION_CONTAINER],
        also: &[],
    };

    fn read<P: Apis>(from: &mut Uia<'_, P>) -> Call<Option<u32>> {
        let named = from
            .platform
            .cached_elements(from.element, uia::SELECTION_CONTAINER);
        let Some(container) = alone(named)?.and_then(|named| named.into_iter().next()) else {
            return Ok(None);
        };
        let container = alone(from.platform.refresh(&container, &[uia::SELECTED_COUNT]))?;
        let mut read = Uia {
            platform: &mut *from.platform,
            element: &container,
            window: from.window,
            told: Told::none(),
            headers: from.headers,
            selectable: None,
        };
        let count = read.cached().ask(uia::SELECTED_COUNT).or_fail()?;
        Ok(if let Value::I4(count) = count {
            u32::try_from(count).ok()
        } else {
            None
        })
    }
}

#[cfg(test)]
mod tests;
