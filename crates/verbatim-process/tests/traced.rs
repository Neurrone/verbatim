//! A traced process's ring, copied by its parent after it ended
//! (`docs/design/trace.md`, "5. Load and replay"): each test runs this
//! executable again as a child that inherits a section, as a reader
//! inherits Core's, takes it as a traced process takes its own and writes
//! lines, blobs and a caught panic through a recorder whose sink tees into
//! memory and into its ring. Once the child has ended, the parent copies
//! the section through its own view: the dump's loaded log equals the
//! memory's, and wrapped, it holds the memory's start and its newest lines
//! with the numbers between them counted as overwritten; the panic's slot
//! holds its input line. A last test launches the child as Core's shell
//! launches a reader, through `launch_kept` with its section, and the
//! child starts its recorder as a traced process does, through
//! `start::start` with the recording its line names: the parent's copy
//! holds the child's start lines.

// Tests may panic and expect freely.
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::num::{NonZeroU32, NonZeroU64};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::recorder::{Carrier, KeyLines as _};

use verbatim_process::crash::{DumpWriter, WriterEnd};
use verbatim_process::guardian::job::start_outside_jobs;
use verbatim_process::recording::args::Recording;
use verbatim_process::recording::dump::{Destination, Dump, Kind as DumpKind, Named, ToCopy};
use verbatim_process::recording::start::{Build, Starting, start};
use verbatim_process::recording::trace::{SectionValue, Traced};
use verbatim_recording::blob::Hash;
use verbatim_recording::dump::{CopyRecord, DUMP_FILE, DumpRecord, SlotRecord, ring_file};
use verbatim_recording::files::Disk;
use verbatim_recording::ids::{LogId, ReaderRole};
use verbatim_recording::line::{Apartment, Backtrace, Kind, PanicCatch};
use verbatim_recording::load::{Dumped, Log, Numbered, load_dump, load_log};
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::{Waits, hash_of};
use verbatim_recording::ring::{Held, Input, SLOT_BYTES, Slot, copy, parse_slots, ring};
use verbatim_recording::utf16::Utf16;
use verbatim_test_temp::TempFolder;
use verbatim_win32::section::Section;
use verbatim_windows_calls::api::{FilesApi as _, Recorded};

/// The log the child writes.
const LOG: LogId = LogId::Core {
    pid: NonZeroU32::MIN,
    generation: NonZeroU32::MIN,
};

/// The start region's last line: the `process` and `thread` lines.
const START: u64 = 2;

/// The section: its header, a small start region, the panic slots and a
/// ring of about half a MiB.
const SECTION_BYTES: usize = 1 << 20;

/// The files the child reads, each stored as a blob.
const FILES: [(&str, usize); 3] = [("a.bin", 16), ("b.bin", 3000), ("c.bin", 700)];

/// The bytes of the file `name`, `len` long.
fn content(name: &str, len: usize) -> Vec<u8> {
    name.bytes().cycle().take(len).collect()
}

/// The child's argument `key=value`, passed after the test's name, which
/// the test harness takes as a filter that matches nothing.
fn argument(key: &str) -> Option<String> {
    std::env::args().find_map(|argument| {
        argument
            .strip_prefix(key)
            .and_then(|rest| rest.strip_prefix('='))
            .map(str::to_owned)
    })
}

/// The section this child's line names after `--`, which the test harness
/// takes as filters that match nothing, taken as a traced process's parse
/// takes it; none when the line names none.
fn inherited() -> Option<verbatim_process::recording::trace::InheritedSection> {
    let line: Vec<OsString> = std::env::args_os()
        .skip_while(|argument| argument != "--")
        .skip(1)
        .collect();
    match Recording::take(line).expect("the line's recording").0 {
        Recording::Traced { section, .. } => Some(section),
        Recording::Off => None,
    }
}

/// The test harness's arguments that run the child test `name` alone,
/// then `--` and the traced recording of `section`.
fn child_line(name: &str, section: &Section) -> OsString {
    let mut line = OsString::from(format!(
        "{name} --exact --ignored --nocapture --test-threads=1 --"
    ));
    line.push(
        Recording::Traced {
            section: SectionValue::of(section),
            folder: None,
        }
        .arguments(),
    );
    line
}

/// Runs this executable as the child, inheriting `section`, writing
/// `steps` steps, reading its files from `folder` and writing the memory's
/// log to `out`; waits for its end.
fn run_child(section: &Section, steps: u64, folder: &Path, out: &Path) {
    let mut line = OsString::from("traced.exe ");
    line.push(format!("steps={steps} folder="));
    line.push(folder.as_os_str());
    line.push(" out=");
    line.push(out.as_os_str());
    line.push(" ");
    line.push(child_line("child_writes_a_traced_log", section));
    ran(section, &line);
}

/// Runs this executable by `line` as a child inheriting `section`, to its end
/// with code 0.
fn ran(section: &Section, line: &OsString) {
    let exe = std::env::current_exe().expect("this test's executable");
    let (child, _) = start_outside_jobs(&exe, line, &[section.handle()]).expect("the child starts");
    assert!(
        child.wait_exit(Duration::from_secs(10)).expect("a wait"),
        "the child ended"
    );
    assert!(
        matches!(child.exit(), verbatim_process::ExitRead::Exited(0)),
        "the child succeeded: {:?}",
        child.exit()
    );
}

/// The child: takes its section, writes through a teeing recorder, and
/// writes the memory's log out. Run alone, with no section, it does
/// nothing.
#[test]
#[ignore = "run by the tests below as their child"]
fn child_writes_a_traced_log() {
    let Some(section) = inherited() else {
        return;
    };
    let steps: u64 = argument("steps").unwrap().parse().unwrap();
    let folder = PathBuf::from(argument("folder").unwrap());
    let out = PathBuf::from(argument("out").unwrap());
    let section = section.take().expect("the inherited section");
    let (sink, store) = ring(section.map().expect("a view"), SLOT_BYTES).unwrap();
    let memory = Memory::teeing(LOG, Box::new(sink), Box::new(store)).unwrap();
    let recorder = memory.recorder;
    std::thread::scope(|scope| {
        for _ in 0..3 {
            scope.spawn(|| {
                for step in 0..steps / 2 {
                    recorder.clock(step);
                }
            });
        }
        let mut disk = Recorded::new(Disk, recorder);
        for step in 0..steps {
            recorder.clock(step);
            if step % 10 == 0 {
                recorder.input();
            }
            if step % 50 == 0 {
                let (name, _) = FILES[usize::try_from(step / 50).unwrap() % FILES.len()];
                let path = Utf16::of_path(&folder.join(name)).unwrap();
                let Ok(_read) = disk.read(&path);
            }
            if step % 97 == 0 {
                Carrier::of(recorder).lost(NonZeroU64::MIN);
            }
        }
    });
    recorder.input();
    recorder.panic(
        ("boom", "traced.rs:1:1"),
        PanicCatch::Caught {
            edge: "the child".to_owned(),
        },
        || Backtrace::NotCaptured,
        Waits::ForTheLock,
    );
    std::fs::write(out, memory.bytes()).unwrap();
}

/// What the child wrote: its memory's log, and the dump of its section,
/// copied once it ended, loaded; with the panic slots' copy.
fn traced(steps: u64) -> (Log, Dumped, Vec<Slot>) {
    let folder = TempFolder::new("traced");
    let mut blobs: BTreeMap<Hash, Vec<u8>> = BTreeMap::new();
    for (name, len) in FILES {
        let bytes = content(name, len);
        std::fs::write(folder.path().join(name), &bytes).unwrap();
        blobs.insert(hash_of(&bytes), bytes);
    }
    let out = folder.path().join("memory.jsonl");
    let section = Section::new(SECTION_BYTES).unwrap();
    run_child(&section, steps, folder.path(), &out);
    let view = section.map().unwrap();
    assert_eq!(
        view.len(),
        SECTION_BYTES,
        "the size the parent's view reads"
    );
    let copied = copy(view.words());
    let written = std::fs::read(&out).unwrap();
    let written = load_log(LOG, &written, &blobs).unwrap();
    let dumped = load_dump(LOG, &copied.bytes()).unwrap();
    let slots = parse_slots(&copied).unwrap();
    assert_eq!(slots.rejected, None);
    (written, dumped, slots.slots)
}

/// The text of `log`'s line `n`.
fn text_of(log: &Log, n: NonZeroU64) -> Vec<u8> {
    let numbered = log.lines.iter().find(|line| line.n == n).unwrap();
    numbered.line.text().unwrap().into_bytes()
}

/// The one slot filled holds the panic's input line: the `take` before it.
fn assert_the_panics_input_held(written: &Log, slots: &[Slot]) {
    let last = written.lines.last().unwrap();
    assert_eq!(last.line.kind.name(), "panic");
    let input = NonZeroU64::new(last.n.get() - 1).unwrap();
    assert_eq!(
        slots.first(),
        Some(&Slot::Held(Held {
            panic: last.n,
            input,
            content: Input::Copied(text_of(written, input)),
        })),
        "the panic's slot"
    );
    assert!(slots.iter().skip(1).all(|slot| *slot == Slot::Empty));
}

#[test]
fn an_unwrapped_trace_loads_as_the_log_its_process_wrote() {
    let (written, dumped, slots) = traced(400);
    let Dumped::FromStart(log) = dumped else {
        panic!("an unwrapped ring replays from its start");
    };
    assert_eq!(log.header, written.header);
    assert_eq!(log.lines, written.lines, "every line, in its order");
    assert_eq!(log.blobs, written.blobs, "every blob");
    assert_eq!(written.blobs.len(), FILES.len());
    assert_the_panics_input_held(&written, &slots);
}

#[test]
fn a_wrapped_trace_loads_its_window_after_the_overwritten_numbers() {
    let (written, dumped, slots) = traced(20_000);
    let Dumped::NoWholeCheckpoint { log, overwritten } = dumped else {
        panic!("a wrapped ring has no checkpoint before its window");
    };
    let overwritten = overwritten.expect("lines were overwritten");
    assert_eq!(overwritten.first.get(), START + 1, "after the start region");
    let hole_end = START + overwritten.count.get();
    let expected: Vec<Numbered> = written
        .lines
        .iter()
        .filter(|line| line.n.get() <= START || line.n.get() > hole_end)
        .cloned()
        .collect();
    assert!(
        expected.len() > 1000,
        "a window of {} lines",
        expected.len()
    );
    assert_eq!(log.header, written.header);
    assert_eq!(log.lines, expected, "the start, then the window's lines");
    assert_the_panics_input_held(&written, &slots);
}

/// The dump of a traced child that ended after a caught panic: its folder
/// holds the record and its ring's image, which loads as the log the
/// child wrote, and the panic's input is in a file beside the folder.
#[test]
fn a_dump_holds_an_ended_child_s_ring_and_its_panicking_input_beside_it() {
    let folder = TempFolder::new("dumped");
    for (name, len) in FILES {
        std::fs::write(folder.path().join(name), content(name, len)).unwrap();
    }
    let out = folder.path().join("memory.jsonl");
    let section = Section::new(SECTION_BYTES).unwrap();
    run_child(&section, 400, folder.path(), &out);
    let dumps = folder.path().join("dumps");
    let named = Named {
        kind: DumpKind::Trace,
        pid: 7,
        reason: "test",
    };
    let sections = vec![ToCopy {
        traced: Traced::new(LOG, section),
        ended: true,
    }];
    let dump = Dump::of(&Destination::Dumps(dumps.clone()), named, None, sections).unwrap();
    let (tell, told) = std::sync::mpsc::channel();
    let mut writer = DumpWriter::default();
    writer.write(dump, move |written| tell.send(written).unwrap());
    let path = told.recv().unwrap().trace.expect("a trace").unwrap();
    assert_eq!(
        writer.finish(Instant::now() + Duration::from_secs(10)),
        WriterEnd::Done
    );
    assert_eq!(path.parent(), Some(dumps.as_path()));
    let name = path.file_name().unwrap().to_str().unwrap().to_owned();
    let record = DumpRecord::parse(&std::fs::read(path.join(DUMP_FILE)).unwrap()).unwrap();
    let [section] = record.sections.as_slice() else {
        panic!("one section: {record:?}");
    };
    assert_eq!((section.log, section.ended), (LOG, true));
    let CopyRecord::Copied { written, slots, .. } = &section.copy else {
        panic!("copied: {section:?}");
    };
    assert!(*written > 0, "the ring's frames");
    let [
        SlotRecord::Written {
            slot: 0,
            panic,
            input,
            file,
        },
    ] = slots.as_slice()
    else {
        panic!("the panic's slot written: {slots:?}");
    };
    let blobs: BTreeMap<Hash, Vec<u8>> = FILES
        .iter()
        .map(|(name, len)| {
            let bytes = content(name, *len);
            (hash_of(&bytes), bytes)
        })
        .collect();
    let memory = std::fs::read(&out).unwrap();
    let memory = load_log(LOG, &memory, &blobs).unwrap();
    let image = std::fs::read(path.join(ring_file(LOG))).unwrap();
    let Dumped::FromStart(log) = load_dump(LOG, &image).unwrap() else {
        panic!("an unwrapped ring replays from its start");
    };
    assert_eq!(
        log.lines, memory.lines,
        "the ring's file is the child's log"
    );
    assert_eq!(memory.lines.last().unwrap().n, *panic);
    assert_eq!(
        std::fs::read(dumps.join(file)).unwrap(),
        text_of(&memory, *input),
        "the input beside the dump"
    );
    let mut entries: Vec<String> = std::fs::read_dir(&dumps)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    entries.sort();
    assert_eq!(entries, [name, file.clone()], "no part left");
}

/// The child launched kept: starts its recorder over the section its line
/// names, as a traced process does, and ends. Run alone, with no section,
/// it does nothing.
#[test]
#[ignore = "run by the test below as its child"]
fn child_starts_traced() {
    let Some(section) = inherited() else {
        return;
    };
    let _recorder = start(
        Recording::Traced {
            section,
            folder: None,
        },
        LOG,
        Build {
            commit: "traced",
            profile: Build::profile(),
        },
        Starting {
            role: "traced child",
            apartment: Apartment::None,
            start: verbatim_recording::start::Start::Unreplayed,
        },
    );
}

/// A child launched as Core's shell launches a reader, through
/// `launch_kept` with its section, which `Kept` keeps, writes its start
/// lines into its ring: the parent's copy holds its `process` line, of
/// its own id, and its starting thread's.
#[test]
fn a_child_launched_kept_starts_its_recorder_in_its_ring() {
    use std::os::windows::io::{AsRawHandle as _, OwnedHandle};
    use verbatim_process::overlapped::{End, Flow, pipe};
    use verbatim_process::{ChildEnds, ChildSpec, ReaderGiven, launch_kept};
    use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::WaitForSingleObject;

    let section = Section::new(SECTION_BYTES).unwrap();
    let arguments = child_line("child_starts_traced", &section);
    let (_commands, theirs_in) = pipe(Flow::Outbound, 0, End::Overlapped).unwrap();
    let (_messages, theirs_out) = pipe(Flow::Inbound, 0, End::Overlapped).unwrap();
    let exe = std::env::current_exe().expect("this test's executable");
    let spec = ChildSpec {
        exe: &exe,
        arguments: &|_, _| arguments.clone(),
        log_name: &verbatim_process::log::ProcessName::outpost(NonZeroU64::MIN),
    };
    let ends = ChildEnds {
        commands: theirs_in,
        messages: theirs_out,
    };
    let generation = verbatim_model::ReaderGeneration {
        core: NonZeroU32::MIN,
        peer: NonZeroU64::MIN,
    };
    let given = ReaderGiven {
        role: ReaderRole::Outpost,
        generation,
        section: Some(section),
        crash: None,
    };
    let kept = launch_kept(&spec, ends, given).expect("the child starts");
    let process = OwnedHandle::from(kept.process);
    #[expect(unsafe_code, reason = "a bounded wait on the child's process")]
    // SAFETY: the child's process handle, open while `process` lives.
    let waited = unsafe { WaitForSingleObject(HANDLE(process.as_raw_handle()), 120_000) };
    assert_eq!(waited, WAIT_OBJECT_0, "the child ended");
    let ring = kept.ring.expect("the section Kept keeps");
    assert_eq!(
        ring.log(),
        LogId::Reader {
            role: ReaderRole::Outpost,
            pid: kept.pid.into(),
            generation: NonZeroU32::MIN,
            peer: NonZeroU64::MIN,
        },
        "named by the reader's own line, its pid the launch's"
    );
    let copied = copy(ring.section().map().unwrap().words());
    let Dumped::FromStart(log) = load_dump(LOG, &copied.bytes()).unwrap() else {
        panic!("a ring with its start lines alone replays from its start");
    };
    let kinds: Vec<&Kind> = log.lines.iter().map(|line| &line.line.kind).collect();
    let [Kind::Process(process), Kind::Thread(thread)] = kinds.as_slice() else {
        panic!("the start lines: {kinds:?}");
    };
    assert_eq!(process.pid.get(), kept.pid.get(), "the child's own process");
    assert_eq!(
        thread.role,
        verbatim_recording::line::ThreadRole::Named("traced child".to_owned())
    );
}

/// The child that records into the folder its line names, writes lines until its
/// ring has overrun its copier, and quits. Run alone, with no section, it does
/// nothing.
#[test]
#[ignore = "run by the test below as its child"]
fn child_quits_after_its_ring_overran_its_copier() {
    let Some(section) = inherited() else {
        return;
    };
    let folder = PathBuf::from(argument("record").unwrap());
    let recording = Recording::Traced {
        section,
        folder: Some(folder),
    };
    let build = Build {
        commit: "traced",
        profile: Build::profile(),
    };
    let starting = Starting {
        role: "traced child",
        apartment: Apartment::None,
        start: verbatim_recording::start::Start::Unreplayed,
    };
    let (recorder, own) = start(recording, LOG, build, starting);
    let copier = own.unwrap().copier.unwrap();
    while copier.ended().is_none() {
        recorder.clock(1);
    }
    let _quit = verbatim_recording::recorder::quit();
    let _copied = copier.finish(Duration::from_secs(1));
}

/// A process that quits after its ring overran its copier: its last line is in
/// no file, so its log is not whole, though it ended with code 0 and its parent
/// saved its rest, and the recording says why.
#[test]
fn a_clean_end_after_an_overrun_leaves_a_log_cut_at_the_hole() {
    use verbatim_recording::copying::LOGS;
    use verbatim_recording::finalize::{Recorded, finalize};
    use verbatim_recording::line::Exit;
    use verbatim_recording::load::{FramesLog, load_recorded};

    let folder = TempFolder::new("overrun");
    let logs = folder.path().join(LOGS);
    std::fs::create_dir(&logs).unwrap();
    let section = Section::new(SECTION_BYTES).unwrap();
    let mut line = OsString::from("traced.exe record=");
    line.push(folder.path());
    line.push(" ");
    line.push(child_line(
        "child_quits_after_its_ring_overran_its_copier",
        &section,
    ));
    ran(&section, &line);
    let ring = Traced::new(LOG, section);
    ring.save_rest(folder.path()).unwrap();
    let FramesLog::Loaded { log, short } = load_recorded(&logs, LOG).unwrap() else {
        panic!("its log");
    };
    let Dumped::FromStart(log) = *log else {
        panic!("it begins at the process's start");
    };
    let Recorded { log, short } = finalize(Recorded { log, short }, Exit::Code(0), 1);
    let why = short.expect("it is not whole");
    assert!(
        why.contains("nothing holds what its ring had after"),
        "{why}"
    );
    let count = |of: fn(&Kind) -> bool| log.lines.iter().filter(|line| of(&line.line.kind)).count();
    assert_eq!(count(|kind| matches!(kind, Kind::Stopped(_))), 0);
    assert_eq!(count(|kind| matches!(kind, Kind::Cut(_))), 1);
}

/// The child whose copier is stuck: it copies its ring into its standard
/// output, a pipe nobody reads, writes lines until the ring has overrun it,
/// and ends its process as a reader does. Run alone, it does nothing.
#[test]
#[ignore = "run by the test below as its child"]
fn child_ends_with_its_copier_stuck() {
    use std::os::windows::io::AsHandle as _;
    use std::sync::Arc;
    use std::sync::atomic::AtomicU64;
    use verbatim_recording::copying::{Copying, copy};
    use verbatim_recording::ring::RingReader;

    if argument("stuck").is_none() {
        return;
    }
    let words: Arc<[AtomicU64]> = (0..SECTION_BYTES / 8).map(|_| AtomicU64::new(0)).collect();
    let (sink, store) = ring(Arc::clone(&words), SLOT_BYTES).unwrap();
    let memory = Memory::teeing(LOG, Box::new(sink), Box::new(store)).unwrap();
    let copying = Arc::new(Copying::from_newest(RingReader::of(words).unwrap()));
    let copied = Arc::clone(&copying);
    std::thread::spawn(move || {
        let out = std::io::stdout().as_handle().try_clone_to_owned();
        copy(copied, || out.map(std::fs::File::from), || {})
    });
    while copying.ended().is_none() {
        memory.recorder.clock(1);
    }
    verbatim_process::child::end_without_detach(7);
}

/// A process whose copier is blocked in a write ends at once: nothing of ours
/// waits for the copier, and its write goes with the process.
#[test]
fn a_process_ends_while_its_copiers_write_is_blocked() {
    use std::os::windows::io::AsRawHandle as _;
    use std::process::{Command, Stdio};
    use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::WaitForSingleObject;

    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["stuck=1", "child_ends_with_its_copier_stuck"])
        .args(["--exact", "--ignored", "--nocapture", "--test-threads=1"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    // Held unread until the child has ended.
    let unread = child.stdout.take();
    #[expect(unsafe_code, reason = "a bounded wait on the child's process")]
    // SAFETY: the child's process handle, open while `child` lives.
    let waited = unsafe { WaitForSingleObject(HANDLE(child.as_raw_handle()), 10_000) };
    if waited != WAIT_OBJECT_0 {
        child.kill().unwrap();
        panic!("the child did not end");
    }
    drop(unread);
    assert_eq!(child.wait().unwrap().code(), Some(7));
}
