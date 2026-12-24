//! `read PositionInSet` through `IAccessible2`: one read of the property per outcome of its
//! own, over mockapp's fixture.

use verbatim_model::property::PropertyId;

use super::{ENTRY, ITEM, Told, reads};
use crate::common::count;

/// The second of its group.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    reads(ITEM, PropertyId::PositionInSet, count(2), Told::Gives(None));
}

/// An object that says none of its group's numbers is valid has no place.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    reads(ENTRY, PropertyId::PositionInSet, None, Told::Gives(None));
}
