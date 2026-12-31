//! The dump thread, writing real snapshots and sections into folders of each
//! test's own. The sections hold no ring, so each one's copy is noted as
//! failed and its dump still written.

use std::num::{NonZeroU32, NonZeroU64};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::thread::ThreadId;
use std::time::Duration;

use verbatim_recording::dump::{KEPT, PART, minidump_file, ring_file};
use verbatim_recording::extra::{CrashDump, DumpReason, DumpedProcess};
use verbatim_recording::ids::LogId;
use verbatim_recording::load::load_dump;
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::unrecorded;
use verbatim_recording::ring::{SLOT_BYTES, ring};
use verbatim_test_temp::TempFolder;
use verbatim_win32::section::Section;
use windows::Win32::System::Threading::{THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_NORMAL};

use super::*;
use crate::crash::{CrashReason, CrashRecord, Minidump, Snapshot, Stacks};
use crate::guardian::job::{Access, GenerationJob, ProcessHandle};
use crate::recording::dump::{Destination, Kind, Named, ToCopy};
use crate::recording::trace::Traced;
use crate::scheduling::{ThreadPriority, own_priority, prioritize_current_thread};

/// How long a test waits for what must come.
const BOUND: Duration = Duration::from_secs(10);

/// The generation the tests' Core is of.
const GENERATION: NonZeroU32 = NonZeroU32::MIN;

/// A process standing for a Core, which runs until its job is dropped.
struct Target {
    _job: GenerationJob,
    process: ProcessHandle,
    pid: NonZeroU32,
}

impl Target {
    fn start() -> Self {
        let job = GenerationJob::create().expect("a job");
        let system = std::env::var_os("SystemRoot").expect("SystemRoot");
        let exe = Path::new(&system).join("System32").join("PING.EXE");
        let (process, pid) = job
            .start(&exe, "-n 120 127.0.0.1".as_ref(), &[])
            .expect("started");
        Self {
            _job: job,
            process,
            pid: NonZeroU32::new(pid).expect("a process id"),
        }
    }

    /// Its minidump, as of a crash that left `record`.
    fn minidump(&self, record: Option<CrashRecord>) -> Minidump {
        Minidump {
            name: CrashDump::new(DumpedProcess::core(self.pid, GENERATION), DumpReason::Crash),
            stacks: Stacks::Taken {
                snapshot: Snapshot::capture(&self.process, self.pid.get(), unrecorded())
                    .expect("the snapshot"),
                record,
            },
        }
    }
}

/// One section with no ring.
fn section() -> Vec<ToCopy> {
    let log = LogId::Core {
        pid: NonZeroU32::MIN,
        generation: GENERATION,
    };
    vec![ToCopy {
        traced: Traced::new(log, Section::new(64 * 1024).expect("a section")),
        ended: true,
    }]
}

/// A dump of `minidump` and a section into the dumps folder `folder`.
fn kept(folder: &Path, minidump: Option<Minidump>) -> Dump {
    let named = Named {
        kind: Kind::Core,
        pid: 7,
        reason: "test",
    };
    let to = Destination::Dumps(folder.to_owned());
    Dump::of(&to, named, minidump, section()).expect("something to write")
}

/// Sends `dump` to `writer`, giving what becomes of it.
fn sent(writer: &mut DumpWriter, dump: Dump) -> Receiver<Written> {
    let (tell, told) = channel();
    writer.write(dump, move |written| {
        tell.send(written).expect("the test waits");
    });
    told
}

/// Waits for `writer`'s dumps, which nothing holds.
fn finished(writer: DumpWriter) {
    assert_eq!(writer.finish(Instant::now() + BOUND), WriterEnd::Done);
}

/// The entries of `folder`, in order.
fn entries(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .expect("the folder reads")
        .map(|entry| entry.expect("an entry").file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// The name of the folder of `written`'s sections.
fn trace_name(written: &Written) -> String {
    let path = written.trace.as_ref().expect("a trace").as_ref().unwrap();
    path.file_name().unwrap().to_str().unwrap().to_owned()
}

fn assert_minidump(path: &Path) {
    let bytes = std::fs::read(path).expect("the minidump");
    assert!(bytes.starts_with(b"MDMP"), "{} is none", path.display());
}

/// Each step of a dump is a line of the process that makes it, and the dump of that
/// process's own log, which holds the write of itself still open, loads.
#[test]
fn a_dumps_steps_are_lines_and_its_writers_own_log_loads_from_it() {
    let target = Target::start();
    let folder = TempFolder::new("writer-lines");
    let log = LogId::Core {
        pid: NonZeroU32::MIN,
        generation: GENERATION,
    };
    let own = Section::new(1 << 20).expect("a section");
    let (sink, store) = ring(own.map().expect("a view"), SLOT_BYTES).expect("a ring");
    let memory = Memory::teeing(log, Box::new(sink), Box::new(store)).expect("a recorder");
    let snapshot = Snapshot::capture(&target.process, target.pid.get(), memory.recorder);
    let minidump = Minidump {
        name: CrashDump::new(
            DumpedProcess::core(target.pid, GENERATION),
            DumpReason::Crash,
        ),
        stacks: Stacks::Taken {
            snapshot: snapshot.expect("the snapshot"),
            record: None,
        },
    };
    let named = Named {
        kind: Kind::Trace,
        pid: 7,
        reason: "test",
    };
    let sections = vec![ToCopy {
        traced: Traced::new(log, own),
        ended: false,
    }];
    let to = Destination::Dumps(folder.path().to_owned());
    let dump = Dump::of(&to, named, Some(minidump), sections).expect("something to write");
    let mut writer = DumpWriter::new(memory.recorder);
    let told = sent(&mut writer, dump);
    let written = told.recv_timeout(BOUND).expect("told");
    finished(writer);

    let typed = |lines: Vec<(&'static str, String)>| {
        let calls = lines.into_iter().filter(|(kind, _)| *kind == "typed");
        let name = |line: &str| line.split('"').nth(1).expect("a name").to_owned();
        calls.map(|(_, line)| name(&line)).collect::<Vec<_>>()
    };
    let steps = ["snapshot", "prune", "write", "free", "write"];
    let steps = steps.map(|step| format!("outside dump {step}"));
    let lines = memory.written().expect("its lines");
    let answered = lines.iter().filter(|(kind, _)| *kind == "returned").count();
    assert_eq!((typed(lines), answered), (steps.to_vec(), steps.len()));

    let trace = written.trace.expect("a trace").expect("written");
    let image = std::fs::read(trace.join(ring_file(log))).expect("its own ring");
    let dumped = load_dump(log, &image).expect("it loads");
    let kinds: Vec<_> = dumped
        .lines
        .iter()
        .map(|one| one.line.kind.name())
        .collect();
    let answered = kinds.iter().filter(|kind| **kind == "returned").count();
    assert_eq!(kinds.last(), Some(&"typed"), "{kinds:?}");
    assert_eq!(answered, steps.len() - 1, "{kinds:?}");
}

/// Two dumps sent at once are written one after the other, in their order,
/// on one thread at normal priority, since who asked for one waits for it, and
/// each is told.
#[test]
fn dumps_sent_at_once_are_written_in_turn_on_one_thread_and_each_told() {
    let folder = TempFolder::new("writer-two");
    let mut writer = DumpWriter::new(unrecorded());
    let (tell, told) = channel::<(String, ThreadId, i32)>();
    for _ in 0..2 {
        let tell = tell.clone();
        writer.write(kept(folder.path(), None), move |written| {
            let from = std::thread::current().id();
            tell.send((trace_name(&written), from, own_priority()))
                .expect("the test waits");
        });
    }
    let [first, second] = [(); 2].map(|()| told.recv_timeout(BOUND).expect("each is told"));
    assert!(first.0.ends_with("-7-0-test"), "{}", first.0);
    assert!(second.0.ends_with("-7-1-test"), "{}", second.0);
    assert_eq!(first.1, second.1, "one thread");
    assert_eq!(first.2, THREAD_PRIORITY_NORMAL.0);
    finished(writer);
    assert_eq!(entries(folder.path()), [first.0, second.0]);
}

/// A record whose exception is at an address the process does not have, as
/// a crashing or hostile child can write, still leaves a whole minidump, in
/// the dumps folder beside its trace and in a recording's folder alone.
#[test]
fn an_unreadable_exception_address_still_leaves_a_minidump() {
    let record = CrashRecord {
        thread: verbatim_model::ThreadId::new(7).unwrap(),
        reason: CrashReason::Exception {
            pointers: NonZeroU64::new(0x1000),
        },
    };
    let target = Target::start();
    let mut writer = DumpWriter::new(unrecorded());

    let dumps = TempFolder::new("writer-bad-address");
    let dump = kept(dumps.path(), Some(target.minidump(Some(record))));
    let written = sent(&mut writer, dump).recv_timeout(BOUND).unwrap();
    let minidump = written.minidump.as_ref().expect("a minidump").as_ref();
    assert_minidump(minidump.unwrap());
    let name = trace_name(&written);
    assert!(name.ends_with("-7-0-crash"), "{name}");
    assert_eq!(entries(dumps.path()), [name.clone(), minidump_file(&name)]);

    let recording = TempFolder::new("writer-bad-address-recorded");
    let named = Named {
        kind: Kind::Core,
        pid: 7,
        reason: "test",
    };
    let dump = Dump::of(
        &Destination::Recording(recording.to_path_buf()),
        named,
        Some(target.minidump(Some(record))),
        Vec::new(),
    );
    let written = sent(&mut writer, dump.unwrap()).recv_timeout(BOUND);
    assert_minidump(&written.unwrap().minidump.unwrap().unwrap());
    let name = format!("crash-core-{}-{GENERATION}-crash.dmp", target.pid);
    assert_eq!(entries(recording.path()), [name]);
    finished(writer);
}

/// Has Windows refuse new files, and no folder, in `folder`, or takes that
/// back.
fn refuse_files(folder: &Path, rule: &[&str]) {
    let done = std::process::Command::new("icacls")
        .arg(folder)
        .args(rule)
        .output()
        .expect("icacls runs");
    assert!(done.status.success(), "{done:?}");
}

/// A minidump that cannot be written, its file refused, is told, and the
/// trace of the same dump is still written.
#[test]
fn a_minidump_that_cannot_be_written_leaves_the_trace() {
    let target = Target::start();
    let folder = TempFolder::new("writer-no-minidump");
    refuse_files(folder.path(), &["/deny", "*S-1-1-0:(WD)"]);
    let mut writer = DumpWriter::new(unrecorded());
    let dump = kept(folder.path(), Some(target.minidump(None)));
    let written = sent(&mut writer, dump).recv_timeout(BOUND).unwrap();
    refuse_files(folder.path(), &["/remove:d", "*S-1-1-0"]);
    let why = written.minidump.as_ref().expect("a minidump").as_ref();
    assert_eq!(why.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(entries(folder.path()), [trace_name(&written)]);
    finished(writer);
}

/// A minidump whose snapshot's clone something else ended is told as failed,
/// though Windows writes one with no memory from it and gives no error, and
/// the trace of the same dump is still written.
#[test]
fn a_minidump_of_a_clone_ended_from_outside_fails_and_leaves_the_trace() {
    let target = Target::start();
    let folder = TempFolder::new("writer-ended-clone");
    let minidump = target.minidump(None);
    let Stacks::Taken { snapshot, .. } = &minidump.stacks else {
        panic!("a snapshot taken");
    };
    let clone = snapshot.clone_pid().expect("the clone's pid");
    let clone = ProcessHandle::open(clone, Access::WatchAndEnd).expect("the clone opens");
    clone.terminate(1).expect("the clone is ended");
    assert!(clone.wait_exit(BOUND).expect("the wait"));
    let mut writer = DumpWriter::new(unrecorded());
    let dump = kept(folder.path(), Some(minidump));
    let written = sent(&mut writer, dump).recv_timeout(BOUND).unwrap();
    let why = written.minidump.as_ref().expect("a minidump").as_ref();
    let why = why.unwrap_err().to_string();
    assert!(why.contains("the snapshot's clone was ended"), "{why}");
    let name = trace_name(&written);
    let part = format!("{}{PART}", minidump_file(&name));
    assert_eq!(entries(folder.path()), [name, part]);
    finished(writer);
}

/// Of one dump more than are kept, the oldest goes with both its files, and
/// each of the newest keeps both.
#[test]
fn the_newest_dumps_keep_their_minidump_and_their_trace() {
    let target = Target::start();
    let folder = TempFolder::new("writer-newest");
    let mut writer = DumpWriter::new(unrecorded());
    let names: Vec<String> = (0..=KEPT)
        .map(|_| {
            let dump = kept(folder.path(), Some(target.minidump(None)));
            trace_name(&sent(&mut writer, dump).recv_timeout(BOUND).unwrap())
        })
        .collect();
    finished(writer);
    let newest: Vec<String> = names[1..]
        .iter()
        .flat_map(|name| [name.clone(), minidump_file(name)])
        .collect();
    assert_eq!(entries(folder.path()), newest);
}

/// A dump that fails is told so once and is not tried again: with its
/// folder writable afterwards, the next dump alone is written there.
#[test]
fn a_dump_that_fails_is_not_tried_again() {
    let folder = TempFolder::new("writer-fails");
    let dumps = folder.path().join("dumps");
    std::fs::write(&dumps, "a file where the folder goes").unwrap();
    let mut writer = DumpWriter::new(unrecorded());
    let failed = sent(&mut writer, kept(&dumps, None));
    let failed = failed.recv_timeout(BOUND).unwrap();
    let why = failed.trace.expect("a trace").unwrap_err();
    assert_eq!(why.kind(), io::ErrorKind::AlreadyExists, "{why}");
    std::fs::remove_file(&dumps).unwrap();
    let next = sent(&mut writer, kept(&dumps, None));
    let next = trace_name(&next.recv_timeout(BOUND).unwrap());
    finished(writer);
    assert!(next.ends_with("-7-1-test"), "{next}");
    assert_eq!(entries(&dumps), [next]);
}

/// With no dump sent there is no thread to wait for, and with one the exit
/// waits until it is written and told.
#[test]
fn the_exit_waits_for_each_dump_sent() {
    // A bound already past, so that anything waited for would show.
    assert_eq!(
        DumpWriter::new(unrecorded()).finish(Instant::now()),
        WriterEnd::Done
    );

    let folder = TempFolder::new("writer-exit");
    let mut writer = DumpWriter::new(unrecorded());
    let told: Vec<Receiver<Written>> = (0..2)
        .map(|_| sent(&mut writer, kept(folder.path(), None)))
        .collect();
    finished(writer);
    let names: Vec<String> = told
        .iter()
        .map(|told| trace_name(&told.try_recv().expect("told before the exit")))
        .collect();
    assert_eq!(entries(folder.path()), names);
}

/// A writer whose every dump is told has none left at a bound already past,
/// though its thread waits for another.
#[test]
fn a_dump_told_is_not_still_being_written_at_a_bound_already_past() {
    let folder = TempFolder::new("writer-told");
    let mut writer = DumpWriter::new(unrecorded());
    writer.write(kept(folder.path(), None), |_written| {});
    let State::Running { last, .. } = &writer.state else {
        panic!("the thread runs");
    };
    assert_eq!(
        last.recv_timeout(BOUND),
        Err(RecvTimeoutError::Disconnected),
        "the dump is told"
    );
    assert_eq!(writer.finish(Instant::now()), WriterEnd::Done);
}

/// A dump sent and not told is still being written, at a bound already past
/// too, though the dump before it was told.
#[test]
fn a_dump_not_told_is_still_being_written_at_a_bound_already_past() {
    let folder = TempFolder::new("writer-untold");
    let mut writer = DumpWriter::new(unrecorded());
    let first = sent(&mut writer, kept(folder.path(), None));
    first.recv_timeout(BOUND).expect("the first is told");
    let (telling, reached) = channel();
    let (release, held) = channel::<()>();
    writer.write(kept(folder.path(), None), move |_written| {
        telling.send(()).expect("the test waits");
        // The test's end lets it go.
        let _ = held.recv();
    });
    reached.recv_timeout(BOUND).expect("the second is written");
    assert_eq!(writer.finish(Instant::now()), WriterEnd::StillWriting);
    drop(release);
}

/// A dump the exit waits for is written at the waiting thread's priority, so
/// that other programs' work holds up neither. The exit's bound is already
/// past, so that it has lent its priority and returned once the dump is let
/// go.
#[test]
fn a_dump_the_exit_waits_for_runs_at_the_waiters_priority() {
    let folder = TempFolder::new("writer-lent");
    let mut writer = DumpWriter::new(unrecorded());
    let (tell, told) = channel();
    let (release, held) = channel::<()>();
    writer.write(kept(folder.path(), None), move |_written| {
        let _ = held.recv();
        tell.send(own_priority()).expect("the test waits");
    });
    prioritize_current_thread(ThreadPriority::Highest).expect("prioritized");
    assert_eq!(writer.finish(Instant::now()), WriterEnd::StillWriting);
    drop(release);
    let lent = told.recv_timeout(BOUND).expect("the dump is told");
    assert_eq!(lent, THREAD_PRIORITY_HIGHEST.0);
}

/// A panic on the dump thread answers, by its drop, the dump it was at, the
/// one queued behind it and one sent after it, whose drop on the sender's
/// thread waits for no snapshot, though its own never comes; the exit then
/// waits for nothing.
#[test]
fn a_panic_on_the_dump_thread_answers_every_dump_by_its_drop() {
    let folder = TempFolder::new("writer-panics");
    let mut writer = DumpWriter::new(unrecorded());
    let (release, held) = channel::<()>();
    writer.write(kept(folder.path(), None), move |_written| {
        // Until the second is queued.
        let _ = held.recv();
        panic!("on purpose");
    });
    let queued = sent(&mut writer, kept(folder.path(), None));
    drop(release);
    let answered = Err(RecvTimeoutError::Disconnected);
    assert_eq!(queued.recv_timeout(BOUND).map(drop), answered);
    let (stuck, _never) = crate::crash::watch::tests::stuck();
    let minidump = Minidump {
        name: CrashDump::new(
            DumpedProcess::core(NonZeroU32::MIN, GENERATION),
            DumpReason::Crash,
        ),
        stacks: Stacks::Coming(stuck),
    };
    let after = sent(&mut writer, kept(folder.path(), Some(minidump)));
    assert_eq!(after.recv_timeout(BOUND).map(drop), answered);
    assert_eq!(writer.finish(Instant::now()), WriterEnd::Done);
}

/// A snapshot that never comes costs its own minidump alone: the trace of
/// its dump is written, and so is the next dump, both parts of it, while the
/// capture is still held.
#[test]
fn a_stuck_capture_costs_its_own_minidump_alone() {
    let folder = TempFolder::new("writer-stuck");
    let mut writer = DumpWriter::new(unrecorded());
    let (stuck, held) = crate::crash::watch::tests::stuck();
    let minidump = Minidump {
        name: CrashDump::new(
            DumpedProcess::core(NonZeroU32::MIN, GENERATION),
            DumpReason::Crash,
        ),
        stacks: Stacks::Coming(stuck),
    };
    let first = sent(&mut writer, kept(folder.path(), Some(minidump)));
    let target = Target::start();
    let next = kept(folder.path(), Some(target.minidump(None)));
    let next = sent(&mut writer, next);
    let first = first.recv_timeout(BOUND).unwrap();
    let missed = first.minidump.as_ref().expect("a minidump").as_ref();
    let missed = missed.unwrap_err().to_string();
    assert!(missed.contains("did not come"), "{missed}");
    let next = next.recv_timeout(BOUND).unwrap();
    next.minidump
        .as_ref()
        .expect("a minidump")
        .as_ref()
        .unwrap();
    let (first, next) = (trace_name(&first), trace_name(&next));
    let minidump = minidump_file(&next);
    assert_eq!(entries(folder.path()), [first, next, minidump]);
    drop(held);
    finished(writer);
}

/// The variable that makes this test's process the writer's, naming its
/// dumps folder.
const OWNER: &str = "VERBATIM_DUMP_WRITER_OWNER";

/// A write that never returns holds the exit until its bound alone, and
/// its thread then ends with its process.
#[test]
fn a_write_that_never_returns_holds_the_exit_until_the_bound_alone() {
    if let Some(folder) = std::env::var_os(OWNER) {
        // The writer's process: its thread is held for good as it tells of
        // its dump, and the process ends with it held.
        let mut writer = DumpWriter::new(unrecorded());
        let (telling, told) = channel();
        writer.write(kept(&PathBuf::from(folder), None), move |_written| {
            telling.send(()).expect("the main thread waits");
            loop {
                std::thread::park();
            }
        });
        told.recv().expect("the dump is written");
        let end = writer.finish(Instant::now() + Duration::from_millis(10));
        std::process::exit(match end {
            WriterEnd::StillWriting => 0,
            WriterEnd::Done => 1,
        });
    }
    let folder = TempFolder::new("writer-held");
    let mut owner = std::process::Command::new(std::env::current_exe().expect("this test"))
        .args([
            "--exact",
            "crash::writer::tests::a_write_that_never_returns_holds_the_exit_until_the_bound_alone",
        ])
        .env(OWNER, folder.path())
        .spawn()
        .expect("the owner runs");
    let process = ProcessHandle::open(owner.id(), Access::Watch).expect("the owner opens");
    let ended = process.wait_exit(BOUND).expect("the wait");
    if !ended {
        owner.kill().expect("the owner is ended");
    }
    assert!(ended, "the held write held its process");
    assert_eq!(owner.wait().expect("its exit").code(), Some(0));
    assert_eq!(entries(folder.path()).len(), 1);
}
