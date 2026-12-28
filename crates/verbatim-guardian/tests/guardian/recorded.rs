//! A crash in a recorded run: Core's, whose minidump lies beside the
//! recording, which lists it (`books/dev/src/explanation/design/dumps.md`, "What
//! a dump holds"), and a reader's. Each recording replays as a whole
//! (`books/dev/src/explanation/design/recording.md`, "The replay").

use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use verbatim_control::client::Client;
use verbatim_process::guardian::job::{Access, Child, ProcessHandle, children};
use verbatim_recording::account::{ACCOUNT, Account};
use verbatim_recording::closes::closes;
use verbatim_recording::copying::{LOGS, frames_file};
use verbatim_recording::ids::{LogId, ReaderRole};
use verbatim_recording::line::{Exit, Kind, Over, Sent, Take, Typed};
use verbatim_recording::load::{Ending, Folder, Log, Numbered};
use verbatim_recording::threads;
use verbatim_recording_db::{DATABASE, files, load};
use verbatim_scenario_replay::recording::{Process, Role};
use verbatim_scenario_replay::whole::{Checked, Checks, Of, check};
use verbatim_windows_calls::api::{Call, MenuCall, ProcessCall};

use super::copies::copy_folder;
use super::desktop::replaying;
use super::dumps::ask;
use super::low::launched_after;
use super::removed::each_line_is_missed;
use super::traces::dumps_all;
use super::{BOUND, GUARDIAN, Guardian, InjectedFault, Names, bound, inject, pid_of, quit};

/// The executable of a listener.
pub const LISTENER: &str = "verbatim-listener-rewrite.exe";
/// The executable of an outpost.
const OUTPOST: &str = "verbatim-outpost-rewrite.exe";

/// The executable of Core.
const CORE: &str = "verbatim-core-rewrite.exe";

/// Waits until `holds`.
pub fn waits(what: &str, holds: impl Fn() -> bool) {
    let until = Instant::now() + bound();
    while !holds() {
        assert!(Instant::now() < until, "{what} is not there");
        std::thread::yield_now();
    }
}

/// Waits until the copier of the process whose log's name begins with `log` has begun
/// its file in `folder`.
pub fn copied(folder: &Path, log: &str) {
    waits(log, || begun(folder, log));
}

/// Whether the copier of the process whose log's name begins with `log` has begun its
/// file in `folder`.
fn begun(folder: &Path, log: &str) -> bool {
    let files = std::fs::read_dir(folder.join(LOGS)).into_iter().flatten();
    files.flatten().any(|file| {
        let name = file.file_name();
        let named = name.to_str().is_some_and(|name| name.starts_with(log));
        named && file.path().metadata().is_ok_and(|file| file.len() > 0)
    })
}

/// Waits until Core `core` runs a reader, and the copier of each that it runs has begun
/// its file in `folder`. Core has its readers launched on a thread of their own, so with
/// its GUI up, or ready, it may run none yet. A stop waits for Core's own copier alone,
/// and names a reader whose copier had not, and one whose process is gone by then has no
/// file, so a test that counts on the readers' logs waits for this before it stops, quits
/// or ends one.
pub fn readers_copied(folder: &Path, core: u32) {
    let core = ProcessHandle::open(core, Access::Watch).expect("Core opens");
    waits("a reader's file", || {
        let started = children(&core).expect("Core's processes");
        let readers = started.into_iter().filter_map(|child| {
            // One not opened, or with no image, has ended.
            let Child::Watched { pid, process } = child else {
                return None;
            };
            let image = process.image().unwrap_or_default();
            let role = if image.ends_with(LISTENER) {
                "listener"
            } else if image.ends_with(OUTPOST) {
                "outpost"
            } else {
                return None;
            };
            Some(begun(folder, &format!("{role}-{pid}-")))
        });
        let begun: Vec<bool> = readers.collect();
        !begun.is_empty() && begun.into_iter().all(|begun| begun)
    });
}

/// The Core `guardian` runs, which has started.
fn core_of(guardian: &Guardian) -> u32 {
    let guardian = ProcessHandle::open(guardian.child.id(), Access::Watch);
    let started = children(&guardian.expect("the guardian opens")).expect("its processes");
    let core = started.into_iter().find_map(|child| match child {
        Child::Watched { pid, process } => {
            let image = process.image().unwrap_or_default();
            image.ends_with(CORE).then_some(pid)
        }
        Child::Unopened { .. } => None,
    });
    core.expect("a Core that runs")
}

/// The folder of a run recorded as Verbatim runs, its harness given `fault`,
/// from Core's start through `during` to Verbatim's quit, and sealed.
pub fn recorded(names: &Names, fault: Option<&str>, during: impl FnOnce(&mut Guardian)) -> PathBuf {
    ends_recorded(names, recording(names, fault), during).0
}

/// Goes on with a recorded run through `during` to Verbatim's quit, once each reader
/// that runs then is in the recording: its folder, sealed, and the launch's whole
/// log.
pub fn ends_recorded(
    names: &Names,
    (mut guardian, recorder, folder): (Guardian, ProcessHandle, PathBuf),
    during: impl FnOnce(&mut Guardian),
) -> (PathBuf, Vec<String>) {
    during(&mut guardian);
    readers_copied(&folder, core_of(&guardian));
    quit(names);
    assert_eq!(guardian.exited(), 0);
    // It seals the folder once the guardian has ended.
    guardian.recorder_exited(&recorder, &folder);
    (folder, guardian.whole_log().to_vec())
}

/// A run recorded as Verbatim runs, its harness given `fault`: its guardian,
/// its recording process and its folder.
pub fn recording(names: &Names, fault: Option<&str>) -> (Guardian, ProcessHandle, PathBuf) {
    recording_at(GUARDIAN.as_ref(), names, fault, "info")
}

/// [`recording`], by the guardian at `exe`, its `RUST_LOG` `filter`.
pub fn recording_at(
    exe: &Path,
    names: &Names,
    fault: Option<&str>,
    filter: &str,
) -> (Guardian, ProcessHandle, PathBuf) {
    let copies = names.copies();
    std::fs::create_dir_all(&copies).expect("a folder for the recording");
    let folder = copies.join("recording");
    let path = folder.to_str().expect("a path of text");
    let arguments = ["--record", "detailed", "--record-folder", path];
    let mut guardian = Guardian::filtered(exe, names, (&arguments, fault), filter);
    let recorder = guardian.expect("the recording process started");
    let recorder = ProcessHandle::open(pid_of(&recorder), Access::Watch).expect("it opens");
    (guardian, recorder, folder)
}

/// The recording sealed in `folder`, loaded.
pub fn loaded(folder: &Path) -> Folder {
    load(&folder.join(DATABASE)).unwrap_or_else(|error| {
        let account = std::fs::read_to_string(folder.join(ACCOUNT));
        let sealing = account.as_ref().map(|account| {
            let account = serde_json::from_str::<Account>(account);
            account.map(|account| account.unsealed(folder))
        });
        // Logs whose headers differ are those of programs of two builds.
        panic!(
            "why it is not sealed: {sealing:?}; {error}; its account: {account:?}. Where a header differs, a program beside the guardian is of another build: build every program its manifest declares under `runs`"
        )
    })
}

/// The exit code a test ends a reader with, which no reader ends with itself.
pub const KILLED: u32 = 0xDEAD;

/// The exit code of an access violation.
const CRASHED: u32 = 0xC000_0005;

/// Whether `log`'s process ended by itself, by its exit code, and that what its
/// threads end with says so too: a reader ended its loops first, its root by
/// Core's end of the pipe and every other told to; and a process that was killed
/// or crashed ended none. A reader Core did not live to read the exit of ended
/// by itself where its log holds its last line, and none says otherwise. None
/// too of a process ended by a code of its own, or one a stop left running.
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
        Exit::Code(_) | Exit::Unknown | Exit::RanOn => return None,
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
pub fn cuts(whole: &Folder) -> Vec<String> {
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
pub fn replays(names: &Names, whole: Folder, generations: &[u32]) {
    let dumps = names.dumps();
    let checked = check(whole, Of::Opened, Checks::Restores).expect("it splits by its Cores");
    let found: Vec<u32> = checked.iter().map(|part| part.generation.get()).collect();
    assert_eq!(found, generations);
    for part in checked {
        let Checked {
            generation,
            readers,
            base,
            not_run,
            outcome,
        } = part;
        assert!(readers > 0, "Core {generation} had readers");
        assert_eq!((base, not_run), (None, Vec::new()), "Core {generation}");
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
    let made = made_on_own_desktop!(|made: &Path| {
        let names = Names::new("recorded-crash");
        let mut core = 0;
        let folder = recorded(&names, None, |guardian| {
            core = guardian.core_started();
            guardian.expect_once("Core is ready");
            let listener = launched_after(guardian, LISTENER, 0);
            readers_copied(&names.copies().join("recording"), core);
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
        copy_folder(&folder, &made.join("recording"));
    });
    replaying(move || {
        let whole = loaded(&made.join("recording"));
        each_line_is_missed(&whole);
        replays(
            &Names::new("recorded-crash-replays"),
            whole.clone(),
            &[1, 2],
        );
        fail_with_the_other_cores_readers(whole);
    });
}

/// Holds that each Core of the recording `swapped` fails to replay with the
/// other's readers.
fn fail_with_the_other_cores_readers(mut swapped: Folder) {
    for log in &mut swapped.logs {
        if let LogId::Reader { generation, .. } = &mut log.id {
            *generation = NonZeroU32::new(3 - generation.get()).expect("the other Core's");
        }
    }
    for part in check(swapped, Of::Opened, Checks::Restores).expect("it splits by its Cores") {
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

/// Verbatim starts with a synthesizer its settings do not name, in a recorded run:
/// it says so once, after what it says of its start, whose sound its folder lacks,
/// and the replay says the same, its words in the place of the sounds too.
#[test]
fn a_start_with_another_synthesizer_is_said_once_and_replays_as_a_whole() {
    on_own_desktop!();
    let names = Names::new("recorded-synth");
    let exe = super::copies::copied(&names, "[speech]\nsynthesizer = \"absent\"\n");
    let (folder, _) = ends_recorded(
        &names,
        recording_at(&exe, &names, None, "info"),
        |guardian| {
            guardian.core_started();
            guardian.expect_once("Core is ready");
        },
    );
    let whole = loaded(&folder);
    let core = whole.logs.iter().find(|log| is_core(&log.id));
    let said = core.expect("Core's log").lines.iter().filter_map(|line| {
        let Kind::Send(Sent::Hand { item, .. }) = &line.line.kind else {
            return None;
        };
        let item: serde_json::Value = serde_json::from_str(item.text()).unwrap();
        let items = item.pointer("/Say/sequence/items")?.as_array()?;
        let words = items.iter().filter_map(|item| item.get("Text")?.as_str());
        Some(words.collect::<Vec<_>>().join(" "))
    });
    let queued: Vec<String> = said.collect();
    let absent = "absent could not be started. Using eSpeak NG.";
    let first: Vec<&str> = queued.iter().take(2).map(String::as_str).collect();
    assert_eq!(first, ["Verbatim started", "Recording enabled"]);
    assert_eq!(queued.last().map(String::as_str), Some("Exiting Verbatim"));
    assert_eq!(queued.iter().filter(|text| *text == absent).count(), 1);
    replays(&names, whole, &[1]);
}

/// Core is killed in a recorded run just after it took a message from each of
/// its readers: each reader's log goes on to its last line, though no Core was
/// left to save it, and the recording replays. Core's own file is gone by then, as if
/// Core had died before its copier made it: its guardian makes it of the ring.
#[test]
fn a_recording_whose_core_was_killed_just_after_its_readers_messages_is_whole() {
    on_own_desktop!();
    let names = Names::new("recorded-kill");
    let folder = recorded(&names, None, |guardian| {
        let pid = guardian.core_started();
        guardian.expect_once("Core is ready");
        copied(&names.copies().join("recording"), "core-");
        readers_copied(&names.copies().join("recording"), pid);
        let core = ProcessHandle::open(pid, Access::WatchAndEnd).expect("it opens");
        let client = Client::connect_pipe_named(&names.control);
        ask(
            &mut client.expect("Core's control pipe"),
            1,
            Instant::now() + bound(),
        );
        let logs = names.copies().join("recording").join(LOGS);
        let file = logs.join(frames_file(LogId::Core {
            pid: NonZeroU32::new(pid).expect("a process id"),
            generation: NonZeroU32::MIN,
        }));
        std::fs::remove_file(file).expect("Core's file goes");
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

/// `DumpRecorder` in a recorded run is answered with a dump as in any run, which
/// changes nothing of the recording.
#[test]
fn a_dump_asked_of_a_core_that_records_is_an_ordinary_one() {
    on_own_desktop!();
    let names = Names::new("recorded-dump");
    let folder = recorded(&names, None, |guardian| {
        let pid = guardian.core_started();
        guardian.expect_once("Core is ready");
        let client = Client::connect_pipe_named(&names.control);
        dumps_all(&names, &mut client.expect("Core's control pipe"), pid);
    });
    let whole = loaded(&folder);
    assert_eq!(cuts(&whole), Vec::<String>::new());
    replays(&names, whole, &[1]);
}

/// A reader killed while its Core hangs, which its guardian then ends: no
/// process that held its ring lives to save its rest, so its log is cut and
/// says so, and no other log is. The guardian's log says why it ended that Core:
/// three reads that found one turn, and its end, in it, that nobody asked for.
#[test]
fn a_reader_killed_just_before_its_core_ends_has_its_log_cut() {
    on_own_desktop!();
    let names = Names::new("recorded-both");
    let mut listener = 0;
    let folder = recorded(&names, None, |guardian| {
        let core = guardian.core_started();
        guardian.expect_once("Core is ready");
        listener = launched_after(guardian, LISTENER, 0);
        readers_copied(&names.copies().join("recording"), core);
        inject(&names, InjectedFault::Hang);
        let process = ProcessHandle::open(listener, Access::WatchAndEnd).expect("it opens");
        process.terminate(KILLED).expect("the listener ends");
        guardian.core_started();
        // Core's own line, in no fixed order with the guardian's of its start.
        guardian.expect_once(" core-2 info processes [-] Core is ready");
    });
    let whole = loaded(&folder);
    let guardian = whole.logs.iter().find(|log| log.id == LogId::Guardian);
    let guardian = guardian.expect("the guardian's log");
    let judged = super::judged::of(guardian);
    let began = super::judged::turn_of(&judged, 1);
    let second = verbatim_model::CORE_ACTIVITY_LIMIT;
    let read = guardian
        .lines
        .iter()
        .find(|line| matches!(line.line.kind, Kind::Guardian(_)));
    let read = read.expect("the turn's second read").line.t;
    let lasted = Duration::from_micros(read.checked_sub(began).expect("it began before"));
    assert!(lasted >= second && lasted < BOUND, "{lasted:?}");
    let hung = r#"end 1 {"ended":{"hung":"in_a_turn"},"asked":"unasked","session":"going","counted":1,"then":"restart"}"#;
    let leaves = r#"leaves "core_ended""#;
    let quit = super::judged::quit_line(2);
    assert_eq!(judged[3..], [hung, &quit, leaves, "stopped"]);
    let cuts = cuts(&whole);
    let [cut] = cuts.as_slice() else {
        panic!("one log is cut: {cuts:?}");
    };
    assert!(cut.starts_with(&format!("listener-{listener}-1-")), "{cut}");
}

/// The guardian is killed in a recorded run, so its job ends Core and the
/// readers: nobody saves what their rings still hold, and the recording process
/// seals what was copied, each log with its last line or cut and saying why.
///
/// Left out of a coverage build, whose jobs do not kill on close: nothing
/// would end Core (`books/dev/src/how-to/coverage.md`).
#[test]
#[cfg_attr(
    coverage,
    ignore = "a coverage build's job does not end Core at the guardian's exit"
)]
fn a_recorded_run_whose_guardian_was_killed_is_sealed_with_its_logs_cut() {
    on_own_desktop!();
    let names = Names::new("recorded-guardian-kill");
    let (mut guardian, recorder, folder) = recording(&names, None);
    let core = guardian.core_started();
    guardian.expect_once("Core is ready");
    readers_copied(&folder, core);
    guardian.child.kill().expect("the guardian ends");
    guardian.recorder_exited(&recorder, &folder);
    let whole = loaded(&folder);
    let cuts = cuts(&whole);
    let is_cut = |log: &Log| {
        cuts.iter()
            .any(|cut| cut.starts_with(&format!("{}:", log.id)))
    };
    for log in &whole.logs {
        let quit = |line: &Numbered| matches!(line.line.kind, Kind::Stopped(_));
        assert_ne!(is_cut(log), log.lines.iter().any(quit), "{}", log.id);
        if !is_reader(&log.id) {
            assert!(is_cut(log), "{} had no time to quit", log.id);
        }
    }
    assert!(whole.logs.iter().any(|log| is_core(&log.id)));
    assert!(whole.logs.iter().any(|log| is_reader(&log.id)));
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
        // Each crashes only once its copier has made its file, so each has a log.
        guardian.expect_count("the rest of a process's log was saved log=listener-", 2);
        let rest = |line: &&String| {
            line.contains("the rest of a process's log was") && line.contains("log=listener-")
        };
        let crashed = guardian.log.iter().filter(rest).count();
        // Before the quit, whose bound on what is still being written is no
        // part of this test. Each one's dump is written after its rest.
        guardian.expect_count("a minidump was written", crashed);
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
    each_line_is_missed(&whole);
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
            Some(Kind::Send(Sent::Hand { item, .. })) if item.text().contains("\"Quit\""))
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
/// at an exit, the guardian told of the quit, the GUI asked to end, speech told of the quit, the exit reported and its sound, the GUI's end, then the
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
    // The one `guardian` line of an ordinary run, so that no change fills
    // recordings with them unseen.
    let judged = super::judged::in_folder(&folder);
    let leaves = r#"leaves "core_ended""#;
    assert_eq!(judged, [&super::judged::quit_line(1), leaves, "stopped"]);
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
    let core = core.expect("Core's log");
    let process = Process::of(core.clone());
    let speech = process.thread_as(Role::Speech).expect("speech's thread");
    let last = process.threads[&speech].lines.last();
    let last = last.map(|place| &core.lines[*place].line.kind);
    assert_eq!(last, Some(&Kind::Over(Over::Ended)), "speech's last line");
    let mut quit = quit_of(core);
    let cut = quit
        .iter()
        .rposition(|line| line == "send \"StopAllSpeech\"");
    quit.drain(..cut.unwrap_or_else(|| panic!("speech is not cut: {quit:?}")));
    let [begins @ .., stopped, ended] = quit.as_slice() else {
        panic!("too few lines: {quit:?}");
    };
    let (leaves, exits) = begins.split_at(begins.len().min(8));
    // The exit's own line, which says which sound it is.
    let exit = leaves.get(5).map_or("", String::as_str);
    let reported = "send {\"Sound\":{\"earcon\":\"Exit\",";
    assert!(exit.starts_with(reported), "{quit:?}");
    let asked = [
        "send \"StopAllSpeech\"",
        "Over(Exit)",
        r#"send {"quitting":"set"}"#,
        "end menu",
        "send \"Quitting\"",
        exit,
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
    each_line_is_missed(&whole);
}
