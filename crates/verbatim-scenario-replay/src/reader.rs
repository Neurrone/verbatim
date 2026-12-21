//! A reader in the replay: its real root, stepped by the shell's neutral
//! half (`verbatim_reader_rules_rewrite::shell`) as its main thread's lines
//! say, over the bench, which is its link; its workers run by the bench
//! over the recording's answers, its registration thread's stand-in, and
//! its callbacks given to the shared builders as its shell's threads give
//! them.
//!
//! A panic the live reader contained is an input of the reader's, taken
//! from the recording, never decided by whether the replay's own code
//! panics, since a panic in code only the live reader runs never recurs
//! here (Claude, 2026-12-20):
//!
//! - A worker's job, or a registration item, whose turn holds the
//!   thread's recorded `send` of the item its catch makes,
//!   `Item::Panicked` or `Item::RegistrationPanicked`, hands the root that
//!   item, the worker retired or the registration thread making only
//!   releases from then on.
//! - A callback whose turn holds a `panic` line drops its event undelivered,
//!   its number, which its `delivered` line holds, taken; so does a
//!   callback delivered inside a call whose own lines hold one (`World`'s
//!   `entered_callback`).
//! - A main thread's turn that holds a `panic` line its catch wrote
//!   (`PanicCatch::Caught`), of a reader whose process Core read ending
//!   with `ReaderEnd::Panicked`'s code, ends the reader there as
//!   `Ending::Panicked(PanickedOn::MainThread)`, keeping only the writes to
//!   Core the turn holds. A panic in the reader's clean end, after its last
//!   turn, is no catch's, so it is not taken for that turn's.
//!
//! The job, item or turn still runs, under the replay's catch
//! ([`crate::caught`]), its reads past the live panic unlisted once it has
//! reached it (`PastPanic`), so a departure before it is listed: a panic of
//! its own is held against the turn's `panic` line by message and file, a
//! difference listed as a departure, and none means the live panic was in
//! code only the live reader runs. A callback delivered inside a call is
//! caught on its own, a panic there listed before it unwinds on (`World`'s
//! `called_back`). Anywhere else nothing is caught, so a panic the
//! recording does not hold fails the replay, as does every failed check of
//! the replay's own, which runs outside any catch.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU64;
use std::rc::Rc;

use verbatim_core_rewrite::ToChild;
use verbatim_core_shell_logic::child::{Carried, FromChild};
use verbatim_listener_logic_rewrite::root::ListenerRoot;
use verbatim_model::Origin;
use verbatim_outpost_logic_rewrite::root::OutpostRoot;
use verbatim_protocol::peer::end::ReaderEnd;
use verbatim_protocol::peer::{FromListener, FromOutpost, Id};
use verbatim_reader_rules_rewrite::bench::{Bench, Did, Element, Pair, Uncaught};
use verbatim_reader_rules_rewrite::crew::WorkerId;
use verbatim_reader_rules_rewrite::event::EventTraces;
use verbatim_reader_rules_rewrite::job::{Catch, Taken, ToWorkerKind, Unread, Unwound};
use verbatim_reader_rules_rewrite::platform::{ReadsBy, Runs};
use verbatim_reader_rules_rewrite::rig::{Steps, stepping};
use verbatim_reader_rules_rewrite::role::Role;
use verbatim_reader_rules_rewrite::shell::{
    self, Ending, Item, Left, PanickedOn, Reading as PipeReading, Root, Stopped, Woke,
};
use verbatim_recording::ids::ThreadNo;
use verbatim_recording::line::{Delivered, Kind, PanicCatch, Take, Unwritten};
use verbatim_recording::start::Start;
use verbatim_windows_calls::api::{Callback, FailedWrite, Frames, Replayed, Untaken};

use crate::caught::{Caught, catching};
use crate::recording::ReaderThread;
use crate::world::{PastPanic, Turns, World};

/// A reader of either kind.
#[derive(Debug)]
pub enum Reader {
    /// The focus listener, with its hooks.
    Listener(Box<Reading<ListenerRoot<Element>>>, Hooks),
    /// An outpost.
    Outpost(Box<Reading<OutpostRoot<Element, Replayed<Turns>>>>),
}

/// What a reader wrote to Core: a message at its place on the pipe, with
/// the message itself.
pub type Written = Vec<(u32, serde_json::Value, FromChild)>;

/// What a reader writes Core.
pub trait ToCore: Pair + serde::Serialize + Into<FromChild> {
    /// The reader's name, as a departure gives it.
    const NAME: &'static str;

    /// The body of Core's message to this reader, as its pipe carries it;
    /// none for a message to another kind of reader.
    fn body(message: &ToChild) -> Option<Result<Vec<u8>, serde_json::Error>>;
}

impl ToCore for FromListener {
    const NAME: &'static str = "the listener";

    fn body(message: &ToChild) -> Option<Result<Vec<u8>, serde_json::Error>> {
        match message {
            ToChild::Listener(_) => Some(serde_json::to_vec(&Carried(message))),
            ToChild::Unassigned(_) | ToChild::Assigned(_) => None,
        }
    }
}

impl ToCore for FromOutpost {
    const NAME: &'static str = "an outpost";

    fn body(message: &ToChild) -> Option<Result<Vec<u8>, serde_json::Error>> {
        match message {
            ToChild::Unassigned(_) | ToChild::Assigned(_) => {
                Some(serde_json::to_vec(&Carried(message)))
            }
            ToChild::Listener(_) => None,
        }
    }
}

/// How Core read the reader's process ending: with a main thread's turn's
/// `panic` line, the evidence that its main thread caught a panic there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordedEnd {
    /// With `ReaderEnd::Panicked`'s code.
    Panicked,
    /// With any other code, or none Core read.
    Otherwise,
}

impl RecordedEnd {
    /// The end exit code `code` records.
    #[must_use]
    pub fn of(code: Option<u32>) -> Self {
        match code.and_then(ReaderEnd::of_code) {
            Some(ReaderEnd::Panicked) => Self::Panicked,
            Some(_) | None => Self::Otherwise,
        }
    }
}

/// How a job or a registration item of the replay's is caught.
enum Catching<'a> {
    /// Nothing is: the recording holds no panic of it, so one here fails
    /// the replay.
    Uncaught,
    /// The recording holds it panicking: it runs, and has unwound whatever it
    /// did here, its own panic, if any, kept to be held against the recorded
    /// one.
    AsRecorded {
        world: &'a RefCell<World>,
        past: PastPanic,
        caught: &'a mut Option<Caught>,
    },
}

impl Catch for Catching<'_> {
    fn catch<T>(self, run: impl FnOnce() -> T) -> Result<T, Unwound> {
        match self {
            Self::Uncaught => Uncaught.catch(run),
            Self::AsRecorded {
                world,
                past,
                caught,
            } => {
                *caught = World::running(world, past, || catching(run)).err();
                Err(Unwound)
            }
        }
    }
}

/// A reader's root and the parts of its process the replay runs.
#[derive(Debug)]
pub struct Reading<R: Root<Element, Sent: Pair>> {
    root: R,
    world: Rc<RefCell<World>>,
    /// Its workers and registration thread, and its main thread's link.
    bench: Bench<R::Sent, Turns>,
    /// The next place on the pipe to Core.
    sent: u32,
    /// What its threads handed its root, by the place of the recorded
    /// `send` it was matched to, until the root takes it.
    given: BTreeMap<usize, Item<Element, R::Sent>>,
    /// Whether it ended.
    ended: bool,
    /// How Core read its process ending.
    end: RecordedEnd,
    /// How many times the checkpoint check restored its root from its own
    /// saved form at a quiet turn; none where the check does not run.
    restores: Option<usize>,
    /// How many items its root took from their recorded content.
    recorded: usize,
}

impl<R> Reading<R>
where
    R: Root<Element, Sent: ToCore>,
    <R::Sent as Role<Element>>::Job: serde::Serialize,
    <R::Sent as Role<Element>>::Done: serde::Serialize,
    Item<Element, R::Sent>: serde::Serialize + serde::de::DeserializeOwned,
    R: Restores,
{
    /// The reader whose root is `root`, over `world`, its
    /// events' traces `traces`, its last message to Core at place `sent`,
    /// restored at each quiet turn when `restores`.
    fn new(
        root: R,
        traces: Rc<EventTraces>,
        (world, sent): (&Rc<RefCell<World>>, u32),
        (runs, end, restores): (Runs, RecordedEnd, bool),
    ) -> Self {
        Self {
            root,
            world: Rc::clone(world),
            bench: Bench::over(Turns(Rc::clone(world)), runs, traces),
            sent,
            given: BTreeMap::new(),
            ended: false,
            end,
            restores: restores.then_some(0),
            recorded: 0,
        }
    }

    /// The reader whose root is `root`, over `world`,
    /// started: its start's effects made. Its events' traces are `traces`.
    fn start(
        root: R,
        traces: Rc<EventTraces>,
        (world, at): (&Rc<RefCell<World>>, (ThreadNo, usize)),
        how: (Runs, RecordedEnd, bool),
    ) -> (Self, Written) {
        let mut reading = Self::new(root, traces, (world, 0), how);
        let written = reading.stepped(at, |root, bench, left| {
            let by = bench.before();
            shell::begin(root, bench, &by, left)
        });
        (reading, written)
    }

    /// Steps its root by `step` on its main thread, in the turn its line
    /// at `place` on `thread` begins, as the shell's neutral half does, and
    /// says what it wrote to Core. Where the turn holds the main thread's
    /// contained panic (the module's docs), the step runs under the catch,
    /// and the reader ends there with only the writes the turn holds.
    fn stepped(
        &mut self,
        (thread, place): (ThreadNo, usize),
        step: impl FnOnce(
            &mut R,
            &mut Bench<R::Sent, Turns>,
            &mut Left<Element, R::Sent>,
        ) -> Result<(), Stopped>,
    ) -> Written {
        let mut left = Left::default();
        let recorded = match self.end {
            RecordedEnd::Panicked => self
                .world
                .borrow()
                .panic_in_turn(thread, place)
                .filter(|(_, panic)| matches!(panic.catch, PanicCatch::Caught { .. })),
            RecordedEnd::Otherwise => None,
        };
        let (root, bench) = (&mut self.root, &mut self.bench);
        let Some((panic, recorded)) = recorded else {
            let ran = stepping(|| step(root, bench, &mut left));
            self.ran(ran);
            let written = self.written(usize::MAX);
            self.restore_quiet();
            return written;
        };
        let writes = self.world.borrow().writes_in_turn((thread, place));
        let steps = Steps::before();
        let past = PastPanic::At {
            thread,
            from: place,
            panic,
        };
        let ran = World::running(&self.world, past, || {
            catching(|| step(root, bench, &mut left))
        });
        match ran {
            Ok(_) => steps.stepped(),
            Err(caught) => self.held_against(&caught, &recorded),
        }
        self.ran(Err(Ending::Panicked(PanickedOn::MainThread).into()));
        self.written(writes)
    }

    /// Holds a panic the replay caught against the `panic` line `recorded`
    /// of the live one, by message and file: a line and a column differ
    /// with every edit above them.
    fn held_against(&self, caught: &Caught, recorded: &verbatim_recording::line::Panic) {
        let file = |location: &str| {
            location
                .rsplitn(3, ':')
                .nth(2)
                .unwrap_or(location)
                .to_owned()
        };
        let replayed = (caught.message(), caught.location.as_deref().map(file));
        let live = (
            Some(recorded.message.as_str()),
            Some(file(&recorded.location)),
        );
        if replayed != live {
            self.world.borrow().departure(format_args!(
                "a contained panic differs: replayed {replayed:?}, recorded {live:?}"
            ));
        }
    }

    /// Lists the reader's end, when it ended.
    fn ran(&mut self, ran: Result<(), Stopped>) {
        if let Err(stopped) = ran {
            self.ended = true;
            let world = self.world.borrow();
            match stopped {
                // The bench fails a write only where the recording holds the
                // live write failing, so the replayed reader stopped where the
                // live one did, which then stepped nothing more. A read the
                // recording lacks, of the clock or of the root's own calls,
                // is judged where it is made: a miss, or nothing past a
                // dump's cut. Any other end is the replayed root's own,
                // which no cut explains.
                // A worker that could not start is the recording's word alone
                // (`given_at`), and ends the reader as it did live.
                Stopped::PipeClosed
                | Stopped::Ends(Ending::Unread(_) | Ending::WorkerUnstarted(..)) => {}
                Stopped::Ends(ending) => {
                    world.departure(format_args!("{} ended: {ending:?}", R::Sent::NAME));
                }
            }
        }
    }

    /// Its messages to Core since this was last asked, each at its place,
    /// the first `kept` of them.
    fn written(&mut self, kept: usize) -> Written {
        let mut written = Vec::new();
        let sent = self.bench.did().into_iter().filter_map(|did| {
            if let Did::Sent(message) = did {
                Some(message)
            } else {
                None
            }
        });
        for message in sent.take(kept) {
            self.sent = self.sent.saturating_add(1);
            let content = serde_json::to_value(&message).unwrap_or(serde_json::Value::Null);
            written.push((self.sent, content, message.into()));
        }
        written
    }

    /// Its root takes Core's message, read at its line at `place` on
    /// `thread`, by the shell's neutral half.
    fn message(&mut self, thread: ThreadNo, place: usize, message: &ToChild) -> Written {
        let body = match R::Sent::body(message) {
            Some(Ok(body)) => body,
            Some(Err(error)) => {
                self.world
                    .borrow()
                    .miss(format_args!("Core's message does not write: {error}"));
                return Vec::new();
            }
            None => {
                self.world.borrow().miss(format_args!(
                    "another reader's message on {}'s pipe",
                    R::Sent::NAME
                ));
                return Vec::new();
            }
        };
        self.read(thread, place, &body)
    }

    /// Steps its root with `woke`, the wake its line at `at` records, by
    /// the shell's neutral half, its input opened as that line.
    fn woken(&mut self, at: (ThreadNo, usize), woke: Woke<Element, R::Sent>) -> Written {
        let mut turns = self.bench.before();
        self.stepped(at, |root, bench, left| {
            shell::turn(root, bench, &mut turns, woke, left)
        })
    }

    /// Its root takes Core's message `body`, as its pipe carried it, read
    /// at its line at `place` on `thread`, by the shell's neutral half.
    fn read(&mut self, thread: ThreadNo, place: usize, body: &[u8]) -> Written {
        self.world.borrow_mut().enter(thread, place);
        // The recording, not a count here, checks its place on the pipe.
        let mut uncounted = std::num::NonZeroU32::MIN;
        let frames = Frames::read(&mut uncounted, vec![body.to_vec()]);
        let then = PipeReading::Going;
        self.woken((thread, place), Woke::Read { frames, then })
    }

    /// Its main thread takes the failure of a write in flight, `error`, the
    /// wake its line at `place` on `thread` records, by the shell's neutral
    /// half, as the live one took it.
    fn write_failed(&mut self, thread: ThreadNo, place: usize, error: std::io::Error) -> Written {
        self.world.borrow_mut().enter(thread, place);
        let failed = FailedWrite::new(error);
        self.woken((thread, place), Woke::Failed(failed))
    }

    /// Its root takes `item`, by the shell's neutral half, as its main
    /// thread's wake at its line at `place` on `thread` brought it.
    fn take(&mut self, at: (ThreadNo, usize), item: Item<Element, R::Sent>) -> Written {
        let items = Untaken::items([self.bench.before().given(item)]);
        self.woken(at, Woke::Own(items))
    }

    /// Its root's own timer, at its line at `place` on `thread`, by the
    /// shell's neutral half; a departure where the replayed root has set
    /// none.
    fn timer(&mut self, (thread, place): (ThreadNo, usize)) -> Written {
        self.world.borrow_mut().enter(thread, place);
        let Some(due) = self.root.next_due() else {
            self.world.borrow().departure(format_args!(
                "a step of {}'s timer, which the replayed root has not set",
                R::Sent::NAME
            ));
            return Vec::new();
        };
        self.woken((thread, place), Woke::Own(Untaken::due(due.0)))
    }

    /// The registration thread takes what the `take` at `place` on
    /// `thread` names: the first thing its root asked and it has not taken,
    /// which it makes through its API, handing a registration's answer to
    /// the root, matched to its recorded `send`.
    fn register(&mut self, thread: ThreadNo, place: usize) {
        let Some(recorded) = self.recorded_send(place) else {
            self.world
                .borrow()
                .miss(format_args!("the take at {place} names no send that reads"));
            return;
        };
        self.world.borrow_mut().enter(thread, place);
        let Some(asked) = self.bench.asked() else {
            self.world.borrow().miss(format_args!(
                "the registration thread took {recorded}, which its root never asked"
            ));
            return;
        };
        if asked != recorded {
            self.world.borrow().departure(format_args!(
                "the registration thread was asked otherwise: replayed {asked}, recorded {recorded}"
            ));
        }
        let told = self.caught(
            (thread, place),
            &Item::RegistrationPanicked,
            |bench, catch| bench.register(catch),
        );
        self.hand_heard(thread);
        if let Some(told) = told {
            self.hand(thread, told);
        }
    }

    /// Runs `run`, what `thread` took at its line at `place`, under the catch
    /// the recording asks: where the turn holds the thread's `send` of
    /// `panicked`, the item its catch makes, as the live one's panic (the
    /// module's docs).
    fn caught<T>(
        &mut self,
        (thread, place): (ThreadNo, usize),
        panicked: &Item<Element, R::Sent>,
        run: impl FnOnce(&mut Bench<R::Sent, Turns>, Catching<'_>) -> T,
    ) -> T {
        let held = serde_json::to_value(panicked).is_ok_and(|content| {
            self.world
                .borrow()
                .holds_send_in_turn((thread, place), &content)
        });
        if !held {
            return run(&mut self.bench, Catching::Uncaught);
        }
        let mut caught = None;
        let recorded = Catching::AsRecorded {
            world: &self.world,
            past: self.past_panic((thread, place)),
            caught: &mut caught,
        };
        let ran = run(&mut self.bench, recorded);
        if let Some(caught) = caught {
            self.held_against_turn((thread, place), &caught);
        }
        ran
    }

    /// A handler's invocation, its thread's line `delivered` at `place`,
    /// delivered into the sink the registration thread added it with,
    /// whose platform answers from the line's turn; what it heard is handed
    /// to the root, each matched to the thread's recorded `send`.
    fn handled(&mut self, (thread, place): (ThreadNo, usize), delivered: &Delivered) {
        let Callback::Uia(callback) = delivered.callback.clone() else {
            self.world
                .borrow()
                .miss("a WinEvent delivered to a UI Automation handler");
            return;
        };
        self.world.borrow_mut().enter(thread, place);
        let sink = self.world.borrow().handler_sink(delivered.to);
        let Some(sink) = sink else {
            self.world.borrow().miss(format_args!(
                "a callback of handler {}, which the reader never added",
                delivered.to
            ));
            return;
        };
        let Some((number, false)) = self.numbered((thread, place)) else {
            return;
        };
        sink.deliver(callback, number);
        self.hand_heard(thread);
    }

    /// Hands the root what the handlers' sinks heard on `thread`, each
    /// matched to the thread's recorded `send`: a callback's, or those of
    /// the callbacks delivered inside the calls of the thread's turn.
    fn hand_heard(&mut self, thread: ThreadNo) {
        for heard in self.bench.heard() {
            self.hand(thread, Item::Delivered(heard));
        }
    }

    /// Has a worker take, by the body its live thread runs, what it took at its
    /// line at `place`, the take of its root's `send` of it, and hands its
    /// root what it told: the item its catch made where the turn holds the worker's contained panic (the
    /// module's docs).
    fn work(&mut self, thread: ThreadNo, place: usize, number: u64) {
        let Some(recorded) = self.recorded_send(place) else {
            self.world
                .borrow()
                .miss(format_args!("the take at {place} names no send that reads"));
            return;
        };
        let id = WorkerId::mint(number);
        let kind = match serde_json::from_value(recorded.clone()) {
            Ok(kind) => kind,
            Err(error) => {
                self.world.borrow().miss(format_args!(
                    "worker {number} took what no root sends: {error}"
                ));
                return;
            }
        };
        self.world.borrow_mut().enter(thread, place);
        let Some(content) = self.bench.sent_to(id) else {
            let what = match kind {
                ToWorkerKind::End(_) => "an end",
                ToWorkerKind::Job(_) => "a job",
            };
            self.world.borrow().miss(format_args!(
                "worker {number} took {what} its root never gave"
            ));
            return;
        };
        match serde_json::from_str::<serde_json::Value>(&content) {
            Ok(replayed) => {
                if replayed != recorded {
                    self.world.borrow().departure(format_args!(
                        "worker {number}'s message differs: replayed {replayed}, recorded {recorded}"
                    ));
                }
            }
            Err(error) => self.world.borrow().miss(format_args!(
                "worker {number}'s message does not read: {error}"
            )),
        }
        let took = self.caught((thread, place), &Item::Panicked(id), |bench, catch| {
            bench.serve(id, catch)
        });
        self.hand_heard(thread);
        match took {
            Some(Ok(Taken::Told(item))) => self.hand(thread, item),
            // The live shell logs it as a defect.
            Some(Ok(Taken::LetGo)) => self.world.borrow().miss(format_args!(
                "a job was sent to worker {number}, whose job panicked"
            )),
            // A read the recording lacks is listed: the job stops at it.
            Some(Ok(Taken::Ended) | Err(Unread { .. })) => {}
            // `sent_to` found the message, which only a worker the bench
            // started is sent.
            None => self
                .world
                .borrow()
                .miss(format_args!("worker {number} was never started")),
        }
    }

    /// Holds a panic the replay caught in the turn of `thread` that its
    /// line at `place` begins against the turn's `panic` line, when the
    /// hook wrote one.
    fn held_against_turn(&self, (thread, place): (ThreadNo, usize), caught: &Caught) {
        let recorded = self.world.borrow().panic_in_turn(thread, place);
        if let Some((_, recorded)) = recorded {
            self.held_against(caught, &recorded);
        }
    }

    /// How far the code of `thread`'s turn that its line at `place` begins,
    /// which the recording holds panicking, may read what the turn lacks:
    /// past its `panic` line, or, with none, nowhere, every miss listed.
    fn past_panic(&self, (thread, place): (ThreadNo, usize)) -> PastPanic {
        match self.world.borrow().panic_in_turn(thread, place) {
            Some((panic, _)) => PastPanic::At {
                thread,
                from: place,
                panic,
            },
            None => PastPanic::No,
        }
    }

    /// The event number of the callback at its `delivered` line at `place`
    /// on `thread`, its line's, and whether it panicked live, as its turn's
    /// `panic` line shows: its event is then dropped undelivered.
    fn numbered(&self, (thread, place): (ThreadNo, usize)) -> Option<(NonZeroU64, bool)> {
        let number = self.world.borrow_mut().number_of(place)?;
        let panicked = self.world.borrow().panic_in_turn(thread, place).is_some();
        Some((number, panicked))
    }

    /// The content of the `send` the take at `place` names
    /// ([`World::sent`]).
    fn recorded_send(&self, place: usize) -> Option<serde_json::Value> {
        let sent = self.sent_by(place)?;
        self.world.borrow().sent(sent)
    }

    /// The place of the `send` the take at `place` names.
    fn sent_by(&self, place: usize) -> Option<usize> {
        let world = self.world.borrow();
        let process = world.process();
        let Some(Kind::Take(Take::Line(number))) = process.lines.get(place).map(|line| &line.kind)
        else {
            return None;
        };
        process.place(number.get())
    }

    /// Hands what a thread made to the root, matched to `thread`'s recorded
    /// `send` of the same content.
    fn hand(&mut self, thread: ThreadNo, item: Item<Element, R::Sent>) {
        let content = match serde_json::to_value(&item) {
            Ok(content) => content,
            Err(error) => {
                self.world
                    .borrow()
                    .miss(format_args!("an item that does not write: {error}"));
                return;
            }
        };
        let matched = self.world.borrow_mut().match_send(thread, &content);
        match matched {
            Some(place) => {
                self.given.insert(place, item);
            }
            // Handed on after the cut, as the live thread may have.
            None if self.world.borrow().past_cut() => {}
            None => self
                .world
                .borrow()
                .departure(format_args!("{content} has no recorded send")),
        }
    }

    /// What its root takes at the `take` at `place`: what a replayed
    /// thread handed it, or, where the turn that handed it began before its
    /// thread's start point, which the replay does not run, the recorded
    /// `send`'s content, read back, as is the word of a worker that could not
    /// start. Anything else no replayed thread made is a departure.
    fn given_at(&mut self, place: usize) -> Option<Item<Element, R::Sent>> {
        let sent = self.sent_by(place);
        if let Some(item) = sent.and_then(|sent| self.given.remove(&sent)) {
            return Some(item);
        }
        let read = self
            .recorded_send(place)
            .ok_or_else(|| "it names no hand-off".to_owned())
            .and_then(|content| restored::item(&content));
        // Windows' own failure, which a worker the reader started tells
        // outside any turn, its end perhaps sent by then but never taken: the
        // recording's, as a contained panic is.
        let unstarted = matches!(&read, Ok(Item::Unstarted(worker, _))
            if self.bench.runs_worker(*worker));
        let before = sent.is_some_and(|sent| self.world.borrow().turn_before_start(sent));
        if !unstarted && !before {
            // Forgotten, so that no element of it strays.
            std::mem::forget(read);
            self.world.borrow().departure(format_args!(
                "{} took line {sent:?}, which no replayed thread made",
                R::Sent::NAME
            ));
            return None;
        }
        match read {
            Ok(item) => {
                if before {
                    self.recorded = self.recorded.saturating_add(1);
                }
                Some(item)
            }
            Err(why) => {
                self.world.borrow().miss(format_args!(
                    "{}'s take at place {place} is not delivered from its recorded content: {why}",
                    R::Sent::NAME
                ));
                None
            }
        }
    }
}

impl Reader {
    /// The reader of an origin that `start`, its log's `Start`, names,
    /// over `world`, started at its main thread's first line at `place`;
    /// none for a `Start` no reader has.
    /// With the checkpoint check when `restores` (its root restored from
    /// its own saved form at each quiet turn).
    pub fn start(
        start: &Start,
        origin: Origin,
        (world, end, restores): (&Rc<RefCell<World>>, RecordedEnd, bool),
        (thread, place): (ThreadNo, usize),
    ) -> Option<(Self, Written)> {
        let traces = Rc::new(EventTraces::new(origin));
        let given = Rc::clone(&traces);
        match start {
            Start::Listener { ignored } => {
                // The event thread sets the desktop's hooks before the root
                // is made, which holds them (`Hooks::start`).
                let (hooks, set) = set_listener_hooks(world, &traces);
                world.borrow_mut().enter(thread, place);
                let ignored = ignored.iter().copied().collect();
                let root = stepping(|| ListenerRoot::new(ignored, set));
                let how = (Runs::Listener, end, restores);
                let (reading, written) = if matches!(hooks, Hooks::Refused) {
                    // The live reader ended there, before its root's start.
                    let mut reading = Reading::new(root, given, (world, 0), how);
                    reading.ended = true;
                    (reading, Vec::new())
                } else {
                    Reading::start(root, given, (world, (thread, place)), how)
                };
                Some((Self::Listener(Box::new(reading), hooks), written))
            }
            Start::Outpost { remote_operations } => {
                world.borrow_mut().enter(thread, place);
                let runs = Runs::Outpost(ReadsBy::chosen(*remote_operations));
                let api = Replayed::new(Turns(Rc::clone(world)));
                let root = OutpostRoot::new(api);
                let how = (runs, end, restores);
                let (reading, written) = Reading::start(root, given, (world, (thread, place)), how);
                Some((Self::Outpost(Box::new(reading)), written))
            }
            Start::Core(_) | Start::Unreplayed => None,
        }
    }

    /// How many items its root took from their recorded content, their
    /// sending turns begun before their threads' start points.
    #[must_use]
    pub fn from_recorded(&self) -> usize {
        match self {
            Self::Listener(reading, _) => reading.recorded,
            Self::Outpost(reading) => reading.recorded,
        }
    }

    /// How many times the checkpoint check restored its root.
    #[must_use]
    pub fn restored(&self) -> usize {
        match self {
            Self::Listener(reading, _) => reading.restores.unwrap_or_default(),
            Self::Outpost(reading) => reading.restores.unwrap_or_default(),
        }
    }

    /// Whether it ended.
    #[must_use]
    pub fn ended(&self) -> bool {
        match self {
            Self::Listener(reading, _) => reading.ended,
            Self::Outpost(reading) => reading.ended,
        }
    }

    /// The ids its root keeps.
    #[must_use]
    pub fn kept(&self) -> BTreeSet<Id> {
        let dump = match self {
            Self::Listener(reading, _) => reading.root.listener().dump(),
            Self::Outpost(reading) => reading.root.outpost().dump(),
        };
        dump.ids.into_iter().map(|(id, _)| id).collect()
    }

    /// Its root takes Core's message, read at its line at `place` on
    /// `thread`.
    pub fn message(&mut self, (thread, place): (ThreadNo, usize), message: &ToChild) -> Written {
        match self {
            Self::Listener(reading, _) => reading.message(thread, place, message),
            Self::Outpost(reading) => reading.message(thread, place, message),
        }
    }

    /// Runs one turn of its thread `ran`'s, begun by the line of kind `kind`
    /// at `at`, Core's message taken as its `receive` line holds it, and
    /// says what it wrote to Core.
    pub fn turn(&mut self, (ran, kind): (ReaderThread, &Kind), at: (ThreadNo, usize)) -> Written {
        match (ran, kind) {
            (_, Kind::Receive(receive)) => return self.read(at, receive.item.text().as_bytes()),
            (ReaderThread::Root, kind) => return self.main(at, kind),
            (ReaderThread::Worker(worker), _) => self.work(at, worker),
            (ReaderThread::Registration, _) => self.register(at),
            (ReaderThread::Callbacks, _) => self.callback(at),
        }
        Vec::new()
    }

    /// Its root takes Core's message `body` as its pipe carried it, read
    /// at its line at `place` on `thread`.
    pub fn read(&mut self, (thread, place): (ThreadNo, usize), body: &[u8]) -> Written {
        match self {
            Self::Listener(reading, _) => reading.read(thread, place, body),
            Self::Outpost(reading) => reading.read(thread, place, body),
        }
    }

    /// Its main thread's turn at its line at `place` on `thread`, whose
    /// kind is `kind`: the failure of a write in flight where the line is
    /// its `unwritten` line, its root's own timer where it is the timer's
    /// `take`, else what the `take` there names.
    fn main(&mut self, at: (ThreadNo, usize), kind: &Kind) -> Written {
        if let Kind::Unwritten(Unwritten::Completing { error }) = kind {
            self.write_failed(at, error.error())
        } else if matches!(kind, Kind::Take(Take::Timer)) {
            match self {
                Self::Listener(reading, _) => reading.timer(at),
                Self::Outpost(reading) => reading.timer(at),
            }
        } else {
            self.take(at)
        }
    }

    /// Its root takes what the `take` at `place` on `thread` names.
    fn take(&mut self, (thread, place): (ThreadNo, usize)) -> Written {
        match self {
            Self::Listener(reading, _) => {
                reading.world.borrow_mut().enter(thread, place);
                match reading.given_at(place) {
                    Some(item) => reading.take((thread, place), item),
                    None => Vec::new(),
                }
            }
            Self::Outpost(reading) => {
                reading.world.borrow_mut().enter(thread, place);
                match reading.given_at(place) {
                    Some(item) => reading.take((thread, place), item),
                    None => Vec::new(),
                }
            }
        }
    }

    /// Its main thread takes the failure of a write in flight, `error`, at
    /// its line at `place` on `thread`.
    fn write_failed(
        &mut self,
        (thread, place): (ThreadNo, usize),
        error: std::io::Error,
    ) -> Written {
        match self {
            Self::Listener(reading, _) => reading.write_failed(thread, place, error),
            Self::Outpost(reading) => reading.write_failed(thread, place, error),
        }
    }

    /// A worker takes what the `take` at `place` on `thread` names.
    fn work(&mut self, (thread, place): (ThreadNo, usize), worker: u64) {
        match self {
            Self::Listener(reading, _) => reading.work(thread, place, worker),
            Self::Outpost(reading) => reading.work(thread, place, worker),
        }
    }

    /// The registration thread takes what its line at `place` on `thread`
    /// names.
    fn register(&mut self, (thread, place): (ThreadNo, usize)) {
        match self {
            Self::Listener(reading, _) => reading.register(thread, place),
            Self::Outpost(reading) => reading.register(thread, place),
        }
    }

    /// A callback runs: its line at `place` on `thread`.
    fn callback(&mut self, (thread, place): (ThreadNo, usize)) {
        let world = match self {
            Self::Listener(reading, _) => Rc::clone(&reading.world),
            Self::Outpost(reading) => Rc::clone(&reading.world),
        };
        let line = world
            .borrow()
            .process()
            .lines
            .get(place)
            .map(|line| line.kind.clone());
        let Some(Kind::Delivered(delivered)) = line else {
            return;
        };
        match (self, &delivered.callback) {
            (Self::Listener(reading, hooks), Callback::Msaa(_)) => {
                delivered_to_hooks(reading, hooks, (thread, place), &delivered);
            }
            (Self::Outpost(_), Callback::Msaa(_)) => {
                world
                    .borrow()
                    .miss("a WinEvent delivered to an outpost, which sets no hook");
            }
            (Self::Listener(reading, _), Callback::Uia(_)) => {
                reading.handled((thread, place), &delivered);
            }
            (Self::Outpost(reading), Callback::Uia(_)) => {
                reading.handled((thread, place), &delivered);
            }
        }
    }
}

mod hooks;
mod restored;
pub use hooks::Hooks;
use hooks::{delivered_to_hooks, hook_sink, set_listener_hooks};
pub use restored::Restores;
pub(crate) use restored::reads_back;

#[cfg(test)]
mod tests;
