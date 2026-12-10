//! The sink's tests, over a real temporary folder, with a test segment
//! server on the test's thread in place of the segment thread; and the
//! segment thread's own, over real files (`docs/design/recording.md`,
//! section 8.2, the tools table).

use std::num::{NonZeroU32, NonZeroU64};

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
fn line(n: usize) -> Vec<u8> {
    let mut line = vec![b'x'; n - 1];
    line.push(b'\n');
    line
}

/// One MiB.
const MIB: usize = 1 << 20;

/// Writes lines of one MiB until the sink asks, giving its request.
fn fill_to_half(sink: &mut Segments, work: &Receiver<SegmentWork>) -> (PathBuf, SyncSender<Made>) {
    for _ in 0..32 {
        assert_eq!(sink.append(&line(MIB)), Appended::Written);
    }
    match work.try_recv() {
        Ok(SegmentWork::Make { path, answer }) => (path, answer),
        other => panic!("no request at half: {other:?}"),
    }
}

/// Writes lines of one MiB until one does not fit, giving that outcome.
fn fill(sink: &mut Segments) -> Appended {
    loop {
        let appended = sink.append(&line(MIB));
        if appended != Appended::Written {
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
    assert_eq!(sink.append(&line(MIB)), Appended::Lost);
    assert!(work.try_recv().is_err(), "asked twice");
    answer.send(Ok(segment::make(&path).unwrap())).unwrap();
    assert_eq!(sink.append(&line(MIB)), Appended::Written);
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
    assert_eq!(sink.append_last(b"{\"stopped\"}\n"), Appended::Written);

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
    assert_eq!(sink.append(&line(LONGEST_LINE + 1)), Appended::Lost);
    assert!(work.try_recv().is_err(), "a line no segment holds asked");
    assert_eq!(sink.append(&line(31 * MIB)), Appended::Written);
    assert!(work.try_recv().is_err(), "asked before half");
    assert_eq!(
        sink.append(&line(LONGEST_LINE - 31 * MIB + 1)),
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
/// segment can hold, retires the sink's segment on the thread.
#[test]
fn a_failed_recorder_start_retires_its_segment() {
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
        LogId::Guardian,
        &header,
        ProcessStart {
            pid: NonZeroU32::MIN,
            image: Utf16::from("g.exe"),
            created: 1,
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
        Ok(SegmentWork::Retire(Retired::Mapped(_)))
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
