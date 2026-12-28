//! `read Role` through `IAccessible2`: one read of the property per outcome of its
//! own, over mockapp's fixture.

use verbatim_model::Role;
use verbatim_model::property::PropertyId;

use super::{ENTRY, HEADING, reads};
use crate::common::role;

/// A heading, which MSAA has no role for.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    reads(HEADING, PropertyId::Role, role(Role::Heading));
}

/// An object whose `IAccessible2` names no role has the one MSAA gives it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    reads(ENTRY, PropertyId::Role, role(Role::EditableText));
}
