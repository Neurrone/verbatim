use std::io::BufReader;
use std::num::{NonZeroU32, NonZeroU64};
use std::thread;
use verbatim_recording::ids::Places;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::recorder::{Recorder, Stamped};

use serde::Deserialize;
use verbatim_protocol::peer::RequestNumber;

use super::read_set::Pipe;
use super::*;
use crate::overlapped::{End, Flow, Wakes as _, pipe};
use crate::port_queue;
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
    verbatim_recording::recorder::unrecorded().send(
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
            other @ (Woke::Item(()) | Woke::Due) => {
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
fn no_item_is_lost_when_sends_race_the_waits() {
    const ITEMS: u32 = 20_000;
    let mut port = RootPort::<u32>::new().expect("a port");
    let inbox = port.inbox();
    let sender = thread::spawn(move || {
        for item in 0..ITEMS {
            inbox.send(item).expect("sent");
        }
    });
    let taken = items(&mut port, ITEMS as usize);
    sender.join().expect("the sender ends");
    assert!(taken.into_iter().eq(0..ITEMS), "every item, in order");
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

impl<M> CoreEnd<M>
where
    M: std::fmt::Debug + PartialEq + Send + 'static + verbatim_recording::recorder::HandOff,
{
    fn new() -> Self {
        Self::recorded(verbatim_recording::recorder::unrecorded())
    }

    fn recorded(recorder: &'static Recorder) -> Self {
        let core = RootPort::new().expect("Core's port");
        Self {
            io: RootPort::new().expect("the I/O thread's port"),
            set: ReadSet::new(core.inbox(), recorder, PipeEnd),
            core,
        }
    }

    /// Hands the I/O thread a control item through its inbox, and turns it
    /// until it has acted on it.
    fn control(&mut self, item: ReadControl<M>) {
        self.io.inbox().send(item).expect("sent");
        while !self.turn() {}
    }

    /// Opens a pipe of `generation`'s, read by `decode` with no places, and
    /// gives the peer's end of it.
    fn open(&mut self, generation: PeerGeneration, decode: Decode<M>) -> BlockingWriter {
        self.open_at(generation, decode, None)
    }

    /// [`Self::open`], its frames received at `places`.
    fn open_at(
        &mut self,
        generation: PeerGeneration,
        decode: Decode<M>,
        places: Option<Places>,
    ) -> BlockingWriter {
        let (ours, theirs) = pipe(Flow::Inbound, 0, End::Overlapped).expect("a pipe");
        self.control(ReadControl::Open(generation, ours, decode, places));
        BlockingWriter::new(theirs).expect("a writer")
    }

    /// One turn of the I/O thread, and whether it was a control item's.
    fn turn(&mut self) -> bool {
        match self.io.wait(Some(BOUND)).expect("waited") {
            Woke::Item(item) => {
                self.set.control(&mut self.io, item).expect("Core is there");
                true
            }
            Woke::Io(completion) => {
                self.set.io(&self.io, &completion).expect("Core is there");
                false
            }
            Woke::Due => panic!("the I/O thread was owed a wake"),
        }
    }

    /// What Core's inbox holds now.
    fn arrived(&mut self) -> Vec<Read<M>> {
        std::iter::from_fn(
            || match self.core.wait(Some(Duration::ZERO)).expect("waited") {
                Woke::Item(item) => Some(item),
                Woke::Due => None,
                Woke::Io(completion) => panic!("Core's port has no files: {completion:?}"),
            },
        )
        .collect()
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

/// Writes `bytes` to a reader's end of its pipe.
fn write(writer: &mut BlockingWriter, bytes: &[u8]) {
    std::io::Write::write_all(writer, bytes).expect("written");
}

/// While Core records, each frame read is written as a `receive` line at
/// its place, an undecodable one's body as text, and each message handed
/// on is stamped by its line.
#[test]
fn each_frame_read_is_received_at_its_place() {
    use verbatim_recording::ids::{Dir, LogId, PipeId, ReaderRole};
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
/// as its peer's pair's: the same frames on two pipes open at once come out as
/// each one's pair, and a frame of the other pair's is undecoded. A pipe closed
/// between them closes neither.
#[test]
fn each_pipe_decodes_its_frames_as_its_own_pairs() {
    let mut end = CoreEnd::new();
    let (notes, closed, words) = (generation(8), generation(9), generation(10));
    let mut to_notes = end.open(notes, |parts| decode(parts).map(Either::Note));
    let _to_closed = end.open(closed, |parts| decode(parts).map(Either::Note));
    let mut to_words = end.open(words, |parts| decode(parts).map(Either::Word));
    end.control(ReadControl::Close(closed));
    let held = [notes, closed, words].map(|peer| end.set.holds(peer));
    assert_eq!(held, [true, false, true]);
    for writer in [&mut to_notes, &mut to_words] {
        write(writer, &encode(&Note(1)).expect("encoded"));
        write(writer, &encode(&Word("one".to_owned())).expect("encoded"));
    }
    drop(to_notes);
    let mut arrived = end.until_ended(notes);
    drop(to_words);
    arrived.extend(end.until_ended(words));
    let (of_notes, of_words): (Vec<_>, Vec<_>) =
        arrived.into_iter().partition(|arrived| match arrived {
            Arrived::Message(peer, _) => *peer == notes,
            Arrived::Undecoded(frame) => frame.item().generation == notes,
            Arrived::Ended(ended) => ended.item().0 == notes,
        });
    assert_eq!(
        [of_notes, of_words],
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

/// Core would wait for good for a pipe's end that its port refused: the I/O
/// thread does not go on without it, and its panic ends Core.
#[test]
fn a_pipes_end_cores_port_refuses_ends_the_reading_thread() {
    /// This test's alone, since the refusal it arms is of a type, for the
    /// whole process: another test's post would take it.
    #[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
    struct Unshared(u32);

    impl verbatim_recording::recorder::HandOff for Unshared {
        fn route(&self) -> verbatim_recording::recorder::route::Route {
            verbatim_recording::recorder::route::Route::ReaderToCore
        }
    }

    let mut end = CoreEnd::<Unshared>::new();
    let (ours, theirs) = pipe(Flow::Inbound, 0, End::Synchronous).expect("a pipe");
    end.control(ReadControl::Open(generation(1), ours, decode, None));
    drop(theirs);
    let refused = port_queue::refused::<Read<Unshared>>(1);
    let Woke::Io(completion) = end.io.wait(Some(BOUND)).expect("waited") else {
        panic!("the pipe's first wake or end");
    };
    // The set's own answer, so that only its panic is one.
    let turned = std::panic::AssertUnwindSafe(|| end.set.io(&end.io, &completion));
    let unwound = std::panic::catch_unwind(turned);
    assert!(
        unwound.is_err(),
        "the thread went on past a gap: {unwound:?}"
    );
    assert_eq!(refused.fired(), 1);
}

/// Core's port dropped is Core gone, which ends the reading quietly.
#[test]
fn a_dropped_port_is_core_gone() {
    let mut end = CoreEnd::<Note>::new();
    let (ours, theirs) = pipe(Flow::Inbound, 0, End::Synchronous).expect("a pipe");
    end.control(ReadControl::Open(generation(1), ours, decode, None));
    end.turn();
    drop(theirs);
    end.core = RootPort::new().expect("another port");
    let Woke::Io(completion) = end.io.wait(Some(BOUND)).expect("waited") else {
        panic!("the pipe's end");
    };
    assert!(matches!(end.set.io(&end.io, &completion), Err(CoreGone)));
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
