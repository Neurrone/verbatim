//! What the guardian records of its judging, for debugging
//! (`crates/verbatim-guardian/src/lines.rs`): the facts of a Core's end, a turn
//! that goes on, what Windows told it, another launch, and why it leaves. The
//! lines of a hang, a launch and the session's end are held where those are
//! tested.

use std::path::Path;

use serde_json::Value;
use verbatim_process::guardian::job::ProcessHandle;
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{GenerationLine, Kind};
use verbatim_recording::load::Log;

use super::recorded::{loaded, recorded, recording};
use super::{Guardian, InjectedFault, Names, bound, inject, quit, window_of};

/// The guardian's lines of its judging in the recording sealed in `folder` by
/// `recorder`, which it waits for: [`of`].
pub fn sealed(recorder: &ProcessHandle, folder: &Path) -> Vec<String> {
    assert!(recorder.wait_exit(bound()).expect("the wait"), "it stays");
    in_folder(folder)
}

/// The guardian's lines of its judging in the recording sealed in `folder`.
pub fn in_folder(folder: &Path) -> Vec<String> {
    let whole = loaded(folder);
    let log = whole.logs.iter().find(|log| log.id == LogId::Guardian);
    of(log.expect("the guardian's log"))
}

/// The lines of the guardian's judging in `log`, in order: each Core's end as
/// `end`, its number and its facts, each `guardian` line as its name and
/// content, and `stopped`.
pub fn of(log: &Log) -> Vec<String> {
    let its = log.lines.iter().filter_map(|line| match &line.line.kind {
        Kind::Generation(GenerationLine::End { n, judged }) => {
            Some(format!("end {n} {}", judged.text()))
        }
        Kind::Guardian(told) => Some(format!("{} {}", told.what, told.item.text())),
        Kind::Stopped(_) => Some("stopped".to_owned()),
        _ => None,
    });
    its.collect()
}

/// The end of a Core that quit, asked to.
pub fn quit_line(n: u32) -> String {
    format!(
        r#"end {n} {{"ended":{{"exited":{{"Ended":"Stopped"}}}},"asked":{{"stop":"exit"}},"session":"going","counted":null,"then":"exit"}}"#
    )
}

/// The end of a Core that crashed, with an access violation, the `counted`th
/// the breaker holds.
fn crash_line(n: u32, counted: u32, then: &str) -> String {
    format!(
        r#"end {n} {{"ended":{{"exited":{{"Crashed":3221225477}}}},"asked":"unasked","session":"going","counted":{counted},"then":"{then}"}}"#
    )
}

/// The reads of one turn of Core `n`'s that `lines` hold, one after another,
/// each with the count of the reads that have seen it: when the turn began,
/// one time in all of them.
pub fn turn_of(lines: &[String], n: u32) -> u64 {
    let turns = lines.iter().filter_map(|line| line.strip_prefix("turn "));
    let mut began = Vec::new();
    for (turn, reads) in turns.zip(2..) {
        let turn: Value = serde_json::from_str(turn).expect("a turn's content");
        assert_eq!((&turn["n"], &turn["reads"]), (&n.into(), &reads.into()));
        began.push(turn["since"]["at"].as_u64().expect("when it began"));
    }
    let [first, second, third] = began.as_slice() else {
        panic!("three reads: {lines:#?}");
    };
    assert_eq!((first, first), (second, third), "one turn");
    *first
}

/// Crashes close together are each recorded with how many the breaker holds, and
/// the third with that Verbatim exits.
#[test]
fn a_third_crash_is_recorded_with_its_count() {
    on_own_desktop!();
    let names = Names::new("recorded-third");
    let (mut guardian, recorder, folder) = recording(&names, None);
    for _ in 1..=3 {
        guardian.core_started();
        inject(&names, InjectedFault::Crash);
        guardian.expect("Core exited abnormally");
    }
    assert_eq!(guardian.exited(), 0);
    assert_eq!(
        sealed(&recorder, &folder),
        [
            crash_line(1, 1, "restart"),
            crash_line(2, 2, "restart"),
            crash_line(3, 3, "exit"),
            r#"leaves "core_ended""#.to_owned(),
            "stopped".to_owned(),
        ]
    );
}

/// A crash after Core said that it is quitting is recorded as an end that was
/// asked for, which no breaker counted.
#[test]
fn a_crash_as_core_exits_is_recorded_as_asked() {
    on_own_desktop!();
    let names = Names::new("recorded-crash-at-exit");
    let folder = recorded(&names, Some("core:crash-at-exit"), |guardian| {
        guardian.core_started();
    });
    let asked = crash_line(1, 0, "exit")
        .replace(r#""unasked""#, r#"{"stop":"exit"}"#)
        .replace(r#""counted":0"#, r#""counted":null"#);
    let lines = [asked, r#"leaves "core_ended""#.to_owned(), "stopped".into()];
    assert_eq!(in_folder(&folder), lines);
}

/// What Windows tells the guardian's window is recorded, each once and in
/// order: a session that may end, that its end was cancelled, a resume from
/// sleep, and Restart Manager's close, which asks it of the session first and
/// quits Verbatim.
#[test]
fn what_windows_tells_the_guardian_is_recorded() {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        ENDSESSION_CLOSEAPP, PBT_APMRESUMEAUTOMATIC, SendMessageW, WM_ENDSESSION,
        WM_POWERBROADCAST, WM_QUERYENDSESSION,
    };
    on_own_desktop!();
    let names = Names::new("recorded-told");
    let (mut guardian, recorder, folder) = recording(&names, None);
    guardian.core_started();
    let window = window_of(guardian.child.id(), "Verbatim guardian");
    let closes = LPARAM(isize::try_from(ENDSESSION_CLOSEAPP).expect("it fits"));
    let resumed = WPARAM(usize::try_from(PBT_APMRESUMEAUTOMATIC).expect("it fits"));
    let (yes, no) = (WPARAM(1), WPARAM(0));
    for (message, wparam, lparam) in [
        (WM_QUERYENDSESSION, no, LPARAM(0)),
        (WM_ENDSESSION, no, LPARAM(0)),
        (WM_POWERBROADCAST, resumed, LPARAM(0)),
        (WM_QUERYENDSESSION, no, closes),
        (WM_ENDSESSION, yes, closes),
    ] {
        // SAFETY: messages with no pointers, sent to the guardian's window.
        unsafe { SendMessageW(window, message, Some(wparam), Some(lparam)) };
    }
    assert_eq!(guardian.exited(), 0);
    assert_eq!(
        sealed(&recorder, &folder),
        [
            r#"told "session_may_end""#.to_owned(),
            r#"told "session_goes_on""#.to_owned(),
            r#"told "resumed""#.to_owned(),
            r#"told "session_may_end""#.to_owned(),
            r#"told "restart_manager""#.to_owned(),
            quit_line(1).replace("going", "may_end"),
            r#"leaves "core_ended""#.to_owned(),
            "stopped".to_owned(),
        ]
    );
}

/// Quits `guardian`, whose recording `recorder` seals in `folder`: the lines of
/// its judging.
pub fn quits(
    names: &Names,
    guardian: &mut Guardian,
    (recorder, folder): (&ProcessHandle, &Path),
) -> Vec<String> {
    quit(names);
    assert_eq!(guardian.exited(), 0);
    sealed(recorder, folder)
}
