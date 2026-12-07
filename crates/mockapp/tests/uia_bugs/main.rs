//! Tests that reproduce faults in Windows' UI Automation, or show that the
//! workaround Verbatim relies on still holds, one module per fault, each
//! named after the fault's heading in `books/dev/src/reference/uia-bugs.md`, which records the
//! fault, its evidence, and which faults have no reproduction test yet.
//! `support` holds the mechanics they share.
//!
//! Every test runs through the UIA test runner (`common/harness.rs`), each
//! in a process of its own on a desktop of its own.

// The scripted provider sleeps to stand in for a slow application.
// These tests call Windows directly to drive and observe the program under
// test.
// Test code may panic, index, cast and compute freely
// (`docs/design/lints-and-unsafe.md`, section 1).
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

#[path = "../common/mod.rs"]
mod common;
#[path = "../common/harness.rs"]
mod harness;

mod a_cache_request_fails_while_uias_first_time_setup_runs_on_another_thread;
mod a_hung_window_named_in_a_system_focus_event_holds_a_processs_uia_events;
mod a_registration_that_times_out_reports_success;
mod elements_cannot_be_passed_to_another_process;
mod focus_events_cannot_be_limited_to_one_application;
mod support;
mod the_connection_timeout_applies_to_the_whole_process;

use a_cache_request_fails_while_uias_first_time_setup_runs_on_another_thread as setup_race;
use a_hung_window_named_in_a_system_focus_event_holds_a_processs_uia_events as hung_focus;
use a_registration_that_times_out_reports_success as timed_out_registration;
use elements_cannot_be_passed_to_another_process as marshal;
use focus_events_cannot_be_limited_to_one_application as focus_scope;
use the_connection_timeout_applies_to_the_whole_process as timeouts;

/// Runs this binary's tests through the UIA test runner, or this binary as
/// a test's helper process when the test started it as one.
fn main() {
    if let Ok(window) = std::env::var(marshal::OWNER) {
        marshal::owner(&window);
    }
    if std::env::var(setup_race::RACER).is_ok() {
        setup_race::racer();
    }
    harness::run_isolated(&[
        (
            "clients_created_at_once_in_a_fresh_process_all_build_cache_requests",
            setup_race::clients_created_at_once_in_a_fresh_process_all_build_cache_requests,
        ),
        (
            "a_focus_handler_on_one_window_is_refused",
            focus_scope::a_focus_handler_on_one_window_is_refused,
        ),
        (
            "a_focus_event_in_a_group_on_one_window_hears_that_applications_focus_alone",
            focus_scope::a_focus_event_in_a_group_on_one_window_hears_that_applications_focus_alone,
        ),
        (
            "a_focus_event_in_a_group_on_a_proxied_window_hears_none_of_its_focus",
            focus_scope::a_focus_event_in_a_group_on_a_proxied_window_hears_none_of_its_focus,
        ),
        (
            "an_element_marshaled_for_another_process_cannot_be_unmarshaled_there",
            marshal::an_element_marshaled_for_another_process_cannot_be_unmarshaled_there,
        ),
        (
            "an_element_marshaled_for_another_apartment_cannot_be_unmarshaled_in_another_process",
            marshal::an_element_marshaled_for_another_apartment_cannot_be_unmarshaled_in_another_process,
        ),
        (
            "an_object_passed_to_another_process_works_until_a_call_passes_it_an_element",
            marshal::an_object_passed_to_another_process_works_until_a_call_passes_it_an_element,
        ),
        (
            "timeouts_set_through_one_client_are_read_by_another",
            timeouts::timeouts_set_through_one_client_are_read_by_another,
        ),
        (
            "the_first_client_in_a_process_has_verbatims_timeouts",
            timeouts::the_first_client_in_a_process_has_verbatims_timeouts,
        ),
        (
            "making_a_client_keeps_the_timeouts_another_set",
            timeouts::making_a_client_keeps_the_timeouts_another_set,
        ),
        (
            "a_group_registered_while_its_provider_is_held_reports_success",
            timed_out_registration::a_group_registered_while_its_provider_is_held_reports_success,
        ),
        (
            "a_read_while_its_provider_is_held_fails",
            timed_out_registration::a_read_while_its_provider_is_held_fails,
        ),
        (
            "a_kept_sender_is_read_live_until_its_provider_removes_it",
            marshal::a_kept_sender_is_read_live_until_its_provider_removes_it,
        ),
        (
            "a_provider_held_raising_its_event_holds_only_its_own_events",
            hung_focus::a_provider_held_raising_its_event_holds_only_its_own_events,
        ),
    ]);
}
