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
use verbatim_reader_rules_rewrite::event::{FOLLOWED, Heard, acceptance, hooked_heard, uia_heard};
use verbatim_reader_rules_rewrite::platform::{Platform, Runs, Value};
use verbatim_reader_rules_rewrite::reader::Effect;
use verbatim_reader_rules_rewrite::rig::stepping;
use verbatim_reader_rules_rewrite::role::{ListenerAnswer, Role};
use verbatim_reader_rules_rewrite::win_event::{Hooked, LISTENER_KINDS, set_hooks};
use verbatim_reader_rules_rewrite::worker::Outcome;
use verbatim_recording::api::{Callback, Replayed, WinEventSink};
use verbatim_recording::ids::ThreadNo;
use verbatim_recording::line::{Delivered, Kind};

use crate::core::without_trace_ids;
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
    /// The hooks the replay set over the recording, as the hook thread
    /// sets them at its start, once its first delivery comes.
    hooks: Hooks,
}

/// The listener's hooks in the replay.
#[derive(Debug)]
enum Hooks {
    /// Not yet set.
    Unset,
    /// Set, their sinks kept by the world under each hook's id, each
    /// putting what it heard in `heard` for the root.
    Set {
        heard: Rc<RefCell<Vec<Heard<Element>>>>,
    },
    /// Their setting failed, which was listed.
    Failed,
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
                hooks: Hooks::Unset,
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
        let line = world
            .borrow()
            .process()
            .lines
            .get(place)
            .map(|line| line.kind.clone());
        match (self, line) {
            (Self::Listener(reader), Some(Kind::Delivered(delivered))) => {
                reader.delivered((thread, place), &delivered);
            }
            (Self::Outpost(_), Some(Kind::Delivered(_))) => {
                world
                    .borrow()
                    .miss("a WinEvent delivered to an outpost, which sets no hook");
            }
            (Self::Listener(reader), Some(Kind::Callback(callback))) => {
                world.borrow_mut().enter(thread, place);
                reader.callback(thread, &callback.kind, &callback.args);
            }
            (Self::Outpost(reader), Some(Kind::Callback(callback))) => {
                world.borrow_mut().enter(thread, place);
                reader.callback(thread, &callback.kind, &callback.args);
            }
            (Self::Listener(_) | Self::Outpost(_), _) => {}
        }
    }
}

impl Listening {
    /// Delivers the recorded callback `delivered`, the hook thread's line at
    /// `place`, into the sink of the hook it names, setting the hooks over
    /// the recording first, as the hook thread did at its start, and hands
    /// the root what the sink heard.
    fn delivered(&mut self, (thread, place): (ThreadNo, usize), delivered: &Delivered) {
        if matches!(self.hooks, Hooks::Unset) {
            self.hooks = self.set_hooks(thread);
        }
        let Hooks::Set { heard } = &self.hooks else {
            return;
        };
        let heard = Rc::clone(heard);
        self.parts.world.borrow_mut().enter(thread, place);
        let sink = self.parts.world.borrow().hook_sink(delivered.to);
        let Some(sink) = sink else {
            self.parts.world.borrow().miss(format_args!(
                "a callback of hook {}, which the listener never set",
                delivered.to
            ));
            return;
        };
        let Callback::Msaa(callback) = delivered.callback;
        sink.deliver(callback);
        let made: Vec<_> = heard.borrow_mut().drain(..).collect();
        for heard in made {
            let content = serde_json::json!({ "Delivered": &heard });
            self.parts.hand(thread, &content, Given::Heard(heard));
        }
    }

    /// Sets the listener's hooks over the recording, from the start of the
    /// hook thread `thread`, with the live hooks' sinks.
    fn set_hooks(&self, thread: ThreadNo) -> Hooks {
        let world = &self.parts.world;
        world.borrow_mut().from_start(thread);
        let heard = Rc::new(RefCell::new(Vec::new()));
        let sink = |hooked: Hooked| {
            let world = Rc::downgrade(world);
            let heard = Rc::clone(&heard);
            WinEventSink::new(move |callback| {
                let Some(world) = world.upgrade() else {
                    return;
                };
                let mut platform = Platform::new(Replayed::new(Turns(world)), Runs::Listener);
                if let Some(made) = hooked_heard(&mut platform, hooked, LISTENER_KINDS, callback) {
                    heard.borrow_mut().push(made);
                }
            })
        };
        let mut api = Replayed::new(Turns(Rc::clone(world)));
        match set_hooks(&mut api, LISTENER_KINDS, sink) {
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
        let heard = match uia_of(kind, args) {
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
