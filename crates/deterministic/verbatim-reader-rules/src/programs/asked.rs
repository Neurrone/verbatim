//! What the readers' programs ask, for the API matrix.

use verbatim_model::FormatSet;
use verbatim_windows_calls::api::uia::{UiaAttributeId, UiaPropertyId};

use crate::execute::attributes;
use crate::facts::header_text;

/// The attributes that a program is asked of each run of a text whose `formats` are
/// read, for the API matrix's counts of what a program executes.
#[must_use]
pub fn attributes_of(formats: FormatSet) -> Vec<UiaAttributeId> {
    attributes::ids(formats)
}

/// What a program caches of each header of a cell, for the same.
#[must_use]
pub fn header_cache() -> Vec<UiaPropertyId> {
    header_text::header_cache()
}
