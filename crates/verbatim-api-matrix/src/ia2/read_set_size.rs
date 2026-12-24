//! `read SetSize` through `IAccessible2`: one read of the property per outcome of its
//! own, over mockapp's fixture.

use verbatim_model::property::PropertyId;

use super::{HEADING, ITEM, Told, reads};
use crate::common::count;

/// One of three.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    reads(ITEM, PropertyId::SetSize, count(3), Told::Gives(None));
}

/// A size of 0 is none.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    reads(HEADING, PropertyId::SetSize, None, Told::Gives(None));
}
