//! A crash in a recorded run: Core's, whose minidump lies beside the
//! recording, which lists it (`docs/design/crash-dumps.md`, "6. The dump and
//! the trace as one"), and a reader's. Each recording replays as a whole
//! (`docs/design/replay-by-types.md`, "A recording of a crash").

use std::num::NonZeroU32;
use std::path::PathBuf;
use std::time::Instant;

use verbatim_control::client::Client;
use verbatim_process::guardian::job::{Access, ProcessHandle};
use verbatim_recording::closes::closes;
use verbatim_recording::ids::{LogId, ReaderRole};
use verbatim_recording::line::{Exit, Kind, Sent, Take, Typed};
use verbatim_recording::load::{Ending, Folder, Log, Numbered};
use verbatim_recording::threads;
use verbatim_recording_db::{DATABASE, files, load};
use verbatim_scenario_replay::whole::{Checked, check};
use verbatim_windows_calls::api::{Call, MenuCall, ProcessCall};

use super::dumps::ask;
use super::low::launched_after;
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
pub fn loaded(folder: &std::path::Path) -> Folder {
    load(&folder.join(DATABASE)).unwrap_or_else(|error| {
        let account = std::fs::read_to_string(folder.join("recorder.jsonl"));
        panic!("{error}; its account: {account:?}")
    })
}

/// The exit code a test ends a reader with, which no reader ends with itself.
const KILLED: u32 = 0xDEAD;

/// The exit code of an access violation.
const CRASHED: u32 = 0xC000_0005;

/// Whether `log`'s process ended by itself, by its exit code, and that what its
/// threads end with says so too: a reader ended its loops first, its root by
/// Core's end of the pipe and every other told to; and a process that was killed
/// or crashed ended none. A reader Core did not live to read the exit of ended
/// by itself where its log holds its last line, and none says otherwise. None
/// too of a process ended by a code of its own.
fn ended_its_loops(log: &Log) -> Option<bool> {
    let mut ends = closes(log);
    let quits = |main: &[String]| main.last().is_some_and(|end| end == "Quit");
    let Ending::Finalized { exit } = log.ending else {
        panic!("{} has no end: {:?}", log.id, log.ending);
    };
    match exit {
        Exit::Code(KILLED | CRASHED) => {
            let ended = |end: &String| !end.starts_with("a panic");
            assert!(!ends.values().flatten().any(ended), "{}: {ends:?}", log.id);
            return Some(false);
        }
        Exit::Code(0) => {}
        Exit::Unknown if ends.get(threads::MAIN).is_some_and(|main| quits(main)) => {}
        Exit::Code(_) | Exit::Unknown => return None,
    }
    if let LogId::Core { .. } = log.id {
        assert_eq!(ends[threads::CORE], ["Exit", "Quit"]);
        return Some(true);
    }
    let whole = [
        "PipeEnded",
        r#"Reader { code: 0, why: "PipeEnded" }"#,
        "Quit",
    ];
    let main = ends.remove(threads::MAIN).unwrap_or_default();
    let last: Vec<_> = log
        .lines
        .iter()
        .rev()
        .take(4)
        .map(|line| (line.n, &line.line))
        .collect();
    assert_eq!(main, whole, "{}: {last:#?}", log.id);
    assert!(
        ends.contains_key(threads::REGISTRATIONS) && ends.values().all(|end| end == &["Ended"]),
        "{}: {ends:?}",
        log.id
    );
    Some(true)
}

/// How many of the logs of `whole` that `is` names are of a process that ended
/// by itself, and how many of one that was killed or crashed, each ending as
/// [`ended_its_loops`] holds it to.
fn ended(whole: &Folder, is: fn(&LogId) -> bool) -> (usize, usize) {
    let logs = whole.logs.iter().filter(|log| is(&log.id));
    let (clean, cut): (Vec<bool>, Vec<bool>) =
        logs.filter_map(ended_its_loops).partition(|clean| *clean);
    (clean.len(), cut.len())
}

const fn is_core(id: &LogId) -> bool {
    matches!(id, LogId::Core { .. })
}

const fn is_reader(id: &LogId) -> bool {
    matches!(id, LogId::Reader { .. })
}

/// `log` begins with its process line and then its starting thread's, the main
/// thread's, before any other thread's line, and holds other threads' too.
fn begins_with_its_main_thread(log: &Log) {
    let [process, thread, rest @ ..] = log.lines.as_slice() else {
        panic!("two lines at least: {:#?}", log.lines);
    };
    let (process, thread) = (&process.line, &thread.line);
    assert!(matches!(process.kind, Kind::Process(_)), "{process:?}");
    let Kind::Thread(start) = &thread.kind else {
        panic!("the starting thread's line second: {thread:?}");
    };
    assert_eq!(start.name.as_deref(), Some(threads::MAIN), "{start:?}");
    assert_eq!(process.th, thread.th, "the starting thread's");
    let other = |line: &Numbered| line.line.th != thread.th;
    assert!(rest.iter().any(other), "no other thread records");
}

/// The logs of `whole` that end early, each with why.
fn cuts(whole: &Folder) -> Vec<String> {
    let lines = whole.logs.iter().flat_map(|log| {
        let id = log.id;
        log.lines.iter().map(move |line| (id, &line.line.kind))
    });
    let cuts = lines.filter_map(|(id, kind)| match kind {
        Kind::Cut(cut) => Some(format!("{id}: {}", cut.why)),
        _ => None,
    });
    cuts.collect()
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

/// Core's first listener is killed in a recorded run, then Core crashes and is
/// restarted, and Verbatim quits: what each thread's log ends with says so, the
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
        let listener = launched_after(guardian, "verbatim-listener-rewrite.exe", 0);
        let listener = ProcessHandle::open(listener, Access::WatchAndEnd);
        let killed = listener.expect("it opens").terminate(KILLED);
        killed.expect("the listener ends");
        guardian.expect("decision=Exited(");
        // Core alone holds a killed reader's ring, and saves its last lines on
        // its dump thread: a Core that crashes before it has loses them.
        guardian.expect_once("the rest of a process's log was saved");
        inject(&names, InjectedFault::Crash);
        let ended = guardian.expect("Core exited abnormally");
        assert!(ended.contains("Crashed(3221225477)"), "{ended}");
        guardian.core_started();
        // Core's own line, in no fixed order with the guardian's of its start.
        guardian.expect_once(" core-2 info processes [-] Core is ready");
    });

    let whole = loaded(&folder);
    let files = files(&folder.join(DATABASE)).expect("the recording lists its files");
    eprintln!("{files}");
    let dump = format!("crash-core-{core}-1-crash.dmp");
    let listed: Vec<&str> = files.listed.iter().map(|(file, _)| &*file.name).collect();
    assert_eq!(listed, [dump.as_str()]);
    assert_eq!(files.wrong(), Vec::<String>::new());
    let bytes = std::fs::read(folder.join(&dump)).expect("the dump");
    assert!(bytes.starts_with(b"MDMP"), "it is no minidump");
    assert_eq!(names.dumps(), Vec::<String>::new());

    assert_eq!(cuts(&whole), Vec::<String>::new());
    assert_eq!(ended(&whole, is_core), (1, 1));
    let (clean, killed) = ended(&whole, is_reader);
    assert!(clean > 0, "the second Core's readers");
    assert_eq!(killed, 1, "the first Core's listener");
    super::removed::each_line_is_missed(&whole);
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

/// Core is killed in a recorded run just after it took a message from each of
/// its readers: each reader's log goes on to its last line, though no Core was
/// left to save it, and the recording replays.
#[test]
fn a_recording_whose_core_was_killed_just_after_its_readers_messages_is_whole() {
    on_own_desktop!();
    let names = Names::new("recorded-kill");
    let folder = recorded(&names, None, |guardian| {
        let core = guardian.core_started();
        guardian.expect_once("Core is ready");
        let core = ProcessHandle::open(core, Access::WatchAndEnd).expect("it opens");
        let client = Client::connect_pipe_named(&names.control);
        ask(
            &mut client.expect("Core's control pipe"),
            1,
            Instant::now() + bound(),
        );
        core.terminate(KILLED).expect("Core ends");
        guardian.core_started();
        // Core's own line, in no fixed order with the guardian's of its start.
        guardian.expect_once(" core-2 info processes [-] Core is ready");
    });
    let whole = loaded(&folder);
    assert_eq!(cuts(&whole), Vec::<String>::new());
    assert_eq!(ended(&whole, is_core), (1, 1));
    let readers = whole.logs.iter().filter(|log| is_reader(&log.id)).count();
    assert_eq!(
        ended(&whole, is_reader),
        (readers, 0),
        "each to its last line"
    );
    replays(&names, whole, &[1, 2]);
}

/// Every listener of a recorded run panics at its first turn, contained, then
/// crashes, and Core replaces the first: the recording, with each crashed
/// listener's pipe's end and exit in it, its panic the last thing its root's
/// log says, replays as a whole.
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
    let folder = recorded(&names, Some("listener:caught-panic-crash"), |guardian| {
        guardian.core_started();
        for _ in 0..2 {
            guardian.expect("decision=Ended(Listener");
            guardian.expect("Crashed(3221225477))");
        }
        // Before the quit, whose bound on what is still being written is no
        // part of this test.
        guardian.expect_count("a minidump was written", 2);
    });
    let whole = loaded(&folder);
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
    let (_, crashed) = ended(&whole, is_reader);
    assert!(crashed >= 2, "{crashed} listeners crashed");
    let listeners = whole.logs.iter().filter_map(|log| match log.id {
        LogId::Reader {
            role: ReaderRole::Listener,
            peer,
            ..
        } => Some((peer, log)),
        _ => None,
    });
    let mut listeners: Vec<_> = listeners.collect();
    listeners.sort_by_key(|(peer, _)| *peer);
    // One whose launch was under way as Core took the quit is never Core's: it
    // reads no exit of it, and holds no ring to save.
    if let Some((_, last)) = listeners.last()
        && last.ending
            == (Ending::Finalized {
                exit: Exit::Unknown,
            })
    {
        listeners.pop();
    }
    assert!(listeners.len() >= 2, "Core took the exit of each other");
    for (_, log) in listeners {
        assert_eq!(ended_its_loops(log), Some(false), "{}", log.id);
        let root = &closes(log)[threads::MAIN];
        assert_eq!(root, &["a panic caught by start fault"], "{}", log.id);
    }
    super::removed::each_line_is_missed(&whole);
    replays(&names, whole, &[1]);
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
/// at an exit, the GUI asked to end, the exit sound, the GUI's end, then the
/// takes of what its inbox still brings, each reader's exit with its code among
/// them, and at last why its log stopped. The order is judged from the quit's
/// cut on, the last there is: a timer of Core's already due as the quit is
/// taken is stepped first, its lines between the take and that cut, a cut and
/// speech of its own among them. The clock read for the quit's own step comes
/// after those, so a timer's cut is never taken for a quit's that is missing.
#[test]
fn core_leaves_in_order_and_records_each_readers_exit() {
    on_own_desktop!();
    let names = Names::new("recorded-quit");
    let folder = recorded(&names, None, |guardian| {
        guardian.core_started();
        guardian.expect_once("Core is ready");
    });
    let whole = loaded(&folder);
    assert_eq!(ended(&whole, is_core), (1, 0));
    let (readers, cut) = ended(&whole, is_reader);
    let known = whole.logs.iter().filter(|log| is_reader(&log.id)).count();
    assert_eq!(
        (readers, cut),
        (known, 0),
        "a quit ends every reader's loops"
    );
    for reader in whole.logs.iter().filter(|log| is_reader(&log.id)) {
        begins_with_its_main_thread(reader);
    }
    let core = whole.logs.iter().find(|log| is_core(&log.id));
    let mut quit = quit_of(core.expect("Core's log"));
    let cut = quit
        .iter()
        .rposition(|line| line == "send {\"Cancel\":null}");
    quit.drain(..cut.unwrap_or_else(|| panic!("speech is not cut: {quit:?}")));
    let [begins @ .., stopped, ended] = quit.as_slice() else {
        panic!("too few lines: {quit:?}");
    };
    let (leaves, exits) = begins.split_at(begins.len().min(5));
    let asked = [
        "send {\"Cancel\":null}",
        "Over(Exit)",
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
    super::removed::each_line_is_missed(&whole);
}
