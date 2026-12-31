//! `step Resume` through UI Automation: a walk down goes on from where it paused.

use crate::common::{Api, held_going_on, in_parts, past_a_gone_node};

/// A walk read a node at a time gives what it gives read at once.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    in_parts(Api::Uia);
}

/// A walk paused at a node that has gone since has nothing below it, and
/// goes on to the node after it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    past_a_gone_node(Api::Uia);
}

/// A worker abandoned while the application holds its call answers once
/// the call returns, and makes no call after it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn hang() {
    assert_eq!(held_going_on(Api::Uia), "FragmentRoot");
}
