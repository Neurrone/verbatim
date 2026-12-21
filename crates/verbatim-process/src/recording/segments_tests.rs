//! The sink's tests, over a real temporary folder, with a test segment
//! server on the test's thread in place of the segment thread; and the
//! segment thread's own, over real files.

use std::num::{NonZeroU32, NonZeroU64};
use verbatim_recording::recorder::testing::TestLines as _;

use verbatim_recording::line::{
    Header, ProcessStart, Profile, ThreadRole, ThreadStart, VERSION, VideoStart, Windows,
};
use verbatim_recording::recorder::Recorder;
use verbatim_recording::utf16::Utf16;
use verbatim_test_temp::TempFolder;

use super::*;

/// A sink over a real first segment in `folder`, whose segment work comes
/// to the returned receiver, the test's server.
fn new_sink(folder: &TempFolder) -> (Segments, Receiver<SegmentWork>) {
    let names = SegmentNames {
        folder: folder.path().to_owned(),
        id: LogId::Core {
            pid: NonZeroU32::new(10).unwrap(),
            generation: NonZeroU32::MIN,
        },
    };
    let first = segment::make(&names.path(NonZeroU32::MIN)).unwrap();
    let (server, work) = mpsc::channel();
    (Segments::over(first, names, server), work)
}

/// A line of `n` bytes, newline included.
/// A line of `len` bytes as the sink answers it written: a segment takes
/// its text.
fn written(len: usize) -> Appended {
    Appended::Written {
        at: Placed::NotInRing,
        took: u64::try_from(len).unwrap(),
    }
}

fn line(n: usize) -> Vec<u8> {
    let mut line = vec![b'x'; n - 1];
    line.push(b'\n');
    line
}

/// `text` as a numbered line.
fn numbered(text: &[u8]) -> NumberedLine<'_> {
    NumberedLine {
        n: NonZeroU64::MIN,
        role: verbatim_recording::recorder::Role::Other,
        text,
    }
}

/// `text` offered as a numbered line.
fn offered(text: &[u8]) -> Offered<'_> {
    Offered::Line(numbered(text))
}

/// One MiB.
const MIB: usize = 1 << 20;

/// Writes lines of one MiB until the sink asks, giving its request.
fn fill_to_half(sink: &mut Segments, work: &Receiver<SegmentWork>) -> (PathBuf, SyncSender<Made>) {
    for _ in 0..32 {
        assert_eq!(sink.append(offered(&line(MIB))), written(MIB));
    }
    match work.try_recv() {
        Ok(SegmentWork::Make { path, answer }) => (path, answer),
        other => panic!("no request at half: {other:?}"),
    }
}

/// Writes lines of one MiB until one does not fit, giving that outcome.
fn fill(sink: &mut Segments) -> Appended {
    loop {
        let appended = sink.append(offered(&line(MIB)));
        if appended != written(MIB) {
            return appended;
        }
    }
}

/// The sink asks at half, loses lines while the answer is held, takes the
/// answer at the next line that does not fit, writes it into segment 2 and
/// retires the filled one; nothing is asked twice.
#[test]
fn a_held_answer_loses_lines_until_it_comes() {
    let folder = TempFolder::new("segments-held");
    let (mut sink, work) = new_sink(&folder);
    let (path, answer) = fill_to_half(&mut sink, &work);
    assert!(path.ends_with("core-10-1-2.jsonl"), "{}", path.display());
    assert_eq!(fill(&mut sink), Appended::Lost);
    assert_eq!(sink.append(offered(&line(MIB))), Appended::Lost);
    assert!(work.try_recv().is_err(), "asked twice");
    answer.send(Ok(segment::make(&path).unwrap())).unwrap();
    assert_eq!(sink.append(offered(&line(MIB))), written(MIB));
    match work.try_recv() {
        Ok(SegmentWork::Retire(Retired::Mapped(filled))) => {
            assert!(filled.path().ends_with("core-10-1-1.jsonl"));
        }
        other => panic!("the filled segment was not retired: {other:?}"),
    }
    drop(sink);
    let second = std::fs::read(&path).unwrap();
    assert_eq!(&second[MIB - 1..=MIB], b"\n\0");
}

/// An answer of `Err` fails the sink with its why; a request whose sender
/// was dropped, as the segment thread's panic drops it, fails it too,
/// never reading as not ready.
#[test]
fn a_failed_or_dropped_request_fails_the_sink() {
    let folder = TempFolder::new("segments-failed");
    let (mut sink, work) = new_sink(&folder);
    let (_, answer) = fill_to_half(&mut sink, &work);
    answer.send(Err("disk full".to_owned())).unwrap();
    assert_eq!(fill(&mut sink), Appended::Failed("disk full".to_owned()));
    assert_eq!(
        sink.append_last(&[numbered(b"{\"stopped\"}\n")]),
        written(12)
    );

    let folder = TempFolder::new("segments-dropped");
    let (mut sink, work) = new_sink(&folder);
    let (_, answer) = fill_to_half(&mut sink, &work);
    drop(answer);
    assert_eq!(
        fill(&mut sink),
        Appended::Failed("the segment thread ended".to_owned())
    );
}

/// A line that does not fit while nothing is asked asks and is lost; a
/// line longer than a segment can hold is lost and asks nothing.
#[test]
fn a_line_that_does_not_fit_while_idle_asks_and_a_longest_line_is_lost() {
    let folder = TempFolder::new("segments-idle");
    let (mut sink, work) = new_sink(&folder);
    assert_eq!(
        sink.append(offered(&line(LONGEST_LINE + 1))),
        Appended::Lost
    );
    assert!(work.try_recv().is_err(), "a line no segment holds asked");
    assert_eq!(sink.append(offered(&line(31 * MIB))), written(31 * MIB));
    assert!(work.try_recv().is_err(), "asked before half");
    assert_eq!(
        sink.append(offered(&line(LONGEST_LINE - 31 * MIB + 1))),
        Appended::Lost
    );
    assert!(matches!(work.try_recv(), Ok(SegmentWork::Make { .. })));
}

/// The sink's drop retires its current segment and its pending request on
/// the thread, and makes no system call itself.
#[test]
fn a_stop_retires_the_current_segment_and_the_request() {
    let folder = TempFolder::new("segments-drop");
    let (mut sink, work) = new_sink(&folder);
    let _request = fill_to_half(&mut sink, &work);
    drop(sink);
    assert!(matches!(
        work.try_recv(),
        Ok(SegmentWork::Retire(Retired::Mapped(_)))
    ));
    assert!(matches!(
        work.try_recv(),
        Ok(SegmentWork::Retire(Retired::Asked(_)))
    ));
    assert!(matches!(work.try_recv(), Err(TryRecvError::Disconnected)));
}

/// A `Recorder::start` that fails over a made sink, here at a header no
/// segment can hold, abandons the sink, whose segment the thread deletes.
#[test]
fn a_failed_recorder_start_abandons_its_segment() {
    let folder = TempFolder::new("segments-start");
    let (sink, work) = new_sink(&folder);
    let header = Header {
        version: VERSION,
        commit: "x".repeat(SEGMENT_BYTES),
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
    };
    let started = Recorder::start(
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
        Box::new(|| 1),
    );
    assert!(started.is_err());
    assert!(matches!(
        work.try_recv(),
        Ok(SegmentWork::Retire(Retired::Abandoned(_)))
    ));
}

/// The real thread answers `Make` with a segment of full size, answers a
/// name that exists with `Err` and leaves that file unchanged, takes a
/// retired request's answer, and ends once its sender is dropped, every
/// item served.
#[test]
fn the_segment_thread_makes_refuses_retires_and_ends() {
    let folder = TempFolder::new("segments-thread");
    let (server, work) = mpsc::channel();
    let thread = std::thread::spawn(move || serve(&work));
    let made = folder.path().join("core-1-1-2.jsonl");
    let (answer, receiver) = mpsc::sync_channel(1);
    server
        .send(SegmentWork::Make {
            path: made.clone(),
            answer,
        })
        .unwrap();
    let mapped = receiver.recv().unwrap().unwrap();
    assert_eq!(mapped.room(), SEGMENT_BYTES);
    assert_eq!(
        std::fs::metadata(&made).unwrap().len(),
        SEGMENT_BYTES as u64
    );
    let taken = folder.path().join("core-1-1-3.jsonl");
    std::fs::write(&taken, b"kept").unwrap();
    let (answer, receiver) = mpsc::sync_channel(1);
    server
        .send(SegmentWork::Make {
            path: taken.clone(),
            answer,
        })
        .unwrap();
    assert!(receiver.recv().unwrap().is_err());
    assert_eq!(std::fs::read(&taken).unwrap(), b"kept");
    let (answer, receiver) = mpsc::sync_channel(1);
    server
        .send(SegmentWork::Make {
            path: folder.path().join("core-1-1-4.jsonl"),
            answer,
        })
        .unwrap();
    server
        .send(SegmentWork::Retire(Retired::Asked(receiver)))
        .unwrap();
    server
        .send(SegmentWork::Retire(Retired::Mapped(mapped)))
        .unwrap();
    drop(server);
    thread.join().unwrap();
    // Every segment was unmapped and closed: each file can be deleted.
    for name in ["core-1-1-2.jsonl", "core-1-1-4.jsonl"] {
        std::fs::remove_file(folder.path().join(name)).unwrap();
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
    use verbatim_recording::ids::{Dir, PipeId, Places, ReaderRole};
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
