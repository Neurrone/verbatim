//! Whether an element's suggestions are open.

use super::{OfElement, Reads};
use crate::platform::{Apis, Call};
use crate::values::{Uia, alone, uia};
use verbatim_model::property::props;

/// Whether its controller-for relation names any element. Which controls tell of their
/// suggestions is Core's to say, by their behaviours.
impl OfElement for props::Suggestions {
    const READS: Reads = Reads {
        ids: &[uia::CONTROLLER_FOR],
        also: &[],
    };

    fn read<P: Apis>(from: &mut Uia<'_, P>) -> Call<Option<bool>> {
        // Its cache holds them, and none is read.
        let open = (from.platform).cached_elements(from.element, uia::CONTROLLER_FOR);
        Ok(Some(alone(open)?.is_some_and(|open| !open.is_empty())))
    }
}

#[cfg(test)]
mod tests;
