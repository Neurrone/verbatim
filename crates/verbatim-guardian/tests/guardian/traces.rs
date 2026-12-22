//! Dumps of the trace (`docs/design/trace.md`, "4. Dumps"), from real
//! processes: Core launched by the guardian with `--trace`, its readers
//! launched kept by Core's shell. The guardian's dump of a dead Core holds
//! Core's section alone, beside its minidump; Core's shell's, at a reader's
//! defect or when asked, holds Core's and every live reader's. Each ring
//! loads, and holds its own process's start lines.

use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

use verbatim_control::client::Client;
use verbatim_control::protocol::{Frame, ReplyPayload, Request};
use verbatim_process::arguments::GENERATION;
use verbatim_recording::closes::closes;
use verbatim_recording::dump::{
    CopyRecord, DUMP_FILE, DumpRecord, INPUT_INFIX, KEPT, PART, ring_file,
};
use verbatim_recording::ids::{LogId, ReaderRole};
use verbatim_recording::line::Kind;
use verbatim_recording::load::{Dumped, Log, load_dump};
use verbatim_recording::ring::unbegun;
use verbatim_recording::start::Start;
use verbatim_recording::threads;
use verbatim_recording::utf16::Utf16;
use windows::Win32::System::Threading::THREAD_PRIORITY_HIGHEST;

use super::{Guardian, Names, quit};

impl Names {
    /// The minidumps written so far.
    pub(super) fn dmps(&self) -> Vec<String> {
        self.dumps()
            .into_iter()
            .filter(|name| {
                Path::new(name)
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("dmp"))
            })
            .collect()
    }

    /// The dump folders of `prefix`'s kind written so far, in time order.
    fn folders(&self, prefix: &str) -> Vec<PathBuf> {
        self.dumps()
            .into_iter()
            .filter(|name| name.starts_with(prefix))
            .map(|name| self.dumps.join(name))
            .filter(|path| path.is_dir())
            .collect()
    }

    /// The panicking inputs written beside `folder`.
    fn inputs(&self, folder: &Path) -> Vec<PathBuf> {
        let name = folder.file_name().unwrap().to_str().unwrap();
        let prefix = format!("{name}{INPUT_INFIX}");
        self.dumps()
            .into_iter()
            .filter(|entry| entry.starts_with(&prefix))
            .map(|entry| self.dumps.join(entry))
            .collect()
    }
}

/// A dump's record, read from its folder.
fn record(folder: &Path) -> DumpRecord {
    let text = std::fs::read(folder.join(DUMP_FILE)).expect("the dump's record");
    DumpRecord::parse(&text).expect("a dump's record")
}

/// Loads `log`'s ring from `folder`.
fn load(folder: &Path, log: LogId) -> Log {
    let image = std::fs::read(folder.join(ring_file(log))).expect("the ring's image");
    match load_dump(log, &image).expect("the ring loads") {
        Dumped::FromStart(log)
        | Dumped::NoWholeCheckpoint { log, .. }
        | Dumped::FromCheckpoint { log, .. } => log,
    }
}

/// Loads `log`'s ring from `folder` and checks its start lines: its
/// `process` line, of the log's own process and role, and for Core of its
/// own generation, then its starting thread's.
fn assert_starts(folder: &Path, log: LogId) {
    let loaded = load(folder, log);
    let kinds: Vec<&Kind> = loaded.lines.iter().map(|line| &line.line.kind).collect();
    let [Kind::Process(process), Kind::Thread(_), ..] = kinds.as_slice() else {
        panic!("{log}'s start lines: {kinds:?}");
    };
    assert_eq!(Some(process.pid), log.pid(), "{log}'s own process");
    match (log, &process.start) {
        (LogId::Core { generation, .. }, Start::Core(core)) => {
            let given = core
                .arguments
                .iter()
                .skip_while(|argument| **argument != Utf16::from(GENERATION))
                .nth(1);
            assert_eq!(
                given,
                Some(&Utf16::from(generation.to_string().as_str())),
                "{log}'s own generation: {:?}",
                core.arguments
            );
        }
        (
            LogId::Reader {
                role: ReaderRole::Listener,
                ..
            },
            Start::Listener { .. },
        )
        | (
            LogId::Reader {
                role: ReaderRole::Outpost,
                ..
            },
            Start::Outpost { .. },
        ) => {}
        (log, start) => panic!("{log}'s ring holds another role's start: {start:?}"),
    }
}

/// Each reader's section in `record` names the Core generation of the
/// dump's Core section.
fn assert_one_generation(record: &DumpRecord) {
    let generations: Vec<_> = record
        .sections
        .iter()
        .map(|section| section.log.generation())
        .collect();
    assert!(
        generations.windows(2).all(|pair| pair[0] == pair[1]),
        "{record:?}"
    );
}

/// No dump of Core's trace was written: Core ended as asked, or was
/// replaced.
pub(super) fn assert_no_core_dump(names: &Names) {
    let core: Vec<String> = names
        .dumps()
        .into_iter()
        .filter(|name| name.starts_with("core-"))
        .collect();
    assert_eq!(core, Vec::<String>::new());
}

/// Every one of the guardian's `count` dumps of Core's trace, named for
/// `reason`: each holds Core's section alone, ended, copied, whose ring
/// holds Core's start lines; and beside each a minidump of its name when
/// `minidump`. Gives the folders.
pub(super) fn assert_core_traces(
    names: &Names,
    count: usize,
    reason: &str,
    minidump: bool,
) -> Vec<PathBuf> {
    let folders = names.folders("core-");
    assert_eq!(folders.len(), count, "{:?}", names.dumps());
    for folder in &folders {
        let name = folder.file_name().unwrap().to_str().unwrap();
        assert!(name.ends_with(&format!("-{reason}")), "{name}");
        let dmp = folder.with_file_name(format!("{name}.dmp"));
        assert_eq!(dmp.is_file(), minidump, "{}", dmp.display());
        let record = record(folder);
        let [section] = record.sections.as_slice() else {
            panic!("Core's section alone: {record:?}");
        };
        assert!(matches!(section.log, LogId::Core { .. }), "{record:?}");
        assert!(section.ended, "Core had ended");
        assert!(
            matches!(section.copy, CopyRecord::Copied { .. }),
            "{record:?}"
        );
        assert_starts(folder, section.log);
    }
    folders
}

/// [`assert_core_traces`] of the dumps kept of three Cores that each left
/// one: the newest, by the guardian's own count of its dumps.
pub(super) fn assert_newest_core_traces(
    names: &Names,
    reason: &str,
    minidump: bool,
) -> Vec<PathBuf> {
    let folders = assert_core_traces(names, KEPT, reason, minidump);
    for (folder, n) in folders.iter().rev().zip([2, 1, 0]) {
        let name = folder.file_name().unwrap().to_str().unwrap();
        assert!(name.ends_with(&format!("-{n}-{reason}")), "{name}");
    }
    folders
}

/// What Core's thread ends with in each Core's dump in `folders`: `ends`.
pub(super) fn assert_core_ends(folders: &[PathBuf], ends: &[&str]) {
    for folder in folders {
        let log = load(folder, record(folder).sections[0].log);
        assert_eq!(closes(&log)[threads::CORE], ends, "{}", log.id);
    }
}

/// A panic on Core's thread at `InjectFault`: each Core's dump has a
/// panicking input beside it, the `take` its turn began at, which names
/// the hand-off line in Core's ring that holds the fault.
pub(super) fn assert_the_panicking_request(names: &Names, folders: &[PathBuf]) {
    for folder in folders {
        let inputs = names.inputs(folder);
        let [input] = inputs.as_slice() else {
            panic!(
                "one panicking input beside {}: {inputs:?}",
                folder.display()
            );
        };
        let text = std::fs::read_to_string(input).expect("the input");
        let taken = text
            .split_once(r#""tk":{"line":"#)
            .and_then(|(_, rest)| rest.split(|c: char| !c.is_ascii_digit()).next())
            .and_then(|digits| digits.parse::<u64>().ok())
            .unwrap_or_else(|| panic!("a take: {text}"));
        let section = &record(folder).sections[0];
        let log = load(folder, section.log);
        let handed = log
            .lines
            .iter()
            .find(|line| line.n.get() == taken)
            .unwrap_or_else(|| panic!("line {taken} in Core's ring"));
        let handed = handed.line.text().expect("its text");
        assert!(
            handed.contains(r#"{"InjectFault":"panic_core"}"#),
            "{handed}"
        );
    }
}

/// The `at`th little-endian 32-bit word from byte `from` of a minidump.
fn word(bytes: &[u8], from: usize, at: usize) -> u32 {
    let at = from + 4 * at;
    u32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"))
}

/// Where the stream of `kind` begins in a minidump, by its directory
/// (`MINIDUMP_HEADER`, `MINIDUMP_DIRECTORY`).
fn stream(bytes: &[u8], kind: u32) -> Option<usize> {
    assert!(bytes.starts_with(b"MDMP"), "it is no minidump");
    let directory = usize::try_from(word(bytes, 0, 3)).expect("an offset");
    (0..usize::try_from(word(bytes, 0, 2)).expect("a count"))
        .map(|entry| directory + 12 * entry)
        .find(|&entry| word(bytes, entry, 0) == kind)
        .map(|entry| usize::try_from(word(bytes, entry, 2)).expect("an offset"))
}

/// The thread and the code of a minidump's `ExceptionStream`.
fn exception_in(bytes: &[u8]) -> Option<(u32, u32)> {
    stream(bytes, 6).map(|at| (word(bytes, at, 0), word(bytes, at, 2)))
}

/// The ids of a minidump's `ThreadListStream`, 48 bytes each.
fn threads_in(bytes: &[u8]) -> Vec<u32> {
    let at = stream(bytes, 3).expect("a thread list");
    (0..usize::try_from(word(bytes, at, 0)).expect("a count"))
        .map(|thread| word(bytes, at + 4 + 48 * thread, 0))
        .collect()
}

/// A reader of `role` crashed: Core's shell dumped its section, ended,
/// with Core's, live, each ring holding its own process's start lines, save
/// that of a live reader launched just before the copy, which may not have
/// begun it; and, where it ran its exception filter, its minidump of the
/// dump's name, whose exception is `exception` on one of its threads. Every
/// reader of `role` ends so, and each dump deletes an older one, so Verbatim
/// is ended first, and the newest whole dump it left is read.
pub(super) fn assert_a_reader_s_dump(
    mut guardian: Guardian,
    names: &Names,
    role: &str,
    exception: Option<u32>,
) {
    guardian.expect("a dump was written");
    quit(names);
    assert_eq!(guardian.exited(), 0);
    let mut folders = names.folders("trace-");
    folders.retain(|folder| !folder.to_string_lossy().ends_with(PART));
    let folder = folders.last().expect("a dump of the trace");
    let minidump = PathBuf::from(format!("{}.dmp", folder.display()));
    let found = minidump.exists().then(|| {
        let bytes = std::fs::read(&minidump).expect("the minidump");
        let (thread, code) = exception_in(&bytes).expect("an exception stream");
        assert!(
            threads_in(&bytes).contains(&thread),
            "{thread} is no thread of it"
        );
        code
    });
    assert_eq!(found, exception, "{}", minidump.display());
    let record = record(folder);
    let core = record
        .sections
        .iter()
        .find(|section| matches!(section.log, LogId::Core { .. }))
        .expect("Core's section");
    assert!(!core.ended, "Core runs");
    let reader = record
        .sections
        .iter()
        .find(|section| section.ended)
        .expect("the ended reader's section");
    assert!(
        reader.log.to_string().starts_with(role),
        "{role}: {record:?}"
    );
    assert_one_generation(&record);
    for section in &record.sections {
        assert!(
            matches!(section.copy, CopyRecord::Copied { .. }),
            "{record:?}"
        );
        let started = section.ended || matches!(section.log, LogId::Core { .. });
        let image = std::fs::read(folder.join(ring_file(section.log))).expect("the ring's image");
        if started || !unbegun(&image) {
            assert_starts(folder, section.log);
        }
    }
}

/// `DumpRecorder`, asked of the Core `pid` by `client`, is answered with the
/// folder of a dump in the dumps folder, which holds its section and its live
/// readers'.
pub fn dumps_all(names: &Names, client: &mut Client, pid: u32) {
    let frame = client.request(Request::DumpRecorder).expect("the reply");
    let Frame::Reply {
        payload: ReplyPayload::DumpRecorder { path },
        ..
    } = frame
    else {
        panic!("a dump's folder: {frame:?}");
    };
    let folder = PathBuf::from(path);
    assert_eq!(folder.parent(), Some(names.dumps.as_path()));
    let record = record(&folder);
    assert!(
        record.sections.len() >= 2,
        "Core's and a reader's: {record:?}"
    );
    let core = record.sections.first().expect("Core's section first");
    assert_eq!(core.log.pid(), NonZeroU32::new(pid), "{record:?}");
    assert_one_generation(&record);
    for section in &record.sections {
        assert!(!section.ended, "every process runs: {record:?}");
        assert_starts(&folder, section.log);
    }
}

/// `DumpRecorder` in a run that does not record.
#[test]
fn a_dump_asked_of_core_holds_its_section_and_its_readers() {
    let names = Names::new("dump-asked");
    let mut guardian = Guardian::start(&names, &[], None);
    let pid = guardian.core_started();
    // Readiness: the listener and the spare outposts run, so that each
    // reader's ring has begun; a launch alone left the listener's section
    // unbegun at the copy.
    guardian.expect_once("Core is ready");
    let mut client = Client::connect_pipe_named(&names.control).expect("Core's control pipe");
    dumps_all(&names, &mut client, pid);
    quit(&names);
    assert_eq!(guardian.exited(), 0);
}

/// `DumpRecorder` asked on two connections before either's answer is read:
/// each connection is answered with the folder of a dump of its own, whole.
/// That one thread writes both in turn is the dump writer's own test
/// (`verbatim-process`, `crash::writer`).
#[test]
fn two_dumps_asked_at_once_are_each_written_and_answered() {
    let names = Names::new("dump-two");
    let mut guardian = Guardian::start(&names, &[], None);
    guardian.core_started();
    guardian.expect_once("Core is ready");
    let mut clients =
        [(); 2].map(|()| Client::connect_pipe_named(&names.control).expect("Core's control pipe"));
    for client in &mut clients {
        client
            .send(Request::DumpRecorder)
            .expect("the dump is asked");
    }
    let mut folders = clients.map(|mut client| {
        let frame = client.next_frame().expect("the dump's answer");
        let Frame::Reply {
            payload: ReplyPayload::DumpRecorder { path },
            ..
        } = frame
        else {
            panic!("a dump's folder: {frame:?}");
        };
        PathBuf::from(path)
    });
    // Which connection's request reached Core first is not known.
    folders.sort();
    assert_eq!(folders.to_vec(), names.folders("trace-"));
    for (folder, n) in folders.iter().zip(0..) {
        let name = folder.file_name().unwrap().to_str().unwrap();
        assert!(name.ends_with(&format!("-{n}-asked")), "{name}");
        assert_one_generation(&record(folder));
    }
    quit(&names);
    assert_eq!(guardian.exited(), 0);
}

/// `DumpRecorder` on one connection, its dump written and held back from its
/// answer, then `Quit` on another, whose exit lets the dump go: the dump is
/// answered before the connection closes, its folder is whole, and no part is
/// left. A connection's own requests are answered one at a time, so a `Quit`
/// on the dump's connection would wait for its answer. The dump thread is let
/// go at Core's thread's priority, lent as the exit begins, since its bound
/// runs from there.
#[test]
fn a_dump_unanswered_as_core_quits_is_answered() {
    let names = Names::new("dump-quit");
    let mut guardian = Guardian::start(&names, &[], Some("core:hold-dumps-to-exit"));
    let mut client = a_dump_held(&names, &mut guardian);
    quit(&names);
    let path = loop {
        match client.next_frame() {
            Ok(Frame::Reply {
                payload: ReplyPayload::DumpRecorder { path },
                ..
            }) => break PathBuf::from(path),
            Ok(_) => {}
            Err(error) => panic!("the connection closed with no dump's answer: {error}"),
        }
    };
    assert_eq!(guardian.exited(), 0);
    assert_one_generation(&record(&path));
    let name = path.file_name().unwrap().to_str().unwrap();
    assert_eq!(names.dumps(), [name], "the whole dump, and no part");
    let log = guardian.whole_log();
    let held = log
        .iter()
        .find(|line| line.contains("a dump held for a test is answered"))
        .unwrap_or_else(|| panic!("it was not held:\n{log:#?}"));
    let at_cores = format!("priority={}", THREAD_PRIORITY_HIGHEST.0);
    assert!(
        held.contains(&at_cores),
        "not at Core's thread's priority: {held}"
    );
    let left = |line: &String| line.contains(LEFT_AT_THE_BOUND);
    assert!(!log.iter().any(left), "{log:#?}");
}

/// A dump still held at Core's exit bound is given up: Core says so in its
/// log and ends as at any quit, and the connection closes with no answer.
#[test]
fn a_dump_held_past_cores_exit_bound_is_given_up() {
    let names = Names::new("dump-given-up");
    let mut guardian = Guardian::start(&names, &[], Some("core:hold-dumps"));
    let mut client = a_dump_held(&names, &mut guardian);
    quit(&names);
    while let Ok(frame) = client.next_frame() {
        assert!(
            !matches!(
                frame,
                Frame::Reply {
                    payload: ReplyPayload::DumpRecorder { .. },
                    ..
                }
            ),
            "{frame:?}"
        );
    }
    guardian.expect(LEFT_AT_THE_BOUND);
    guardian.expect("Core has quit");
    assert_eq!(guardian.exited(), 0);
    assert_no_core_dump(&names);
}

/// Core's line of a dump it left unfinished at its exit bound.
const LEFT_AT_THE_BOUND: &str = "a dump was still being written at Core's exit bound";

/// Asks the Core of `guardian`, whose start fault holds dumps, for one, and
/// waits until it is written: the connection it was asked on.
fn a_dump_held(names: &Names, guardian: &mut Guardian) -> Client {
    guardian.core_started();
    guardian.expect_once("Core is ready");
    let mut client = Client::connect_pipe_named(&names.control).expect("Core's control pipe");
    client
        .send(Request::DumpRecorder)
        .expect("the dump is asked");
    guardian.expect("a dump was written");
    client
}
