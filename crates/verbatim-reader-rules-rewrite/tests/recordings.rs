//! The platform over recordings of real programs.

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
#![cfg(feature = "world")]

use verbatim_reader_rules_rewrite::bench::Bench;
use verbatim_reader_rules_rewrite::platform::{Access, CallError, Platform};
use verbatim_world::Why;

const NOTEPAD_CARET: &str = include_str!(
    "../../verbatim-core-rewrite/src/features/editable_text/scenarios/notepad_caret/world-1.jsonl"
);

/// Asking for what the platform has no name for fails a replay's step, and
/// is never answered as having no value.
#[test]
fn a_number_with_no_name_is_a_logged_miss() {
    const CLICKABLE_POINT: i32 = 30014;
    const FONT_WEIGHT: i32 = 40007;
    let bench = Bench::<verbatim_model::peer::FromOutpost>::new(NOTEPAD_CARET)
        .expect("the recording loads");
    let mut platform = bench.platform(20_000_000);
    let plain = Access::Plain;
    let document = platform.focused(&[CLICKABLE_POINT]).expect("a focus");
    let text = platform.document(&document).expect("a text");
    bench.no_misses();

    let cached = platform.cached(&document, CLICKABLE_POINT, plain);
    assert_eq!(cached, Err(CallError::Failed));
    let current = platform.current(&document, CLICKABLE_POINT, plain);
    assert_eq!(current, Err(CallError::Failed));
    let weight = platform.attribute(&text, FONT_WEIGHT);
    assert_eq!(weight, Err(CallError::Failed));
    let server = bench.server.borrow();
    let misses: Vec<_> = server.misses().iter().map(|miss| &miss.why).collect();
    let property = &Why::PropertyNotRecorded;
    assert_eq!(misses, [property, property, &Why::AttributeNotRecorded]);
}
