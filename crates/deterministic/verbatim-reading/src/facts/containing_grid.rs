//! The grid a cell is in, which tells which table it is.

use super::{OfElement, Reads};
use crate::platform::{Apis, Call};
use crate::values::{Uia, alone, uia};
use verbatim_model::objects::RuntimeId;
use verbatim_model::property::props;

/// The runtime id of the grid the element is a cell of, none for one that
/// is no cell. NVDA catches no failure of it
/// (`NVDAObjects/UIA/__init__.py` 2322 to 2334), and fills the grid's cache
/// first, for an object it makes of it; the id needs none.
impl OfElement for props::ContainingGrid {
    const READS: Reads = Reads {
        ids: &[uia::CONTAINING_GRID],
        also: &[],
    };

    fn read<P: Apis>(from: &mut Uia<'_, P>) -> Call<Option<RuntimeId>> {
        let named = from
            .platform
            .cached_elements(from.element, uia::CONTAINING_GRID);
        let Some(grid) = alone(named)?.and_then(|named| named.into_iter().next()) else {
            return Ok(None);
        };
        alone(from.platform.runtime_id(&grid)).map(|id| Some(id.into()))
    }
}

#[cfg(test)]
mod tests;
