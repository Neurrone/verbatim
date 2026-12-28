//! The elements an element controls, as a search box its suggestions.

use super::{OfElement, Reads};
use crate::platform::{Apis, Call};
use crate::values::{Uia, alone, uia};
use ::verbatim_log::{self as log};
use verbatim_log::Category;
use verbatim_model::objects::RuntimeId;
use verbatim_model::property::props;

/// The most elements that one element is told to control.
const MOST_CONTROLLED: usize = 16;

/// The runtime id of each element the element controls, none when it names
/// none. One that failed, or has gone, fails the property.
///
/// NVDA uses it to tell whether an item just selected is inside something the
/// focus controls, and tries each element named until one holds it
/// (`NVDAObjects/__init__.py` 1314 to 1326), so any of them may matter. A
/// field names the one or two parts of its suggestions, and each id is a
/// call at every focus: past [`MOST_CONTROLLED`] the rest are left out, with
/// a log line, so that no program's list holds up its focus (Claude,
/// 2026-12-25).
impl OfElement for props::ControllerFor {
    const READS: Reads = Reads {
        ids: &[uia::CONTROLLER_FOR],
        also: &[],
    };

    fn read<P: Apis>(from: &mut Uia<'_, P>) -> Call<Option<Vec<RuntimeId>>> {
        let named = from
            .platform
            .cached_elements(from.element, uia::CONTROLLER_FOR);
        let named = alone(named)?.unwrap_or_default();
        if named.len() > MOST_CONTROLLED {
            log::handled!(
                Category::Events,
                named = named.len(),
                read = MOST_CONTROLLED,
                "an element controls more elements than are read; the rest are left out"
            );
        }
        let ids = named
            .iter()
            .take(MOST_CONTROLLED)
            .map(|element| alone(from.platform.runtime_id(element)).map(RuntimeId::from));
        let ids = ids.collect::<Call<Vec<_>>>()?;
        Ok((!ids.is_empty()).then_some(ids))
    }
}

#[cfg(test)]
mod tests;
