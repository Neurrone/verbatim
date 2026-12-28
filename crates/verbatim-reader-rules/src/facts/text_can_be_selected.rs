//! Whether the text of a control can be selected, by which NVDA gives it the caret
//! keys.

use super::role::ROLE;
use super::{OfElement, Reads};
use crate::platform::{Apis, Call};
use crate::values::{Uia, uia};
use verbatim_model::property::props;

/// Whether its text can be selected (`NVDAObjects/UIA/__init__.py` 1481 to
/// 1484), none for one with no text pattern or whose role makes its text
/// navigable, which NVDA does not ask. NVDA catches no failure of it.
impl OfElement for props::TextCanBeSelected {
    const READS: Reads = Reads {
        ids: &[uia::HAS_TEXT],
        also: ROLE,
    };

    fn read<P: Apis>(from: &mut Uia<'_, P>) -> Call<Option<bool>> {
        let mut cached = from.cached();
        if !cached.set_or_unset(uia::HAS_TEXT)? || cached.role()?.has_navigable_text() {
            return Ok(None);
        }
        if let Some(read) = from.selectable {
            return read;
        }
        let read = from.platform.text_can_be_selected(from.element);
        from.selectable = Some(read);
        read
    }
}

#[cfg(test)]
mod tests;
