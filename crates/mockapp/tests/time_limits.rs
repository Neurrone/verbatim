//! UIA's time limits against a provider that never answers
//! (`books/dev/src/reference/adr/0001-focus.md`, "Time limits"): mockapp holds the next
//! provider call (`hold`) until the test releases it, and each limit is
//! shown to end the wait while the call is still held.
//!
//! - A property read, one provider call on a held element, ends at UIA's
//!   transaction timeout, which the process's first client set
//!   ([`verbatim_uia::UIA_TRANSACTION_TIMEOUT`]).
//! - A subscription's move onto a held window ends at UIA's connection
//!   timeout, and the registration's next move is made after it, as is
//!   another registration's move, since every registration of a process
//!   shares its registering thread: the client counts one call ended by
//!   the timeout (`verbatim_faults::Fault::RegistrationCallPassedTimeout`), so
//!   this binary is built only with the `faults` feature.
//! - A tree walk whose step to an element's first child is held fails with
//!   the step's `UIA_E_TIMEOUT`, rather than reading the element as having
//!   no children.
//!
//! Each test runs in a process of its own on a desktop of its own
//! (`common/harness.rs`), since the timeouts belong to the process.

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

#[path = "common/batch.rs"]
mod batch;
mod common;
#[path = "common/harness.rs"]
mod harness;

use std::sync::Arc;

use std::sync::mpsc;
use std::time::Instant;

use verbatim_faults::Fault;
use verbatim_uia::{
    ElementExt as _, Fill, Node, Part, PropertyEvent, Registration, Scope, Shape, Subscription,
    UIA_TRANSACTION_TIMEOUT, Uia,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    TreeScope_Children, UIA_AutomationPropertyChangedEventId, UIA_NamePropertyId,
};
use windows::core::BSTR;

/// A property read held in the provider fails with `UIA_E_TIMEOUT` once
/// UIA's transaction timeout has passed, while the call is still held: one
/// timeout, not UIA's default transaction timeout of 20 seconds.
fn a_held_property_read_ends_at_the_transaction_timeout() {
    common::init_com();
    let title = common::unique_title("mockapp-held-read");
    let mut app = common::spawn("small.json", "uia", &title);
    let hwnd = common::find_window(&title).0 as isize;
    let (ready_tx, ready) = mpsc::channel::<()>();
    let (go, go_rx) = mpsc::channel::<()>();
    let reader = std::thread::spawn(move || {
        common::init_com();
        let uia = Uia::new().expect("a UIA client");
        let nodes = uia
            .request::<Node>(Node::all_on())
            .expect("a cache request");
        // Fetched before the hold, so the held call is a transaction.
        let window = uia
            .window_element(hwnd, &nodes)
            .expect("mockapp's window element");
        ready_tx.send(()).expect("the test waits");
        go_rx.recv().expect("the test says when");
        let started = Instant::now();
        let answer = window.live().element().has_keyboard_focus();
        (answer, started.elapsed())
    });
    ready.recv().expect("the reader is ready");
    app.hold();
    go.send(()).expect("the reader waits");
    let held = app.held();
    let (answer, elapsed) = reader.join().expect("the reader returns");
    app.release();
    assert_eq!(held, "GetPropertyValue", "the read was the call held");
    let error = answer.expect_err("the held read failed");
    assert!(
        verbatim_uia::timed_out(&error),
        "the read ended by UIA's timeout: {error}"
    );
    assert!(
        elapsed >= UIA_TRANSACTION_TIMEOUT && elapsed < UIA_TRANSACTION_TIMEOUT * 2,
        "the read ended after one transaction timeout: {elapsed:?}"
    );
    app.quit();
}

/// Counts every registration call, of any registration, that takes past
/// UIA's connection timeout; the guard's drop fails the test if more did
/// than the one a test asserts.
fn count_timed_out_calls() -> verbatim_faults::Guard {
    verbatim_faults::arm(Fault::RegistrationCallPassedTimeout, |_: &u64| true, 1)
}

/// A subscription moved onto the subtree of a window whose provider holds
/// its call, the window's element looked up before the hold, and moved
/// again, while that call is held, onto another application's window: both
/// moves are made, the next registering on the other window, as that
/// application counts it, though the held call is still held, and exactly
/// one registration call of the two moves took past UIA's connection
/// timeout, as the client counts them
/// (`verbatim_faults::Fault::RegistrationCallPassedTimeout`). So no other
/// registration call of either move waited out the timeout; a wait into
/// the held application by anything but a registration call is not
/// counted, and is left to review (Dickson, 2026-11-03).
fn a_held_subscription_move_returns_at_the_connection_timeout() {
    common::init_com();
    let held_title = common::unique_title("mockapp-held-move");
    let mut held_app = common::spawn("small.json", "uia", &held_title);
    let next_title = common::unique_title("mockapp-next-move");
    let next_app = common::spawn_counting_registrations("small.json", &next_title);
    let registration = Registration::with_parts(
        vec![Part::shaped::<PropertyEvent>(Subscription::Properties {
            properties: vec![UIA_NamePropertyId],
            callback: Arc::new(|_, _| {}),
        })],
        Scope::Nothing,
    )
    .expect("a registration");
    let held_window = common::window_subtree(common::find_window(&held_title).0 as isize);
    let next_hwnd = common::find_window(&next_title);
    let next_window = common::window_subtree(next_hwnd.0 as isize);
    let advised = || common::advised(next_hwnd, UIA_AutomationPropertyChangedEventId.0);
    assert_eq!(
        advised(),
        0,
        "nothing is registered on the other window yet"
    );

    let timeouts = count_timed_out_calls();
    held_app.hold();
    registration.retarget(held_window);
    let held = held_app.held();
    registration.retarget(next_window);
    registration.settle();
    assert_eq!(held, "FragmentRoot", "the registration's call was held");
    assert_eq!(
        timeouts.fired(),
        1,
        "one registration call of the two moves took past the connection timeout"
    );
    drop(timeouts);
    assert_eq!(advised(), 1, "the next move registered on the other window");
    held_app.release();
    registration.close();
    held_app.quit();
    next_app.quit();
}
/// Two registrations of one process share its registering thread, so a
/// second registration's commands wait behind the first's: its move and
/// settle, asked for while the first registration's move onto a window
/// whose provider holds its call is held, wait until that move has returned
/// at UIA's connection timeout, so the second's settle returns after that
/// one registration call took past the connection timeout, and no other
/// registration call of either registration did, as the client counts
/// them; and its move has then
/// registered on the other application's window, as that application
/// counts it. Whether the second move was made
/// after the held one rather than before it is not shown: the settle waits
/// for both either way.
fn a_second_registrations_commands_wait_behind_the_firsts_held_move() {
    common::init_com();
    let held_title = common::unique_title("mockapp-held-first");
    let mut held_app = common::spawn("small.json", "uia", &held_title);
    let next_title = common::unique_title("mockapp-second-registration");
    let next_app = common::spawn_counting_registrations("small.json", &next_title);
    let registration = || {
        Registration::with_parts(
            vec![Part::shaped::<PropertyEvent>(Subscription::Properties {
                properties: vec![UIA_NamePropertyId],
                callback: Arc::new(|_, _| {}),
            })],
            Scope::Nothing,
        )
        .expect("a registration")
    };
    let first = registration();
    let second = registration();
    let held_window = common::window_subtree(common::find_window(&held_title).0 as isize);
    let next_hwnd = common::find_window(&next_title);
    let next_window = common::window_subtree(next_hwnd.0 as isize);
    let advised = || common::advised(next_hwnd, UIA_AutomationPropertyChangedEventId.0);
    assert_eq!(
        advised(),
        0,
        "nothing is registered on the other window yet"
    );

    let timeouts = count_timed_out_calls();
    held_app.hold();
    first.retarget(held_window);
    let held = held_app.held();
    second.retarget(next_window);
    second.settle();
    assert_eq!(
        held, "FragmentRoot",
        "the first registration's call was held"
    );
    assert_eq!(
        timeouts.fired(),
        1,
        "only the first registration's held move took past the connection timeout"
    );
    drop(timeouts);
    assert_eq!(
        advised(),
        1,
        "the second registration's move registered on the other window"
    );
    held_app.release();
    first.close();
    second.close();
    held_app.quit();
    next_app.quit();
}

/// A classic tree dump from mockapp's list, whose read of the list's
/// children is held at its first provider call, the list's `FragmentRoot`,
/// which UIA asks before it navigates, fails with that read's
/// `UIA_E_TIMEOUT` once UIA's transaction timeout has passed, rather than
/// reading the list as having no items.
fn a_tree_walk_held_at_a_child_step_fails_with_the_timeout() {
    common::init_com();
    let title = common::unique_title("mockapp-held-tree");
    let mut app = common::spawn("small.json", "uia", &title);
    let hwnd = common::find_window(&title).0 as isize;
    let uia = Uia::new().expect("a UIA client");
    let nodes = uia
        .request::<Node>(Node::all_on())
        .expect("a cache request");
    // The list, a child of the window, found and walked before the hold, so
    // the held call is the held walk's first step. It is found by a search
    // of the window's children, not by a walk of the window's tree, which
    // would read the window's title bar: UIA asks the window's thread for
    // the title bar's location (`WM_GETTITLEBARINFOEX`), and Windows answers
    // that request for one window at a time across the desktop, so on a
    // busy machine the read can outlast the transaction timeout.
    let window = uia.window_live(hwnd).expect("mockapp's window element");
    let condition = uia
        .property_condition(UIA_NamePropertyId, &VARIANT::from(BSTR::from("Options")))
        .expect("a condition");
    let list = window
        .find_first(TreeScope_Children, &condition, &nodes)
        .expect("the search")
        .expect("the window's list");
    let fill = Fill::new(&nodes);
    let every = |_: &verbatim_uia::Cached<verbatim_uia::Node>| verbatim_uia_rops::batch::Judged {
        matched: true,
        pruned: false,
    };
    // The tree dump's walk of the list by calls, as a walk the program
    // builder cannot run is read.
    let walk = || {
        use verbatim_model::batch::{Op, View, Walk};
        use verbatim_uia_rops::batch::{Segment, run_batch};
        let mut shape = batch::Shape::of(None);
        let subject = shape.object(list.live().element());
        shape.fills = vec![&fill];
        shape.judge = Some(&every);
        shape.calls_only = true;
        shape.step(Op::Descendants {
            subject,
            walk: Box::new(Walk {
                depth: 8,
                view: View::Raw,
                matcher: None,
                prune: None,
                include_subject: false,
                limit: 64,
                nodes: 64,
                set: Vec::new(),
            }),
        });
        let answer = run_batch(&Segment {
            remote: false,
            ..shape.segment(&uia)
        });
        answer.steps.into_iter().next().expect("the walk's outcome")
    };
    let verbatim_uia_rops::batch::Ran::Done(verbatim_uia_rops::batch::Found::Descendants(unheld)) =
        walk()
    else {
        panic!("the list's tree");
    };
    assert_eq!(unheld.nodes.len(), 2, "the list's two items, unheld");

    app.hold();
    let walked = walk();
    let held = app.held();
    app.release();
    assert_eq!(
        held, "FragmentRoot",
        "the read of the list's children was held"
    );
    assert!(
        matches!(walked, verbatim_uia_rops::batch::Ran::TimedOut),
        "the walk ended by UIA's timeout: {walked:?}"
    );
    app.quit();
}

/// Runs each test on a desktop of its own (`common/harness.rs`).
fn main() {
    harness::run_isolated(&[
        (
            "a_held_property_read_ends_at_the_transaction_timeout",
            a_held_property_read_ends_at_the_transaction_timeout,
        ),
        (
            "a_held_subscription_move_returns_at_the_connection_timeout",
            a_held_subscription_move_returns_at_the_connection_timeout,
        ),
        (
            "a_second_registrations_commands_wait_behind_the_firsts_held_move",
            a_second_registrations_commands_wait_behind_the_firsts_held_move,
        ),
        (
            "a_tree_walk_held_at_a_child_step_fails_with_the_timeout",
            a_tree_walk_held_at_a_child_step_fails_with_the_timeout,
        ),
    ]);
}
