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

use verbatim_core_rewrite::{Input as CoreInput, ToChild};
use verbatim_listener_logic_rewrite::root::ListenerRoot;
use verbatim_model::Origin;
use verbatim_outpost_logic_rewrite::root::OutpostRoot;
use verbatim_protocol::peer::end::ReaderEnd;
use verbatim_protocol::peer::{FromListener, FromOutpost, Id, PeerGeneration, Worked};
use verbatim_reader_rules_rewrite::bench::{Bench, Did, Element, Pair};
use verbatim_reader_rules_rewrite::crew::WorkerId;
use verbatim_reader_rules_rewrite::event::{EventTraces, Listened};
use verbatim_reader_rules_rewrite::platform::{ReadsBy, Runs};
use verbatim_reader_rules_rewrite::rig::{Steps, stepping};
use verbatim_reader_rules_rewrite::role::{Hears, Role};
use verbatim_reader_rules_rewrite::shell::{
    self, Ending, Io, Item, Left, PanickedOn, Root, Stopped, Woke,
};
use verbatim_reader_rules_rewrite::win_event::{hooked_tell, set_hooks};
use verbatim_reader_rules_rewrite::worker::Outcome;
use verbatim_recording::ids::ThreadNo;
use verbatim_recording::line::{Delivered, Kind, PanicCatch, Unwritten};
use verbatim_recording::start::Start;
use verbatim_windows_calls::api::{Callback, Replayed, WinEventSink};

use crate::caught::{Caught, catching};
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
/// Core's input of it.
pub type Written = Vec<(u32, serde_json::Value, CoreInput)>;

/// What a reader writes Core, as Core's input.
pub trait ToCore: Pair + serde::Serialize {
    /// The reader's name, as a departure gives it.
    const NAME: &'static str;

    /// Core's input of `message`, from the reader of `generation`.
    fn input(generation: PeerGeneration, message: Self) -> CoreInput;

    /// The body of Core's message to this reader, as its pipe carries it;
    /// none for a message to another kind of reader.
    fn body(message: &ToChild) -> Option<Result<Vec<u8>, serde_json::Error>>;
}

impl ToCore for FromListener {
    const NAME: &'static str = "the listener";

    fn input(generation: PeerGeneration, message: Self) -> CoreInput {
        CoreInput::Listener(generation, message)
    }

    fn body(message: &ToChild) -> Option<Result<Vec<u8>, serde_json::Error>> {
        match message {
            ToChild::Listener(message) => Some(serde_json::to_vec(message)),
            ToChild::Unassigned(_) | ToChild::Assigned(_) => None,
        }
    }
}

impl ToCore for FromOutpost {
    const NAME: &'static str = "an outpost";

    fn input(generation: PeerGeneration, message: Self) -> CoreInput {
        CoreInput::Outpost(generation, message)
    }

    fn body(message: &ToChild) -> Option<Result<Vec<u8>, serde_json::Error>> {
        match message {
            ToChild::Unassigned(message) => Some(serde_json::to_vec(message)),
            ToChild::Assigned(message) => Some(serde_json::to_vec(message)),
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

/// A reader's root and the parts of its process the replay runs.
#[derive(Debug)]
pub struct Reading<R: Root<Element, Sent: Pair>> {
    root: R,
    generation: PeerGeneration,
    world: Rc<RefCell<World>>,
    /// The traces its callbacks' events begin.
    traces: Rc<EventTraces>,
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
}

/// The listener's hooks in the replay.
#[derive(Debug)]
pub enum Hooks {
    /// Not yet set.
    Unset,
    /// Set, their sinks kept by the world under each hook's id, each
    /// putting what it heard in `heard` for the root.
    Set {
        /// What the hooks heard, until it is handed to the root.
        heard: Rc<RefCell<Vec<Listened<Element>>>>,
    },
    /// Their setting failed, which was listed.
    Failed,
}

impl<R> Reading<R>
where
    R: Root<Element, Sent: ToCore>,
    <R::Sent as Role<Element>>::Job: serde::Serialize,
    <R::Sent as Role<Element>>::Answer: serde::Serialize,
    <R::Sent as Hears<Element>>::Delivered: serde::Serialize,
    Outcome<Element, R::Sent>: serde::Serialize,
{
    /// The reader of `generation` whose root is `root`, over `world`,
    /// started: its start's effects made. Its events' traces are `origin`'s.
    fn start(
        root: R,
        (generation, origin): (PeerGeneration, Origin),
        (world, at): (&Rc<RefCell<World>>, (ThreadNo, usize)),
        (runs, end): (Runs, RecordedEnd),
    ) -> (Self, Written) {
        let traces = Rc::new(EventTraces::new(origin));
        let mut reading = Self {
            root,
            generation,
            world: Rc::clone(world),
            bench: Bench::over(Turns(Rc::clone(world)), runs, Rc::clone(&traces)),
            traces,
            sent: 0,
            given: BTreeMap::new(),
            ended: false,
            end,
        };
        let written = reading.stepped(at, |root, bench, left| {
            let started = root.start();
            shell::make(bench, started, left)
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
            &mut Left<Element, R::Sent, Item<Element, R::Sent>>,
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
            return self.written(usize::MAX);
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
                Stopped::Ends(ending) => {
                    world.departure(format_args!("{} ended: {ending:?}", R::Sent::NAME));
                }
                // The bench fails a write only where the recording holds the
                // live write failing, so the replayed reader stopped where the
                // live one did, which then stepped nothing more.
                Stopped::PipeClosed => {}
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
            written.push((self.sent, content, R::Sent::input(self.generation, message)));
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

    /// Its root takes Core's message `body`, as its pipe carried it, read
    /// at its line at `place` on `thread`, by the shell's neutral half.
    fn read(&mut self, thread: ThreadNo, place: usize, body: &[u8]) -> Written {
        self.world.borrow_mut().enter(thread, place);
        self.stepped((thread, place), |root, bench, left| {
            shell::message(root, bench, body, left)
        })
    }

    /// Its main thread takes the failure of a write in flight, `error`, the
    /// wake its line at `place` on `thread` records, by the shell's neutral
    /// half, as the live one took it.
    fn write_failed(&mut self, thread: ThreadNo, place: usize, error: std::io::Error) -> Written {
        self.world.borrow_mut().enter(thread, place);
        self.stepped((thread, place), |root, bench, left| {
            shell::woken(root, bench, Woke::Io(Io::Written(Err(error))), left)
        })
    }

    /// Its root takes `item`, by the shell's neutral half, as its main
    /// thread's wake at its line at `place` on `thread` brought it.
    fn take(&mut self, at: (ThreadNo, usize), item: Item<Element, R::Sent>) -> Written {
        self.stepped(at, |root, bench, left| {
            shell::woken(root, bench, Woke::Items(vec![item]), left)
        })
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
        let item = Item::RegistrationPanicked;
        let held = serde_json::to_value(&item).is_ok_and(|content| {
            self.world
                .borrow()
                .holds_send_in_turn((thread, place), &content)
        });
        if held {
            let past = self.past_panic((thread, place));
            let bench = &mut self.bench;
            let made = World::running(&self.world, past, || bench.register(|run| catching(run)));
            if let Err(caught) = &made {
                self.held_against_turn((thread, place), caught);
            }
            self.hand_heard(thread);
            self.bench.registration_unwound();
            return self.hand(thread, item);
        }
        let Ok(made) = self
            .bench
            .register(|run| Ok::<_, std::convert::Infallible>(run()));
        self.hand_heard(thread);
        let Some((asked, answer)) = made else {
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
        if let Some(answer) = answer {
            self.hand(thread, Item::Answered(answer));
        }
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

    /// Runs the job a worker took at its line at `place`, the take of its
    /// root's `send` of it, and hands its root what it gave: the item its
    /// catch made where the turn holds the worker's contained panic (the
    /// module's docs).
    fn work(&mut self, thread: ThreadNo, place: usize, number: u64) {
        let Some(recorded) = self.recorded_send(place) else {
            self.world
                .borrow()
                .miss(format_args!("the take at {place} names no send that reads"));
            return;
        };
        if recorded.get("End").is_some() {
            return;
        }
        let id = WorkerId::mint(number);
        self.world.borrow_mut().enter(thread, place);
        let Some(content) = self.bench.given_to(id) else {
            self.world.borrow().miss(format_args!(
                "worker {number} took a job its root never gave"
            ));
            return;
        };
        match serde_json::from_str::<serde_json::Value>(&content) {
            Ok(replayed) => {
                if replayed != recorded {
                    self.world.borrow().departure(format_args!(
                        "worker {number}'s job differs: replayed {replayed}, recorded {recorded}"
                    ));
                }
            }
            Err(error) => self
                .world
                .borrow()
                .miss(format_args!("worker {number}'s job does not read: {error}")),
        }
        let item = Item::Panicked(id);
        let held = serde_json::to_value(&item).is_ok_and(|content| {
            self.world
                .borrow()
                .holds_send_in_turn((thread, place), &content)
        });
        if held {
            let past = self.past_panic((thread, place));
            let (world, bench) = (&self.world, &mut self.bench);
            let ran = World::running(world, past, || bench.run_on(id, |run| catching(run)));
            if let Err(caught) = &ran {
                self.held_against_turn((thread, place), caught);
            }
            self.hand_heard(thread);
            self.bench.unwound(id);
            return self.hand(thread, item);
        }
        let (world, bench) = (&self.world, &mut self.bench);
        let began = world.borrow_mut().now();
        let Ok(ran) = bench.run_on(id, |run| Ok::<_, std::convert::Infallible>(run()));
        self.hand_heard(thread);
        let Some((_, outcome, counts)) = ran else {
            // `given_to` found the job, and a job is given only to a worker
            // the bench started.
            self.world
                .borrow()
                .miss(format_args!("worker {number} was never started"));
            return;
        };
        let ended = self.world.borrow_mut().now();
        // Its calls are those its platform's gate let through, counted as
        // the live worker counts them.
        let Ok(worked) = Worked::between(
            verbatim_protocol::peer::Time(began),
            verbatim_protocol::peer::Time(ended),
            counts.total(),
        ) else {
            self.world.borrow().miss("a job that ended before it began");
            return;
        };
        self.hand(thread, Item::Completed(id, outcome, worked));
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

    /// The content of the `send` the take at `place` names, its objects
    /// named by origin, as every hand-off is compared ([`World::sent`]).
    fn recorded_send(&self, place: usize) -> Option<serde_json::Value> {
        let sent = self.sent_by(place)?;
        self.world.borrow().sent(sent)
    }

    /// The place of the `send` the take at `place` names.
    fn sent_by(&self, place: usize) -> Option<usize> {
        let world = self.world.borrow();
        let process = world.process();
        let Some(Kind::Take(verbatim_recording::line::Take::Line(number))) =
            process.lines.get(place).map(|line| &line.kind)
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
            None => self
                .world
                .borrow()
                .departure(format_args!("{content} has no recorded send")),
        }
    }

    /// What its root takes at the `take` at `place`: what a replayed
    /// thread handed it, or, for what no thread the replay runs makes,
    /// `unrun`'s reading of the recorded `send`.
    fn given_at(
        &mut self,
        place: usize,
        unrun: impl FnOnce(&serde_json::Value) -> Option<Item<Element, R::Sent>>,
    ) -> Option<Item<Element, R::Sent>> {
        let sent = self.sent_by(place);
        if let Some(item) = sent.and_then(|sent| self.given.remove(&sent)) {
            return Some(item);
        }
        let item = self.recorded_send(place).as_ref().and_then(unrun);
        if item.is_none() {
            self.world.borrow().departure(format_args!(
                "{} took line {sent:?}, which no replayed thread made",
                R::Sent::NAME
            ));
        }
        item
    }
}

impl Reader {
    /// The reader of a generation and an origin that `start`, its log's `Start`, names,
    /// over `world`, started at its main thread's first line at `place`;
    /// none for a `Start` no reader has.
    pub fn start(
        start: &Start,
        ids: (PeerGeneration, Origin),
        (world, end): (&Rc<RefCell<World>>, RecordedEnd),
        (thread, place): (ThreadNo, usize),
    ) -> Option<(Self, Written)> {
        world.borrow_mut().enter(thread, place);
        match start {
            Start::Listener { ignored } => {
                let ignored = ignored.iter().copied().collect();
                // Its desktop hooks only its part holds, which the replay
                // never writes; the replayed event thread sets its own.
                let root = stepping(|| ListenerRoot::new(ignored, Vec::new()));
                let (reading, written) =
                    Reading::start(root, ids, (world, (thread, place)), (Runs::Listener, end));
                Some((Self::Listener(Box::new(reading), Hooks::Unset), written))
            }
            Start::Outpost { remote_operations } => {
                let runs = Runs::Outpost(ReadsBy::chosen(*remote_operations));
                let api = Replayed::new(Turns(Rc::clone(world)));
                let root = OutpostRoot::new(api);
                let (reading, written) =
                    Reading::start(root, ids, (world, (thread, place)), (runs, end));
                Some((Self::Outpost(Box::new(reading)), written))
            }
            Start::Core(_) | Start::Unreplayed => None,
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
    /// its `unwritten` line, else what the `take` there names.
    pub fn main(&mut self, at: (ThreadNo, usize), kind: &Kind) -> Written {
        if let Kind::Unwritten(Unwritten::Completing { error }) = kind {
            self.write_failed(at, error.error())
        } else {
            self.take(at)
        }
    }

    /// Its root takes what the `take` at `place` on `thread` names.
    fn take(&mut self, (thread, place): (ThreadNo, usize)) -> Written {
        match self {
            Self::Listener(reading, _) => {
                reading.world.borrow_mut().enter(thread, place);
                match reading.given_at(place, |_| None) {
                    Some(item) => reading.take((thread, place), item),
                    None => Vec::new(),
                }
            }
            Self::Outpost(reading) => {
                reading.world.borrow_mut().enter(thread, place);
                match reading.given_at(place, |_| None) {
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
    pub fn work(&mut self, (thread, place): (ThreadNo, usize), worker: u64) {
        match self {
            Self::Listener(reading, _) => reading.work(thread, place, worker),
            Self::Outpost(reading) => reading.work(thread, place, worker),
        }
    }

    /// The registration thread takes what its line at `place` on `thread`
    /// names.
    pub fn register(&mut self, (thread, place): (ThreadNo, usize)) {
        match self {
            Self::Listener(reading, _) => reading.register(thread, place),
            Self::Outpost(reading) => reading.register(thread, place),
        }
    }

    /// A callback runs: its line at `place` on `thread`.
    pub fn callback(&mut self, (thread, place): (ThreadNo, usize)) {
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

/// Delivers the recorded callback `delivered`, the hook thread's line at
/// `place`, into the sink of the hook it names, setting the listener's
/// hooks over the recording first, as the hook thread did at its start,
/// and hands the root what the sink heard.
fn delivered_to_hooks(
    reading: &mut Reading<ListenerRoot<Element>>,
    hooks: &mut Hooks,
    (thread, place): (ThreadNo, usize),
    delivered: &Delivered,
) {
    if matches!(hooks, Hooks::Unset) {
        *hooks = set_listener_hooks(&reading.world, &reading.traces, thread);
    }
    let Hooks::Set { heard } = hooks else {
        return;
    };
    let heard = Rc::clone(heard);
    reading.world.borrow_mut().enter(thread, place);
    let sink = reading.world.borrow().hook_sink(delivered.to);
    let Some(sink) = sink else {
        reading.world.borrow().miss(format_args!(
            "a callback of hook {}, which the listener never set",
            delivered.to
        ));
        return;
    };
    let Callback::Msaa(callback) = delivered.callback else {
        return;
    };
    let Some((number, false)) = reading.numbered((thread, place)) else {
        return;
    };
    sink.numbered(callback, number);
    let made: Vec<_> = heard.borrow_mut().drain(..).collect();
    for heard in made {
        reading.hand(thread, Item::Delivered(heard));
    }
    reading.hand_heard(thread);
}

/// Sets the listener's hooks over the recording, from the start of the
/// hook thread `thread`, with the live hooks' sinks.
fn set_listener_hooks(
    world: &Rc<RefCell<World>>,
    traces: &Rc<EventTraces>,
    thread: ThreadNo,
) -> Hooks {
    world.borrow_mut().from_start(thread);
    let heard = Rc::new(RefCell::new(Vec::new()));
    let sink = || {
        let world = Rc::downgrade(world);
        let (heard, traces) = (Rc::clone(&heard), Rc::clone(traces));
        // The replay delivers each callback with its line's number
        // (`WinEventSink::numbered`), never drawing one from the count.
        WinEventSink::new(traces.numbers(), move |callback, number| {
            let Some(world) = world.upgrade() else {
                return;
            };
            let mut api = Replayed::new(Turns(world));
            if let Some(tell) = hooked_tell(&mut api, callback, traces.of(number)) {
                heard.borrow_mut().push(Listened::WinEvent(tell));
            }
        })
    };
    let mut api = Replayed::new(Turns(Rc::clone(world)));
    match set_hooks(&mut api, sink) {
        // The replay's hooks are their ids, which hold nothing.
        Ok(_) => Hooks::Set { heard },
        Err(failed) => {
            world.borrow().miss(format_args!(
                "the listener's hooks were not set: {failed:?}"
            ));
            Hooks::Failed
        }
    }
}

#[cfg(test)]
mod tests;
