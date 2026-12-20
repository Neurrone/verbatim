//! A native crash in each reader (`docs/design/containment.md`, section
//! 1.2): the reader's own unhandled-exception filter ends it with the
//! exception's code, which Core parses as `ChildEnd::Crashed`, and Windows
//! Error Reporting writes no Application Error entry for it.

use std::process::Command;
use std::time::Instant;

use super::{Guardian, Names, quit};

/// The run's every reader of `taker` given `taker:crash` crashes at its
/// first turn: Core reads the first one's end, its pipe's end decided as
/// `role`'s, as `Crashed(0xC0000005)`, and Windows Error Reporting has
/// written nothing for `image`. Windows Error Reporting writes its entry
/// while the faulting process waits for its report, before it exits, so
/// an entry would be there once Core has read the exit; it is looked for
/// once Verbatim has quit, later still. With the filter removed, the entry
/// was found (2026-12-20).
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
    quit(&names);
    assert_eq!(guardian.exited(), 0);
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

/// A crash of the listener at its first turn.
#[test]
fn a_listener_s_crash_is_read_as_a_crash_and_reported_to_no_one() {
    a_reader_s_crash("listener", "Listener", "verbatim-listener-rewrite.exe");
}

/// A crash of an outpost at its first turn.
#[test]
fn an_outpost_s_crash_is_read_as_a_crash_and_reported_to_no_one() {
    a_reader_s_crash("outpost", "Outpost", "verbatim-outpost-rewrite.exe");
}
