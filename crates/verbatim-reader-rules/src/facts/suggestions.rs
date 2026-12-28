//! Whether a text field's suggestions are open.

use super::{OfElement, Reads};
use crate::platform::{Apis, Call};
use crate::values::{Uia, alone, text_of, uia};
use verbatim_model::property::props;

/// Absent unless the text pattern is available or the automation id is
/// `SearchTextBox` or `TextBox`; then whether the controller-for relation names any
/// element.
impl OfElement for props::Suggestions {
    const READS: Reads = Reads {
        ids: &[uia::HAS_TEXT, uia::AUTOMATION_ID, uia::CONTROLLER_FOR],
        also: &[],
    };

    fn read<P: Apis>(from: &mut Uia<'_, P>) -> Call<Option<bool>> {
        // One that failed is empty (1866 to 1871), and leaves whether
        // it has a text to say, and that leaves the id.
        let mut cached = from.cached();
        let id = text_of(cached.ask(uia::AUTOMATION_ID).or_unset()?);
        let field = cached.set_or_unset(uia::HAS_TEXT)?
            || matches!(id.as_str(), "SearchTextBox" | "TextBox");
        if !field {
            return Ok(None);
        }
        // Its cache holds them, and none is read.
        let open = (from.platform).cached_elements(from.element, uia::CONTROLLER_FOR);
        Ok(Some(alone(open)?.is_some_and(|open| !open.is_empty())))
    }
}

#[cfg(test)]
mod tests;
