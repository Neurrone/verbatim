//! A reader in the replay: its real root, stepped by the shell's neutral
//! half (`verbatim_reader_process::shell`) as its main thread's lines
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
//! - A worker's job, or a registration item, whose next line where its catch
//!   is asked is the thread's `panic` line, or the `send` of the item the catch
//!   makes, `Item::Panicked` or `Item::RegistrationPanicked`, hands the root that
//!   item, the worker retired or the registration thread making only
//!   releases from then on.
//! - A callback that a `panic` line names as its input drops its event
//!   undelivered, its number, which its `delivered` line holds, taken; so does
//!   a callback delivered inside a call (`World::number_of`).
//! - A main thread's turn whose next line is so its `panic` line ends the reader
//!   there as `Ending::Panicked(PanickedOn::MainThread)`. A panic in the reader's
//!   clean end is after its `over` line, so it is not taken for a turn's.
//!
//! The job, item or turn runs up to the live panic, under the replay's catch
//! ([`crate::caught`]): what it asks for past that is a note, and what it leaves
//! unmade before it is a miss. A panic of its own is held against the `panic`
//! line by message and file, a difference listed as a departure, and none means
//! the live panic was in code only the live reader runs. A panic the recording
//! does not hold is a miss, or a note past its thread's last line, and ends what
//! it would live: a job, an item or the reader. A callback delivered inside a
//! call is caught on its own, a panic there listed before it unwinds on
//! (`Turns`'s `called_back`). Every failed check of the replay's own runs outside
//! any catch, and fails the replay.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::num::{NonZeroU32, NonZeroU64};
use std::rc::Rc;

use verbatim_core::ToChild;
use verbatim_core_shell_logic::child::{Carried, FromChild};
use verbatim_listener_logic::root::ListenerRoot;
use verbatim_model::Origin;
use verbatim_outpost_logic::root::OutpostRoot;
use verbatim_protocol::peer::end::ReaderEnd;
use verbatim_protocol::peer::{
    FromListener, FromOutpost, HeldView, Id, ToAssignedOutpost, ToListener,
};
use verbatim_reader_process::bench::{Bench, Did, Element, Handed, Pair};
use verbatim_reader_process::crew::WorkerId;
use verbatim_reader_process::heard::EventTraces;
use verbatim_reader_process::job::{Catch, Taken, ToWorkerKind, Unread, Unwound};
use verbatim_reader_process::reader::Dump;
use verbatim_reader_process::rig::Steps;
use verbatim_reader_process::role::Role;
use verbatim_reader_process::shell::{
    self, Ending, Item, Left, PanickedOn, Reading as PipeReading, Root, SentPlaces, Stopped, Woke,
};
use verbatim_reading::platform::{ReadsBy, Runs};
use verbatim_recording::ids::ThreadNo;
use verbatim_recording::line::{Delivered, Halt, Kind, Take, Unwritten};
use verbatim_recording::start::Start;
use verbatim_windows_calls::api::{Callback, FailedWrite, Frames, Replayed, Stamped, Untaken};

use crate::caught::catching;
use crate::judge::same;
use crate::leaks;
use crate::recording::ReaderThread;
use crate::world::{CatchLine, Turns, World};

/// A reader of either kind.
#[derive(Debug)]
pub enum Reader {
    /// The focus listener, with its hooks.
    Listener(Box<Reading<ListenerRoot<Element>>>, Hooks),
    /// An outpost.
    Outpost(Box<Reading<OutpostRoot<Element, Replayed<Turns>>>>),
}

/// What a reader wrote to Core: a message at its place on the pipe, its JSON
/// text, with the message itself.
pub type Written = Vec<(NonZeroU32, String, FromChild)>;

/// What a reader writes Core.
pub trait ToCore: Pair + serde::Serialize + Into<FromChild> {
    /// The reader's name, as a departure gives it.
    const NAME: &'static str;

    /// The body of Core's message to this reader, as its pipe carries it;
    /// none for a message to another kind of reader.
    fn body(message: &ToChild) -> Option<Result<Vec<u8>, serde_json::Error>>;

    /// What Core's message to this reader, `body`, says that Core holds of its
    /// objects; none for one that says nothing of them.
    fn told(body: &[u8]) -> Option<HeldView>;
}

impl ToCore for FromListener {
    const NAME: &'static str = "the listener";

    fn body(message: &ToChild) -> Option<Result<Vec<u8>, serde_json::Error>> {
        match message {
            ToChild::UnstartedListener(_) | ToChild::Listener(_) | ToChild::Recording(_) => {
                Some(serde_json::to_vec(&Carried(message)))
            }
            ToChild::Unassigned(_) | ToChild::Assigned(_) => None,
        }
    }

    fn told(body: &[u8]) -> Option<HeldView> {
        match serde_json::from_slice(body).ok()? {
            ToListener::Ask(ask) => Some(ask.held),
            ToListener::Cancel(cancel) => Some(cancel.held),
            ToListener::HeldView(held) => Some(held),
            ToListener::Exited(_) | ToListener::Rules(_) | ToListener::Recording(_) => None,
        }
    }
}

impl ToCore for FromOutpost {
    const NAME: &'static str = "an outpost";

    fn body(message: &ToChild) -> Option<Result<Vec<u8>, serde_json::Error>> {
        match message {
            ToChild::Unassigned(_) | ToChild::Assigned(_) | ToChild::Recording(_) => {
                Some(serde_json::to_vec(&Carried(message)))
            }
            ToChild::UnstartedListener(_) | ToChild::Listener(_) => None,
        }
    }

    /// An outpost with no program is told of no objects, and keeps none.
    fn told(body: &[u8]) -> Option<HeldView> {
        match serde_json::from_slice(body).ok()? {
            ToAssignedOutpost::Ask(ask) => Some(ask.held),
            ToAssignedOutpost::Cancel(cancel) => Some(cancel.held),
            ToAssignedOutpost::HeldView(held) => Some(held),
            ToAssignedOutpost::Rules(_) | ToAssignedOutpost::Recording(_) => None,
        }
    }
}

/// The replay's catch of a job or a registration item, which unwinds where its
/// live one did, by the recording's word (`World::unwound`).
impl Catch for Turns {
    fn catch<T>(self, run: impl FnOnce() -> T) -> Result<T, Unwound> {
        contained(&self.0, run)
    }
}

/// Runs `run`, the current turn's work, to where its live one unwound or its own
/// panic does.
fn contained<T>(world: &Rc<RefCell<World>>, run: impl FnOnce() -> T) -> Result<T, Unwound> {
    let (ran, caught) = match catching(run) {
        Ok(ran) => (Ok(ran), None),
        Err(caught) => (Err(Unwound), Some(caught)),
    };
    if world.borrow_mut().unwound(caught.as_ref()) {
        return Err(Unwound);
    }
    ran
}

/// How far a reader is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Life {
    /// Its root is stepped.
    Runs,
    /// Its root is stepped no more: a write failed, its root ended at a defect or
    /// its registration thread's panic, or the replay stopped.
    Stopped,
    /// Its root ended, and its registrations end with it.
    Ended,
}

/// A reader's root and the parts of its process the replay runs.
#[derive(Debug)]
pub struct Reading<R: Root<Element, Sent: Pair>> {
    root: R,
    world: Rc<RefCell<World>>,
    /// Its workers and registration thread, and its main thread's link.
    bench: Bench<R::Sent, Turns>,
    life: Life,
    /// How many times the checkpoint check restored its root from its own
    /// saved form at a quiet turn; none where the check does not run.
    restores: Option<usize>,
    /// How many items its root took from their recorded content.
    recorded: usize,
    /// The objects of its workers' found leaked, each listed once.
    leaked: BTreeSet<Id>,
}

impl<R> Reading<R>
where
    R: Root<Element, Sent: ToCore>,
    <R::Sent as Role<Element>>::Job: serde::Serialize,
    <R::Sent as Role<Element>>::Done: serde::Serialize,
    Item<Element, R::Sent>: serde::Serialize + serde::de::DeserializeOwned,
    R: Restores,
{
    /// The reader whose root is `root`, over `world`, its events' traces
    /// `traces` and what its hooks hand it in `handed`, its next message to
    /// Core at the place `sent` says, restored at each quiet turn when
    /// `restores`.
    fn new(
        root: R,
        (traces, handed): (Rc<EventTraces>, Handed<R::Sent>),
        (world, sent): (&Rc<RefCell<World>>, SentPlaces),
        (runs, restores): (Runs, bool),
    ) -> Self {
        let mut bench = Bench::over(Turns(Rc::clone(world)), runs, traces).handing(handed);
        bench.sent_from(sent);
        Self {
            root,
            world: Rc::clone(world),
            bench,
            life: Life::Runs,
            restores: restores.then_some(0),
            recorded: 0,
            leaked: BTreeSet::new(),
        }
    }

    /// The reader whose root is `root`, over `world`,
    /// started: its start's effects made. `hears` is its events' traces and
    /// what its hooks hand it in.
    fn start(
        root: R,
        hears: (Rc<EventTraces>, Handed<R::Sent>),
        world: &Rc<RefCell<World>>,
        how: (Runs, bool),
    ) -> (Self, Written) {
        let mut reading = Self::new(root, hears, (world, SentPlaces::FIRST), how);
        let written = reading.stepped(|root, bench, left| {
            let by = bench.before();
            shell::begin(root, bench, &by, left)
        });
        (reading, written)
    }

    /// Steps its root by `step` on its main thread, in the turn its line
    /// begins, which the world entered, as the shell's neutral half does, and
    /// says what it wrote to Core. The step runs under the catch of its main
    /// thread (the module's docs).
    fn stepped(
        &mut self,
        step: impl FnOnce(
            &mut R,
            &mut Bench<R::Sent, Turns>,
            &mut Left<Element, R::Sent>,
        ) -> Result<(), Stopped>,
    ) -> Written {
        let mut left = Left::default();
        let unwound = Ending::from(Unwound);
        let over = shell::over(&unwound, ReaderEnd::Panicked);
        self.world.borrow_mut().contain(CatchLine::Over(over));
        let (root, bench) = (&mut self.root, &mut self.bench);
        let steps = Steps::before();
        let ran = contained(&self.world, || step(root, bench, &mut left));
        if ran.is_ok() {
            steps.stepped();
        }
        self.ran(ran.unwrap_or_else(|Unwound| Err(unwound.into())));
        let written = self.written();
        if self.life == Life::Runs {
            self.workers_leak();
            self.restore_quiet();
        }
        written
    }

    /// Holds the reader's end, when it ended, against its main thread's `over`
    /// line. The bench fails a write only where the recording holds the live
    /// write failing, so the replayed reader stopped where the live one did,
    /// which then stepped nothing more until its pipe ended. A read the
    /// recording lacks is judged where it is made.
    fn ran(&mut self, ran: Result<(), Stopped>) {
        let Err(stopped) = ran else {
            return;
        };
        self.life = Life::Stopped;
        match stopped {
            Stopped::PipeClosed | Stopped::Ends(Ending::Unread(_)) => {}
            Stopped::Ends(ending) => {
                let over = shell::over(&ending, shell::exit_code(&ending));
                self.world.borrow_mut().ended(R::Sent::NAME, &over);
                if !matches!(
                    ending,
                    Ending::Defect(_) | Ending::Panicked(PanickedOn::Registration)
                ) {
                    self.life = Life::Ended;
                }
            }
        }
    }

    /// Its messages to Core since this was last asked, each at the place its shell
    /// counted, as the live one counts them, but for one the recording lacks,
    /// which was judged as it was made ([`World::unwritten`]) and no live reader
    /// wrote.
    ///
    /// Each defect its root found since then is a miss, as one of Core's shell's is.
    /// The recording holds none, so one the live reader found too is as much a miss:
    /// only a bug makes one, and the recorded run had it. A worker's panic is not
    /// among them, being the recording's to say; and past a stop of the root's
    /// replay, which answers nothing more, one follows from the stop.
    fn written(&mut self) -> Written {
        let mut written = Vec::new();
        let mut sent = Vec::new();
        let stopped = self.world.borrow().root_stopped();
        for did in self.bench.did() {
            match did {
                Did::Sent(message) => sent.push(message),
                Did::Defect(what) if !stopped => {
                    let world = self.world.borrow();
                    world.wrong_here(format_args!("a defect of the reader's: {what}"));
                }
                Did::Defect(_)
                | Did::JobPanicked
                | Did::Started(_)
                | Did::Gave(..)
                | Did::Ended(_)
                | Did::Abandoned(_)
                | Did::RegistersDesktop
                | Did::SetsHooks
                | Did::ChangesRefusals(_)
                | Did::Registers(_)
                | Did::Unregisters(_)
                | Did::ReleasesOnRegistration(_)
                | Did::Recording(_)
                | Did::Logged(_) => {}
            }
        }
        let places = self.world.borrow_mut().wrote();
        for (message, place) in sent.into_iter().zip(places) {
            let Some(place) = place else {
                continue;
            };
            let content = serde_json::to_string(&message).unwrap_or_else(|_| "null".to_owned());
            written.push((place, content, message.into()));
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
                    .borrow_mut()
                    .stops(format_args!("Core's message does not write: {error}"));
                return Vec::new();
            }
            None => {
                self.world.borrow_mut().stops(format_args!(
                    "another reader's message on {}'s pipe",
                    R::Sent::NAME
                ));
                return Vec::new();
            }
        };
        self.read(thread, place, &body)
    }

    /// Steps its root with `woke`, the wake the line the world entered
    /// records, by the shell's neutral half, its input opened as that line.
    fn woken(&mut self, woke: Woke<Element, R::Sent>) -> Written {
        let mut turns = self.bench.before();
        self.stepped(|root, bench, left| shell::turn(root, bench, &mut turns, woke, left))
    }

    /// Its root takes Core's message `body`, as its pipe carried it, read
    /// at its line at `place` on `thread`, by the shell's neutral half.
    fn read(&mut self, thread: ThreadNo, place: usize, body: &[u8]) -> Written {
        if !self.world.borrow_mut().enter(thread, place) {
            return Vec::new();
        }
        self.given(body)
    }

    /// Its root takes `body` in the turn the world is in.
    fn given(&mut self, body: &[u8]) -> Written {
        // The recording, not a count here, checks its place on the pipe.
        let mut uncounted = NonZeroU32::MIN;
        let frames = Frames::read(&mut uncounted, vec![body.to_vec()]);
        let then = PipeReading::Going;
        let written = self.woken(Woke::Read { frames, then });
        self.leaks(body);
        written
    }

    /// Lists what its root, which took Core's message `body`, keeps otherwise
    /// than the message says Core holds ([`leaks`]).
    fn leaks(&self, body: &[u8]) {
        let world = self.world.borrow();
        if self.life != Life::Runs || world.root_stopped() {
            return;
        }
        let Some(told) = R::Sent::told(body) else {
            return;
        };
        for leak in leaks::after_a_message(&told, &self.root.dump()) {
            world.wrong_here(leak);
        }
    }

    /// Lists, where its root is quiet, what its workers keep that the root does
    /// not ([`leaks::of_workers`]): not of one abandoned, whose job still runs,
    /// nor of one whose replay is over at a miss, which it follows from.
    fn workers_leak(&mut self) {
        let world = self.world.borrow();
        if self.root.quiet().is_err() || world.root_stopped() {
            return;
        }
        let abandoned = self.root.abandoned();
        let trusted = |worker: WorkerId| {
            !abandoned.contains(&worker) && !world.stopped(ReaderThread::Worker(worker.get()))
        };
        let kept = self.bench.kept().filter(|(worker, _)| trusted(*worker));
        for (id, leak) in leaks::of_workers(kept, &self.root.dump()) {
            if self.leaked.insert(id) {
                world.wrong_here(leak);
            }
        }
    }

    /// Its main thread takes the failure of a write in flight, `error`, the
    /// wake its line at `place` on `thread` records, by the shell's neutral
    /// half, as the live one took it.
    fn write_failed(&mut self, thread: ThreadNo, place: usize, error: std::io::Error) -> Written {
        if !self.world.borrow_mut().enter(thread, place) {
            return Vec::new();
        }
        let failed = FailedWrite::new(error);
        self.woken(Woke::Failed(failed))
    }

    /// Its main thread takes what ends its root with neither a message nor an
    /// item, `halt`, its line at `place` on `thread`, as the live one took it.
    fn halted(&mut self, (thread, place): (ThreadNo, usize), halt: &Halt) -> Written {
        if let Halt::NotJson { body, .. } = halt {
            return self.read(thread, place, body);
        }
        if !self.world.borrow_mut().enter(thread, place) {
            return Vec::new();
        }
        let then = match halt {
            Halt::Wait(error) => return self.woken(Woke::Unwaited(error.error())),
            Halt::PipeFailed(error) => PipeReading::Ended(Err(error.error())),
            Halt::Unframed(why) => PipeReading::Undecoded(why.clone()),
            Halt::PipeEnded | Halt::NotJson { .. } => PipeReading::Ended(Ok(())),
        };
        let frames = Frames::read(&mut NonZeroU32::MIN.clone(), Vec::new());
        self.woken(Woke::Read { frames, then })
    }

    /// Its root takes what its line at `place` on `thread` names, by the shell's
    /// neutral half.
    fn taken(&mut self, thread: ThreadNo, place: usize) -> Written {
        if !self.world.borrow_mut().enter(thread, place) {
            return Vec::new();
        }
        let Some(item) = self.given_at(place) else {
            return Vec::new();
        };
        self.woken(Woke::Own(Untaken::items([item])))
    }

    /// Its root's own timer, at its line at `place` on `thread`, by the
    /// shell's neutral half; a miss where the replayed root has set none.
    fn timer(&mut self, (thread, place): (ThreadNo, usize)) -> Written {
        if !self.world.borrow_mut().enter(thread, place) {
            return Vec::new();
        }
        let Some(due) = self.root.next_due() else {
            self.world.borrow_mut().stops(format_args!(
                "a step of {}'s timer, which the replayed root has not set",
                R::Sent::NAME
            ));
            return Vec::new();
        };
        self.woken(Woke::Own(Untaken::due(due.0)))
    }

    /// The content of the `send` the take at `place` on `thread` names, its turn
    /// entered; none, listed, where it names none that reads.
    fn entered(&self, (thread, place): (ThreadNo, usize)) -> Option<String> {
        if !self.world.borrow_mut().enter(thread, place) {
            return None;
        }
        let recorded = self.recorded_send(place);
        if recorded.is_none() {
            self.world
                .borrow_mut()
                .stops(format_args!("the take at {place} names no send that reads"));
        }
        recorded
    }

    /// `thread`, which the turn is of, took what its root never gave it, `what`:
    /// a miss, unless the root's replay is over, which it follows from. Its own is
    /// over with it.
    fn never_given(&self, what: impl std::fmt::Display) {
        let mut world = self.world.borrow_mut();
        if world.root_stopped() {
            world.leave();
        } else {
            world.stops(what);
        }
    }

    /// The registration thread takes what the `take` at `place` on
    /// `thread` names: the first thing its root asked and it has not taken,
    /// which it makes through its API, handing a registration's answer to
    /// the root, matched to its recorded `send`.
    fn register(&mut self, thread: ThreadNo, place: usize) {
        let Some(recorded) = self.entered((thread, place)) else {
            return;
        };
        let Some(asked) = self.bench.asked() else {
            return self.never_given(format_args!(
                "the registration thread took {recorded}, which its root never asked"
            ));
        };
        if !same(&asked, &recorded) {
            self.world.borrow().differs(format_args!(
                "the registration thread was asked otherwise: replayed {asked}, recorded {recorded}"
            ));
        }
        self.contain(&Item::RegistrationPanicked);
        if let Some(told) = self.bench.register(Turns(Rc::clone(&self.world))) {
            self.hand(told);
        }
    }

    /// [`Reader::end_registrations`].
    fn end_registrations(&mut self) {
        let mut world = self.world.borrow_mut();
        if !world.enter_end() {
            return;
        }
        if self.life == Life::Ended {
            drop(world);
            self.bench.end_registrations();
        } else if world.root_stopped() {
            // Its end follows from the root's, which was judged.
            world.leave();
        }
    }

    /// The turn's work is what its thread's catch contains, whose item is
    /// `panicked`.
    fn contain(&self, panicked: &Item<Element, R::Sent>) {
        if let Ok(item) = serde_json::to_value(panicked) {
            self.world.borrow_mut().contain(CatchLine::Item(item));
        }
    }

    /// A handler's invocation, its thread's line `delivered` at `place`,
    /// delivered into the sink the registration thread added it with,
    /// whose platform answers from the line's turn, and which hands the root
    /// what it heard.
    fn handled(&mut self, (thread, place): (ThreadNo, usize), delivered: &Delivered) {
        let Callback::Uia(callback) = delivered.callback.clone() else {
            self.world
                .borrow()
                .wrong("a WinEvent delivered to a UI Automation handler");
            return;
        };
        if !self.world.borrow_mut().enter(thread, place) {
            return;
        }
        let sink = self.world.borrow().handler_sink(delivered.to);
        let Some(sink) = sink else {
            self.world.borrow_mut().stops(format_args!(
                "a callback of handler {}, which the reader never added",
                delivered.to
            ));
            return;
        };
        let Some(number) = self.numbered(place) else {
            return;
        };
        sink.deliver(callback, number);
    }

    /// Has a worker take, by the body its live thread runs, what it took at its
    /// line at `place`, the take of its root's `send` of it, and hands its
    /// root what it told: the item its catch made where the turn holds the worker's contained panic (the
    /// module's docs).
    fn work(&mut self, thread: ThreadNo, place: usize, number: u64) {
        let Some(recorded) = self.entered((thread, place)) else {
            return;
        };
        let id = WorkerId::mint(number);
        let kind = match serde_json::from_str(&recorded) {
            Ok(kind) => kind,
            Err(error) => {
                self.world.borrow_mut().stops(format_args!(
                    "worker {number} took what no root sends: {error}"
                ));
                return;
            }
        };
        let Some(content) = self.bench.sent_to(id) else {
            let what = match kind {
                ToWorkerKind::End(_) => "an end",
                ToWorkerKind::Job(_) => "a job",
            };
            return self.never_given(format_args!(
                "worker {number} took {what} its root never gave"
            ));
        };
        if !same(&content, &recorded) {
            self.world.borrow().differs(format_args!(
                "worker {number}'s message differs: replayed {content}, recorded {recorded}"
            ));
        }
        self.contain(&Item::Panicked(id));
        let took = self.bench.serve(id, Turns(Rc::clone(&self.world)));
        match took {
            Some(Ok(Taken::Told(item))) => self.hand(item),
            // The live shell logs it as a defect.
            Some(Ok(Taken::LetGo)) => self.world.borrow().wrong(format_args!(
                "a job was sent to worker {number}, whose job panicked"
            )),
            // A read the recording lacks is listed: the job stops at it.
            Some(Ok(Taken::Ended) | Err(Unread { .. })) => {}
            // `sent_to` found the message, which only a worker the bench
            // started is sent.
            None => self
                .world
                .borrow()
                .wrong(format_args!("worker {number} was never started")),
        }
    }

    /// The event number of the callback at its `delivered` line at `place`
    /// ([`World::number_of`]).
    fn numbered(&self, place: usize) -> Option<NonZeroU64> {
        self.world.borrow_mut().number_of(place)
    }

    /// The content of the `send` the take at `place` names
    /// ([`World::sent`]).
    fn recorded_send(&self, place: usize) -> Option<String> {
        let sent = self.sent_by(place)?;
        self.world.borrow().sent(sent).map(str::to_owned)
    }

    /// The number of the line the take at `place` names.
    fn names(&self, place: usize) -> Option<NonZeroU64> {
        let world = self.world.borrow();
        match world.opener(place) {
            Some((_, Kind::Take(Take::Line(number)))) => Some(*number),
            _ => None,
        }
    }

    /// The place of the `send` the take at `place` names.
    fn sent_by(&self, place: usize) -> Option<usize> {
        let number = self.names(place)?;
        self.world.borrow().numbered(number).map(|(sent, _)| sent)
    }

    /// Hands what the thread of the current turn made to the root, by that
    /// turn.
    fn hand(&self, item: Item<Element, R::Sent>) {
        self.bench.handed().hand(item, &self.bench.before());
    }

    /// What its root takes at the `take` at `place`: what a replayed thread
    /// or callback handed it, where one did, else the recorded `send`'s
    /// content, read back.
    fn given_at(&mut self, place: usize) -> Option<Stamped<Item<Element, R::Sent>>> {
        let given = self
            .names(place)
            .and_then(|sent| self.bench.handed().take(sent));
        given.or_else(|| {
            let item = self.recorded_at(place, self.sent_by(place))?;
            Some(self.bench.before().given(item))
        })
    }

    /// The content of the `send` at `sent` that the `take` at `place`
    /// names, read back, for a hand-off no replayed thread gave, which is listed
    /// where the replay runs its turn ([`World::not_given`]).
    fn recorded_at(&mut self, place: usize, sent: Option<usize>) -> Option<Item<Element, R::Sent>> {
        if let Some(sent) = sent {
            self.world.borrow_mut().not_given(sent);
        }
        let read = self
            .recorded_send(place)
            .ok_or_else(|| "it names no hand-off".to_owned())
            .and_then(restored::item);
        // Windows' own failure, which a worker tells outside any turn: the
        // replayed root must have started that worker.
        if let Ok(Item::Unstarted(worker, _)) = &read
            && !self.bench.runs_worker(*worker)
        {
            std::mem::forget(read);
            self.world.borrow_mut().stops(format_args!(
                "{} took line {sent:?}, the word of a worker the replayed root never started",
                R::Sent::NAME
            ));
            return None;
        }
        match read {
            Ok(item) => {
                let before = sent.is_some_and(|sent| self.world.borrow().turn_before_start(sent));
                self.recorded = self.recorded.saturating_add(usize::from(before));
                Some(item)
            }
            Err(why) => {
                self.world.borrow_mut().stops(format_args!(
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
        (world, restores): (&Rc<RefCell<World>>, bool),
        (thread, place): (ThreadNo, usize),
    ) -> Option<(Self, Written)> {
        let traces = Rc::new(EventTraces::new(origin));
        match start {
            // Whether its crashes are left to Windows changes nothing the replay runs.
            Start::Listener { ignored, .. } => {
                // Its rules, Core's first message, have it set its hooks.
                world.borrow_mut().enter(thread, place);
                let ignored = ignored.iter().copied().collect();
                let root = ListenerRoot::new(ignored);
                let hears = (traces, Handed::default());
                let (reading, written) =
                    Reading::start(root, hears, world, (Runs::Listener, restores));
                Some((Self::Listener(Box::new(reading), Hooks::Unasked), written))
            }
            Start::Outpost {
                remote_operations, ..
            } => {
                world.borrow_mut().enter(thread, place);
                let runs = Runs::Outpost(ReadsBy::chosen(*remote_operations));
                let api = Replayed::new(Turns(Rc::clone(world)));
                let root = OutpostRoot::new(api);
                let how = (runs, restores);
                let (reading, written) =
                    Reading::start(root, (traces, Handed::default()), world, how);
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
            Self::Listener(reading, _) => reading.life != Life::Runs,
            Self::Outpost(reading) => reading.life != Life::Runs,
        }
    }

    /// Its root's state.
    pub(crate) fn dump(&self) -> Dump {
        match self {
            Self::Listener(reading, _) => reading.root.dump(),
            Self::Outpost(reading) => reading.root.dump(),
        }
    }

    /// Its root takes Core's message, read at its line at `place` on
    /// `thread`.
    pub fn message(&mut self, (thread, place): (ThreadNo, usize), message: &ToChild) -> Written {
        match self {
            Self::Listener(reading, hooks) => {
                let written = reading.message(thread, place, message);
                set_asked(reading, hooks);
                written
            }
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
            Self::Listener(reading, hooks) => {
                let written = reading.read(thread, place, body);
                set_asked(reading, hooks);
                written
            }
            Self::Outpost(reading) => reading.read(thread, place, body),
        }
    }

    /// Its root, just restored, takes Core's message `body` once more, in the turn
    /// its root part's line begins ([`crate::Options::deliver_again`]).
    pub(crate) fn read_again(&mut self, body: &[u8]) -> Written {
        match self {
            Self::Listener(reading, _) => reading.given(body),
            Self::Outpost(reading) => reading.given(body),
        }
    }

    /// Its main thread's turn at its line at `place` on `thread`, whose
    /// kind is `kind`: the failure of a write in flight where the line is
    /// its `unwritten` line, its root's end where it is a `halt`, its root's own timer where it is the timer's
    /// `take`, else what the `take` there names.
    fn main(&mut self, at: (ThreadNo, usize), kind: &Kind) -> Written {
        if let Kind::Unwritten(Unwritten::Completing { error }) = kind {
            self.write_failed(at, error.error())
        } else if let Kind::Halt(halt) = kind {
            match self {
                Self::Listener(reading, _) => reading.halted(at, halt),
                Self::Outpost(reading) => reading.halted(at, halt),
            }
        } else if matches!(kind, Kind::Take(Take::Timer { .. })) {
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
            Self::Listener(reading, _) => reading.taken(thread, place),
            Self::Outpost(reading) => reading.taken(thread, place),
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

    /// Ends its registrations, as its registration thread does where its root's
    /// end was neither a defect nor that thread's own panic, once every turn has
    /// run: the one part of a reader's end that calls an application. What it did
    /// there is the thread's next lines.
    pub fn end_registrations(&mut self) {
        match self {
            Self::Listener(reading, _) => reading.end_registrations(),
            Self::Outpost(reading) => reading.end_registrations(),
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

    /// A callback runs, or the hook thread takes the refusals its root sent it: its
    /// line at `place` on `thread`.
    fn callback(&mut self, (thread, place): (ThreadNo, usize)) {
        let world = match self {
            Self::Listener(reading, _) => Rc::clone(&reading.world),
            Self::Outpost(reading) => Rc::clone(&reading.world),
        };
        let line = world.borrow().opener(place).map(|(_, kind)| kind.clone());
        let delivered = match (line, &mut *self) {
            (Some(Kind::Delivered(delivered)), _) => delivered,
            // The hook thread's one item from its root.
            (Some(Kind::Take(_)), Self::Listener(reading, hooks)) => {
                return refusals_taken(reading, hooks, (thread, place));
            }
            _ => return,
        };
        match (self, &delivered.callback) {
            (Self::Listener(reading, hooks), Callback::Msaa(_)) => {
                delivered_to_hooks(reading, hooks, (thread, place), &delivered);
            }
            (Self::Outpost(_), Callback::Msaa(_)) => {
                world
                    .borrow()
                    .wrong("a WinEvent delivered to an outpost, which sets no hook");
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

/// Sets the listener's hooks where the message its root has just taken had it
/// ask for them, which only its rules do. The live reader ended there, as it
/// made that effect, where they were not set.
fn set_asked(reading: &mut Reading<ListenerRoot<Element>>, hooks: &mut Hooks) {
    let Some(refusals) = reading.bench.takes_hooks() else {
        return;
    };
    *hooks = set_listener_hooks(
        &reading.world,
        reading.bench.traces(),
        reading.bench.handed(),
        refusals,
    );
    if matches!(hooks, Hooks::Unset) {
        reading.life = Life::Stopped;
    }
}

mod hooks;
mod restored;
pub use hooks::Hooks;
use hooks::{delivered_to_hooks, hook_sink, refusals_taken, set_listener_hooks};
pub use restored::Restores;
pub(crate) use restored::reads_back;

#[cfg(test)]
pub(crate) mod tests;
