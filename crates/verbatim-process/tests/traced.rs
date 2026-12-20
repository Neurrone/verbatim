//! A traced process's ring, copied by its parent after it ended
//! (`docs/design/trace.md`, "5. Load and replay"): each test runs this
//! executable again as a child that inherits a section, as a reader
//! inherits Core's, takes it as a traced process takes its own and writes
//! lines, blobs and a caught panic through a recorder whose sink tees into
//! memory and into its ring. Once the child has ended, the parent copies
//! the section through its own view: the dump's loaded log equals the
//! memory's, and wrapped, it holds the memory's start and its newest lines
//! with the numbers between them counted as overwritten; the panic's slot
//! holds its input line.

// Tests may panic and expect freely.
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::num::{NonZeroU32, NonZeroU64};
use std::path::{Path, PathBuf};
use std::time::Duration;

use verbatim_process::guardian::job::start_outside_jobs;
use verbatim_process::recording::trace;
use verbatim_recording::blob::Hash;
use verbatim_recording::files::Disk;
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Backtrace, PanicCatch};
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

/// Runs this executable as the child, inheriting `section`, writing
/// `steps` steps, reading its files from `folder` and writing the memory's
/// log to `out`; waits for its end.
fn run_child(section: &Section, steps: u64, folder: &Path, out: &Path) {
    use std::os::windows::io::AsRawHandle as _;
    let value = section.handle().as_raw_handle().expose_provenance();
    let mut line = OsString::from(
        "traced.exe child_writes_a_traced_log --exact --ignored --nocapture --test-threads=1",
    );
    line.push(format!(" section={value} steps={steps} folder="));
    line.push(folder.as_os_str());
    line.push(" out=");
    line.push(out.as_os_str());
    let exe = std::env::current_exe().expect("this test's executable");
    let (child, _) =
        start_outside_jobs(&exe, &line, &[section.handle()]).expect("the child starts");
    assert!(
        child.wait_exit(Duration::from_secs(120)).expect("a wait"),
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
    let Some(value) = argument("section") else {
        return;
    };
    let steps: u64 = argument("steps").unwrap().parse().unwrap();
    let folder = PathBuf::from(argument("folder").unwrap());
    let out = PathBuf::from(argument("out").unwrap());
    let section = trace::take(value.parse().unwrap()).expect("the inherited section");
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
                recorder.due();
            }
            if step % 50 == 0 {
                let (name, _) = FILES[usize::try_from(step / 50).unwrap() % FILES.len()];
                let path = Utf16::of_path(&folder.join(name)).unwrap();
                let Ok(_read) = disk.read(&path);
            }
            if step % 97 == 0 {
                recorder.lost(NonZeroU64::MIN);
            }
        }
    });
    recorder.due();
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
    let written = load_log(LOG, &[(NonZeroU32::MIN, &written)], &blobs).unwrap();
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

/// The one slot filled holds the panic's input line: the `due` before it.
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
