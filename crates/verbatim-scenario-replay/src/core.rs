//! Core in the replay: its real reducer, stepped as its shell steps it,
//! with each recorded item it took read back into the input the shell
//! makes of it, and its shell's effects done by the shell's neutral half
//! over the recording's answers.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;
use std::rc::Rc;

use verbatim_core_rewrite::{
    ChildKind, ControlInput, Decision, Effect, HarnessNumber, Input, LaunchTicket, Leaving,
    Reducer, Reply, ToChild,
};
use verbatim_core_shell_logic::inbox::{self, LaunchedChild, Parts, Stop};
use verbatim_core_shell_logic::serve::{self, Shell, Steps, Taken};
use verbatim_core_shell_logic::start::{Ignored, Reducing};
use verbatim_core_shell_logic::{Composing, Windows as _};
use verbatim_input::FromHook;
use verbatim_model::{HookForeground, Pid};
use verbatim_protocol::peer::end::ChildEnd;
use verbatim_protocol::peer::{PeerGeneration, Time, UndecodedFrame};
use verbatim_recording::ids::{Dir, LogId, PipeId, PipePlace, ReaderRole, ThreadNo};
use verbatim_recording::line::{Kind, Take};
use verbatim_windows_calls::api::{
    Hands, MenuApi, MenuAt, Missed, Replayed, ReplayedTurns, Sends, ShellApi as _, Turn, Untaken,
};
use verbatim_windows_calls::object::ObjectId;
use verbatim_windows_calls::utf16::Utf16;

use crate::keys::{Hook, Keys};
use crate::world::{Turns, World};
use breaking::Breaking;
use finished::Finished;
pub use started::{Started, core_start, started};

/// What a line holds of an inbox item's live parts: the form Core's shell
/// writes them in ([`inbox::Item`]).
#[derive(Debug)]
enum Line {}

impl Parts for Line {
    /// The input the message is.
    type Message = Input;
    type Ticket = PeerGeneration;
    type Launched = LaunchedChild;
    type Exit = PeerGeneration;
    type Lost = serde::de::IgnoredAny;
    type Reply = ();
}

/// An item of Core's inbox as its hand-off writes it.
type Item = inbox::Item<Line>;

/// What a `take` of Core's thread names, read back.
type Waking = inbox::Waking<Line>;

/// A control request as its hand-off writes it, without its reply.
type Control = inbox::Control<()>;

/// The frame a `receive` line of `text` says did not decode; none for a
/// message.
fn undecoded(text: &str) -> Option<UndecodedFrame> {
    serde_json::from_str(text).ok()
}

/// A generation's number, as Core's launches are kept by.
const fn number(generation: PeerGeneration) -> u64 {
    generation.0.0.get()
}

/// Where Core's reducer is.
#[derive(Debug)]
enum State {
    /// Before its start's `take`.
    Unstarted,
    /// Stepping.
    Running(Box<Reducer>),
    /// It asked its shell to exit.
    Exited,
    /// Its root part did not restore: the replay listed the miss, which
    /// fails it, and steps nothing.
    Unrestored,
    /// A read of its shell's that the recording does not answer stopped
    /// it: the replay listed the miss, which fails it, and steps nothing
    /// after it on a read it does not have.
    Missed(Missed),
}

/// How the replayed Core's loop stopped ([`Shell::Exited`]).
#[derive(Debug)]
enum Stopped {
    /// Core asked its shell to exit.
    Exit,
    /// A read of its shell's missed ([`State::Missed`]).
    Missed(Missed),
}

impl std::convert::From<Missed> for Stopped {
    fn from(miss: Missed) -> Self {
        Self::Missed(miss)
    }
}

/// Something Core's speech effects did, in order, as the run-twice check
/// compares them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Spoken {
    /// An utterance said: its id, and its id, segments and key as its
    /// `Speak` hand-off writes them.
    Say(u64, serde_json::Value),
    /// All speech stopped.
    StopAll,
    /// Stale utterances dropped.
    DropStale(Vec<u64>),
}

/// Core, replayed: its reducer, and its shell's replayed half, which the
/// loop's neutral half steps a turn at a time, as the recording woke Core's
/// thread (`verbatim_core_shell_logic::serve`).
#[derive(Debug)]
pub struct Core {
    thread: ThreadNo,
    /// Its thread's turns, over the recording.
    turns: ReplayedTurns<Turns>,
    state: State,
    shell: Replaying,
    /// Whether the checkpoint check runs, at each quiet turn restoring
    /// Core from its own saved form ([`Core::restore_quiet`]), with how
    /// many times it restored Core so far; none where it does not run.
    restores: Option<usize>,
}

/// Core's shell in the replay: what it applies, read back from the
/// recording.
#[derive(Debug)]
struct Replaying {
    log: LogId,
    world: Rc<RefCell<World>>,
    windows: Composing<Replayed<Turns>>,
    /// The GUI's menu, each post checked against Core's log where the
    /// shell makes it and answered from it.
    menu: Replayed<Turns>,
    tickets: BTreeMap<PeerGeneration, LaunchTicket>,
    children: BTreeMap<PeerGeneration, LogId>,
    /// The children whose pipe Core closed, after which Core reads none
    /// of their messages.
    closed: BTreeSet<LogId>,
    places: BTreeMap<PeerGeneration, NonZeroU32>,
    hook: Hook,
    /// The readers' logs the replay runs, each with the place of its first
    /// message to Core the replayed reader writes again: those after its
    /// root part, or all from its start.
    senders: BTreeMap<LogId, NonZeroU32>,
    /// The number of the line the turn under way began at.
    at: u64,
    /// The processes Core ignores, which it never opens, held from the
    /// recording as its main thread held them.
    ignored: Ignored<ObjectId>,
    /// The harness's ready event, which Core sets at readiness, and its
    /// shell's acts, its keys sent among them, each checked against Core's
    /// log where the shell makes it.
    ready: (Option<Utf16>, Replayed<Turns>),
    /// The messages Core wrote to its children, each at its place, for
    /// the scheduler to deliver.
    outbox: Vec<(PipePlace, ToChild)>,
    /// What Core said, stopped and dropped, in order, each with the
    /// number of the line its turn began at.
    spoken: Vec<(u64, Spoken)>,
    /// What Core's decisions log said, in order.
    decisions: Vec<Decision>,
    /// The answers Core gave the control plane, and the open pipes it
    /// dropped, each its own once the work that did it finished.
    finished: Finished,
    /// Core broken on purpose ([`crate::Options::drop_pipes_at`]).
    breaking: Breaking,
}

/// An item of Core's thread's turn in the replay: its `take`, with the
/// input a replayed reader wrote for a message it names.
#[derive(Debug, serde::Serialize)]
struct Woke {
    take: Take,
    #[serde(skip)]
    message: Option<Box<Input>>,
}

impl Core {
    /// Core of log `log`, whose thread is `thread`, over `world`, from
    /// `from`, with the checkpoint check when `restores`, and with the
    /// readers' logs the replay runs, `senders`, each with the place of its
    /// first message to Core the replayed reader writes again.
    ///
    /// # Errors
    ///
    /// When the hook's tables do not parse.
    pub fn new(
        (log, thread): (LogId, ThreadNo),
        world: Rc<RefCell<World>>,
        started: Started,
        (from, restores, senders): (From, bool, BTreeMap<LogId, NonZeroU32>),
    ) -> Result<Self, verbatim_model::GestureParseError> {
        // A Core whose ignored processes the recording does not hold never
        // starts: its replay listed the miss, which fails it. From a root
        // part, they are its shell's facts.
        let (ignored, state, hook) = match from {
            From::Start => {
                let hook =
                    Hook::Decided(Box::new(Keys::new(&started.settings, started.frequency)?));
                match hold_ignored(&world, &started.ignored) {
                    Ok(ignored) => (ignored, State::Unstarted, hook),
                    Err(miss) => (Ignored::none(), State::Missed(miss), hook),
                }
            }
            From::Checkpoint(_) => (Ignored::none(), State::Unstarted, Hook::Taken),
        };
        let mut core = Self {
            thread,
            turns: ReplayedTurns(Turns(Rc::clone(&world))),
            state,
            restores: restores.then_some(0),
            shell: Replaying {
                log,
                windows: Composing::new(Replayed::new(Turns(Rc::clone(&world)))),
                menu: Replayed::new(Turns(Rc::clone(&world))),
                ready: (started.ready, Replayed::new(Turns(Rc::clone(&world)))),
                world,
                tickets: BTreeMap::new(),
                children: BTreeMap::new(),
                closed: BTreeSet::new(),
                places: BTreeMap::new(),
                hook,
                senders,
                at: 0,
                ignored,
                outbox: Vec::new(),
                spoken: Vec::new(),
                decisions: Vec::new(),
                finished: Finished::new(),
                breaking: Breaking::default(),
            },
        };
        if let From::Checkpoint(place) = from {
            core.restore_at(place);
        }
        Ok(core)
    }

    /// Its log.
    #[must_use]
    pub const fn log(&self) -> LogId {
        self.shell.log
    }

    /// The answers of its process.
    #[must_use]
    pub const fn world(&self) -> &Rc<RefCell<World>> {
        &self.shell.world
    }

    /// Core's records, while it runs.
    #[must_use]
    pub fn reducer(&self) -> Option<&Reducer> {
        match &self.state {
            State::Running(reducer) => Some(reducer),
            State::Unstarted | State::Exited | State::Unrestored | State::Missed(_) => None,
        }
    }

    /// When Core's own timer is next due, while it runs.
    #[must_use]
    pub fn next_due(&self) -> Option<u64> {
        self.reducer()?.next_due().map(|due| due.at().0)
    }

    /// Whether Core closed the pipe of the child whose log is `child`, so
    /// that it read none of the child's messages after.
    #[must_use]
    pub fn closed(&self, child: LogId) -> bool {
        self.shell.closed.contains(&child)
    }

    /// The messages Core wrote to its children since the last call, each
    /// at its place.
    pub fn written(&mut self) -> std::vec::Drain<'_, (PipePlace, ToChild)> {
        self.shell.outbox.drain(..)
    }

    /// The answers Core gave the control plane since the last call, in
    /// order.
    pub fn answered(&mut self) -> Vec<String> {
        self.shell.finished.answered()
    }

    /// What Core said, stopped and dropped, in order, each with the
    /// number of the line its turn began at, taken.
    pub fn spoken(&mut self) -> Vec<(u64, Spoken)> {
        std::mem::take(&mut self.shell.spoken)
    }

    /// Runs the turn Core's thread's line at `place` begins: a key the hook
    /// decided, or a `take`, given what the replayed readers wrote to Core's
    /// pipes, by the place of each message's `receive`.
    pub fn woken(&mut self, place: usize, received: &mut BTreeMap<usize, Input>) {
        self.shell.begin(self.thread, place);
        match self.shell.line(place) {
            // From a later root part, the hook is not run again.
            Some(Kind::Key(record)) => {
                if let Hook::Decided(keys) = &mut self.shell.hook
                    && let Err(differs) = keys.decide(&record)
                {
                    self.shell
                        .miss(format_args!("a key decided otherwise: {differs}"));
                }
            }
            Some(Kind::Take(take)) if matches!(self.state, State::Unstarted) => self.start(&take),
            Some(Kind::Take(Take::Timer)) => {
                let due = self.next_due();
                match (due, &self.state) {
                    (Some(due), _) => self.turn(Untaken::due(due)),
                    (None, State::Running(_)) => self
                        .shell
                        .departure("a step of Core's timer, which the replayed Core has not set"),
                    (None, _) => self.turn(Untaken::items([])),
                }
            }
            Some(Kind::Take(take)) => {
                let message = match &take {
                    Take::Line(number) => self
                        .shell
                        .world
                        .borrow()
                        .process()
                        .place(number.get())
                        .and_then(|sent| received.remove(&sent)),
                    Take::Key { .. } | Take::Pass { .. } | Take::Off { .. } | Take::Timer => None,
                };
                self.turn(self.item(take, message.map(Box::new)));
            }
            Some(_) | None => {}
        }
    }

    /// The item of `take`, for its turn to open.
    fn item(&self, take: Take, message: Option<Box<Input>>) -> Untaken<Woke> {
        Untaken::items([self.turns.given(Woke { take, message })])
    }

    /// Starts Core's reducer from its start's `take`, as Core's thread does
    /// before its loop, and begins the loop.
    fn start(&mut self, take: &Take) {
        let reducing = match take {
            Take::Line(number) => self.shell.hand(number.get()),
            Take::Key { .. } | Take::Pass { .. } | Take::Off { .. } | Take::Timer => None,
        };
        let Some(text) = reducing else {
            self.shell
                .miss(format_args!("Core took {take:?} before its start"));
            return;
        };
        let Reducing {
            settings,
            own,
            own_integrity,
            announcement,
        } = match serde_json::from_str::<Reducing>(&text) {
            Ok(reducing) => reducing,
            Err(error) => {
                self.shell
                    .miss(format_args!("a malformed `Reducing` line: {error}"));
                return;
            }
        };
        let Some(generation) = self.shell.log.generation() else {
            self.shell.miss("Core's log names no generation");
            return;
        };
        // The start's own line gives its first time.
        let given = self.turns.given(());
        let started = Turn::start(&mut self.turns, given);
        let (mut turn, now) = match started.and_then(|((), mut turn)| {
            let now = turn.next_time()?;
            Ok((turn, now))
        }) {
            Ok(started) => started,
            Err(miss) => {
                self.state = State::Missed(miss);
                return;
            }
        };
        let mut reducer = Reducer::new(Time(now), &settings, own, generation, own_integrity);
        if let Some(said) = announcement {
            reducer.announce_recording(said);
        }
        self.state = State::Running(Box::new(reducer));
        let State::Running(reducer) = &mut self.state else {
            return;
        };
        let ran = serve::begin(reducer.as_mut(), &mut self.shell, &mut turn);
        self.ended(&ran);
    }

    /// One turn of Core's loop, as its shell's neutral half makes it.
    fn turn(&mut self, woken: Untaken<Woke>) {
        self.break_at();
        let reducer = match &mut self.state {
            State::Running(reducer) => reducer,
            // Stopped at a miss its replay listed, which fails it: what
            // follows was never read by this Core.
            State::Missed(_) | State::Unrestored => return,
            State::Unstarted | State::Exited => {
                self.shell.departure(format_args!(
                    "Core's thread woke at line {} after Core's run ended",
                    self.shell.at
                ));
                return;
            }
        };
        let ran = match serve::turn(reducer.as_mut(), &mut self.shell, &mut self.turns, woken) {
            Ok(()) => Ok(()),
            Err(serve::Stop::Exited(stopped)) => Err(stopped),
            Err(serve::Stop::Released(lost)) => {
                self.shell
                    .miss(format_args!("Core released its keys for {lost:?}"));
                Ok(())
            }
        };
        self.ended(&ran);
    }

    /// A turn ended as `ran` says. One a miss stopped is judged only on
    /// what it finished: the stop drops the reducer, which live Core never
    /// does, and what that drop tells is neither Core's answer nor its
    /// defect.
    fn ended(&mut self, ran: &Result<(), Stopped>) {
        match *ran {
            Ok(()) => self.shell.settle(),
            Err(Stopped::Exit) => {
                self.state = State::Exited;
                self.shell.settle();
            }
            Err(Stopped::Missed(miss)) => {
                self.state = State::Missed(miss);
                self.shell.finished.discard();
            }
        }
        self.restore_quiet();
    }
}

impl Replaying {
    /// The kind of its thread's line at `place`.
    fn line(&self, place: usize) -> Option<Kind> {
        self.world
            .borrow()
            .process()
            .lines
            .get(place)
            .map(|line| line.kind.clone())
    }

    /// Enters `thread`'s turn that its line at `place` begins, and holds
    /// that line's number for what the turn says and answers.
    fn begin(&mut self, thread: ThreadNo, place: usize) {
        self.world.borrow_mut().enter(thread, place);
        let number = self.world.borrow().process().numbers.get(place).copied();
        match number {
            Some(number) => self.at = number,
            None => self.miss(format_args!(
                "Core's turn at place {place}, which its log does not number"
            )),
        }
    }

    /// The content of the hand-off whose `send` is line `number`.
    fn hand(&self, number: u64) -> Option<String> {
        let world = self.world.borrow();
        let process = world.process();
        let place = process.place(number)?;
        let Kind::Send(verbatim_recording::line::Sent::Hand(json)) =
            &process.lines.get(place)?.kind
        else {
            return None;
        };
        Some(json.text().to_owned())
    }

    /// The inputs a `take` of Core's thread gives its reducer.
    fn taken<D: Steps>(&mut self, take: &Take, reducer: &D) -> Vec<Input> {
        let Some(waking) = self.read_back(take) else {
            return Vec::new();
        };
        match waking {
            Waking::Item(item) => self.item(item),
            Waking::Message(_, input) => vec![input],
            Waking::Undecoded(frame) => vec![Input::Undecoded(frame.generation)],
            Waking::Hooked(FromHook::Key(told)) => match self.hook.reached(told) {
                Ok(hooked) => reducer.key(&hooked),
                Err(differs) => {
                    self.miss(differs);
                    Vec::new()
                }
            },
            Waking::Hooked(FromHook::Handled(number)) => {
                vec![Input::HarnessKey(HarnessNumber::new(number))]
            }
            // Logged live, stepping nothing.
            Waking::Hooked(FromHook::WakeRefused { .. }) => Vec::new(),
        }
    }

    /// What `take` names, read back from the line that holds it; none,
    /// listed, for what does not read back.
    fn read_back(&mut self, take: &Take) -> Option<Waking> {
        match take {
            Take::Line(number) => {
                let place = self.world.borrow().process().place(number.get());
                let Some(place) = place else {
                    self.miss(format_args!("a take of line {number}, which the log lacks"));
                    return None;
                };
                match self.line(place) {
                    Some(Kind::Receive(receive)) => self.unreplayed(&receive),
                    Some(Kind::Send(verbatim_recording::line::Sent::Hand(json))) => {
                        let text = json.text();
                        self.parsed("an item", text).map(Waking::Item)
                    }
                    Some(_) | None => {
                        self.miss(format_args!(
                            "a take of line {number}, which is no hand-off"
                        ));
                        None
                    }
                }
            }
            Take::Key { item, .. } => self
                .parsed("a hook's post", item.text())
                .map(Waking::Hooked),
            Take::Pass { .. } | Take::Off { .. } | Take::Timer => {
                self.miss(format_args!("a take Core's thread never makes: {take:?}"));
                None
            }
        }
    }

    /// `text`, a line's content, as `what` says it is; none, listed, where
    /// it does not read back.
    fn parsed<T: serde::de::DeserializeOwned>(&self, what: &str, text: &str) -> Option<T> {
        serde_json::from_str(text)
            .inspect_err(|error| {
                self.miss(format_args!(
                    "{what} that does not read back: {error}: {text}"
                ));
            })
            .ok()
    }

    /// A reader's frame no replayed reader wrote: the recorded one, read
    /// back. It is listed only where its reader's turn that sent it is
    /// replayed, which should have written it; one sent before the reader's
    /// root part, or by a reader the replay does not run, is delivered from
    /// its recorded content.
    fn unreplayed(&mut self, receive: &verbatim_recording::line::Receive) -> Option<Waking> {
        let child = receive.at.pipe.child;
        if self
            .senders
            .get(&child)
            .is_some_and(|first| receive.at.place >= *first)
        {
            self.departure(format_args!(
                "Core took {:?}, which no replayed reader wrote",
                receive.at
            ));
        }
        let text = receive.item.text();
        if let Some(frame) = undecoded(text) {
            return Some(Waking::Undecoded(frame));
        }
        let generation = self.generation_of(child)?;
        let what = "a reader's message";
        let input = match child {
            LogId::Reader {
                role: ReaderRole::Listener,
                ..
            } => Input::Listener(generation, self.parsed(what, text)?),
            LogId::Reader {
                role: ReaderRole::Outpost,
                ..
            } => Input::Outpost(generation, self.parsed(what, text)?),
            LogId::Guardian | LogId::Core { .. } => return None,
        };
        Some(Waking::Message(generation, input))
    }

    /// The generation of the child whose log is `child`.
    fn generation_of(&self, child: LogId) -> Option<PeerGeneration> {
        self.children
            .iter()
            .find(|(_, each)| **each == child)
            .map(|(generation, _)| *generation)
    }

    /// The inputs of an item Core's inbox took.
    fn item(&mut self, item: Item) -> Vec<Input> {
        match item {
            Item::Ended(generation) => vec![Input::PipeEnded(generation)],
            Item::Launched(ticket, LaunchedChild { pid, kind }) => {
                self.launched(number(ticket), pid, kind)
            }
            Item::LaunchFailed(ticket) => match self.ticket(number(ticket)) {
                Some(ticket) => vec![Input::LaunchFailed(ticket)],
                None => Vec::new(),
            },
            Item::Exited(generation) => self.exited(number(generation)),
            Item::ProgramExited(run) => vec![Input::ProgramExited(run)],
            Item::Unwaited(generation) => self
                .launched_generation(number(generation))
                .map(|generation| Input::Exited(generation, ChildEnd::EndedByCore))
                .into_iter()
                .collect(),
            Item::Unjoined(generation) => self
                .launched_generation(number(generation))
                .map(Input::PipeEnded)
                .into_iter()
                .collect(),
            Item::Spoke(progress) => vec![Input::SpeechProgress(progress)],
            Item::Hooked => vec![Input::Hooked],
            Item::Control(control) => self.control(&control),
            Item::Stop(Stop::Quit) | Item::Quit => vec![Input::Quit(Leaving::Quit)],
            Item::Stop(Stop::Replaced) => vec![Input::Quit(Leaving::Replaced)],
            Item::ErrorLogged { line } => vec![Input::ErrorLogged(line)],
            // A defect of Core's, which fails the replay as it does Core.
            Item::Strayed(generation) => {
                self.miss(format_args!(
                    "Core's shell was told of a stray open pipe, of generation {}",
                    number(generation)
                ));
                Vec::new()
            }
            // Core's end at another thread's loss, which the replay does not
            // follow yet (`docs/design/replay-by-types.md`, "How each last
            // turn ended").
            Item::ReleaseHeldKeys(_) => {
                self.miss("Core's end as another of its threads was lost, which is not replayed");
                Vec::new()
            }
        }
    }

    /// The ticket of generation `number`, which Core's launch holds.
    fn ticket(&mut self, number: u64) -> Option<LaunchTicket> {
        let found = self
            .tickets
            .keys()
            .copied()
            .find(|generation| generation.0.0.get() == number);
        let ticket = found.and_then(|generation| self.tickets.remove(&generation));
        if ticket.is_none() {
            self.miss(format_args!(
                "a launch of generation {number}, which Core never asked"
            ));
        }
        ticket
    }

    fn launched(&mut self, number: u64, pid: Pid, kind: ChildKind) -> Vec<Input> {
        let Some(ticket) = self.ticket(number) else {
            return Vec::new();
        };
        let generation = ticket.generation();
        if let Some(core) = self.log.generation() {
            self.children.insert(
                generation,
                LogId::Reader {
                    role: match kind {
                        ChildKind::Listener => ReaderRole::Listener,
                        ChildKind::Outpost => ReaderRole::Outpost,
                    },
                    pid: pid.into(),
                    generation: core,
                    peer: generation.0.0,
                },
            );
        }
        vec![Input::Launched(ticket.launched(self.finished.stray()), pid)]
    }

    /// The launched child of generation `number`; none, listed as a miss,
    /// for one Core never launched.
    fn launched_generation(&mut self, number: u64) -> Option<PeerGeneration> {
        let found = self
            .children
            .keys()
            .copied()
            .find(|generation| generation.0.0.get() == number);
        if found.is_none() {
            self.miss(format_args!(
                "an end of generation {number}, which Core never launched"
            ));
        }
        found
    }

    /// A child's exit, its code read as Core's shell reads it, through its
    /// process calls, answered from Core's log.
    fn exited(&mut self, number: u64) -> Vec<Input> {
        let found = self
            .children
            .iter()
            .find(|(generation, _)| generation.0.0.get() == number)
            .map(|(generation, child)| (*generation, child.pid()));
        let Some((generation, Some(pid))) = found else {
            self.miss(format_args!(
                "an exit of generation {number}, which Core never launched"
            ));
            return Vec::new();
        };
        match self.windows.exit_code(Pid::from(pid)) {
            Ok(read) => vec![Input::Exited(generation, read.end())],
            // Listed, which fails the replay: no end is told on a read
            // the recording does not have.
            Err(Missed { .. }) => Vec::new(),
        }
    }

    /// The inputs of a control request, with a reply whose answer the
    /// replay keeps.
    fn control(&mut self, control: &Control) -> Vec<Input> {
        match *control {
            // A fault is acted by the shell, never stepped: Core's
            // recording ends at its `fault` call. A dump is the shell's
            // own work, on a thread of its own, and steps nothing.
            Control::Read(_) | Control::InjectFault(_) | Control::DumpRecorder(()) => Vec::new(),
            // As the shell pops it, at the pointer, without Core's queue; a
            // miss is the world's to list, and the answer only the control
            // plane's reply.
            Control::OpenMenu(()) => {
                let _ = self.menu.show(&MenuAt::Pointer);
                Vec::new()
            }
            Control::AwaitIdle { after, within, .. } => {
                vec![Input::Control(ControlInput::AwaitIdle {
                    after,
                    within,
                    reply: Reply::new(self.finished.answer()),
                })]
            }
            Control::DumpTree { locations, .. } => {
                vec![Input::Control(ControlInput::DumpTree {
                    locations,
                    reply: Reply::new(self.finished.answer()),
                })]
            }
            Control::Quit => vec![Input::Quit(Leaving::Quit)],
        }
    }

    /// Writes `message` to the child of `generation`, at its next place.
    fn write(&mut self, generation: PeerGeneration, message: ToChild) {
        let Some(child) = self.children.get(&generation).copied() else {
            self.miss(format_args!(
                "a message to {generation:?}, which never launched"
            ));
            return;
        };
        let place = self
            .places
            .get(&generation)
            .map_or(Some(NonZeroU32::MIN), |place| place.checked_add(1));
        let Some(place) = place else {
            self.miss(format_args!(
                "a message to {generation:?} past the pipe's last place"
            ));
            return;
        };
        self.places.insert(generation, place);
        self.outbox.push((
            PipePlace {
                pipe: PipeId {
                    child,
                    dir: Dir::ToChild,
                },
                place,
            },
            message,
        ));
    }

    fn miss(&self, what: impl std::fmt::Display) {
        self.world.borrow().miss(what);
    }

    fn departure(&self, what: impl std::fmt::Display) {
        self.world.borrow().departure(what);
    }

    /// The work under way finished: lists each open pipe it dropped.
    fn settle(&mut self) {
        for strayed in self.finished.settle() {
            self.miss(format_args!(
                "Core dropped a launched child's open pipe undischarged, of generation {}",
                number(strayed)
            ));
        }
    }

    /// Applies `effect`, whose step was made at `now`.
    fn effect(
        &mut self,
        effect: Effect,
        now: Time,
        inline: &mut Vec<Input>,
    ) -> Result<(), Stopped> {
        match effect {
            Effect::Send(sending) => {
                let (generation, message, window) = sending.into_parts();
                if let (Some(number), Some(window)) = (message.asks(), window)
                    && self.windows.hung(window).map_err(Stopped::Missed)?
                {
                    inline.push(Input::RefusedHung(number));
                    return Ok(());
                }
                self.write(generation, message);
            }
            // The child's exit comes as recorded.
            Effect::ClosePipe(open) => {
                let generation = open.close();
                if let Some(child) = self.children.get(&generation) {
                    self.closed.insert(*child);
                }
            }
            Effect::Launch(ticket, _) => {
                self.tickets.insert(ticket.generation(), ticket);
            }
            Effect::Open(generation, run) => {
                let opened = self.ignored.open_run(&mut self.windows, run);
                inline.push(opened.map_err(Stopped::Missed)?.input(generation, run));
            }
            Effect::Check(windows) => {
                let checked = verbatim_core_shell_logic::check(&mut self.windows, windows);
                inline.push(checked.map_err(Stopped::Missed)?);
            }
            Effect::Work(work) => {
                let ignored = |pid| self.ignored.contains(pid);
                let worked =
                    verbatim_core_shell_logic::work(&mut self.windows, &ignored, work, |_| {});
                inline.push(Input::Worked(worked.map_err(Stopped::Missed)?));
            }
            Effect::Say(utterance, key, speech, unsaid) => {
                let _ = unsaid.said(now);
                let content = serde_json::json!([utterance.id().0, speech.segments(), key.get()]);
                let said = Spoken::Say(utterance.id().0, content);
                self.spoken.push((self.at, said));
            }
            Effect::StopAllSpeech => self.spoken.push((self.at, Spoken::StopAll)),
            Effect::DropStaleSpeech(utterances) => {
                let dropped = utterances.iter().map(|each| each.0).collect();
                self.spoken.push((self.at, Spoken::DropStale(dropped)));
            }
            Effect::Answer(answer) => answer.give(),
            Effect::AnswerAfterSpeech(answer) => answer.give(),
            Effect::Exit(..) => return Err(Stopped::Exit),
            Effect::Log(_, decision) => self.decisions.push(decision),
            // As the shell sends them; a miss is the world's to list.
            Effect::SendKeys(keys) => {
                let _ = self.ready.1.send_keys(&keys);
            }
            Effect::ReleaseAtExit(strokes) => {
                let _ = self.ready.1.release_at_exit(&strokes);
            }
            Effect::Press(_) => self.miss("Core pressed a chord, which no command does yet"),
            // A sound, a gesture's line and an entry's start are no output the
            // replay compares, and a watched program's exit comes as recorded, as a child's
            // does.
            Effect::Play(..)
            | Effect::Gesture(..)
            | Effect::Started(_)
            | Effect::Watch(_)
            | Effect::EndChild(..)
            | Effect::Profiles(_)
            | Effect::AbandonWork(_)
            | Effect::OutpostEnded(..) => {}
            // As the shell sets it; a miss is the world's to list.
            Effect::Ready => {
                let (name, acts) = &mut self.ready;
                if let Some(name) = name {
                    let _ = acts.ready(name);
                }
            }
            // As the shell pops it; a miss is the world's to list, and the
            // answer only the shell's log.
            Effect::ShowMenu => {
                let _ = self.menu.show(&MenuAt::CentreOfDesktop);
            }
        }
        Ok(())
    }
}

/// Core's shell's replayed half: its clock and its effects over the
/// recording, and what each `take` of its thread gives the reducer.
impl Shell for Replaying {
    type Woken = Woke;
    /// The replay's end of Core's run.
    type Exited = Stopped;

    /// The hook's key records carry the view each key was decided by, so
    /// the replay publishes none; it follows each step, which finished.
    fn publish(&mut self, _: Option<HookForeground>) {
        self.breaking.step();
        self.settle();
    }

    fn apply(
        &mut self,
        effect: Effect,
        now: Time,
        _: &impl Sends,
        inline: &mut Vec<Input>,
    ) -> Result<(), Stopped> {
        self.effect(effect, now, inline)?;
        self.settle();
        Ok(())
    }

    fn take<D: Steps>(&mut self, woken: Woke, reducer: &D, _: &impl Hands) -> Taken {
        Taken::Inputs(match woken.message {
            Some(message) => vec![*message],
            None => self.taken(&woken.take, reducer),
        })
    }
}

/// The processes `pids` names, held through Core's recorded process calls
/// in a turn of its main thread from its start, where Core's start held
/// them, so that exactly those live held are held.
///
/// # Errors
///
/// A miss, which the replay lists.
fn hold_ignored(world: &Rc<RefCell<World>>, pids: &[Pid]) -> Result<Ignored<ObjectId>, Missed> {
    let main = world
        .borrow()
        .process()
        .threads
        .iter()
        .find(|(_, thread)| thread.name.as_deref() == Some("main"))
        .map(|(number, _)| *number);
    if let Some(main) = main {
        world.borrow_mut().from_start(main);
    }
    Ignored::hold(&mut Replayed::new(Turns(Rc::clone(world))), pids)
}

mod breaking;
mod finished;
mod restored;
mod started;
#[cfg(test)]
mod tests;

/// Where the replayed Core starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From {
    /// At its start, the hook run again from its `key` lines.
    Start,
    /// At its root part, the line at this place: the hook is not run
    /// again, and each key is taken from its `take`.
    Checkpoint(usize),
}
