use std::io::BufReader;
use std::num::{NonZeroU32, NonZeroU64};
use std::thread;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::recorder::{Recorder, Stamped};

use serde::Deserialize;
use verbatim_protocol::peer::RequestNumber;

use super::read_set::Pipe;
use super::read_set::handed;
use super::*;
use crate::overlapped::{End, Flow, pipe};
use crate::transport::{BlockingReader, BlockingWriter, read_frame};
use std::os::windows::io::OwnedHandle;
use std::sync::mpsc;
use std::time::Duration;
use std::time::Instant;
use verbatim_protocol::peer::{PeerGeneration, UndecodedFrame};

/// How long a test waits for what it is owed before it fails.
const BOUND: Duration = Duration::from_secs(10);

/// A message of the tests' own.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Note(u32);

/// A message of another pair's.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Word(String);

/// The tests' messages are read from a reader's pipe.
impl verbatim_recording::recorder::HandOff for Note {
    fn route(&self) -> verbatim_recording::recorder::route::Route {
        verbatim_recording::recorder::route::Route::ReaderToCore
    }
}

impl verbatim_recording::recorder::HandOff for Either {
    fn route(&self) -> verbatim_recording::recorder::route::Route {
        verbatim_recording::recorder::route::Route::ReaderToCore
    }
}

impl verbatim_recording::recorder::HandOff for Word {
    fn route(&self) -> verbatim_recording::recorder::route::Route {
        verbatim_recording::recorder::route::Route::ReaderToCore
    }
}

/// What Core's inbox takes of either pair.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
enum Either {
    Note(Note),
    Word(Word),
}

/// A message as Core's I/O thread hands it on while Core does not record.
fn unrecorded<M: Serialize>(message: M) -> Stamped<M> {
    Recorder::off().send(
        verbatim_recording::recorder::route::Route::CoreInbox,
        message,
    )
}

/// An undecoded frame of `generation`'s with body `body`, unrecorded.
fn undecoded(generation: PeerGeneration, body: &str) -> Stamped<UndecodedFrame> {
    unrecorded(UndecodedFrame {
        generation,
        undecoded: body.to_owned(),
    })
}

fn generation(number: u64) -> PeerGeneration {
    PeerGeneration(RequestNumber(NonZeroU64::new(number).expect("not zero")))
}

/// A body of `length` bytes, each its own, so a cut or interleaved frame
/// shows.
fn body(index: usize, length: usize) -> Vec<u8> {
    (0..length)
        .map(|at| u8::try_from((index * 31 + at) % 251).expect("under 251"))
        .collect()
}

fn framed(body: &[u8]) -> Vec<u8> {
    let mut frame = Vec::new();
    put_frame(&mut frame, |buffer| {
        buffer.extend_from_slice(body);
        Ok(())
    })
    .expect("framed");
    frame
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
            other @ (Woke::Inbox(_) | Woke::Due) => {
                panic!("only the writer's completions come: {other:?}")
            }
        }
    }
    Ok(())
}

#[test]
fn every_frame_is_read_whole_and_in_order_and_the_end_only_after_the_last() {
    let mut port = RootPort::<()>::new().expect("a port");
    let (ours, theirs) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
    let mut writer = PipeWriter::new(port.associate(ours).expect("associated"));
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
    finish(&mut port, &mut writer).expect("every write completes");
    assert_eq!(writer.state(), WriterState::Closed);
    let read = reading.join().expect("the reader ends").expect("read");
    assert_eq!(read.len(), bodies.len());
    assert!(read == bodies, "every frame whole and in order");
}

#[test]
fn a_write_that_fails_at_once_is_the_end() {
    let mut port = RootPort::<()>::new().expect("a port");
    let (ours, theirs) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
    let mut writer = PipeWriter::new(port.associate(ours).expect("associated"));
    drop(theirs);
    assert!(matches!(
        writer.send(framed(b"one")),
        Err(Unsent::Failed(error)) if error.kind() == io::ErrorKind::BrokenPipe
    ));
    assert_eq!(writer.state(), WriterState::Failed);
    assert!(matches!(writer.send(framed(b"two")), Err(Unsent::Ended)));
    assert_eq!(writer.key(), None, "the handle is dropped");
}

#[test]
fn a_write_that_fails_in_flight_is_the_end() {
    let mut port = RootPort::<()>::new().expect("a port");
    let (ours, theirs) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
    let mut writer = PipeWriter::new(port.associate(ours).expect("associated"));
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

#[test]
fn an_idle_writer_closes_at_once_and_its_reader_sees_the_end() {
    let mut port = RootPort::<()>::new().expect("a port");
    let (ours, theirs) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
    let mut writer = PipeWriter::new(port.associate(ours).expect("associated"));
    let reading = read_all(theirs);
    writer.send(framed(b"only")).expect("sent");
    finish(&mut port, &mut writer).expect("written");
    assert_eq!(writer.state(), WriterState::Idle);
    writer.close();
    assert_eq!(writer.state(), WriterState::Closed);
    assert_eq!(
        reading.join().expect("the reader ends").expect("read"),
        [b"only".to_vec()]
    );
}

#[test]
fn inbox_items_come_in_the_order_sent_across_senders() {
    let mut port = RootPort::<&'static str>::new().expect("a port");
    let inbox = port.inbox();
    inbox.send("first").expect("sent");
    let other = inbox.clone();
    thread::spawn(move || other.send("second").expect("sent"))
        .join()
        .expect("the sender ends");
    inbox.send("third").expect("sent");
    let mut taken = Vec::new();
    while taken.len() < 3 {
        match port.wait(Some(BOUND)).expect("waited") {
            Woke::Inbox(items) => taken.extend(items),
            other @ (Woke::Io(_) | Woke::Due) => {
                panic!("only the inbox wakes the port: {other:?}")
            }
        }
    }
    assert_eq!(taken, ["first", "second", "third"]);
}

#[test]
fn a_wake_whose_drain_finds_nothing_is_not_returned() {
    let mut port = RootPort::<u32>::new().expect("a port");
    let inbox = port.inbox();
    inbox.send(1).expect("sent");
    inbox.send(2).expect("sent");
    // Two wakes are queued; the first drain takes both items.
    assert!(
        matches!(port.wait(Some(BOUND)).expect("waited"), Woke::Inbox(items) if items == [1, 2])
    );
    assert!(matches!(
        port.wait(Some(Duration::ZERO)).expect("waited"),
        Woke::Due
    ));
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
    // The wake a sleep left early still posts.
    port.port().post(sleep.key()).expect("posted");
    port.inbox().send(7).expect("sent");
    assert!(matches!(port.wait(Some(BOUND)).expect("waited"), Woke::Inbox(items) if items == [7]));
}

#[test]
fn no_item_is_lost_when_sends_race_the_drains() {
    const ITEMS: u32 = 20_000;
    let mut port = RootPort::<u32>::new().expect("a port");
    let inbox = port.inbox();
    let sender = thread::spawn(move || {
        for item in 0..ITEMS {
            inbox.send(item).expect("sent");
        }
    });
    let mut taken = Vec::new();
    while taken.len() < ITEMS as usize {
        match port.wait(Some(BOUND)).expect("waited") {
            Woke::Inbox(items) => taken.extend(items),
            other @ (Woke::Io(_) | Woke::Due) => {
                panic!("an item was lost: {other:?} after {}", taken.len())
            }
        }
    }
    sender.join().expect("the sender ends");
    assert!(taken.into_iter().eq(0..ITEMS), "every item, in order");
}

#[test]
fn an_inbox_whose_port_has_gone_gives_the_item_back() {
    let port = RootPort::<u32>::new().expect("a port");
    let inbox = port.inbox();
    drop(port);
    assert!(matches!(inbox.send(4), Err(Unposted::Gone(4))));
}

/// Waits on `port` until `ring` has given `count` items, failing at any
/// other wake.
fn drain_ring(port: &mut RootPort<()>, ring: &mut RingTaker<u32>, count: usize) -> Vec<u32> {
    let mut taken = Vec::new();
    while taken.len() < count {
        match port.wait(Some(BOUND)).expect("waited") {
            Woke::Io(completion) if ring.woke(&completion) => taken.extend(ring.take()),
            other @ (Woke::Io(_) | Woke::Inbox(_) | Woke::Due) => {
                panic!("an item was lost: {other:?} after {}", taken.len())
            }
        }
    }
    taken
}

#[test]
fn no_ring_item_is_lost_when_sends_race_the_drains() {
    const ITEMS: u32 = 20_000;
    let mut port = RootPort::<()>::new().expect("a port");
    let (mut poster, mut ring) = port.ring::<u32>(ITEMS as usize).expect("a ring");
    let sender = thread::spawn(move || {
        for item in 0..ITEMS {
            assert!(matches!(
                poster.send(item, |item| item),
                Ok(RingSent::Woken)
            ));
        }
    });
    let taken = drain_ring(&mut port, &mut ring, ITEMS as usize);
    sender.join().expect("the sender ends");
    assert!(taken.into_iter().eq(0..ITEMS), "every item, in order");
}

#[test]
fn a_full_ring_gives_the_item_back_and_takes_it_once_drained() {
    let mut port = RootPort::<()>::new().expect("a port");
    let (mut poster, mut ring) = port.ring::<u32>(2).expect("a ring");
    assert!(matches!(poster.send(1, |item| item), Ok(RingSent::Woken)));
    assert!(matches!(poster.send(2, |item| item), Ok(RingSent::Woken)));
    assert!(matches!(
        poster.send(3, |item| item),
        Err(RingRefused::Full(3))
    ));
    assert_eq!(drain_ring(&mut port, &mut ring, 2), [1, 2]);
    assert!(matches!(poster.send(3, |item| item), Ok(RingSent::Woken)));
    assert_eq!(drain_ring(&mut port, &mut ring, 1), [3]);
}

#[test]
fn a_ring_whose_taker_has_gone_gives_the_item_back() {
    let mut port = RootPort::<()>::new().expect("a port");
    let (mut poster, ring) = port.ring::<u32>(4).expect("a ring");
    drop(ring);
    assert!(matches!(
        poster.send(4, |item| item),
        Err(RingRefused::Gone(4))
    ));
}

#[test]
fn each_ring_takes_only_its_own_wakes() {
    let mut port = RootPort::<()>::new().expect("a port");
    let (mut first, mut first_ring) = port.ring::<u32>(4).expect("a ring");
    let (mut second, mut second_ring) = port.ring::<u32>(4).expect("a ring");
    assert!(matches!(second.send(2, |item| item), Ok(RingSent::Woken)));
    assert!(matches!(first.send(1, |item| item), Ok(RingSent::Woken)));
    let mut taken = Vec::new();
    for _ in 0..2 {
        let Woke::Io(completion) = port.wait(Some(BOUND)).expect("waited") else {
            panic!("only the rings wake the port");
        };
        assert_ne!(first_ring.woke(&completion), second_ring.woke(&completion));
        if first_ring.woke(&completion) {
            taken.push(("first", first_ring.take()));
        } else {
            taken.push(("second", second_ring.take()));
        }
    }
    assert_eq!(taken, [("second", vec![2]), ("first", vec![1])]);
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

/// The item a test's set makes of a pipe's end.
#[derive(Debug, PartialEq, serde::Serialize)]
struct PipeEnd(PeerGeneration);

/// Posted to Core's inbox by its I/O thread.
impl verbatim_recording::recorder::HandOff for PipeEnd {
    fn route(&self) -> verbatim_recording::recorder::route::Route {
        verbatim_recording::recorder::route::Route::CoreInbox
    }
}

/// What a test's set hands on.
type Read<M> = Arrived<M, PipeEnd>;

/// Core's side of a test: the I/O thread's port and set, and Core's port,
/// driven by the test's thread.
struct CoreEnd<M> {
    io: RootPort<ReadControl<M>>,
    set: ReadSet<M, PipeEnd, Read<M>>,
    core: RootPort<Read<M>>,
}

impl<M: std::fmt::Debug + PartialEq + verbatim_recording::recorder::HandOff> CoreEnd<M> {
    fn new() -> Self {
        Self::recorded(Box::leak(Box::new(Recorder::off())))
    }

    fn recorded(recorder: &'static Recorder) -> Self {
        let core = RootPort::new().expect("Core's port");
        Self {
            io: RootPort::new().expect("the I/O thread's port"),
            set: ReadSet::new(core.inbox(), recorder, PipeEnd),
            core,
        }
    }

    /// Hands the I/O thread a control item through its inbox.
    fn control(&mut self, item: ReadControl<M>) {
        self.io.inbox().send(item).expect("sent");
        self.turn();
    }

    /// One turn of the I/O thread.
    fn turn(&mut self) {
        match self.io.wait(Some(BOUND)).expect("waited") {
            Woke::Inbox(items) => {
                for item in items {
                    self.set.control(&mut self.io, item).expect("Core is there");
                }
            }
            Woke::Io(completion) => self.set.io(&self.io, &completion).expect("Core is there"),
            Woke::Due => panic!("the I/O thread was owed a wake"),
        }
    }

    /// What Core's inbox holds now.
    fn arrived(&mut self) -> Vec<Read<M>> {
        match self.core.wait(Some(Duration::ZERO)).expect("waited") {
            Woke::Inbox(items) => items,
            Woke::Due => Vec::new(),
            Woke::Io(completion) => panic!("Core's port has no files: {completion:?}"),
        }
    }

    /// Turns the I/O thread until `generation`'s end has reached Core,
    /// and returns everything that did.
    fn until_ended(&mut self, generation: PeerGeneration) -> Vec<Read<M>> {
        let mut arrived = Vec::new();
        let ended = |arrived: &Read<M>| match arrived {
            Arrived::Ended(ended) => *ended.item() == PipeEnd(generation),
            Arrived::Message(..) | Arrived::Undecoded(_) => false,
        };
        while !arrived.iter().any(ended) {
            self.turn();
            arrived.extend(self.arrived());
        }
        arrived
    }
}

/// While Core records, each frame read is written as a `receive` line at
/// its place, an undecodable one's body as text, and each message handed
/// on is stamped by its line.
#[test]
fn each_frame_read_is_received_at_its_place() {
    use verbatim_recording::ids::{Dir, LogId, PipeId, Places, ReaderRole};
    use verbatim_recording::memory::Memory;
    use verbatim_recording::recorder::Stamp;
    let one = NonZeroU32::MIN;
    let memory = Memory::start(LogId::Core {
        pid: one,
        generation: one,
    })
    .expect("a log in memory");
    let mut end = CoreEnd::recorded(memory.recorder);
    let (ours, theirs) = pipe(Flow::Inbound, 0, End::Overlapped).expect("a pipe");
    let peer = thread::spawn(move || -> io::Result<()> {
        let mut writer = BlockingWriter::new(theirs)?;
        std::io::Write::write_all(&mut writer, &encode(&Note(1))?)?;
        std::io::Write::write_all(&mut writer, &framed(b"\"not a note\""))?;
        std::io::Write::write_all(&mut writer, &encode(&Note(2))?)?;
        Ok(())
    });
    let peer_one = generation(5);
    let child = LogId::Reader {
        role: ReaderRole::Outpost,
        pid: one,
        generation: one,
        peer: NonZeroU64::MIN,
    };
    let places = Places::new(PipeId {
        child,
        dir: Dir::ToCore,
    });
    end.control(ReadControl::Open(
        peer_one,
        ours,
        decode::<Note>,
        Some(places),
    ));
    let arrived = end.until_ended(peer_one);
    peer.join().expect("the peer ends").expect("written");
    let stamps: Vec<_> = arrived
        .iter()
        .filter_map(|arrived| match arrived {
            Arrived::Message(_, message) => Some(message.stamp()),
            Arrived::Undecoded(_) | Arrived::Ended(_) => None,
        })
        .collect();
    let received: Vec<_> = memory
        .log()
        .expect("loads")
        .lines
        .iter()
        .filter(|numbered| numbered.line.kind.name() == "receive")
        .map(|numbered| Stamp::Line(numbered.n))
        .collect();
    assert_eq!(stamps, [received[0], received[2]]);
    let pipe = r#"{"child":"outpost-1-1-1","dir":"to_core"}"#;
    assert_eq!(
        memory.written().expect("read back"),
        [
            (
                "receive",
                format!(r#"{{"at":{{"pipe":{pipe},"place":1}},"item":1}}"#)
            ),
            (
                "receive",
                format!(
                    r#"{{"at":{{"pipe":{pipe},"place":2}},"item":{{"generation":5,"undecoded":"\"not a note\""}}}}"#
                )
            ),
            (
                "receive",
                format!(r#"{{"at":{{"pipe":{pipe},"place":3}},"item":2}}"#)
            ),
            // The pipe's end, stamped for Core's take.
            (
                "send",
                r#"{"hand":{"route":"core_inbox","item":5}}"#.to_owned()
            ),
        ]
    );
}

#[test]
fn core_hears_a_peers_messages_in_order_then_its_end_and_nothing_after() {
    let mut end = CoreEnd::new();
    let (ours, theirs) = pipe(Flow::Inbound, 0, End::Overlapped).expect("a pipe");
    let peer = thread::spawn(move || -> io::Result<()> {
        let mut writer = BlockingWriter::new(theirs)?;
        std::io::Write::write_all(&mut writer, &encode(&Note(1))?)?;
        std::io::Write::write_all(&mut writer, &framed(b"not a note"))?;
        std::io::Write::write_all(&mut writer, &encode(&Note(2))?)?;
        Ok(())
    });
    let peer_one = generation(5);
    end.control(ReadControl::Open(peer_one, ours, decode::<Note>, None));
    assert!(end.set.holds(peer_one));
    let arrived = end.until_ended(peer_one);
    peer.join().expect("the peer ends").expect("written");
    assert_eq!(
        arrived,
        [
            Arrived::Message(peer_one, unrecorded(Note(1))),
            Arrived::Undecoded(undecoded(peer_one, "not a note")),
            Arrived::Message(peer_one, unrecorded(Note(2))),
            Arrived::Ended(unrecorded(PipeEnd(peer_one))),
        ]
    );
    assert!(!end.set.holds(peer_one));
    assert!(end.set.pipes.is_empty());
    assert_eq!(end.arrived(), [], "nothing after the end");
}

/// Each pipe's frames are decoded once, by the decode it was opened with,
/// as its peer's pair's: the same frames on two pipes come out as each
/// one's pair, and a frame of the other pair's is undecoded.
#[test]
fn each_pipe_decodes_its_frames_as_its_own_pairs() {
    let mut end = CoreEnd::new();
    let mut opened = Vec::new();
    let notes: Decode<Either> = |parts| decode(parts).map(Either::Note);
    let words: Decode<Either> = |parts| decode(parts).map(Either::Word);
    for (number, decode) in [(8, notes), (9, words)] {
        let (ours, theirs) = pipe(Flow::Inbound, 0, End::Overlapped).expect("a pipe");
        thread::spawn(move || -> io::Result<()> {
            let mut writer = BlockingWriter::new(theirs)?;
            std::io::Write::write_all(&mut writer, &encode(&Note(1))?)?;
            std::io::Write::write_all(&mut writer, &encode(&Word("one".to_owned()))?)
        })
        .join()
        .expect("the peer ends")
        .expect("written");
        let peer = generation(number);
        end.control(ReadControl::Open(peer, ours, decode, None));
        opened.push(end.until_ended(peer));
    }
    let (notes, words) = (generation(8), generation(9));
    assert_eq!(
        opened,
        [
            vec![
                Arrived::Message(notes, unrecorded(Either::Note(Note(1)))),
                Arrived::Undecoded(undecoded(notes, r#""one""#)),
                Arrived::Ended(unrecorded(PipeEnd(notes))),
            ],
            vec![
                Arrived::Undecoded(undecoded(words, "1")),
                Arrived::Message(words, unrecorded(Either::Word(Word("one".to_owned())))),
                Arrived::Ended(unrecorded(PipeEnd(words))),
            ],
        ]
    );
}

#[test]
fn a_frame_cut_by_the_pipes_end_is_the_end() {
    let mut end = CoreEnd::new();
    let (ours, theirs) = pipe(Flow::Inbound, 0, End::Overlapped).expect("a pipe");
    let mut cut = encode(&Note(3)).expect("encoded");
    cut.truncate(cut.len() - 2);
    let mut whole = encode(&Note(1)).expect("encoded");
    whole.extend(cut);
    thread::spawn(move || -> io::Result<()> {
        std::io::Write::write_all(&mut BlockingWriter::new(theirs)?, &whole)
    })
    .join()
    .expect("the peer ends")
    .expect("written");
    let peer_one = generation(6);
    end.control(ReadControl::Open(peer_one, ours, decode::<Note>, None));
    assert_eq!(
        end.until_ended(peer_one),
        [
            Arrived::Message(peer_one, unrecorded(Note(1))),
            Arrived::Ended(unrecorded(PipeEnd(peer_one)))
        ]
    );
}

#[test]
fn close_cancels_the_read_in_flight_and_the_set_no_longer_holds_the_pipe() {
    let mut end = CoreEnd::new();
    let (ours, theirs) = pipe(Flow::Inbound, 0, End::Overlapped).expect("a pipe");
    let peer_one = generation(7);
    end.control(ReadControl::Open(peer_one, ours, decode::<Note>, None));
    // The posted wake starts the read, which waits: the peer has written
    // nothing.
    end.turn();
    let key = *end.set.pipes.keys().next().expect("one pipe");
    assert!(matches!(
        end.set.pipes.get(&key),
        Some(Pipe::Reading { .. })
    ));
    end.control(ReadControl::Close(peer_one));
    assert!(!end.set.holds(peer_one));
    assert!(matches!(
        end.set.pipes.get(&key),
        Some(Pipe::Cancelled { .. })
    ));
    // The cancelled read's completion comes, and the reader is dropped.
    end.turn();
    assert!(end.set.pipes.is_empty());
    // What the peer writes now reaches nobody, and no end is sent for a
    // pipe Core closed.
    let mut writer = BlockingWriter::new(theirs).expect("a writer");
    assert!(std::io::Write::write_all(&mut writer, &encode(&Note(9)).expect("encoded")).is_err());
    assert_eq!(end.arrived(), []);
}

/// Only a port its thread has dropped is Core gone: a refused wake leaves
/// the item for Core's next wake, and the reading goes on.
#[test]
fn only_a_dropped_port_is_core_gone() {
    assert!(handed::<u8>(Ok(())).is_ok());
    assert!(handed::<u8>(Err(Unposted::Wake(io::Error::other("refused")))).is_ok());
    assert!(matches!(handed(Err(Unposted::Gone(1u8))), Err(CoreGone)));
}

/// A completion that comes while no write is in flight is refused, and the
/// writer, left as it was, goes on writing.
#[test]
fn a_completion_with_no_write_in_flight_is_refused_and_the_writer_goes_on() {
    let mut port = RootPort::<()>::new().expect("a port");
    let (ours, theirs) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
    let mut writer = PipeWriter::new(port.associate(ours).expect("associated"));
    port.port()
        .post(writer.key().expect("a key"))
        .expect("posted");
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
    assert_eq!(
        reading.join().expect("joined").expect("read"),
        vec![b"after".to_vec()]
    );
}

/// A writer counts the frames waiting behind its write in flight, and
/// none once they are written.
#[test]
fn a_writer_counts_the_frames_behind_its_write_in_flight() {
    let mut port = RootPort::<()>::new().expect("a port");
    let (ours, theirs) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
    let mut writer = PipeWriter::new(port.associate(ours).expect("associated"));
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

/// A duplicate of an associated file completes its operations through the
/// same port under the same key, and a read the duplicate started is
/// cancelled through the other handle.
#[test]
fn a_duplicates_read_completes_on_the_port_and_is_cancelled_through_the_other_handle() {
    use crate::overlapped::{PipeIo, Started};
    let mut port = RootPort::<()>::new().expect("a port");
    let (ours, _theirs) = pipe(Flow::Inbound, 0, End::Overlapped).expect("a pipe");
    let file = port.associate(ours).expect("associated");
    let duplicate = file.duplicate().expect("duplicated");
    assert_eq!(duplicate.key(), file.key());
    let Started::Pending(read) = PipeIo::new(64).read(&duplicate) else {
        panic!("nothing was written, so the read waits");
    };
    read.cancel(&file);
    let Woke::Io(completion) = port.wait(Some(BOUND)).expect("waited") else {
        panic!("the cancelled read's completion comes");
    };
    assert_eq!(completion.key, file.key());
    let Ok((_, ended)) = read.complete(&duplicate, &completion) else {
        panic!("the completion is the read's");
    };
    let error = ended.expect_err("the read was cancelled");
    assert_eq!(error.raw_os_error(), Some(995), "ERROR_OPERATION_ABORTED");
}
