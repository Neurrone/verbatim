//! `read Level` through `IAccessible2`: one read of the property per outcome of its
//! own, over mockapp's fixture.

use verbatim_model::property::PropertyId;

use super::{ENTRY, HEADING, ITEM, reads};
use crate::common::count;

/// The level of its group's numbers, and where they have none that of its
/// attributes.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    reads(HEADING, PropertyId::Level, count(2));
    reads(ITEM, PropertyId::Level, count(4));
}

/// An object with neither has no level.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    reads(ENTRY, PropertyId::Level, None);
}
