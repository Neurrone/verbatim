//! A reader's main thread over a scripted link: its due stepped before
//! queued input and only once it has come, the time each step is made at, an undecodable frame's end, a worker that could not start,
//! and each ending's code.

use verbatim_protocol::peer::end::ReaderEnd;
use verbatim_protocol::peer::{FromListener, Time};
use verbatim_windows_calls::api::{
    At, Call, FailedWrite, Frames, ReplayedSink, ReplayedTurns, Sends, Source, Stamp, Stamped,
    Turn, Turns, Untaken, WinEventSink,
};
use verbatim_windows_calls::blob::Hash;
use verbatim_windows_calls::json::{Body, Json};
use verbatim_windows_calls::object::ObjectId;

use super::workers::{Workers, Works};
use super::{
    Ending, Item, Left, Link, Reading, Root, SentPlaces, ShellInput, Stepped, Stop, Stopped,
    Undecoded, Unsent, Woke, exit_code, message_time, timed, turn,
};
use crate::arena::Names;
use crate::crew::{Posted, WorkerId};
use crate::job::ToWorker;
use crate::platform::UnopenedElement;
use crate::reader::Effect;
use crate::role::{ListenerAnswer, ListenerAsks};
use crate::worker::{Job, Outcome};

/// The elements of these tests, which hold nothing.
type E = ();

/// A link which writes down what the shell made
/// through it.
#[derive(Default)]
struct Scripted {
    workers: Workers<Counted>,
    made: Vec<&'static str>,
    places: SentPlaces,
    /// The place each send was made at, in order.
    sent_at: Vec<u32>,
    /// What each send fails with, in turn; a send past them is written.
    unsent: Vec<Unsent>,
    /// What each wait brings, in turn.
    wakes: std::collections::VecDeque<std::io::Result<Woke<E, FromListener>>>,
}

impl super::Waits<E, FromListener> for Scripted {
    fn between<R: crate::saved::Saves>(&mut self, _: &R) {}

    fn wait(&mut self, _: Option<Time>) -> Woke<E, FromListener> {
        self.made.push("wait");
        let woke = self.wakes.pop_front().expect("a wake the test scripted");
        woke.unwrap_or_else(Woke::Unwaited)
    }
}

/// A worker, which takes what it is sent.
#[derive(Debug)]
struct Counted;

impl Works<E, FromListener> for Counted {
    type Unsent = std::convert::Infallible;

    fn post(&mut self, _: ToWorker<E, FromListener>, _: &impl Sends) -> Result<(), Self::Unsent> {
        Ok(())
    }

    fn abandon(&mut self) {}
}

impl Link<E, FromListener> for Scripted {
    type Worker = Counted;

    fn send(
        &mut self,
        _: FromListener,
        _: &Body,
        at: std::num::NonZeroU32,
        _: &impl Sends,
    ) -> Result<(), Unsent> {
        self.made.push("send");
        self.sent_at.push(at.get());
        if self.unsent.is_empty() {
            Ok(())
        } else {
            Err(self.unsent.remove(0))
        }
    }

    fn workers(&mut self) -> &mut Workers<Counted> {
        &mut self.workers
    }

    fn places(&mut self) -> &mut SentPlaces {
        &mut self.places
    }

    fn start(&mut self, _: WorkerId) -> Counted {
        self.made.push("start");
        Counted
    }

    fn ended(&mut self, _: WorkerId, Counted: Counted) {
        self.made.push("end");
    }

    fn keep(&mut self, unsent: std::convert::Infallible) {
        match unsent {}
    }

    fn ask(&mut self, _: ListenerAsks, _: &impl Sends) {
        self.made.push("ask");
    }

    fn release(&mut self, _: Vec<UnopenedElement<E>>, _: &impl Sends) {
        self.made.push("release");
    }

    fn record(&mut self, _: verbatim_protocol::peer::recording::ToReader, _: &impl Sends) {
        self.made.push("record");
    }

    fn logged(&mut self, _: Option<verbatim_model::TraceId>, _: &'static str) {
        self.made.push("logged");
    }

    fn defect(&mut self, _: Option<verbatim_model::TraceId>, _: &'static str) {
        self.made.push("defect");
    }

    fn job_panicked(&mut self) {
        self.made.push("job panicked");
    }
}

/// A root due at `due` until it is stepped with `Due`, which takes only the
/// frame `ok`, writes down each input's kind and its step's time, and
/// answers each with `effects`'s next.
#[derive(Default)]
struct Writing {
    due: Option<Time>,
    stepped: Vec<&'static str>,
    times: Vec<u64>,
    effects: Vec<Vec<Effect<E, FromListener>>>,
}

impl Writing {
    fn effects(&mut self) -> Vec<Effect<E, FromListener>> {
        self.effects.pop().unwrap_or_default()
    }
}

/// It holds no part: a checkpoint is the live shell's.
impl crate::saved::Saves for Writing {
    fn saved(
        &self,
    ) -> Result<Result<crate::saved::Saved, crate::saved::Unsaved>, crate::saved::NotQuiet> {
        Err(crate::saved::NotQuiet::Job)
    }
}

impl Root<E> for Writing {
    type Sent = FromListener;

    fn start(&mut self) -> Vec<Effect<E, FromListener>> {
        Vec::new()
    }

    fn message<T: Turns>(
        &mut self,
        body: &[u8],
        turn: &mut Turn<'_, T>,
    ) -> Result<Vec<Effect<E, FromListener>>, Stop> {
        let now = message_time(turn)?;
        self.times.push(now.0);
        if body != b"ok" {
            return Err(Stop::Undecoded(Undecoded("not ok".to_owned())));
        }
        self.stepped.push("message");
        Ok(self.effects())
    }

    fn step<T: Turns>(
        &mut self,
        input: ShellInput<E, FromListener>,
        turn: &mut Turn<'_, T>,
    ) -> Stepped<E, FromListener> {
        let (input, now) = timed(input, turn)?;
        self.times.push(now.0);
        self.stepped.push(match input {
            ShellInput::Due => {
                self.due = None;
                "due"
            }
            ShellInput::Answered(ListenerAnswer::Registered(_)) => "registered",
            ShellInput::Completed(..) | ShellInput::Panicked(_) | ShellInput::Delivered(_) => {
                "other"
            }
        });
        Ok(self.effects())
    }

    fn next_due(&self) -> Option<Time> {
        self.due
    }
}

/// A write's failure because Core closed its pipe, as std gives it on
/// every platform, so that these tests run on Linux too.
fn closed() -> std::io::Error {
    std::io::Error::from(std::io::ErrorKind::BrokenPipe)
}

/// The end a stop is, which these tests' stops are.
fn ended(stopped: Stopped) -> Ending {
    match stopped {
        Stopped::Ends(ending) => ending,
        Stopped::PipeClosed => panic!("a write found the pipe closed"),
    }
}

/// A wake of `items`.
fn posted(items: Vec<Item<E, FromListener>>) -> Woke<E, FromListener> {
    let items = items
        .into_iter()
        .map(|item| Stamped::made(Stamp::Off, item));
    Woke::Own(Untaken::items(items))
}

/// A wake of a read that gave the frames `bodies`, then stood as `then`.
fn a_read(bodies: &[&[u8]], then: Reading) -> Woke<E, FromListener> {
    let bodies = bodies.iter().map(|body| body.to_vec()).collect();
    let frames = Frames::read(&mut std::num::NonZeroU32::MIN.clone(), bodies);
    Woke::Read { frames, then }
}

/// Takes `woke` at time `at`.
fn woken_at(
    at: u64,
    (root, link): (&mut Writing, &mut Scripted),
    woke: Woke<E, FromListener>,
    left: &mut Left<E, FromListener>,
) -> Result<(), Stopped> {
    turn(root, link, &mut At(at), woke, left)
}

/// Takes `woke` at time 0.
fn woken(
    root: &mut Writing,
    link: &mut Scripted,
    woke: Woke<E, FromListener>,
    left: &mut Left<E, FromListener>,
) -> Result<(), Stopped> {
    woken_at(0, (root, link), woke, left)
}

/// Serves `root` over `link`, every time 0.
fn served(root: &mut Writing, link: &mut Scripted, left: &mut Left<E, FromListener>) -> Ending {
    super::serve(root, link, (At(0).turn(), |_| Ok(At(0))), (&mut None, left))
}

fn registered() -> Item<E, FromListener> {
    Item::Answered(ListenerAnswer::Registered(Ok(())))
}

/// A due that has passed is stepped before input queued behind it, though
/// the wait brought that input first; one not yet passed is not.
#[test]
fn a_passed_due_is_stepped_before_queued_input() {
    let mut root = Writing {
        due: Some(Time(100)),
        ..Writing::default()
    };
    let mut link = Scripted::default();
    let mut left = Left::default();
    let mut at = |root: &mut Writing, at| {
        woken_at(at, (root, &mut link), posted(vec![registered()]), &mut left).expect("a turn");
    };
    at(&mut root, 99);
    assert_eq!(root.stepped, ["registered"]);
    at(&mut root, 100);
    assert_eq!(root.stepped, ["registered", "due", "registered"]);
    // Each input's first step is made at its line's time, and only a later
    // one reads the clock.
    assert_eq!(root.times, [99, 100, 101]);
}

/// The due is stepped before a frame of Core's as before an item.
#[test]
fn a_passed_due_is_stepped_before_a_frame() {
    let mut root = Writing {
        due: Some(Time(100)),
        ..Writing::default()
    };
    let (mut link, mut left) = (Scripted::default(), Left::default());
    let frames = a_read(&[b"ok", b"ok"], Reading::Going);
    woken_at(100, (&mut root, &mut link), frames, &mut left).expect("a turn");
    assert_eq!(root.stepped, ["due", "message", "message"]);
    assert_eq!(root.times, [100, 101, 101]);
}

/// An input whose overdue `Due` ends the reader is kept, as the item behind
/// it is, and the root is not stepped with it.
#[test]
fn an_input_whose_overdue_due_ends_the_reader_is_kept() {
    let mut root = Writing {
        due: Some(Time(0)),
        effects: vec![vec![process()]],
        ..Writing::default()
    };
    let mut link = Scripted {
        unsent: vec![Unsent::Failed(closed())],
        ..Scripted::default()
    };
    let mut left = Left::default();
    let items = posted(vec![registered(), registered()]);
    let stopped = woken(&mut root, &mut link, items, &mut left).expect_err("its stop");
    assert!(matches!(stopped, Stopped::PipeClosed), "{stopped:?}");
    assert_eq!(root.stepped, ["due"]);
    assert!(
        matches!(left.input, Some(ShellInput::Answered(_))),
        "{:?}",
        left.input
    );
    assert_eq!(left.untaken(), 1);
}

/// A recording that holds a turn's first line and no clock read after it.
struct Unclocked;

impl Source for Unclocked {
    fn answer(&mut self, _: &Call) -> Option<Json> {
        None
    }

    fn unparsed(&mut self, _: &Call, _: &serde_json::Error) {}

    fn now(&mut self) -> Option<u64> {
        None
    }

    fn began(&mut self) -> Option<u64> {
        Some(0)
    }

    fn timer(&mut self, due: u64) -> bool {
        panic!("no timer, due at {due}");
    }

    fn due(&mut self, due: Option<u64>) -> bool {
        due == Some(0)
    }

    fn dropped(&mut self) -> Option<verbatim_windows_calls::api::Refusal> {
        None
    }

    fn hooked(&mut self, _: ObjectId, _: WinEventSink) {}

    fn handled(&mut self, _: ObjectId, _: ReplayedSink) {}

    fn registering(&mut self, _: &verbatim_windows_calls::api::Asked) -> Option<ObjectId> {
        None
    }

    fn handed(
        &self,
        _: verbatim_windows_calls::api::route::Route,
        _: &str,
    ) -> Option<std::num::NonZeroU64> {
        None
    }

    fn refused(&mut self) -> bool {
        false
    }

    fn unwritten(&mut self, _: std::num::NonZeroU32) -> Option<std::io::Error> {
        None
    }

    fn blob(&mut self, _: &Call, _: Hash) -> Option<std::sync::Arc<[u8]>> {
        None
    }
}

/// An input whose step's clock read the recording lacks, the due having taken
/// the turn's first time, is kept with the item behind it: either may hold
/// an element, which the main thread does not release.
#[test]
fn an_input_whose_clock_read_misses_is_kept() {
    let mut root = Writing {
        due: Some(Time(0)),
        ..Writing::default()
    };
    let (mut link, mut left) = (Scripted::default(), Left::default());
    let items = posted(vec![registered(), registered()]);
    let mut turns = ReplayedTurns(Unclocked);
    let stopped = turn(&mut root, &mut link, &mut turns, items, &mut left).expect_err("its stop");
    assert!(
        matches!(stopped, Stopped::Ends(Ending::Unread(_))),
        "{stopped:?}"
    );
    assert_eq!(root.stepped, ["due"]);
    assert!(
        matches!(left.input, Some(ShellInput::Answered(_))),
        "{:?}",
        left.input
    );
    assert_eq!(left.untaken(), 1);
}

/// A frame of Core's that does not decode ends the reader as `Malformed`,
/// its root never stepped with it: the reader cannot tell which request it
/// was. The frame before it, read with it, is stepped.
#[test]
fn an_undecodable_frame_ends_the_reader() {
    let mut root = Writing::default();
    let mut link = Scripted::default();
    let mut left = Left::default();
    let read = a_read(&[b"ok"], Reading::Undecoded("not a frame".to_owned()));
    let ending = woken(&mut root, &mut link, read, &mut left)
        .map_err(ended)
        .expect_err("its end");
    assert!(matches!(ending, Ending::Undecoded(_)), "{ending:?}");
    assert_eq!(root.stepped, ["message"]);
    assert_eq!(exit_code(&ending), ReaderEnd::Malformed);

    let read = a_read(&[b"not ok"], Reading::Going);
    let ending = woken(&mut root, &mut link, read, &mut left)
        .map_err(ended)
        .expect_err("its end");
    assert!(matches!(ending, Ending::Undecoded(_)), "{ending:?}");
    assert_eq!(root.stepped, ["message"]);
}

/// A worker that could not start ends the reader as `StartFailed` before
/// its root is stepped with what is queued behind it, which is kept for the
/// process's end.
#[test]
fn a_worker_that_could_not_start_ends_the_reader_as_start_failed() {
    let mut root = Writing::default();
    let mut link = Scripted::default();
    let mut left = Left::default();
    let unstarted = Item::Unstarted(WorkerId::mint(3), "no apartment".to_owned());
    let ending = woken(
        &mut root,
        &mut link,
        posted(vec![unstarted, registered()]),
        &mut left,
    )
    .map_err(ended)
    .expect_err("its end");
    assert!(
        matches!(&ending, Ending::WorkerUnstarted(worker, error) if *worker == WorkerId::mint(3) && error == "no apartment"),
        "{ending:?}"
    );
    assert_eq!(root.stepped, Vec::<&str>::new());
    assert_eq!(left.untaken(), 1);
    assert_eq!(exit_code(&ending), ReaderEnd::StartFailed);
}

/// The effects of a step are made in order through the link; at a defect, as a job for a
/// worker the shell does not hold is, its end or its abandonment, the reader ends, the
/// effects after it kept unmade.
#[test]
fn effects_are_made_in_order_until_a_defect() {
    let worker = WorkerId::mint(1);
    let release = Job::Release(Vec::new(), Vec::new());
    for (effect, defect) in [
        (
            Effect::Job(Posted::at(worker), release, Names::new()),
            "a job for a worker the shell has no channel for",
        ),
        (
            Effect::End(worker, Outcome::Done),
            "the end of a worker the shell has no channel for",
        ),
        (
            Effect::Abandon(worker),
            "the abandonment of a worker the shell has no channel for",
        ),
    ] {
        let mut root = Writing {
            effects: vec![vec![
                Effect::Log(None, "first"),
                effect,
                Effect::Defect(None, "after"),
            ]],
            ..Writing::default()
        };
        let mut link = Scripted::default();
        let mut left = Left::default();
        let ending = woken(&mut root, &mut link, posted(vec![registered()]), &mut left)
            .map_err(ended)
            .expect_err("its end");
        assert!(
            matches!(ending, Ending::Defect(why) if why == defect),
            "{ending:?}"
        );
        assert_eq!(link.made, ["logged"]);
        assert_eq!(left.effects.len(), 1);
        assert_eq!(exit_code(&ending), ReaderEnd::Defect);
    }
}

/// The shell counts each message's place on the pipe to Core as it sends it,
/// across steps and turns, from where the link's count stands, a failed
/// write's place taken too, so no link numbers its own.
#[test]
fn each_message_to_core_takes_the_next_place() {
    let mut root = Writing {
        effects: vec![vec![process(), process()], vec![process()], vec![process()]],
        ..Writing::default()
    };
    let mut link = Scripted {
        places: SentPlaces::from_next(std::num::NonZeroU32::new(5).unwrap()),
        unsent: vec![Unsent::AfterEnd],
        ..Scripted::default()
    };
    // The first write fails as a defect; the scripted link then writes the rest.
    let mut left = Left::default();
    let first = woken(&mut root, &mut link, posted(vec![registered()]), &mut left);
    assert!(first.is_err(), "{first:?}");
    let (mut root, mut left) = (
        Writing {
            effects: vec![vec![process(), process()], vec![process()]],
            ..Writing::default()
        },
        Left::default(),
    );
    let items = posted(vec![registered(), registered()]);
    woken(&mut root, &mut link, items, &mut left).expect("a turn");
    assert_eq!(link.sent_at, [5, 6, 7, 8]);
    assert_eq!(link.places.next().get(), 9);
}

/// Each ending exits with its deliberate end's code.
#[test]
fn each_ending_exits_with_its_code() {
    let error = || std::io::Error::other("failed");
    let cases = [
        (Ending::PipeEnded, ReaderEnd::PipeClosed),
        (Ending::PipeFailed(error()), ReaderEnd::PipeBroke),
        (Ending::Undecoded("bad".to_owned()), ReaderEnd::Malformed),
        (Ending::WriteFailed(error()), ReaderEnd::PipeBroke),
        (Ending::Port(error()), ReaderEnd::Defect),
        (
            Ending::WorkerUnstarted(WorkerId::mint(1), "no apartment".to_owned()),
            ReaderEnd::StartFailed,
        ),
        (Ending::Root(ReaderEnd::StartFailed), ReaderEnd::StartFailed),
        (Ending::Defect("a defect"), ReaderEnd::Defect),
    ];
    for (ending, end) in cases {
        assert_eq!(exit_code(&ending), end, "{ending:?}");
    }
}

/// What the pipes complete ends the reader as it says: Core's pipe ended
/// between frames, failed, or a write that failed; frames read before the
/// pipe's end are stepped first.
#[test]
fn the_pipes_completions_end_the_reader_as_they_say() {
    let error = || std::io::Error::other("failed");
    let mut root = Writing::default();
    let mut link = Scripted::default();
    let mut left = Left::default();
    let mut io = |root: &mut Writing, io| woken(root, &mut link, io, &mut left);
    let pipe_ended = a_read(&[b"ok"], Reading::Ended(Ok(())));
    let ending = io(&mut root, pipe_ended)
        .map_err(ended)
        .expect_err("its end");
    assert!(matches!(ending, Ending::PipeEnded), "{ending:?}");
    assert_eq!(root.stepped, ["message"]);
    let failed = a_read(&[], Reading::Ended(Err(error())));
    let ending = io(&mut root, failed).map_err(ended).expect_err("its end");
    assert!(matches!(ending, Ending::PipeFailed(_)), "{ending:?}");
    let ending = io(&mut root, Woke::Failed(FailedWrite::new(error())))
        .map_err(ended)
        .expect_err("its end");
    assert!(matches!(ending, Ending::WriteFailed(_)), "{ending:?}");
    let going = a_read(&[b"ok"], Reading::Going);
    io(&mut root, going).expect("a read that goes on");
    assert_eq!(root.stepped, ["message", "message"]);
}

/// A wake for the root's due steps it with `Due` once its time has come, and
/// one that came early steps nothing.
#[test]
fn a_due_wake_steps_the_root_with_due() {
    let mut root = Writing {
        due: Some(Time(100)),
        ..Writing::default()
    };
    let mut link = Scripted::default();
    let mut left = Left::default();
    let mut due_at = |root: &mut Writing, at| {
        let due = Woke::Own(Untaken::due(100));
        woken_at(at, (root, &mut link), due, &mut left).expect("a turn");
    };
    due_at(&mut root, 99);
    assert_eq!(root.stepped, [] as [&str; 0], "the wake came early");
    due_at(&mut root, 100);
    assert_eq!(
        (root.stepped.as_slice(), root.due),
        (["due"].as_slice(), None)
    );
    assert_eq!(root.times, [100]);
}

/// A message for Core: a program's record.
fn process() -> Effect<E, FromListener> {
    Effect::Send(FromListener::Process(
        verbatim_protocol::peer::ProcessKey::Run(verbatim_protocol::peer::ProcessRun {
            pid: verbatim_model::Pid::of::<7>(),
            created: 1,
        }),
    ))
}

/// A send that fails ends the reader as a failed write, and one after the
/// writer's end as a defect, each keeping the effects after it unmade.
#[test]
fn a_failed_send_ends_the_reader_keeping_the_effects_after_it() {
    for (unsent, code) in [
        (
            Unsent::Failed(std::io::Error::other("failed")),
            ReaderEnd::PipeBroke,
        ),
        (Unsent::AfterEnd, ReaderEnd::Defect),
    ] {
        let mut root = Writing {
            effects: vec![vec![process(), Effect::Log(None, "after")]],
            ..Writing::default()
        };
        let mut link = Scripted {
            unsent: vec![unsent],
            ..Scripted::default()
        };
        let mut left = Left::default();
        let ending = woken(&mut root, &mut link, posted(vec![registered()]), &mut left)
            .map_err(ended)
            .expect_err("its end");
        assert_eq!(exit_code(&ending), code, "{ending:?}");
        assert_eq!(link.made, ["send"]);
        assert_eq!(left.effects.len(), 1);
    }
}

/// The main thread serves its root: its start's effects, then each wait's
/// wake stepped in turn, until a wait fails, which ends the reader as a
/// defect of the shell's; or until a step ends it, its unmade effects
/// kept.
#[test]
fn serving_steps_each_wake_until_the_reader_ends() {
    let mut root = Writing {
        effects: vec![vec![process()]],
        ..Writing::default()
    };
    let mut link = Scripted {
        wakes: [
            Ok(posted(vec![registered()])),
            Err(std::io::Error::other("the port")),
        ]
        .into(),
        ..Scripted::default()
    };
    let mut left = Left::default();

    let ending = served(&mut root, &mut link, &mut left);
    assert!(matches!(ending, Ending::Port(_)), "{ending:?}");
    assert_eq!(exit_code(&ending), ReaderEnd::Defect);
    assert_eq!(root.stepped, ["registered"]);
    assert_eq!(link.made, ["wait", "send", "wait"]);
    assert_eq!((left.untaken(), left.effects.len()), (0, 0));

    let mut root = Writing {
        effects: vec![vec![Effect::Abandon(WorkerId::mint(1)), process()]],
        ..Writing::default()
    };
    let mut link = Scripted {
        wakes: [Ok(posted(vec![registered(), registered()]))].into(),
        ..Scripted::default()
    };
    let mut left = Left::default();

    let ending = served(&mut root, &mut link, &mut left);
    assert!(
        matches!(
            ending,
            Ending::Defect("the abandonment of a worker the shell has no channel for")
        ),
        "{ending:?}"
    );
    assert_eq!(link.made, ["wait"]);
    assert_eq!((left.untaken(), left.effects.len()), (1, 1));
}

/// A write that fails because Core closed its pipe, which std gives as
/// `BrokenPipe` (on Windows, "The pipe is being closed" and a broken pipe,
/// which the live shell's test meets on a real pipe), whether at its start
/// or at its completion, stops the reader stepping, and the read alone says how the
/// pipe ended: its end between frames is a clean end. What comes before
/// it is kept unstepped, and what Core wrote before its close is not
/// stepped, for a step could only send.
#[test]
fn a_write_to_a_closed_pipe_waits_for_the_reads_end() {
    for (unsent, written) in [(Some(Unsent::Failed(closed())), None), (None, Some(()))] {
        let mut root = Writing {
            effects: vec![vec![process(), Effect::Log(None, "after")]],
            ..Writing::default()
        };
        let read_ended = a_read(&[b"ok"], Reading::Ended(Ok(())));
        let mut wakes = vec![Ok(posted(vec![registered()]))];
        wakes.extend(written.map(|()| Ok(Woke::Failed(FailedWrite::new(closed())))));
        wakes.extend([Ok(posted(vec![registered()])), Ok(read_ended)]);
        let mut link = Scripted {
            unsent: unsent.into_iter().collect(),
            wakes: wakes.into(),
            ..Scripted::default()
        };
        let mut left = Left::default();

        let ending = served(&mut root, &mut link, &mut left);
        assert!(matches!(ending, Ending::PipeEnded), "{ending:?}");
        assert_eq!(exit_code(&ending), ReaderEnd::PipeClosed);
        assert_eq!(root.stepped, ["registered"]);
        let effects_left = usize::from(written.is_none());
        assert_eq!((left.untaken(), left.effects.len()), (1, effects_left));
    }
}

/// After a write found Core's pipe closed, a read that fails ends the
/// reader as a broken pipe; and a write that fails for another reason
/// still ends it so at once, without waiting for the read.
#[test]
fn a_write_that_fails_otherwise_still_ends_the_reader_as_a_broken_pipe() {
    let mut root = Writing {
        effects: vec![vec![process()]],
        ..Writing::default()
    };
    let read_failed = a_read(&[], Reading::Ended(Err(std::io::Error::other("failed"))));
    let mut link = Scripted {
        unsent: vec![Unsent::Failed(closed())],
        wakes: [Ok(posted(vec![registered()])), Ok(read_failed)].into(),
        ..Scripted::default()
    };
    let ending = served(&mut root, &mut link, &mut Left::default());
    assert!(matches!(ending, Ending::PipeFailed(_)), "{ending:?}");
    assert_eq!(exit_code(&ending), ReaderEnd::PipeBroke);

    for unsent in [Some(Unsent::Failed(std::io::Error::other("failed"))), None] {
        let mut root = Writing {
            effects: vec![vec![process()]],
            ..Writing::default()
        };
        let mut wakes = vec![Ok(posted(vec![registered()]))];
        if unsent.is_none() {
            wakes.push(Ok(Woke::Failed(FailedWrite::new(std::io::Error::other(
                "failed",
            )))));
        }
        let mut link = Scripted {
            unsent: unsent.into_iter().collect(),
            wakes: wakes.into(),
            ..Scripted::default()
        };
        let ending = served(&mut root, &mut link, &mut Left::default());
        assert!(matches!(ending, Ending::WriteFailed(_)), "{ending:?}");
        assert_eq!(exit_code(&ending), ReaderEnd::PipeBroke);
    }
}

/// A frame whose step's write finds Core's pipe closed, read with the
/// pipe's end, ends the reader at that end without another wait: the frames
/// after it are not stepped.
#[test]
fn a_closed_write_read_with_the_pipes_end_ends_at_once() {
    let mut root = Writing {
        effects: vec![vec![process()]],
        ..Writing::default()
    };
    let read = a_read(&[b"ok", b"ok"], Reading::Ended(Ok(())));
    let mut link = Scripted {
        unsent: vec![Unsent::Failed(closed())],
        wakes: [Ok(read)].into(),
        ..Scripted::default()
    };
    let ending = served(&mut root, &mut link, &mut Left::default());
    assert!(matches!(ending, Ending::PipeEnded), "{ending:?}");
    assert_eq!(root.stepped, ["message"]);
    assert_eq!(link.made, ["wait", "send"]);
}

/// An overdue due whose write finds Core's pipe closed, woken by a read
/// that holds only the pipe's end: the reader ends at that end, which no
/// further wait would bring.
#[test]
fn a_due_whose_write_finds_the_pipe_closed_keeps_the_reads_end() {
    let mut root = Writing {
        due: Some(Time(0)),
        effects: vec![vec![process()]],
        ..Writing::default()
    };
    let read = a_read(&[], Reading::Ended(Ok(())));
    let mut link = Scripted {
        unsent: vec![Unsent::Failed(closed())],
        wakes: [Ok(read)].into(),
        ..Scripted::default()
    };
    let ending = served(&mut root, &mut link, &mut Left::default());
    assert!(matches!(ending, Ending::PipeEnded), "{ending:?}");
}
