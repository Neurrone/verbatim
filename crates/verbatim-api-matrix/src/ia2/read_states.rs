//! `read States` through `IAccessible2`: one read of the property per outcome of its
//! own, over mockapp's fixture.

use verbatim_model::State;
use verbatim_model::property::PropertyId;

use super::{ENTRY, ITEM, Told, reads};
use crate::common::states;

/// Required, an invalid entry and of several lines, beside what MSAA says of it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let more = [
        State::Focusable,
        State::Required,
        State::InvalidEntry,
        State::Multiline,
    ];
    reads(
        ENTRY,
        PropertyId::States,
        states(&more),
        Told::Gives(states(&[State::Focusable])),
    );
}

/// An object with no state in either, whose set is empty.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    reads(
        ITEM,
        PropertyId::States,
        states(&[]),
        Told::Gives(states(&[])),
    );
}
