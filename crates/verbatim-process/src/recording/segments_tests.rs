//! The sink and its segment thread, over real files in a temporary
//! folder: a writer that waits for a held thread and writes on, the
//! failures that end a log, and the deadlocks the thread's rule removes,
//! each in a child process whose hang the parent ends.

use std::io::Read as _;
use std::num::{NonZeroU32, NonZeroU64};
use std::os::windows::io::AsRawHandle as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Condvar, Mutex, OnceLock, mpsc};
use std::time::Duration;

use verbatim_faults::{Fault, Guard, arm};
use verbatim_recording::ids::{Dir, PipeId, Places, ReaderRole};
use verbatim_recording::line::{
    Apartment, Exit, Header, Kind, ProcessStart, Profile, StopWhy, ThreadRole, ThreadStart,
    VERSION, VideoStart, Windows,
};
use verbatim_recording::recorder::Recorder;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::utf16::Utf16;
use verbatim_test_temp::TempFolder;
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::WaitForSingleObject;

use super::*;

/// The log the tests write.
fn core() -> LogId {
    core_of(10)
}

/// The log of Core `pid`: a test that arms a point names a log no other
/// test of this binary writes, since the points are process-wide.
fn core_of(pid: u32) -> LogId {
    LogId::Core {
        pid: NonZeroU32::new(pid).unwrap(),
        generation: NonZeroU32::MIN,
    }
}

/// The names of `id`'s segments in `folder`.
fn names(folder: &Path, id: LogId) -> SegmentNames {
    SegmentNames {
        folder: folder.to_owned(),
        id,
    }
}

/// A sink of `id`'s over a real first segment in `folder`, with its thread.
fn new_sink(folder: &Path, id: LogId) -> (Segments, JoinHandle<()>) {
    let names = names(folder, id);
    let first = segment::create_new(&names.path(NonZeroU32::MIN)).unwrap();
    Segments::start_serving(first, names).unwrap()
}

/// A header with `commit`.
fn header(commit: String) -> Header {
    Header {
        version: VERSION,
        commit,
        profile: Profile::Debug,
        windows: Windows {
            build: 1,
            revision: 1,
            display_version: Utf16::from("25H2"),
            uia_core: Utf16::from("1"),
        },
        frequency: NonZeroU64::MIN,
        offset: 0,
        video: VideoStart::None,
    }
}

/// A recorder of `id`'s over `sink`, with the header `header`.
fn recorder(sink: Segments, header: &Header, id: LogId) -> Result<Recorder, String> {
    Recorder::start(
        Box::new(sink),
        Box::new(verbatim_recording::memory::MemoryStore::default()),
        id,
        header,
        ProcessStart {
            pid: NonZeroU32::MIN,
            image: Utf16::from("core.exe"),
            created: 1,
            start: verbatim_recording::start::Start::Unreplayed,
        },
        ThreadStart {
            name: Some("main".to_owned()),
            role: ThreadRole::Named("main".to_owned()),
            apartment: Apartment::None,
        },
        Box::new(|| 1),
    )
}

/// How many lines [`write`] writes: past a first segment [`fill`] filled.
const LINES: usize = 20;

/// The bytes of a line written after [`fill`], of which [`LINES`] are more
/// than the room it leaves.
const SHORT_LINE: usize = 16 << 10;

/// The bytes [`fill`] writes.
const FILLED: usize = LONGEST_LINE - 4 * SHORT_LINE;

/// Fills `sink`'s first segment, before its recorder starts, with spaces,
/// which are the header line's leading whitespace to the loader, but for
/// room for the log's first lines and a few of [`SHORT_LINE`] bytes:
/// encoding a segment's worth of lines takes seconds in a debug build.
fn fill(sink: &mut Segments) {
    append_spaces(sink, FILLED);
}

/// Appends `bytes` spaces to `sink`, as [`fill`] does.
fn append_spaces(sink: &mut Segments, bytes: usize) {
    let appended = sink.append(Offered::Header(&vec![b' '; bytes]));
    assert!(matches!(appended, Appended::Written { .. }), "{appended:?}");
}

/// Cuts from each of the log `id`'s segments in `folder` what no line is in:
/// [`fill`]'s spaces from the first, and the zeroes from the end of each.
/// Finalizing and loading read each file byte by byte several times, which
/// for whole segments takes seconds in a debug build.
fn cut_to_the_lines(folder: &Path, id: LogId) {
    /// More than all the lines the tests write take.
    const LINES_ROOM: usize = 1 << 20;
    for number in 1..=u32::try_from(files(folder)).unwrap() {
        let path = names(folder, id).path(NonZeroU32::new(number).unwrap());
        let bytes = std::fs::read(&path).unwrap();
        let (filled, rest) = bytes.split_at(if number == 1 { FILLED } else { 0 });
        let (lines, zeroes) = rest.split_at(rest.len().min(LINES_ROOM));
        // Compared whole, not byte by byte: that is quick in a debug build.
        assert!(filled == vec![b' '; filled.len()], "not the filling");
        assert!(zeroes == vec![0; zeroes.len()], "a line past {LINES_ROOM}");
        std::fs::write(&path, lines).unwrap();
    }
}

/// Waits until `sink`'s thread has made every spare, and gives how many are
/// ready; fewer than [`AHEAD`] if they were not made in [`LIMIT`].
fn spares(sink: &Segments) -> usize {
    let ready = |work: &Work| match work {
        Work::Open { ready, .. } => ready.len(),
        Work::Failed { .. } | Work::Closed(..) => 0,
    };
    let (work, _) = sink
        .backlog
        .changed
        .wait_timeout_while(sink.backlog.lock(), LIMIT, |work| ready(work) < AHEAD)
        .unwrap();
    ready(&work)
}

/// How many files `folder` holds.
fn files(folder: &Path) -> usize {
    std::fs::read_dir(folder).unwrap().count()
}

/// Writes [`LINES`] `receive` lines of about `bytes` bytes through
/// `recorder`, then gives why it stopped, if it did.
fn write(recorder: &Recorder, bytes: usize) -> Option<StopWhy> {
    let mut places = Places::new(PipeId {
        child: LogId::Reader {
            role: ReaderRole::Outpost,
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
            peer: NonZeroU64::MIN,
        },
        dir: Dir::ToCore,
    });
    let text = "x".repeat(bytes);
    for _ in 0..LINES {
        let _ = recorder.receive(places.next_place(), &text);
    }
    recorder.stopped()
}

/// The longest any wait of these tests is given; each takes a fraction of a
/// second when it works, since [`fill`] fills the first segment.
const LIMIT: Duration = Duration::from_secs(5);

/// How long a child may take before it is taken as hung: it takes a fraction
/// of a second.
const HUNG: Duration = Duration::from_secs(9);

/// A writer that finds no segment ready waits for the held segment thread,
/// is seen waiting, and once the thread is let go writes on: the log,
/// finalized, holds every line, numbered with none missing, and no `gap`.
#[test]
fn a_writer_waits_for_a_held_segment_thread_then_writes_on() {
    let folder = TempFolder::new("segments-held");
    let id = core_of(11);
    let held = arm(
        Fault::SegmentThreadHeld,
        move |armed: &LogId| *armed == id,
        1,
    );
    let waits = arm(Fault::WriterWaits, move |armed: &LogId| *armed == id, 1);
    let (mut sink, thread) = new_sink(folder.path(), id);
    fill(&mut sink);
    let recorder = recorder(sink, &header("x".to_owned()), id).unwrap();
    std::thread::scope(|scope| {
        let writer = scope.spawn(|| write(&recorder, SHORT_LINE));
        assert!(waits.wait_fired(LIMIT), "the writer never waited");
        assert!(!writer.is_finished(), "the writer went on while held");
        held.release();
        assert_eq!(writer.join().unwrap(), None);
    });
    recorder.quits();
    drop(recorder);
    thread.join().unwrap();
    cut_to_the_lines(folder.path(), id);
    verbatim_recording::finalize::finalize(folder.path(), id, Exit::Code(0), 2).unwrap();
    let loaded = verbatim_recording::load::load_folder(folder.path()).unwrap();
    let [log] = loaded.logs.as_slice() else {
        panic!("one log: {loaded:?}");
    };
    let numbers: Vec<u64> = log.lines.iter().map(|line| line.n.get()).collect();
    let expected: Vec<u64> = (1..=u64::try_from(numbers.len()).unwrap()).collect();
    assert_eq!(numbers, expected);
    let kinds = |is: fn(&Kind) -> bool| log.lines.iter().filter(|line| is(&line.line.kind)).count();
    assert_eq!(kinds(|kind| matches!(kind, Kind::Receive(_))), LINES);
    assert_eq!(kinds(|kind| matches!(kind, Kind::Gap(_))), 0);
}

/// Where no panic hook fails the backlog, as in the guardian, whose hook
/// only writes the panic's line, a segment thread that panics fails it as
/// it unwinds: the waiting writer wakes and the log stops with why. The
/// writer has its own thread and a leaked recorder, so that one never woken
/// fails the test instead of hanging it.
#[test]
fn a_segment_thread_that_unwinds_with_no_hook_stops_the_log() {
    let folder = TempFolder::new("segments-unwinds");
    let id = core_of(12);
    let is_ours = move |armed: &LogId| *armed == id;
    let held = arm(Fault::SegmentThreadHeld, is_ours, 1);
    let waits = arm(Fault::WriterWaits, is_ours, 1);
    let _panics = arm(Fault::SegmentThreadPanics, is_ours, 1);
    let (mut sink, thread) = new_sink(folder.path(), id);
    fill(&mut sink);
    let recorder: &'static Recorder = Box::leak(Box::new(
        recorder(sink, &header("x".to_owned()), id).unwrap(),
    ));
    let (stopped, stop) = mpsc::channel();
    std::thread::spawn(move || stopped.send(write(recorder, SHORT_LINE)));
    assert!(waits.wait_fired(LIMIT), "the writer never waited");
    held.release();
    match stop.recv_timeout(LIMIT).expect("the writer never woke") {
        Some(StopWhy::Failed(why)) => assert!(why.contains("panicked"), "{why}"),
        other => panic!("the log went on: {other:?}"),
    }
    assert!(thread.join().is_err(), "the segment thread did not panic");
}

/// A log that ends with its first segment under half used, as a short run's
/// does, leaves that one file: its thread made no spare for finishing the
/// recording to read.
#[test]
fn a_log_under_half_a_segment_leaves_no_spare_file() {
    let folder = TempFolder::new("segments-short");
    let (mut sink, thread) = new_sink(folder.path(), core());
    append_spaces(&mut sink, SEGMENT_BYTES / 2 - 1);
    assert!(
        matches!(&*sink.backlog.lock(), Work::Open { ahead: 0, .. }),
        "a spare was asked for"
    );
    drop(sink);
    thread.join().unwrap();
    assert_eq!(files(folder.path()), 1);
}

/// The byte that half fills the first segment has the thread make the
/// spares, so that they are ready before the segment is full.
#[test]
fn a_log_past_half_a_segment_has_its_spares_ready() {
    let folder = TempFolder::new("segments-half");
    let (mut sink, thread) = new_sink(folder.path(), core());
    append_spaces(&mut sink, SEGMENT_BYTES / 2 - 1);
    append_spaces(&mut sink, 1);
    assert_eq!(spares(&sink), AHEAD);
    drop(sink);
    thread.join().unwrap();
    assert_eq!(files(folder.path()), 1 + AHEAD);
}

/// A line too long for what is left of a first segment under half used asks
/// for the next itself, and is written there. The writer has its own thread,
/// so that one never woken fails the test instead of hanging it.
#[test]
fn a_long_line_after_under_half_a_segment_is_written() {
    let folder = TempFolder::new("segments-long-line");
    let (mut sink, thread) = new_sink(folder.path(), core());
    append_spaces(&mut sink, SEGMENT_BYTES / 4);
    let (written, write) = mpsc::channel();
    let writer = std::thread::spawn(move || {
        append_spaces(&mut sink, LONGEST_LINE);
        written.send(sink.current.written()).unwrap();
    });
    let written = write.recv_timeout(LIMIT).expect("the writer never woke");
    assert_eq!(written, LONGEST_LINE);
    writer.join().unwrap();
    thread.join().unwrap();
}

/// A segment the thread cannot make, its name taken, ends the log as
/// `Failed` with why at the writer that waits for it.
#[test]
fn a_segment_not_made_ends_the_log_with_why() {
    let folder = TempFolder::new("segments-unmade");
    std::fs::write(
        names(folder.path(), core()).path(NonZeroU32::new(2).unwrap()),
        b"taken",
    )
    .unwrap();
    let (mut sink, thread) = new_sink(folder.path(), core());
    fill(&mut sink);
    let recorder = recorder(sink, &header("x".to_owned()), core()).unwrap();
    match write(&recorder, SHORT_LINE) {
        Some(StopWhy::Failed(why)) => assert!(why.contains("could not be made"), "{why}"),
        other => panic!("the log went on: {other:?}"),
    }
    drop(recorder);
    thread.join().unwrap();
}

/// A line longer than a segment holds ends the log, never lost, as every
/// loss in segments does.
#[test]
fn a_line_longer_than_a_segment_fails() {
    let folder = TempFolder::new("segments-longest");
    let (mut sink, thread) = new_sink(folder.path(), core());
    assert!(matches!(sink.losses(), Losses::EndTheLog));
    let mut line = vec![b'x'; LONGEST_LINE];
    line.push(b'\n');
    let appended = sink.append(Offered::Line(NumberedLine {
        n: NonZeroU64::MIN,
        role: verbatim_recording::recorder::Role::Other,
        text: &line,
    }));
    assert!(
        matches!(&appended, Appended::Failed(why) if why.contains("longer than a segment")),
        "{appended:?}"
    );
    drop(sink);
    thread.join().unwrap();
}

/// The sink's drop gives the thread every segment, which it unmaps and
/// closes before it ends: each file can then be deleted.
#[test]
fn a_stop_retires_every_segment_and_ends_the_thread() {
    let folder = TempFolder::new("segments-drop");
    let (mut sink, thread) = new_sink(folder.path(), core());
    fill(&mut sink);
    assert_eq!(spares(&sink), AHEAD);
    drop(sink);
    thread.join().unwrap();
    for entry in std::fs::read_dir(folder.path()).unwrap() {
        std::fs::remove_file(entry.unwrap().path()).unwrap();
    }
}

/// A `Recorder::start` that fails over a made sink, here at a header no
/// segment can hold, abandons the sink: its thread deletes the first
/// segment and those it made ahead.
#[test]
fn a_failed_recorder_start_deletes_its_segments() {
    let folder = TempFolder::new("segments-start");
    let (mut sink, thread) = new_sink(folder.path(), core());
    fill(&mut sink);
    assert_eq!(spares(&sink), AHEAD);
    // Each character is six bytes of JSON, so that a debug build encodes a
    // sixth of a segment's characters.
    let header = header("\u{1}".repeat(SEGMENT_BYTES / 6 + 1));
    let why = recorder(sink, &header, core()).unwrap_err();
    assert!(why.contains("longer than a segment"), "{why}");
    thread.join().unwrap();
    assert_eq!(files(folder.path()), 0);
}

/// Set in a child, which runs its case instead of judging it, to the
/// folder its parent made and deletes once the child has ended, since the
/// child's segments may stay mapped until it exits.
const CHILD: &str = "VERBATIM_SEGMENTS_TEST_CHILD";

/// The folder a child writes in, none in the parent.
fn child_folder() -> Option<std::path::PathBuf> {
    std::env::var_os(CHILD).map(std::path::PathBuf::from)
}

/// Runs this binary's test `name`, of this module, again as a child, and
/// gives its standard error; a child that has not ended in [`HUNG`] is
/// taken as hung, ended, and the test fails.
fn child(name: &str) -> String {
    let folder = TempFolder::new("segments-child");
    let module = module_path!()
        .split_once("::")
        .map_or(module_path!(), |(_, path)| path);
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([&format!("{module}::{name}"), "--exact", "--nocapture"])
        .env(CHILD, folder.path())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let read = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        text
    });
    let limit = u32::try_from(HUNG.as_millis()).unwrap();
    // SAFETY: the handle is the child's, open while `child` lives.
    let waited = unsafe { WaitForSingleObject(HANDLE(child.as_raw_handle()), limit) };
    let hung = waited != WAIT_OBJECT_0;
    if hung {
        let _ = child.kill();
    }
    let status = child.wait().unwrap();
    let stderr = read.join().unwrap();
    assert!(!hung, "the child hung: {stderr}");
    assert!(status.success(), "the child failed: {stderr}");
    stderr
}

/// The child's installed recorder, which its error hook writes through.
static INSTALLED: OnceLock<&'static Recorder> = OnceLock::new();

/// The child's verdict, which its Core release waits for: libtest takes the
/// panic hook's lock as it ends, which a thread parked inside the hook holds
/// for good, so the child's end is the release's, as Core's is.
static VERDICT: (Mutex<Option<bool>>, Condvar) = (Mutex::new(None), Condvar::new());

/// The child's Core release, run by the panic hook on the panicking thread:
/// waits for the child's verdict, then ends the process with it, a failure
/// where none came in [`LIMIT`].
fn released() -> ! {
    let (verdict, _) = VERDICT
        .1
        .wait_timeout_while(VERDICT.0.lock().unwrap(), LIMIT, |verdict| {
            verdict.is_none()
        })
        .unwrap();
    let passed = *verdict == Some(true);
    drop(verdict);
    crate::child::end_without_detach(u32::from(!passed))
}

/// In a child: installs the process's recorder over real segments in
/// `folder`, whose thread is held before its first segment, with Core's
/// panic policy, whose release ends the child with its verdict; starts a writer, and once it waits
/// gives `then` the guard that holds the thread, and gives why the log
/// stopped. What `then` gives is kept until the writer has woken.
fn waiting_writer<T>(folder: &Path, then: impl FnOnce(&Guard) -> T) -> Option<StopWhy> {
    crate::panics::install(crate::panics::Policy::Core { release: released });
    let held = arm(Fault::SegmentThreadHeld, |id: &LogId| *id == core(), 1);
    let waits = arm(Fault::WriterWaits, |id: &LogId| *id == core(), 1);
    let (mut sink, _thread) = new_sink(folder, core());
    fill(&mut sink);
    let recorder = recorder(sink, &header("x".to_owned()), core()).unwrap();
    let Ok(recorder) = verbatim_recording::recorder::install(recorder) else {
        panic!("a recorder was installed before");
    };
    let _ = INSTALLED.set(recorder);
    let (stopped, stop) = mpsc::channel();
    std::thread::spawn(move || stopped.send(write(recorder, SHORT_LINE)).unwrap());
    assert!(waits.wait_fired(LIMIT), "the writer never waited");
    let _kept = then(&held);
    stop.recv_timeout(LIMIT).unwrap()
}

/// With a writer waiting inside the recorder's lock, the segment thread
/// panics: its panic hook fails the backlog before it could wait for the
/// lock, and writes its line only if the lock is free, so the writer wakes
/// and the log stops, naming the panic. Waiting for the lock first would
/// hang the child.
#[test]
fn a_segment_thread_that_panics_under_a_waiting_writer_stops_the_log() {
    let Some(folder) = child_folder() else {
        let stderr = child("a_segment_thread_that_panics_under_a_waiting_writer_stops_the_log");
        assert!(
            stderr.contains("a test's segment thread panics"),
            "{stderr}"
        );
        return;
    };
    let stopped = waiting_writer(&folder, |held| {
        let panics = arm(Fault::SegmentThreadPanics, |id: &LogId| *id == core(), 1);
        held.release();
        panics
    });
    match stopped {
        Some(StopWhy::Failed(why)) => assert!(why.contains("panicked"), "{why}"),
        other => panic!("the log went on: {other:?}"),
    }
    // The panicking thread's release ends the child, as the verdict says.
    *VERDICT.0.lock().unwrap() = Some(true);
    VERDICT.1.notify_all();
    loop {
        std::thread::park();
    }
}

/// With a writer waiting inside the recorder's lock, as in Core's shell,
/// whose logged errors post a hand-off and so write a line, the segment
/// thread cannot make the next segment: it logs a warning, not an error,
/// and fails the backlog, so the writer wakes and the log stops with why.
/// Logging an error would hang the child.
#[test]
fn a_segment_not_made_under_a_waiting_writer_in_core_s_shell_stops_the_log() {
    let Some(folder) = child_folder() else {
        child("a_segment_not_made_under_a_waiting_writer_in_core_s_shell_stops_the_log");
        return;
    };
    crate::log::start(
        crate::log::ProcessName::core(NonZeroU32::MIN),
        None,
        crate::log::Chosen::from_env(),
    );
    crate::log::on_error(|_| {
        if let Some(recorder) = INSTALLED.get() {
            recorder.clock(1);
        }
    });
    std::fs::write(
        names(&folder, core()).path(NonZeroU32::new(2).unwrap()),
        b"taken",
    )
    .unwrap();
    let stopped = waiting_writer(&folder, Guard::release);
    match stopped {
        Some(StopWhy::Failed(why)) => assert!(why.contains("could not be made"), "{why}"),
        other => panic!("the log went on: {other:?}"),
    }
}

/// The per-line figures over the real sink and segment thread:
/// the time per line on the writing thread, encode and copy under the lock,
/// for lines of the sizes the five scenarios write, and the process's page
/// faults per line, the segment thread's touch included. A measurement, run
/// by hand: `cargo test -p verbatim-process --release --lib per_line -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement, run by hand"]
fn per_line_cost() {
    const LINES: u32 = 200_000;
    let folder = TempFolder::new("segments-per-line");
    let names = SegmentNames {
        folder: folder.path().to_owned(),
        id: LogId::Core {
            pid: NonZeroU32::new(10).unwrap(),
            generation: NonZeroU32::MIN,
        },
    };
    let first = segment::create_new(&names.path(NonZeroU32::MIN)).unwrap();
    let sink = Segments::start(first, names).unwrap();
    let header = Header {
        version: VERSION,
        commit: "x".to_owned(),
        profile: Profile::Release,
        windows: Windows {
            build: 1,
            revision: 1,
            display_version: Utf16::from("25H2"),
            uia_core: Utf16::from("1"),
        },
        frequency: NonZeroU64::MIN,
        offset: 0,
        video: VideoStart::None,
    };
    let recorder = Recorder::start(
        Box::new(sink),
        Box::new(verbatim_recording::memory::MemoryStore::default()),
        LogId::Guardian,
        &header,
        ProcessStart {
            pid: NonZeroU32::MIN,
            image: Utf16::from("g.exe"),
            created: 1,
            start: verbatim_recording::start::Start::Unreplayed,
        },
        ThreadStart {
            name: Some("main".to_owned()),
            role: ThreadRole::Named("main".to_owned()),
            apartment: verbatim_recording::line::Apartment::None,
        },
        Box::new(crate::clock::now_us),
    )
    .unwrap();
    let mut places = Places::new(PipeId {
        child: LogId::Reader {
            role: ReaderRole::Outpost,
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
            peer: NonZeroU64::MIN,
        },
        dir: Dir::ToCore,
    });
    // A child's message of about 200 bytes, as the pipes' lines hold.
    let message = serde_json::json!({"announce": {"trace": 12_345, "speech": [
        "verbatim-e2e-explorer_focus-explorer-folder - File Explorer", "Items View list",
        "Inner not selected 1 of 4"], "window": 1_234_567, "at": 1_796_921_470_185_872_u64}});
    let faults = page_faults();
    let started = std::time::Instant::now();
    for n in 0..LINES {
        match n % 3 {
            0 => recorder.clock(u64::from(n)),
            1 => drop(recorder.receive(places.next_place(), &message)),
            _ => recorder.pipe_send(places.next_place()),
        }
    }
    let elapsed = started.elapsed();
    let faults = page_faults() - faults;
    println!(
        "{LINES} lines: {:.3} µs per line, {:.4} page faults per line ({faults} in all)",
        elapsed.as_secs_f64() * 1e6 / f64::from(LINES),
        f64::from(faults) / f64::from(LINES),
    );
}

/// This process's page faults so far.
fn page_faults() -> u32 {
    #[repr(C)]
    #[derive(Default)]
    struct MemoryCounters {
        size: u32,
        page_faults: u32,
        rest: [usize; 8],
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(process: isize, counters: *mut MemoryCounters, size: u32)
        -> i32;
    }
    let mut counters = MemoryCounters {
        size: u32::try_from(std::mem::size_of::<MemoryCounters>()).unwrap(),
        ..MemoryCounters::default()
    };
    // SAFETY: the pseudo handle of the current process needs no closing.
    let process = unsafe { GetCurrentProcess() };
    // SAFETY: the counters are a writable struct of the size given.
    let ok = unsafe { K32GetProcessMemoryInfo(process, &raw mut counters, counters.size) };
    assert_ne!(ok, 0);
    counters.page_faults
}
