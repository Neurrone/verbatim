use std::io::BufReader;
use std::thread;

use serde::Deserialize;

use super::*;
use crate::overlapped::{End, Flow, Wakes as _, pipe};
use crate::testing::framed;
use crate::transport::{BlockingReader, read_frame};
use std::os::windows::io::OwnedHandle;
use std::sync::mpsc;
use std::time::Duration;
use std::time::Instant;

/// How long a test waits for what it is owed before it fails.
const BOUND: Duration = Duration::from_secs(10);

/// A message of the tests' own.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Note(u32);

/// A body of `length` bytes, each its own, so a cut or interleaved frame
/// shows.
fn body(index: usize, length: usize) -> Vec<u8> {
    (0..length)
        .map(|at| u8::try_from((index * 31 + at) % 251).expect("under 251"))
        .collect()
}

/// A writer, the port its completions come by and its pipe's other end.
fn writer() -> (RootPort<()>, PipeWriter, OwnedHandle) {
    let mut port = RootPort::new().expect("a port");
    let (ours, theirs) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
    let writer = PipeWriter::new(port.associate(ours).expect("associated"));
    (port, writer, theirs)
}

/// Reads every frame's body from `theirs` until the pipe ends.
fn read_all(theirs: OwnedHandle) -> thread::JoinHandle<io::Result<Vec<Vec<u8>>>> {
    thread::spawn(move || {
        let mut reader = BufReader::new(BlockingReader::new(theirs)?);
        let mut bodies = Vec::new();
        while let Some(frame) = read_frame(&mut reader)? {
            bodies.push(frame.parts().without_raw()?.to_vec());
        }
        Ok(bodies)
    })
}

/// Takes the writer's completions until it is closed or has failed.
fn finish(port: &mut RootPort<()>, writer: &mut PipeWriter) -> io::Result<()> {
    while matches!(writer.state(), WriterState::InFlight | WriterState::Closing) {
        match port.wait(Some(BOUND)).expect("waited") {
            Woke::Io(completion) => writer.complete(&completion)?,
            other @ (Woke::Item(()) | Woke::Due) => {
                panic!("only the writer's completions come: {other:?}")
            }
        }
    }
    Ok(())
}

#[test]
fn every_frame_is_read_whole_and_in_order_and_the_end_only_after_the_last() {
    let (mut port, mut writer, theirs) = writer();
    let reading = read_all(theirs);
    // Bodies from a few bytes to many times the pipe's buffer, so writes
    // pend and frames queue behind them.
    let bodies: Vec<Vec<u8>> = (0..60)
        .map(|index| body(index, [3, 5_000, 200_000][index % 3]))
        .collect();
    for body in &bodies {
        writer.send(framed(body)).expect("sent");
    }
    assert_eq!(writer.state(), WriterState::InFlight);
    writer.close();
    assert_eq!(
        writer.state(),
        WriterState::Closing,
        "closed with a write in flight"
    );
    assert!(
        matches!(writer.send(framed(b"late")), Err(Unsent::Ended)),
        "a frame sent after the close is refused"
    );
    finish(&mut port, &mut writer).expect("every write completes");
    assert_eq!(writer.state(), WriterState::Closed);
    let read = reading.join().expect("the reader ends").expect("read");
    assert_eq!(read.len(), bodies.len());
    assert!(read == bodies, "every frame whole and in order");
}

#[test]
fn a_write_that_fails_in_flight_is_the_end() {
    let (mut port, mut writer, theirs) = writer();
    writer.send(framed(&body(0, 200_000))).expect("sent");
    writer.send(framed(b"after")).expect("queued");
    assert_eq!(writer.state(), WriterState::InFlight);
    drop(theirs);
    let failed = finish(&mut port, &mut writer).expect_err("the write in flight fails");
    assert_eq!(failed.kind(), io::ErrorKind::BrokenPipe);
    assert_eq!(writer.state(), WriterState::Failed);
    assert!(matches!(writer.send(framed(b"later")), Err(Unsent::Ended)));
}

/// `file` again, by a handle that may not write to it, so that a write by
/// it fails whatever the pipe's other end does.
fn unwritable(file: &OwnedHandle) -> OwnedHandle {
    use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _};
    use windows::Win32::Foundation::{DUPLICATE_HANDLE_OPTIONS, DuplicateHandle, HANDLE};
    use windows::Win32::Storage::FileSystem::{FILE_READ_ATTRIBUTES, SYNCHRONIZE};
    use windows::Win32::System::Threading::GetCurrentProcess;
    let mut limited = HANDLE::default();
    // SAFETY: the calling process's pseudo-handle, which needs no closing.
    let this_process = unsafe { GetCurrentProcess() };
    // SAFETY: the source is open while `file` lives, and the handle written
    // is owned below.
    unsafe {
        DuplicateHandle(
            this_process,
            HANDLE(file.as_raw_handle()),
            this_process,
            &raw mut limited,
            (FILE_READ_ATTRIBUTES | SYNCHRONIZE).0,
            false,
            DUPLICATE_HANDLE_OPTIONS(0),
        )
    }
    .expect("a second handle");
    // SAFETY: just made, and owned by nothing else.
    unsafe { OwnedHandle::from_raw_handle(limited.0) }
}

/// A write that fails while the pipe's reader lives closes the pipe, though
/// the failed writer is kept: the reader reads its end, on which a reader
/// process of Core's ends itself.
#[test]
fn a_failed_write_ends_the_pipe_for_a_reader_still_reading() {
    let mut port = RootPort::<()>::new().expect("a port");
    let (ours, theirs) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
    let limited = unwritable(&ours);
    // The one handle left to Core's end is the writer's.
    drop(ours);
    let mut writer = PipeWriter::new(port.associate(limited).expect("associated"));
    let (read, ended) = mpsc::channel();
    let reading = read_all(theirs);
    thread::spawn(move || read.send(reading.join().expect("the reader ends")));
    assert!(matches!(
        writer.send(framed(b"one")),
        Err(Unsent::Failed(error)) if error.kind() == io::ErrorKind::PermissionDenied
    ));
    let bodies = ended.recv_timeout(BOUND).expect("the pipe's end is read");
    assert_eq!(bodies.expect("read"), Vec::<Vec<u8>>::new());
    assert_eq!(writer.state(), WriterState::Failed);
}

/// The next `count` items `port` gives, failing at anything else.
fn items<T: Send + std::fmt::Debug>(port: &mut RootPort<T>, count: usize) -> Vec<T> {
    (0..count)
        .map(|taken| match port.wait(Some(BOUND)).expect("waited") {
            Woke::Item(item) => item,
            other @ (Woke::Io(_) | Woke::Due) => {
                panic!("an item was lost: {other:?} after {taken}")
            }
        })
        .collect()
}

/// What was taken off the port with an item before is given to a sleep's wait
/// with no timer set for it.
#[test]
fn a_sleep_with_an_item_already_taken_sets_no_timer() {
    const SLEEP: Duration = Duration::from_millis(1);
    let mut port = RootPort::<u32>::new().expect("a port");
    let sleep = port.sleep_timer().expect("a timer");
    port.inbox().send(1).expect("sent");
    port.inbox().send(2).expect("sent");
    assert_eq!(items(&mut port, 1), [1]);
    let slept = port.wait_for_sleep(&sleep, SLEEP).expect("waited");
    assert!(matches!(slept, Slept::Woke(Woke::Item(2))), "{slept:?}");
    let due = port.wait(Some(SLEEP * 20)).expect("waited");
    assert!(matches!(due, Woke::Due), "{due:?}");
    assert_eq!(sleep.went_off(), 0);
}

/// A sleep's wait ends when its high-resolution timer goes off, with no
/// timeout of the port's to end it, and never before its time.
#[test]
fn a_sleep_is_ended_by_its_timer() {
    const SLEEP: Duration = Duration::from_millis(10);
    let (ended, ends) = mpsc::channel();
    // Unjoined: a wait the timer never ends would hold the test for ever.
    let _waiter = thread::spawn(move || {
        let mut port = RootPort::<()>::new().expect("a port");
        let sleep = port.sleep_timer().expect("a timer");
        let began = Instant::now();
        let woke = port.wait_for_sleep(&sleep, SLEEP).expect("waited");
        let _ = ended.send((matches!(woke, Slept::Ended), began.elapsed()));
    });
    let (due, took) = ends.recv_timeout(BOUND).expect("the timer ended the wait");
    assert!(due, "nothing but the timer ended the sleep");
    assert!(took >= SLEEP, "the wait ended early, after {took:?}");
}

/// A sleep timer's wake that comes after its sleep ended otherwise is not
/// returned to a later wait as a completion.
#[test]
fn a_late_sleep_wake_is_passed_over() {
    let mut port = RootPort::<u32>::new().expect("a port");
    let sleep = port.sleep_timer().expect("a timer");
    port.inbox().send(6).expect("sent");
    let slept = port
        .wait_for_sleep(&sleep, Duration::from_millis(1))
        .expect("waited");
    assert!(matches!(slept, Slept::Woke(Woke::Item(6))), "{slept:?}");
    // The sleep was left early, and its wake still comes.
    let until = Instant::now() + BOUND;
    while sleep.went_off() == 0 {
        assert!(Instant::now() < until, "the timer never went off");
        thread::yield_now();
    }
    port.inbox().send(7).expect("sent");
    assert_eq!(items(&mut port, 1), [7]);
}

#[test]
fn a_message_round_trips_through_the_codec_and_a_raw_section_is_refused() {
    let frame = encode(&Note(7)).expect("encoded");
    let read = read_frame(&mut frame.as_slice())
        .expect("read")
        .expect("a frame");
    assert_eq!(decode::<Note>(read.parts()).expect("decoded"), Note(7));
    let mut with_raw = Vec::new();
    crate::transport::put_frame_with_raw(
        &mut with_raw,
        |body| serde_json::to_writer(body, &Note(7)).map_err(io::Error::other),
        |raw| {
            raw.push(1);
            Ok(())
        },
    )
    .expect("framed");
    let read = read_frame(&mut with_raw.as_slice())
        .expect("read")
        .expect("a frame");
    assert!(decode::<Note>(read.parts()).is_err());

    // Another message's frame says where it went wrong, not what it held:
    // the line it is logged in is written at the default level.
    let frame = encode(&"a name").expect("framed");
    let read = read_frame(&mut frame.as_slice())
        .expect("read")
        .expect("a frame");
    let Err(Undecoded(why)) = decode::<Note>(read.parts()) else {
        panic!("another message's frame decoded");
    };
    assert_eq!(why, "JSON of another shape at line 1, column 8");
}

/// A completion that comes while no write is in flight is refused, and the
/// writer, left as it was, goes on writing.
#[test]
fn a_completion_with_no_write_in_flight_is_refused_and_the_writer_goes_on() {
    let mut port = RootPort::<()>::new().expect("a port");
    let (ours, theirs) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
    let file = port.associate(ours).expect("associated");
    port.queue().wake(&file).expect("posted");
    let mut writer = PipeWriter::new(file);
    let Woke::Io(completion) = port.wait(Some(BOUND)).expect("waited") else {
        panic!("the posted completion");
    };
    let refused = writer
        .complete(&completion)
        .expect_err("no write is in flight");
    assert_eq!(refused.kind(), io::ErrorKind::Other);
    assert_eq!(
        refused.to_string(),
        "a write's completion with no write in flight"
    );
    assert_eq!(writer.state(), WriterState::Idle);
    let reading = read_all(theirs);
    writer.send(framed(b"after")).expect("sent");
    finish(&mut port, &mut writer).expect("written");
    writer.close();
    assert_eq!(writer.state(), WriterState::Closed, "an idle one, at once");
    assert_eq!(
        reading.join().expect("joined").expect("read"),
        vec![b"after".to_vec()]
    );
}

/// A writer counts the frames waiting behind its write in flight, and
/// none once they are written.
#[test]
fn a_writer_counts_the_frames_behind_its_write_in_flight() {
    let (mut port, mut writer, theirs) = writer();
    assert_eq!(writer.queued(), 0);
    writer.send(framed(&body(0, 200_000))).expect("sent");
    assert_eq!(writer.queued(), 0, "the first frame is in flight");
    writer.send(framed(b"second")).expect("queued");
    writer.send(framed(b"third")).expect("queued");
    assert_eq!(writer.queued(), 2);
    let reading = read_all(theirs);
    finish(&mut port, &mut writer).expect("written");
    assert_eq!(writer.queued(), 0);
    writer.close();
    let read = reading.join().expect("the reader ends").expect("read");
    assert_eq!(read.len(), 3);
}
