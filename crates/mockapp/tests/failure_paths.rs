//! A registration of `verbatim-uia`'s on an ended application's window is
//! not made, against mockapp's provider.
//!
//! It arms no fault point; `cargo xtask faults` builds and runs it with
//! `time_limits`, each test in a process of its own (`common/harness.rs`).

// The scripted provider sleeps to stand in for a slow application.
// These tests call Windows directly to drive and observe the program under
// test.
// Test code may panic, index, cast and compute freely.
#![allow(
    unsafe_code,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::disallowed_methods,
    clippy::exit,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::map_err_ignore,
    clippy::panic,
    clippy::panic_in_result_fn,
    clippy::string_slice,
    clippy::unreachable,
    clippy::unwrap_in_result,
    clippy::unwrap_used
)]

mod common;
#[path = "common/harness.rs"]
mod harness;

use std::sync::Arc;

use verbatim_uia::{Part, PropertyEvent, Registration, Subscription};
use windows::Win32::UI::Accessibility::UIA_NamePropertyId;

/// A registration on the subtree of a window whose application has ended
/// registers on no element, so it is answered with the failure, not made.
fn a_registration_on_an_ended_applications_window_is_not_made() {
    common::init_com();
    let title = common::unique_title("mockapp-registration-ended");
    let app = common::spawn("small.json", "uia", &title);
    let scope = common::window_subtree(common::find_window(&title).0 as isize);
    app.quit();
    let registration = Registration::with_parts(
        vec![Part::shaped::<PropertyEvent>(Subscription::Properties {
            properties: vec![UIA_NamePropertyId],
            callback: Arc::new(|_, _| {}),
        })],
        scope,
    );
    assert!(
        registration.is_err(),
        "a registration on no element is answered with its failure"
    );
}

/// Runs each test on a desktop of its own (`common/harness.rs`).
fn main() {
    harness::run_isolated(&[(
        "a_registration_on_an_ended_applications_window_is_not_made",
        a_registration_on_an_ended_applications_window_is_not_made,
    )]);
}
