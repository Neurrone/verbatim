//! The one panic hook (`verbatim_process::panics`), in a child process:
//! each test runs this executable again as a child, which installs the hook
//! and panics, and judges the child's exit and standard error.
//!
//! A panic on a thread that does not catch ends the process, or releases
//! it in Core, before anything on that thread unwinds; a panic inside
//! `catching` unwinds to it and the process goes on.

// Tests may panic and expect freely.
#![allow(clippy::expect_used, clippy::panic)]

use std::process::{Command, Output};

use verbatim_process::child::end_without_detach;
use verbatim_process::panics::{KeyHookThread, Policy, catching, install};
use verbatim_protocol::peer::end::{CoreEnd, ReaderEnd};

/// Set in a child, which runs the case instead of judging it.
const CHILD: &str = "VERBATIM_PANICS_TEST_CHILD";

/// What a value on the panicking thread writes as it is dropped, which an
/// unwind would do.
const DROPPED: &str = "a value on the panicking thread was dropped";

/// The exit code of Core's release in these tests, apart from every end's.
const RELEASED: u32 = 0x5245;

/// A value whose drop is told on standard error.
struct Told;

impl Drop for Told {
    fn drop(&mut self) {
        eprintln!("{DROPPED}");
    }
}

/// Whether this process is a case's child.
fn is_child() -> bool {
    std::env::var_os(CHILD).is_some()
}

/// Runs the test `name` of this executable again as a child.
fn child(name: &str) -> Output {
    Command::new(std::env::current_exe().expect("this test's executable"))
        .args([name, "--exact", "--nocapture", "--test-threads=1"])
        .env(CHILD, "1")
        .output()
        .expect("the child runs")
}

/// The child's exit code and its standard error.
fn ended(output: &Output) -> (Option<u32>, String) {
    let code = output.status.code().map(i32::cast_unsigned);
    (code, String::from_utf8_lossy(&output.stderr).into_owned())
}

/// Panics on a new thread that does not catch, holding a [`Told`], and
/// waits for it; reached past the join only when the thread unwound.
fn panic_outside_a_catch() {
    let joined = std::thread::Builder::new()
        .name("verbatim-test-panics".to_owned())
        .spawn(|| {
            let _told = Told;
            panic!("a panic outside a catch, on purpose");
        })
        .expect("the thread starts")
        .join();
    eprintln!("the panicking thread unwound: {}", joined.is_err());
}

/// The release of these tests' Core: told, then the process ends.
fn release() -> ! {
    eprintln!("released");
    end_without_detach(RELEASED)
}

/// A reader's policy ends the process with `ReaderEnd::Panicked`'s code at
/// a panic on a thread that does not catch, and the thread drops nothing.
#[test]
fn a_panic_outside_a_catch_ends_the_process_before_it_unwinds() {
    if is_child() {
        install(Policy::Ends);
        panic_outside_a_catch();
        return;
    }
    let (code, error) = ended(&child(
        "a_panic_outside_a_catch_ends_the_process_before_it_unwinds",
    ));
    assert_eq!(code, Some(ReaderEnd::Panicked.code()), "{error}");
    assert!(
        error.contains("thread 'verbatim-test-panics' panicked at "),
        "{error}"
    );
    assert!(!error.contains(DROPPED), "{error}");
}

/// A panic inside `catching` unwinds to it, dropping what the thread
/// held, and the process goes on.
#[test]
fn a_panic_inside_a_catch_unwinds_to_it() {
    if is_child() {
        install(Policy::Ends);
        let caught = std::thread::spawn(|| {
            catching("the test's edge", || {
                let _told = Told;
                panic!("a panic inside a catch, on purpose");
            })
            .map_err(|panicked| panicked.edge)
        })
        .join()
        .expect("the thread returns");
        eprintln!("caught at {caught:?}");
        return;
    }
    let output = child("a_panic_inside_a_catch_unwinds_to_it");
    let (code, error) = ended(&output);
    assert_eq!(code, Some(0), "{error}");
    assert!(error.contains(DROPPED), "{error}");
    assert!(
        error.contains("caught at Err(\"the test's edge\")"),
        "{error}"
    );
}

/// Core's policy releases at a panic on a thread that does not catch,
/// before the thread unwinds.
#[test]
fn core_s_policy_releases_at_a_panic_outside_a_catch() {
    if is_child() {
        install(Policy::Core { release });
        panic_outside_a_catch();
        return;
    }
    let (code, error) = ended(&child("core_s_policy_releases_at_a_panic_outside_a_catch"));
    assert_eq!(code, Some(RELEASED), "{error}");
    assert!(error.contains("released"), "{error}");
    assert!(!error.contains(DROPPED), "{error}");
}

/// On the keyboard hook's thread, Core's policy ends the process at once
/// at a panic outside a catch, with no release.
#[test]
fn core_s_policy_ends_at_once_on_the_key_hook_thread() {
    if is_child() {
        install(Policy::Core { release });
        let joined = KeyHookThread::spawn("verbatim-test-hook", |_marked| {
            let _told = Told;
            panic!("a panic on the hook's thread, on purpose");
        })
        .expect("the thread starts")
        .join();
        eprintln!("the hook's thread unwound: {}", joined.is_err());
        return;
    }
    let (code, error) = ended(&child("core_s_policy_ends_at_once_on_the_key_hook_thread"));
    assert_eq!(code, Some(CoreEnd::Panicked.code()), "{error}");
    assert!(!error.contains("released"), "{error}");
    assert!(!error.contains(DROPPED), "{error}");
}
