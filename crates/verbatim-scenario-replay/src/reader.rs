//! A reader in the replay: its real root, its workers run by the bench
//! over the recording's answers, its registration thread's stand-in, and
//! its callbacks given to the shared builders as its shell's threads give
//! them (`docs/design/recording.md`, section 4).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;
use std::rc::Rc;

use verbatim_core_rewrite::{Input as CoreInput, ToChild};
use verbatim_listener_logic_rewrite::{self as listener, Listener};
use verbatim_model::Pid;
use verbatim_model::event_kind::{EVENT_KINDS, EventKind, Source};
use verbatim_model::peer::window::TellWindow;
use verbatim_model::peer::{
    FromListener, FromOutpost, Id, PeerGeneration, ProcessRun, RequestNumber, Time, Worked,
};
use verbatim_outpost_logic_rewrite::{self as outpost, Outpost};
use verbatim_raw::raw::Raw;
use verbatim_reader_rules_rewrite::answers::{self, RunHold};
use verbatim_reader_rules_rewrite::bench::{Bench, Did, Element, Pair, Registrar};
use verbatim_reader_rules_rewrite::crew::WorkerId;
use verbatim_reader_rules_rewrite::event::{FOLLOWED, Heard, acceptance, heard_win, uia_heard};
use verbatim_reader_rules_rewrite::platform::{Platform, Runs, Value};
use verbatim_reader_rules_rewrite::reader::Effect;
use verbatim_reader_rules_rewrite::rig::stepping;
use verbatim_reader_rules_rewrite::role::{ListenerAnswer, Role};
use verbatim_reader_rules_rewrite::win_event::{LISTENER_KINDS, RawWinEvent, WinEvent, filter};
use verbatim_reader_rules_rewrite::worker::Outcome;
use verbatim_recording::api::Replayed;
use verbatim_recording::ids::ThreadNo;
use verbatim_recording::line::Kind;

use crate::core::without_trace_ids;
use crate::untyped::{FilterLines, ReplayRaw};
use crate::world::{Route, Turns, World};

/// What a reader's own threads hand its root, made by the replay.
#[derive(Debug)]
pub enum Back<H: Role<Element>> {
    /// A worker's job ran.
    Completed(WorkerId, Outcome<Element, H>, Worked),
    /// The registration thread's answer.
    Answered(<H as Role<Element>>::Answer),
}

/// A reader of either kind.
#[derive(Debug)]
pub enum Reader {
    /// The focus listener.
    Listener(Box<Listening>),
    /// An outpost.
    Outpost(Box<Outposting>),
}

/// What a reader's root was given by its own threads, by the place of the
/// recorded `send` it was matched to.
#[derive(Debug)]
enum Given<M: Pair, H> {
    Back(Back<M>),
    Heard(H),
}

/// The parts every reader has.
#[derive(Debug)]
struct Parts<M: Pair, H> {
    generation: PeerGeneration,
    world: Rc<RefCell<World>>,
    bench: Bench<M, Turns>,
    /// The next place on the pipe to Core.
    sent: u32,
    /// What its threads handed its root, until the root takes it.
    given: BTreeMap<usize, Given<M, H>>,
    /// Whether its root ended it.
    ended: bool,
}

/// What a reader wrote to Core: a message at its place on the pipe, with
/// Core's input of it.
pub type Written = Vec<(u32, serde_json::Value, CoreInput)>;

impl<M: Pair + serde::Serialize, H> Parts<M, H>
where
    <M as Role<Element>>::Job: serde::Serialize,
{
    fn new(generation: PeerGeneration, world: &Rc<RefCell<World>>) -> Self {
        let registrar: Rc<RefCell<dyn Registrar>> = world.clone();
        Self {
            generation,
            world: Rc::clone(world),
            bench: Bench::over(Turns(Rc::clone(world)), registrar),
            sent: 0,
            given: BTreeMap::new(),
            ended: false,
        }
    }

    /// The clock read a root's step makes.
    fn now(&self) -> Time {
        Time(self.world.borrow_mut().now())
    }

    /// Takes the effects of a root's step: its messages to Core, each at
    /// its place, and what its registration thread then makes, each
    /// matched to the registration thread's recorded `send`.
    fn took(
        &mut self,
        effects: Vec<Effect<Element, M>>,
        input: impl Fn(M) -> CoreInput,
        answered: impl Fn(<M as Role<Element>>::Answer) -> Given<M, H>,
    ) -> Written
    where
        <M as Role<Element>>::Answer: serde::Serialize,
    {
        self.bench.take(effects);
        let mut written = Vec::new();
        for did in self.bench.did() {
            if let Did::Sent(message) = did {
                self.sent = self.sent.saturating_add(1);
                let content = serde_json::to_value(&message).unwrap_or(serde_json::Value::Null);
                written.push((self.sent, content, input(message)));
            }
        }
        let registration = {
            let world = self.world.borrow();
            let threads = &world.process().threads;
            threads
                .iter()
                .find(|(_, thread)| thread.role == crate::recording::Role::Registration)
                .map(|(number, _)| *number)
        };
        while let Some(answer) = self.bench.register() {
            let content = serde_json::json!({ "Answered": &answer });
            let matched = registration.and_then(|thread| {
                self.world
                    .borrow_mut()
                    .match_send(thread, &without_trace_ids(content))
            });
            match matched {
                Some(place) => {
                    self.given.insert(place, answered(answer));
                }
                None => self
                    .world
                    .borrow()
                    .departure("a registration's answer with no recorded send"),
            }
        }
        written
    }

    /// Runs the job a worker took at its line at `place`, the take of its
    /// root's `send` of it.
    fn work(
        &mut self,
        thread: ThreadNo,
        place: usize,
        number: u64,
    ) -> Option<(WorkerId, Outcome<Element, M>, Worked)> {
        let recorded = self.recorded_send(place)?;
        if recorded.get("End").is_some() {
            return None;
        }
        let id = WorkerId::mint(number);
        self.world.borrow_mut().enter(thread, place);
        let began = self.now();
        let Some((content, outcome)) = self.bench.run_on(id) else {
            self.world.borrow().miss(format_args!(
                "worker {number} took a job its root never gave"
            ));
            return None;
        };
        let ended = self.now();
        let replayed: serde_json::Value = serde_json::from_str(&content).unwrap_or_default();
        if without_trace_ids(replayed.clone()) != without_trace_ids(recorded.clone()) {
            self.world.borrow().departure(format_args!(
                "worker {number}'s job differs: replayed {replayed}, recorded {recorded}"
            ));
        }
        let calls = self.world.borrow_mut().answer("counted calls", &[]);
        let calls = match calls {
            Some(Raw::Uint(calls)) => u32::try_from(calls).ok(),
            Some(_) | None => None,
        };
        let Some(calls) = calls else {
            self.world.borrow().miss("a job's count of calls");
            return None;
        };
        let Ok(worked) = Worked::between(began, ended, calls) else {
            self.world.borrow().miss("a job that ended before it began");
            return None;
        };
        Some((id, outcome, worked))
    }

    /// The content of the `send` the take at `place` names.
    fn recorded_send(&self, place: usize) -> Option<serde_json::Value> {
        let world = self.world.borrow();
        let process = world.process();
        let Some(Kind::Take(verbatim_recording::line::Take::Line(number))) =
            process.lines.get(place).map(|line| &line.kind)
        else {
            return None;
        };
        let sent = process.place(number.get())?;
        let text = crate::recording::hand_of(&process.lines.get(sent)?.kind)?;
        serde_json::from_str(text).ok()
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

    /// Hands what a thread made to the root, matched to `thread`'s
    /// recorded `send` of the same content.
    fn hand(&mut self, thread: ThreadNo, content: &serde_json::Value, given: Given<M, H>) {
        let matched = self
            .world
            .borrow_mut()
            .match_send(thread, &without_trace_ids(content.clone()));
        match matched {
            Some(place) => {
                self.given.insert(place, given);
            }
            None => self
                .world
                .borrow()
                .departure(format_args!("{content} has no recorded send")),
        }
    }
}

/// The focus listener.
#[derive(Debug)]
pub struct Listening {
    root: Listener<Element>,
    parts: Parts<FromListener, Heard<Element>>,
}

/// An outpost.
#[derive(Debug)]
pub struct Outposting {
    root: Outpost<Element>,
    parts: Parts<FromOutpost, (RequestNumber, TellWindow, Heard<Element>)>,
}

impl Reader {
    /// The reader of `generation`, of kind `listener` or an outpost, over
    /// `world`, started at its main thread's first line at `place`.
    pub fn start(
        listening: bool,
        generation: PeerGeneration,
        world: &Rc<RefCell<World>>,
        (thread, place): (ThreadNo, usize),
    ) -> (Self, Written) {
        world.borrow_mut().enter(thread, place);
        if listening {
            let ignored = world.borrow_mut().answer("ignored processes", &[]);
            let ignored: BTreeSet<Pid> = match ignored {
                Some(Raw::List(pids)) => pids
                    .iter()
                    .filter_map(|pid| {
                        let Raw::Uint(pid) = pid else {
                            return None;
                        };
                        u32::try_from(*pid).ok().map(Pid)
                    })
                    .collect(),
                Some(_) | None => BTreeSet::new(),
            };
            let (root, effects) = stepping(|| Listener::new(ignored));
            let mut reader = Listening {
                root,
                parts: Parts::new(generation, world),
            };
            let written = reader.took(effects);
            (Self::Listener(Box::new(reader)), written)
        } else {
            let mut reader = Outposting {
                root: Outpost::default(),
                parts: Parts::new(generation, world),
            };
            let effects = stepping(|| reader.root.start());
            let written = reader.took(effects);
            (Self::Outpost(Box::new(reader)), written)
        }
    }

    /// Whether its root ended it.
    #[must_use]
    pub fn ended(&self) -> bool {
        match self {
            Self::Listener(reader) => reader.parts.ended,
            Self::Outpost(reader) => reader.parts.ended,
        }
    }

    /// The ids its root keeps.
    #[must_use]
    pub fn kept(&self) -> BTreeSet<Id> {
        let dump = match self {
            Self::Listener(reader) => reader.root.dump(),
            Self::Outpost(reader) => reader.root.dump(),
        };
        dump.ids.into_iter().map(|(id, _)| id).collect()
    }

    /// Its root takes Core's message, read at its line at `place` on
    /// `thread`.
    pub fn message(&mut self, (thread, place): (ThreadNo, usize), message: ToChild) -> Written {
        match self {
            Self::Listener(reader) => reader.message(thread, place, message),
            Self::Outpost(reader) => reader.message(thread, place, message),
        }
    }

    /// Its root takes what the `take` at `place` on `thread` names.
    pub fn take(&mut self, (thread, place): (ThreadNo, usize)) -> Written {
        match self {
            Self::Listener(reader) => reader.take(thread, place),
            Self::Outpost(reader) => reader.take(thread, place),
        }
    }

    /// A worker takes what the `take` at `place` on `thread` names.
    pub fn work(&mut self, (thread, place): (ThreadNo, usize), worker: u64) {
        match self {
            Self::Listener(reader) => {
                if let Some((id, outcome, worked)) = reader.parts.work(thread, place, worker) {
                    let content = serde_json::json!({ "Completed": [id, &outcome, worked] });
                    reader.parts.hand(
                        thread,
                        &content,
                        Given::Back(Back::Completed(id, outcome, worked)),
                    );
                }
            }
            Self::Outpost(reader) => {
                if let Some((id, outcome, worked)) = reader.parts.work(thread, place, worker) {
                    let content = serde_json::json!({ "Completed": [id, &outcome, worked] });
                    reader.parts.hand(
                        thread,
                        &content,
                        Given::Back(Back::Completed(id, outcome, worked)),
                    );
                }
            }
        }
    }

    /// A callback runs: its line at `place` on `thread`.
    pub fn callback(&mut self, (thread, place): (ThreadNo, usize)) {
        let world = match self {
            Self::Listener(reader) => Rc::clone(&reader.parts.world),
            Self::Outpost(reader) => Rc::clone(&reader.parts.world),
        };
        world.borrow_mut().enter(thread, place);
        let line = world
            .borrow()
            .process()
            .lines
            .get(place)
            .map(|line| line.kind.clone());
        let Some(Kind::Callback(callback)) = line else {
            return;
        };
        match self {
            Self::Listener(reader) => reader.callback(thread, &callback.kind, &callback.args),
            Self::Outpost(reader) => reader.callback(thread, &callback.kind, &callback.args),
        }
    }
}

impl Listening {
    fn took(&mut self, effects: Vec<Effect<Element, FromListener>>) -> Written {
        let generation = self.parts.generation;
        self.parts.took(
            effects,
            |message| CoreInput::Listener(generation, message),
            |answer| Given::Back(Back::Answered(answer)),
        )
    }

    fn message(&mut self, thread: ThreadNo, place: usize, message: ToChild) -> Written {
        let ToChild::Listener(message) = message else {
            self.parts
                .world
                .borrow()
                .miss("an outpost's message on the listener's pipe");
            return Vec::new();
        };
        self.parts.world.borrow_mut().enter(thread, place);
        let now = self.parts.now();
        self.step(listener::Input::Core(message), now)
    }

    fn step(&mut self, input: listener::Input<Element>, now: Time) -> Written {
        match stepping(|| self.root.step(input, now)) {
            Ok(effects) => self.took(effects),
            Err(failed) => {
                self.parts.ended = true;
                self.parts
                    .world
                    .borrow()
                    .departure(format_args!("the listener ended: {failed:?}"));
                Vec::new()
            }
        }
    }

    fn take(&mut self, thread: ThreadNo, place: usize) -> Written {
        self.parts.world.borrow_mut().enter(thread, place);
        let sent = self.parts.sent_by(place);
        let given = sent.and_then(|sent| self.parts.given.remove(&sent));
        let input = match given {
            Some(Given::Back(Back::Completed(id, outcome, worked))) => {
                listener::Input::Completed(id, outcome, worked)
            }
            Some(Given::Back(Back::Answered(ListenerAnswer::Registered(made)))) => {
                listener::Input::Registered(made)
            }
            Some(Given::Back(Back::Answered(ListenerAnswer::Exited(run)))) => {
                listener::Input::Exited(run)
            }
            Some(Given::Back(Back::Answered(ListenerAnswer::Unopenable(run)))) => {
                listener::Input::Unopenable(run)
            }
            Some(Given::Heard(heard)) => listener::Input::Heard(heard),
            None => {
                let Some(input) = self
                    .parts
                    .recorded_send(place)
                    .as_ref()
                    .and_then(world_answer)
                else {
                    self.parts.world.borrow().departure(format_args!(
                        "the listener took line {sent:?}, which no replayed thread made"
                    ));
                    return Vec::new();
                };
                input
            }
        };
        let now = self.parts.now();
        self.step(input, now)
    }

    fn callback(&mut self, thread: ThreadNo, kind: &str, args: &[Raw]) {
        let heard = match kind {
            "win_event" => win_event(&self.parts.world, args),
            uia => match uia_of(uia, args) {
                Some((registration, kind, sender, change)) => {
                    match self.parts.world.borrow().route(registration) {
                        Some(Route::Desktop) => {}
                        Some(Route::Follow { .. }) | None => {
                            self.parts.world.borrow().miss(format_args!(
                                "a callback of registration {registration}, which the listener never made"
                            ));
                            return;
                        }
                    }
                    let mut platform = self.parts.bench.platform();
                    uia_heard(&mut platform, kind, (sender, None), change).ok()
                }
                None => None,
            },
        };
        if let Some(heard) = heard {
            let content = serde_json::json!({ "Delivered": &heard });
            self.parts.hand(thread, &content, Given::Heard(heard));
        }
    }
}

/// A listener's input from a thread the replay does not run: an exit wait.
fn world_answer(content: &serde_json::Value) -> Option<listener::Input<Element>> {
    let answered = content.get("Answered")?;
    if let Some(run) = answered.get("Exited") {
        return serde_json::from_value::<ProcessRun>(run.clone())
            .ok()
            .map(listener::Input::Exited);
    }
    let run = answered.get("Unopenable")?;
    serde_json::from_value::<ProcessRun>(run.clone())
        .ok()
        .map(listener::Input::Unopenable)
}

/// What the listener's hook thread hears of a recorded `WinEvent`: its
/// filter, then the shared builder.
fn win_event(world: &Rc<RefCell<World>>, args: &[Raw]) -> Option<Heard<Element>> {
    let [
        Raw::Int(hook),
        Raw::Uint(event),
        Raw::Int(hwnd),
        Raw::Int(id_object),
        Raw::Int(id_child),
        Raw::Uint(thread),
        Raw::Uint(time),
    ] = args
    else {
        world
            .borrow_mut()
            .unparsed("win_event", &Raw::List(args.to_vec()));
        return None;
    };
    let event = u32::try_from(*event).ok()?;
    let hwnd = isize::try_from(*hwnd).ok()?;
    let id_object = i32::try_from(*id_object).ok()?;
    let id_child = i32::try_from(*id_child).ok()?;
    let raw_reads = ReplayRaw::new(Rc::clone(world));
    // A miss, or an answer of another shape, is listed and the event not
    // delivered.
    let desktop_name = raw_reads.desktop_name_hook(*hook).ok()?;
    let raw = RawWinEvent {
        event,
        hwnd,
        id_object,
        id_child,
    };
    let mut reads = FilterLines::new(raw_reads);
    let kept = filter(raw, LISTENER_KINDS, desktop_name, &mut reads);
    // An event filtered over a miss, which the world listed, is not
    // delivered.
    let kept = reads.kept(kept).ok()??;
    let delivered = WinEvent {
        kind: kept.kind,
        event,
        hwnd,
        id_object: kept.id_object,
        id_child,
        thread: u32::try_from(*thread).ok()?,
        time: u32::try_from(*time).ok()?,
        // Not an input of any reducer: the time it was raised is logged.
        raised_ms_ago: 0,
    };
    let mut platform = Platform::new(Replayed::new(Turns(Rc::clone(world))), Runs::Listener);
    heard_win(&mut platform, &delivered)
}

/// A property's change as a callback gives it: the property and its new
/// value.
type Change = (
    verbatim_model::property::PropertyId,
    Result<Value, verbatim_model::peer::AppFailure>,
);

/// A recorded UI Automation callback: its registration, what it is, its
/// sender, and a changed property's new value; `None` for one with no
/// sender, which the handler drops, or of an event no kind stands for.
fn uia_of(kind: &str, args: &[Raw]) -> Option<(u64, EventKind, Element, Option<Change>)> {
    let (Some(Raw::Uint(registration)), Some(Raw::Int(id))) = (args.first(), args.get(1)) else {
        return None;
    };
    let Some(Raw::Object(sender)) = args.get(2) else {
        return None;
    };
    let id = i32::try_from(*id).ok()?;
    let sender = *sender;
    match kind {
        "uia focus" => Some((*registration, EventKind::UiaFocus, sender, None)),
        "uia property" => {
            let (_, property) = FOLLOWED.iter().find(|(each, _)| *each == id)?;
            let value = answers::new_value(args.get(3)?);
            Some((
                *registration,
                EventKind::UiaPropertyChanged,
                sender,
                Some((*property, value)),
            ))
        }
        _ => {
            let entry = EVENT_KINDS
                .iter()
                .find(|entry| matches!(entry.source, Source::Uia(event) if event == id))?;
            Some((*registration, entry.kind, sender, None))
        }
    }
}

impl Outposting {
    fn took(&mut self, effects: Vec<Effect<Element, FromOutpost>>) -> Written {
        let generation = self.parts.generation;
        self.parts.took(
            effects,
            |message| CoreInput::Outpost(generation, message),
            |answer| Given::Back(Back::Answered(answer)),
        )
    }

    fn message(&mut self, thread: ThreadNo, place: usize, message: ToChild) -> Written {
        self.parts.world.borrow_mut().enter(thread, place);
        // The root reads no clock of its own; the shell's read is answered.
        let _ = self.parts.now();
        let effects = match message {
            ToChild::Unassigned(message) => {
                let world = Rc::clone(&self.parts.world);
                let taken = stepping(|| {
                    self.root.unassigned(&message, |assignment| {
                        let run = assignment.program;
                        let answer = world.borrow_mut().answer(
                            "hold run",
                            &[Raw::Uint(u64::from(run.pid.0)), Raw::Uint(run.created)],
                        );
                        match answer.as_ref().and_then(RunHold::parse) {
                            Some(RunHold::Held) => Ok(()),
                            Some(
                                hold @ (RunHold::Gone | RunHold::Refused | RunHold::Failed(_)),
                            ) => Err(hold),
                            None => Err(RunHold::Gone),
                        }
                    })
                });
                match taken {
                    Ok(effects) => effects,
                    Err(refused) => {
                        self.parts.ended = true;
                        self.parts.world.borrow().departure(format_args!(
                            "the outpost ended at its assignment: {refused:?}"
                        ));
                        return Vec::new();
                    }
                }
            }
            ToChild::Assigned(message) => match stepping(|| self.root.assigned(message)) {
                Ok(effects) => effects,
                Err(untaken) => {
                    self.parts.ended = true;
                    self.parts
                        .world
                        .borrow()
                        .departure(format_args!("the outpost ended: {untaken:?}"));
                    return Vec::new();
                }
            },
            ToChild::Listener(_) => {
                self.parts
                    .world
                    .borrow()
                    .miss("the listener's message on an outpost's pipe");
                return Vec::new();
            }
        };
        self.took(effects)
    }

    fn take(&mut self, thread: ThreadNo, place: usize) -> Written {
        self.parts.world.borrow_mut().enter(thread, place);
        let sent = self.parts.sent_by(place);
        let given = sent.and_then(|sent| self.parts.given.remove(&sent));
        let input = match given {
            Some(Given::Back(Back::Completed(id, outcome, worked))) => {
                outpost::Input::Completed(id, outcome, worked)
            }
            Some(Given::Back(Back::Answered(registered))) => outpost::Input::Registered(registered),
            Some(Given::Heard((number, window, heard))) => {
                outpost::Input::Heard(number, window, heard)
            }
            None => {
                self.parts.world.borrow().departure(format_args!(
                    "an outpost took line {sent:?}, which no replayed thread made"
                ));
                return Vec::new();
            }
        };
        let _ = self.parts.now();
        let effects = stepping(|| self.root.step(input));
        self.took(effects)
    }

    fn callback(&mut self, thread: ThreadNo, kind: &str, args: &[Raw]) {
        let Some((registration, kind, sender, change)) = uia_of(kind, args) else {
            return;
        };
        let route = self.parts.world.borrow().route(registration);
        let Some(Route::Follow { number, window, .. }) = route else {
            self.parts.world.borrow().miss(format_args!(
                "a callback of registration {registration}, which the outpost never made"
            ));
            return;
        };
        let mut platform = self.parts.bench.platform();
        let facts = Ok(acceptance(&mut platform, window));
        let Ok(heard) = uia_heard(&mut platform, kind, (sender, Some(window)), change) else {
            return;
        };
        let content = serde_json::json!({
            "Delivered": { "number": number, "window": &facts, "heard": &heard }
        });
        self.parts
            .hand(thread, &content, Given::Heard((number, facts, heard)));
    }
}
