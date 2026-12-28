//! UI Automation's number for an element.

use super::{OfElement, Reads};
use crate::platform::{Apis, Call};
use crate::values::{Uia, answered};
use verbatim_model::objects::RuntimeId;
use verbatim_model::property::props;

/// The element's runtime id, read by `GetRuntimeId`: one that failed,
/// or whose element has gone, is no identity, logged here as taken, and
/// a refusal stops the run.
impl OfElement for props::RuntimeId {
    const READS: Reads = Reads {
        ids: &[],
        also: &[],
    };

    fn read<P: Apis>(from: &mut Uia<'_, P>) -> Call<Option<RuntimeId>> {
        let id = from.platform.runtime_id(from.element);
        Ok(answered(id, "a runtime id read, taken as no identity")?.map(Into::into))
    }
}

#[cfg(test)]
mod tests;
