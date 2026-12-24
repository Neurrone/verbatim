//! `read Role` through `IAccessible2`: one read of the property per outcome of its
//! own, over mockapp's fixture.

use verbatim_model::Role;
use verbatim_model::property::PropertyId;

use super::{ENTRY, HEADING, Told, reads};
use crate::common::role;

/// A heading, which MSAA has no role for: its object is a grouping there.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    reads(
        HEADING,
        PropertyId::Role,
        role(Role::Heading),
        Told::Gives(role(Role::Group)),
    );
}

/// An object whose `IAccessible2` names no role has the one MSAA gives it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let edit = role(Role::EditableText);
    reads(ENTRY, PropertyId::Role, edit.clone(), Told::Gives(edit));
}
