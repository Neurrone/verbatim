//! A native crash and a fast fail in each reader
//! (`books/dev/src/explanation/design/containment.md`, "Native crashes and
//! fast fails"): the reader's own unhandled-exception filter ends a crash with
//! the exception's code, and a fast fail runs no filter; Core parses each as
//! `ChildEnd::Crashed`, Core's shell dumps its trace, and Windows Error
//! Reporting has no part in it.

use std::process::Command;
use std::time::Instant;

use super::{Guardian, Names, error_mode};

/// The run's every reader of `taker` given `taker:crash` crashes at its
/// first turn: Core reads the first one's end, its pipe's end decided as
/// `role`'s, as `Crashed(0xC0000005)`, its trace is dumped with Core's,
/// and Windows Error Reporting has
/// written nothing for `image`, looked for once Verbatim has quit: with
/// the filter removed, each reader's entry was found by then (2026-12-20).
fn a_reader_s_crash(taker: &str, role: &str, image: &str) {
    let began = Instant::now();
    let names = Names::new(&format!("{taker}-crash"));
    let mut guardian = Guardian::start(&names, &[], Some(&format!("{taker}:crash")));
    guardian.core_started();
    let ended = guardian.expect(&format!("decision=Ended({role}"));
    let generation = &ended[ended.find("PeerGeneration(").expect("its generation")..];
    // Less the `Ended` decision's own closing parenthesis.
    let generation = generation.strip_suffix(')').expect("the decision's end");
    let exited = format!("decision=Exited({generation}, Crashed(3221225477))");
    guardian.expect(&exited);
    super::traces::assert_a_reader_s_dump(guardian, &names, taker, Some(0xC000_0005));
    let entries = error_reports_since(began, image);
    assert!(
        entries.is_empty(),
        "Windows Error Reporting wrote for {image}:\n{}",
        entries.join("\n")
    );
}

/// The Application log's entries from Windows Error Reporting, its
/// Application Error and Windows Error Reporting providers, made since
/// `began` that name `image`.
fn error_reports_since(began: Instant, image: &str) -> Vec<String> {
    // Since a moment before `began`, so an entry made in the same
    // millisecond is not missed.
    let since = began.elapsed().as_millis() + 1_000;
    let query = format!(
        "*[System[(Provider[@Name='Application Error'] or Provider[@Name='Windows Error Reporting']) \
         and TimeCreated[timediff(@SystemTime) <= {since}]]]"
    );
    let output = Command::new("wevtutil")
        .args(["qe", "Application", "/f:text", &format!("/q:{query}")])
        .output()
        .expect("wevtutil runs");
    assert!(
        output.status.success(),
        "wevtutil failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .split("Event[")
        .filter(|entry| entry.to_ascii_lowercase().contains(image))
        .map(str::to_owned)
        .collect()
}

/// The run's every reader of `taker` given `taker:fast-fail` fails fast at
/// its first turn: Core reads its end as `Crashed(0xC0000409)`, its trace is
/// dumped, and one launched once Core's GUI, whose start replaces Core's
/// error mode, is up ends unseen by Windows Error Reporting, as Core does.
fn a_reader_s_fast_fail(taker: &str, image: &str) {
    let names = Names::new(&format!("{taker}-fast-fail"));
    let mut guardian = Guardian::start(&names, &[], Some(&format!("{taker}:fast-fail")));
    guardian.core_started();
    guardian.gui_up(1);
    let reader = error_mode::next_reader(&mut guardian, image);
    error_mode::assert_ended_unreported(&reader);
    guardian.expect("Crashed(3221226505))");
    super::traces::assert_a_reader_s_dump(guardian, &names, taker, None);
}

/// A fast fail of the listener at its first turn.
#[test]
fn a_listener_s_fast_fail_is_read_as_a_crash_and_reported_to_no_one() {
    on_own_desktop!();
    a_reader_s_fast_fail("listener", "verbatim-listener-rewrite.exe");
}

/// A fast fail of an outpost at its first turn.
#[test]
fn an_outpost_s_fast_fail_is_read_as_a_crash_and_reported_to_no_one() {
    on_own_desktop!();
    a_reader_s_fast_fail("outpost", "verbatim-outpost-rewrite.exe");
}

/// A crash of the listener at its first turn.
#[test]
fn a_listener_s_crash_is_read_as_a_crash_and_reported_to_no_one() {
    on_own_desktop!();
    a_reader_s_crash("listener", "Listener", "verbatim-listener-rewrite.exe");
}

/// A crash of an outpost at its first turn.
#[test]
fn an_outpost_s_crash_is_read_as_a_crash_and_reported_to_no_one() {
    on_own_desktop!();
    a_reader_s_crash("outpost", "Outpost", "verbatim-outpost-rewrite.exe");
}
