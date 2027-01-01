use std::num::{NonZeroU32, NonZeroU64};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use verbatim_pipes::link::{RootPort, Woke, decode, encode};
use verbatim_pipes::overlapped::{End, Flow, pipe};
use verbatim_pipes::port_queue;
use verbatim_pipes::transport::{BlockingWriter, put_frame};
use verbatim_protocol::peer::{PeerGeneration, RequestNumber, UndecodedFrame};
use verbatim_recording::ids::Places;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::recorder::{Recorder, Stamped};

use super::{Arrived, CoreGone, Decode, Pipe, ReadControl, ReadSet};

/// How long a test waits for what it is owed before it fails.
const BOUND: Duration = Duration::from_secs(10);

/// The frame of `body`.
fn framed(body: &[u8]) -> Vec<u8> {
    let mut frame = Vec::new();
    put_frame(&mut frame, |buffer| {
        buffer.extend_from_slice(body);
        Ok(())
    })
    .expect("framed");
    frame
}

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
/// its place, an undecodable one's body as text, and all that is handed
/// on is stamped by its line, the pipe's end by its `send`.
#[test]
fn each_frame_read_is_received_at_its_place() {
    use verbatim_recording::ids::{Dir, LogId, PipeId, ReaderRole};
    use verbatim_recording::line::Kind;
    use verbatim_recording::memory::Memory;
    use verbatim_recording::recorder::Stamp;
    let one = NonZeroU32::MIN;
    let memory = Memory::start(LogId::Core {
        pid: one,
        generation: one,
    })
    .expect("a log in memory");
    let mut end = CoreEnd::recorded(memory.recorder);
    let peer_one = generation(5);
    let pipe = PipeId {
        child: LogId::Reader {
            role: ReaderRole::Outpost,
            pid: one,
            generation: one,
            peer: NonZeroU64::MIN,
        },
        dir: Dir::ToCore,
    };
    let mut peer = end.open_at(peer_one, decode::<Note>, Some(Places::new(pipe)));
    write(&mut peer, &encode(&Note(1)).expect("encoded"));
    write(&mut peer, &framed(b"\"not a note\""));
    write(&mut peer, &encode(&Note(2)).expect("encoded"));
    drop(peer);
    let arrived = end.until_ended(peer_one);
    let stamps: Vec<_> = arrived
        .iter()
        .map(|arrived| match arrived {
            Arrived::Message(_, message) => message.stamp(),
            Arrived::Undecoded(frame) => frame.stamp(),
            Arrived::Ended(end) => end.stamp(),
        })
        .collect();
    let log = memory.log().expect("loads");
    let handed_on = |name| ["receive", "send"].contains(&name);
    let lines: Vec<_> = (log.lines.iter())
        .filter(|numbered| handed_on(numbered.line.kind.name()))
        .map(|numbered| Stamp::Line(numbered.n))
        .collect();
    assert_eq!((stamps.len(), stamps), (4, lines));
    let received: Vec<_> = log
        .lines
        .iter()
        .filter_map(|numbered| match &numbered.line.kind {
            Kind::Receive(receive) => Some(receive),
            _ => None,
        })
        .collect();
    let places = received
        .iter()
        .map(|receive| (receive.at.pipe, receive.at.place.get()));
    assert_eq!(
        places.collect::<Vec<_>>(),
        [(pipe, 1), (pipe, 2), (pipe, 3)]
    );
    // The undecoded frame is kept as text.
    let undecoded = received[1].item.text();
    assert!(
        undecoded.contains(r#""undecoded":"\"not a note\"""#),
        "{undecoded}"
    );
}

#[test]
fn core_hears_a_peers_messages_in_order_then_its_end_and_nothing_after() {
    let mut end = CoreEnd::new();
    let peer_one = generation(5);
    let mut peer = end.open(peer_one, decode::<Note>);
    assert!(end.set.holds(peer_one));
    write(&mut peer, &encode(&Note(1)).expect("encoded"));
    write(&mut peer, &framed(b"not a note"));
    write(&mut peer, &encode(&Note(2)).expect("encoded"));
    drop(peer);
    let arrived = end.until_ended(peer_one);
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
    let mut cut = encode(&Note(3)).expect("encoded");
    cut.truncate(cut.len() - 2);
    let mut whole = encode(&Note(1)).expect("encoded");
    whole.extend(cut);
    let peer_one = generation(6);
    write(&mut end.open(peer_one, decode::<Note>), &whole);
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
    let peer_one = generation(7);
    let mut writer = end.open(peer_one, decode::<Note>);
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
    drop(end.open(generation(1), decode));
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
    let peer = end.open(generation(1), decode);
    end.turn();
    drop(peer);
    end.core = RootPort::new().expect("another port");
    let Woke::Io(completion) = end.io.wait(Some(BOUND)).expect("waited") else {
        panic!("the pipe's end");
    };
    assert!(matches!(end.set.io(&end.io, &completion), Err(CoreGone)));
}
