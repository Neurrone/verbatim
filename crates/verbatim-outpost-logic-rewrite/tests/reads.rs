//! How an outpost tells an event of a follow's text: the test is its Core
//! and its workers.

// Test code may panic, index, cast and compute freely
// (`docs/design/lints-and-unsafe.md`, section 1).
#![allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::exit,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::panic_in_result_fn,
    clippy::string_slice,
    clippy::unreachable,
    clippy::unwrap_in_result,
    clippy::unwrap_used
)]

mod served;

use served::{READING, Served, gave, kept_by, told};
use verbatim_model::event_kind::EventKind;
use verbatim_reader_rules_rewrite::rig::Given;

/// A terminal's change is told as the node its follow follows, whose
/// screen Core reads, and its element is released.
#[test]
fn a_terminals_change_is_told_as_its_followed_node() {
    let mut served = Served::new(0);
    let node = served.focused(1, kept_by(READING, 0));
    served.followed(20, &node);
    let terminal = EventKind::TerminalChanged;
    served.now = 2_000_000;
    served.heard(20, terminal);
    let release = gave(READING, Given::Release(0, 1));
    let node = verbatim_protocol::peer::Told::Node(node);
    assert_eq!(served.did(), [told(20, terminal, 2_000_000, node), release]);
    assert_eq!(served.release(), (vec![], vec!["document"]));
}
