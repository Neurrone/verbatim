//! A crash in a recorded run: Core's, whose minidump lies beside the
//! recording, which lists it (`docs/design/crash-dumps.md`, "6. The dump and
//! the trace as one"), and a reader's. Each recording replays as a whole
//! (`docs/design/replay-by-types.md`, "A recording of a crash").

use std::num::NonZeroU32;
use std::path::PathBuf;

use verbatim_process::guardian::job::{Access, ProcessHandle};
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Kind, Sent, Take, Typed};
use verbatim_recording::load::{Folder, Log};
use verbatim_recording_db::{DATABASE, files, load};
use verbatim_scenario_replay::whole::{Checked, check};
use verbatim_windows_calls::api::{Call, MenuCall, ProcessCall};

use super::{Guardian, InjectedFault, Names, bound, inject, pid_of, quit};

/// The folder of a run recorded as Verbatim runs, its harness given `fault`,
/// from Core's start through `during` to Verbatim's quit, and sealed.
pub fn recorded(names: &Names, fault: Option<&str>, during: impl FnOnce(&mut Guardian)) -> PathBuf {
    let copies = names.copies();
    std::fs::create_dir_all(&copies).expect("a folder for the recording");
    let folder = copies.join("recording");
    let path = folder.to_str().expect("a path of text");
    let arguments = ["--record", "detailed", "--record-folder", path];
    let mut guardian = Guardian::start(names, &arguments, fault);
    let recorder = guardian.expect("the recording process started");
    let recorder = ProcessHandle::open(pid_of(&recorder), Access::Watch).expect("it opens");
    during(&mut guardian);
    quit(names);
    assert_eq!(guardian.exited(), 0);
    // It seals the folder once the guardian has ended.
    assert!(recorder.wait_exit(bound()).expect("the wait"), "it stays");
    folder
}

/// The recording sealed in `folder`, loaded.
fn loaded(folder: &std::path::Path) -> Folder {
    load(&folder.join(DATABASE)).unwrap_or_else(|error| {
        let account = std::fs::read_to_string(folder.join("recorder.jsonl"));
        panic!("{error}; its account: {account:?}")
    })
}

/// Every generation `whole` holds passes every check, and they are
/// `generations`, in order, each with no departure, however its Core and its
/// readers ended; the replay writes no dump.
fn replays(names: &Names, whole: Folder, generations: &[u32]) {
    let dumps = names.dumps();
    let checked = check(whole).expect("it splits by its Cores");
    let found: Vec<u32> = checked.iter().map(|part| part.generation.get()).collect();
    assert_eq!(found, generations);
    for part in checked {
        let Checked {
            generation,
            readers,
            outcome,
        } = part;
        assert!(readers > 0, "Core {generation} had readers");
        let listed = outcome.unwrap_or_else(|failed| panic!("Core {generation}: {failed}"));
        let notes = listed.notes.iter().map(ToString::to_string);
        eprintln!("Core {generation}: {:#?}", notes.collect::<Vec<_>>());
        assert_eq!(listed.departures, Vec::<String>::new(), "Core {generation}");
    }
    assert_eq!(names.dumps(), dumps);
}

/// Core crashes in a recorded run and is restarted, and Verbatim quits: the
/// recording process seals the folder with the crash's minidump beside the
/// database, whole and listed there, and none in the dumps folder; and the
/// recording replays as a whole, the Core that crashed and the next each by
/// itself with its own readers, and each fails with the other's.
#[test]
fn a_recorded_run_whose_core_crashed_lists_its_dump_and_replays_as_a_whole() {
    on_own_desktop!();
    let names = Names::new("recorded-crash");
    let mut core = 0;
    let folder = recorded(&names, None, |guardian| {
        core = guardian.core_started();
        guardian.expect_once("Core is ready");
        inject(&names, InjectedFault::Crash);
        let ended = guardian.expect("Core exited abnormally");
        assert!(ended.contains("Crashed(3221225477)"), "{ended}");
        guardian.core_started();
        // Core's own line, in no fixed order with the guardian's of its start.
        guardian.expect_once(" core-2 info processes [-] Core is ready");
    });

    let files = files(&folder.join(DATABASE)).expect("the recording lists its files");
    eprintln!("{files}");
    let dump = format!("crash-core-{core}-1-crash.dmp");
    let listed: Vec<&str> = files.listed.iter().map(|(file, _)| &*file.name).collect();
    assert_eq!(listed, [dump.as_str()]);
    assert_eq!(files.wrong(), Vec::<String>::new());
    let bytes = std::fs::read(folder.join(&dump)).expect("the dump");
    assert!(bytes.starts_with(b"MDMP"), "it is no minidump");
    assert_eq!(names.dumps(), Vec::<String>::new());

    let whole = loaded(&folder);
    let mut swapped = whole.clone();
    replays(&names, whole, &[1, 2]);
    for log in &mut swapped.logs {
        if let LogId::Reader { generation, .. } = &mut log.id {
            *generation = NonZeroU32::new(3 - generation.get()).expect("the other Core's");
        }
    }
    for part in check(swapped).expect("it splits by its Cores") {
        let failed = part
            .outcome
            .expect_err("it replayed with another Core's readers");
        eprintln!(
            "Core {} with the other's readers: {}",
            part.generation,
            failed.lines().next().unwrap_or_default()
        );
    }
}

/// Every listener of a recorded run crashes at its first turn, and Core
/// replaces the first: the recording, with each crashed listener's pipe's end
/// and exit in it, replays as a whole.
#[test]
fn a_recorded_run_whose_listener_crashed_replays_as_a_whole() {
    on_own_desktop!();
    let names = Names::new("recorded-reader-crash");
    let older = [
        "trace-20200101T000000.000Z-1-0-crashed",
        "trace-20200102T000000.000Z-1-0-crashed",
    ];
    for older in older {
        std::fs::create_dir_all(names.dumps.join(older)).expect("an older dump");
    }
    let folder = recorded(&names, Some("listener:crash"), |guardian| {
        guardian.core_started();
        for _ in 0..2 {
            guardian.expect("decision=Ended(Listener");
            guardian.expect("Crashed(3221225477))");
        }
        // Before the quit, whose bound on what is still being written is no
        // part of this test.
        guardian.expect_count("a minidump was written", 2);
    });
    let files = files(&folder.join(DATABASE)).expect("the recording lists its files");
    let dumps: Vec<&str> = files.listed.iter().map(|(file, _)| &*file.name).collect();
    assert!(dumps.len() >= 2, "{dumps:?}");
    for dump in dumps {
        assert!(
            dump.starts_with("crash-listener-") && dump.ends_with("-crashed.dmp"),
            "{dump}"
        );
        let bytes = std::fs::read(folder.join(dump)).expect("the dump");
        assert!(bytes.starts_with(b"MDMP"), "{dump} is no minidump");
    }
    assert_eq!(files.wrong(), Vec::<String>::new());
    let mut kept = names.dumps();
    kept.sort();
    assert_eq!(kept, older);
    replays(&names, loaded(&folder), &[1]);
}

/// What `core`, Core's log, holds from its thread's take of the quit: each of
/// the thread's lines in a word or two, but for a call's answer, a release and
/// the calls that open a process to read its exit code, then the log's end.
fn quit_of(core: &Log) -> Vec<String> {
    let quits = |kind: &Kind| {
        let Kind::Take(Take::Line(number)) = kind else {
            return false;
        };
        let sent = core.lines.iter().find(|line| line.n == *number);
        matches!(sent.map(|line| &line.line.kind),
            Some(Kind::Send(Sent::Hand { item, .. })) if item.text().contains("Quit"))
    };
    let quit = core.lines.iter().rposition(|line| quits(&line.line.kind));
    let from = &core.lines[quit.expect("Core took the quit")..];
    let thread = from[0].line.th;
    let its = from.iter().filter_map(|line| match &line.line.kind {
        Kind::Stopped(stopped) => Some(format!("stopped {:?}", stopped.why)),
        Kind::End(end) => Some(format!("ended {:?}", end.exit)),
        _ if line.line.th != thread => None,
        Kind::Take(_) => Some("take".to_owned()),
        Kind::Send(Sent::Hand { item, .. }) => Some(format!("send {}", item.text())),
        Kind::Speech(speech) => Some(speech.what.clone()),
        Kind::Typed(Typed(Call::Menu(MenuCall::End { .. }))) => Some("end menu".to_owned()),
        Kind::Typed(Typed(Call::Menu(MenuCall::Ended { .. }))) => Some("menu ended".to_owned()),
        Kind::Typed(Typed(Call::Process(ProcessCall::ExitCode { .. }))) => {
            Some("exit code".to_owned())
        }
        Kind::Returned(_) | Kind::Release(_) | Kind::Typed(Typed(Call::Process(_))) => None,
        other => Some(format!("{other:?}")),
    });
    its.collect()
}

/// Core's quit is recorded in the order it is made: speech cut, its loop over
/// at a quit, the GUI asked to end, the exit sound, the GUI's end, then the takes of what its inbox
/// still brings, each reader's exit with its code among them, and at last why
/// its log stopped. The order is judged from the cut on: a timer of Core's
/// already due as the quit is taken is stepped first, its lines between the
/// take and the cut.
#[test]
fn core_leaves_in_order_and_records_each_readers_exit() {
    on_own_desktop!();
    let names = Names::new("recorded-quit");
    let folder = recorded(&names, None, |guardian| {
        guardian.core_started();
        guardian.expect_once("Core is ready");
    });
    let whole = loaded(&folder);
    let logs = |is: fn(&LogId) -> bool| whole.logs.iter().filter(move |log| is(&log.id));
    let readers = logs(|id| matches!(id, LogId::Reader { .. })).count();
    let core = logs(|id| matches!(id, LogId::Core { .. })).next();
    let mut quit = quit_of(core.expect("Core's log"));
    let cut = quit
        .iter()
        .position(|line| line == "send {\"Cancel\":null}");
    quit.drain(..cut.unwrap_or_else(|| panic!("speech is not cut: {quit:?}")));
    let [begins @ .., stopped, ended] = quit.as_slice() else {
        panic!("too few lines: {quit:?}");
    };
    let (leaves, exits) = begins.split_at(begins.len().min(5));
    let asked = [
        "send {\"Cancel\":null}",
        "Over(Exit(Quit))",
        "end menu",
        "sound",
        "menu ended",
    ];
    assert_eq!(leaves, asked, "{quit:?}");
    assert!(
        exits
            .iter()
            .all(|line| line == "take" || line == "exit code"),
        "{quit:?}"
    );
    let codes = exits.iter().filter(|line| *line == "exit code").count();
    assert!(
        readers > 0 && codes == readers,
        "{readers} readers: {quit:?}"
    );
    assert_eq!([stopped, ended], ["stopped Quit", "ended Code(0)"]);
}
