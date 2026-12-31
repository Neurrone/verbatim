//! A native crash in an outpost, and a fast fail in the listener
//! (`books/dev/src/explanation/design/containment.md`, "Native crashes and
//! fast fails"): the reader's own unhandled-exception filter ends a crash with
//! the exception's code, and a fast fail runs no filter; Core parses each as
//! `ChildEnd::Crashed`, Core's shell dumps its trace, and Windows Error
//! Reporting has no part in it.

use super::{Guardian, Names, error_mode};

/// The run's every listener fails fast at its first turn: Core reads its end as
/// `Crashed(0xC0000409)`, its trace is dumped, and one launched once Core's GUI,
/// whose start replaces Core's error mode, is up ends unseen by Windows Error
/// Reporting, as Core does.
#[test]
fn a_listener_s_fast_fail_is_read_as_a_crash_and_reported_to_no_one() {
    on_own_desktop!();
    let names = Names::new("listener-fast-fail");
    let mut guardian = Guardian::start(&names, &[], Some("listener:fast-fail"));
    guardian.core_started();
    guardian.gui_up(1);
    let reader = error_mode::next_reader(&mut guardian, "verbatim-listener.exe");
    error_mode::assert_ended_unreported(&reader);
    guardian.expect("Crashed(3221226505))");
    super::traces::assert_a_reader_s_dump(guardian, &names, "listener", None);
}

/// The run's every outpost crashes at its first turn: Core reads the first one's end,
/// its pipe's end decided as an outpost's, as `Crashed(0xC0000005)`, its trace is
/// dumped with Core's, and one launched once Core's GUI is up ends unseen by Windows
/// Error Reporting.
#[test]
fn an_outpost_s_crash_is_read_as_a_crash_and_reported_to_no_one() {
    on_own_desktop!();
    let names = Names::new("outpost-crash");
    let mut guardian = Guardian::start(&names, &[], Some("outpost:crash"));
    guardian.core_started();
    let ended = guardian.expect("decision=Ended(Outpost");
    let generation = &ended[ended.find("PeerGeneration(").expect("its generation")..];
    // Less the `Ended` decision's own closing parenthesis.
    let generation = generation.strip_suffix(')').expect("the decision's end");
    let exited = format!("decision=Exited({generation}, Crashed(3221225477))");
    guardian.expect(&exited);
    guardian.gui_up(1);
    let reader = error_mode::next_reader(&mut guardian, "verbatim-outpost.exe");
    error_mode::assert_ended_unreported(&reader);
    super::traces::assert_a_reader_s_dump(guardian, &names, "outpost", Some(0xC000_0005));
}
