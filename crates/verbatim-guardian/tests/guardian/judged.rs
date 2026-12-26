//! What the guardian records of its judging, for debugging
//! (`crates/verbatim-guardian/src/lines.rs`): the facts of a Core's end, a turn
//! that goes on, what Windows told it, another launch, and why it leaves. The
//! lines of a hang, a launch and the session's end are held where those are
//! tested.

use std::num::NonZeroU32;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::path::Path;

use serde_json::Value;
use verbatim_model::CORE_ACTIVITY_LIMIT;
use verbatim_process::guardian::job::{Access, ProcessHandle};
use verbatim_process::guardian::pipe::{self, Opened};
use verbatim_recording::copying::LOGS;
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{GenerationLine, Kind};
use verbatim_recording::load::{FramesLog, Log, load_recorded};
use verbatim_windows_calls::start::Start;
use verbatim_windows_calls::utf16::Utf16;

use super::held::Held;
use super::recorded::{copied, loaded, recorded, recording};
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

/// A Core that says it is quitting in the turn that the guardian's next read finds
/// stuck is ended, and does not come back. The guardian's thread is held from its
/// third read of the turn until its fourth is due. Core's word comes meanwhile, and
/// so does a program on the instance pipe, which the guardian's wait gives first:
/// so it reads the stamp again, and judges Core, before it is woken for that word.
/// Core's thread is parked in the turn, so its word is given for it, by its own
/// event.
#[test]
fn a_core_stuck_as_it_says_it_is_quitting_does_not_come_back() {
    on_own_desktop!();
    let names = Names::new("recorded-stuck-quit");
    let (mut guardian, recorder, folder) = recording(&names, None);
    let pid = guardian.core_started();
    let exiting = exiting_of(pid, &folder);
    let core = ProcessHandle::open(pid, Access::Watch).expect("Core opens");
    inject(&names, InjectedFault::Hang);
    guardian.expect("reads: 3");
    let held = Held::thread(guardian.child.id(), "verbatim-guardian");
    let ended = core.wait_exit(CORE_ACTIVITY_LIMIT).expect("the wait");
    assert!(!ended, "the fourth read came before the guardian was held");
    set(&exiting);
    let Opened::Connected(_program) = pipe::open(&names.instance_pipe()) else {
        panic!("the instance pipe opens");
    };
    drop(held);
    assert_eq!(guardian.exited(), 0);
    let lines = sealed(&recorder, &folder);
    turn_of(&lines, 1);
    let ended = r#"end 1 {"ended":{"hung":"in_a_turn"},"asked":{"stop":"exit"},"session":"going","counted":null,"then":"exit"}"#;
    assert_eq!(lines[3..], [ended, r#"leaves "core_ended""#, "stopped"]);
}

/// Core `pid`'s own event that it is quitting, by the handle its arguments name
/// third of its link's, as its recording in `folder` holds them.
fn exiting_of(pid: u32, folder: &Path) -> OwnedHandle {
    use windows::Win32::Foundation::{CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcess, PROCESS_DUP_HANDLE};
    let id = LogId::Core {
        pid: NonZeroU32::new(pid).expect("a process id"),
        generation: NonZeroU32::MIN,
    };
    copied(folder, &id.to_string());
    let (log, _) = load_recorded(&folder.join(LOGS), id).expect("its log so far loads");
    let FramesLog::Loaded { log, .. } = log else {
        panic!("Core's log so far: {log:?}");
    };
    let Kind::Process(start) = &log.lines.first().expect("a line").line.kind else {
        panic!("its first line is its start");
    };
    let Start::Core(start) = &start.start else {
        panic!("Core's start: {start:?}");
    };
    let mut arguments = start.arguments.iter().map(Utf16::lossy);
    let link = arguments.find(|argument| argument == "--guardian");
    let link = link.and_then(|_| arguments.next()).expect("its link");
    let exiting = link.split(',').nth(2).expect("three handles");
    let exiting: usize = exiting.parse().expect("a handle's value");
    // SAFETY: opening a process by its id.
    let core = unsafe { OpenProcess(PROCESS_DUP_HANDLE, false, pid) }.expect("Core opens");
    let mut own = HANDLE::default();
    // SAFETY: no arguments.
    let this = unsafe { GetCurrentProcess() };
    // SAFETY: Core's process, a value it was given as a handle, and a local for
    // this process's own.
    let made = unsafe {
        DuplicateHandle(
            core,
            HANDLE(std::ptr::with_exposed_provenance_mut(exiting)),
            this,
            &raw mut own,
            0,
            false,
            DUPLICATE_SAME_ACCESS,
        )
    };
    // SAFETY: the process opened above, closed once.
    unsafe { CloseHandle(core) }.expect("it closes");
    made.expect("Core's handle is its own event's");
    // SAFETY: the handle just made, owned by nothing else.
    unsafe { OwnedHandle::from_raw_handle(own.0) }
}

/// Sets `event`.
fn set(event: &OwnedHandle) {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Threading::SetEvent;
    // SAFETY: an open event.
    unsafe { SetEvent(HANDLE(event.as_raw_handle())) }.expect("it is set");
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
