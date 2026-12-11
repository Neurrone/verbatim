//! Core in the replay: its real reducer, stepped as its shell steps it,
//! with each recorded item it took read back into the input the shell
//! makes of it, and its shell's effects done by the shell's neutral half
//! over the recording's answers (`docs/design/recording.md`, section 4).

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use verbatim_config::Settings;
use verbatim_core_rewrite::commands;
use verbatim_core_rewrite::{
    ChildKind, ControlInput, Decision, Effect, HarnessNumber, Input, LaunchTicket, Leaving,
    Reducer, Reply, SpeechProgress, ToChild,
};
use verbatim_core_shell_logic::start;
use verbatim_core_shell_logic::{Composing, RunOpened, Windows as _};
use verbatim_model::peer::end::ChildEnd;
use verbatim_model::peer::{PeerGeneration, ProcessRun, Time};
use verbatim_model::{Message, Pid, ReaderSettings};
use verbatim_raw::raw::Raw;
use verbatim_reader_rules_rewrite::replay::{Answers as _, ReplayRaw};
use verbatim_recording::ids::{Dir, LogId, PipeId, PipePlace, ReaderRole, ThreadNo};
use verbatim_recording::line::{Got, Kind, Take};

use crate::keys::Keys;
use crate::recording::Process;
use crate::world::World;

/// What Core's reducer starts from, read back from its `send` line.
#[derive(Debug, serde::Deserialize)]
struct Reducing {
    settings: ReaderSettings,
    own: ProcessRun,
    announcement: Option<Message>,
}

/// A control request as its hand-off writes it, without its reply.
#[derive(Debug, serde::Deserialize)]
enum Control {
    Read(serde::de::IgnoredAny),
    AwaitIdle {
        after: Option<u64>,
        within: Duration,
    },
    DumpTree {
        locations: bool,
    },
    Quit,
    OpenMenu,
}

/// An item of Core's inbox as its hand-off writes it.
#[derive(Debug, serde::Deserialize)]
enum Item {
    Launched(u64, (u32, ChildKind)),
    LaunchFailed(u64),
    Exited(u64),
    Strayed(serde::de::IgnoredAny),
    Spoke(SpeechProgress),
    Hooked,
    Control(Control),
    Stop(Stop),
    ReleaseHeldKeys(serde::de::IgnoredAny),
    Quit,
    ErrorLogged,
}

/// A stop the guardian set.
#[derive(Debug, serde::Deserialize)]
enum Stop {
    Quit,
    Replaced,
}

/// What the keyboard hook posted, as Core's `take` writes it.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Told {
    Key(u64),
    Handled(u64),
    WakeRefused(serde::de::IgnoredAny),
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

/// Core, replayed.
#[derive(Debug)]
pub struct Core {
    thread: ThreadNo,
    log: LogId,
    world: Rc<RefCell<World>>,
    windows: Composing<ReplayRaw>,
    state: State,
    tickets: BTreeMap<PeerGeneration, LaunchTicket>,
    children: BTreeMap<PeerGeneration, LogId>,
    places: BTreeMap<PeerGeneration, NonZeroU32>,
    keys: Keys,
    /// The messages Core wrote to its children, each at its place, for
    /// the scheduler to deliver.
    pub outbox: Vec<(PipePlace, ToChild)>,
    /// What Core said, stopped and dropped, in order.
    pub spoken: Vec<Spoken>,
    /// What Core's decisions log said, in order.
    pub decisions: Vec<Decision>,
    replies: Sender<String>,
    /// The answers Core gave the control plane, in order.
    pub answered: Receiver<String>,
}

thread_local! {
    /// How many launched children's open pipes were dropped undischarged on
    /// this thread ([`stray`]).
    static STRAYED: Cell<u64> = const { Cell::new(0) };
}

/// The replay's drop hook of a launched child's open pipe: counts it, for
/// the step under way to list.
fn stray(_: PeerGeneration) {
    // The count is modular by intent: only whether it moved is read.
    STRAYED.set(STRAYED.get().wrapping_add(1));
}

impl Core {
    /// Core of log `log`, whose thread is `thread`, over `world`.
    ///
    /// # Errors
    ///
    /// When the hook's tables do not parse.
    pub fn new(
        log: LogId,
        thread: ThreadNo,
        world: Rc<RefCell<World>>,
        settings: &Settings,
    ) -> Result<Self, verbatim_model::GestureParseError> {
        let answers: verbatim_reader_rules_rewrite::replay::Shared = world.clone();
        world.borrow_mut().on_from_last(thread);
        let (replies, answered) = channel();
        Ok(Self {
            thread,
            log,
            windows: Composing::new(ReplayRaw::new(answers)),
            world,
            state: State::Unstarted,
            tickets: BTreeMap::new(),
            children: BTreeMap::new(),
            places: BTreeMap::new(),
            keys: Keys::new(settings)?,
            outbox: Vec::new(),
            spoken: Vec::new(),
            decisions: Vec::new(),
            replies,
            answered,
        })
    }

    /// Its log.
    #[must_use]
    pub const fn log(&self) -> LogId {
        self.log
    }

    /// The answers of its process.
    #[must_use]
    pub const fn world(&self) -> &Rc<RefCell<World>> {
        &self.world
    }

    /// Core's records, while it runs.
    #[must_use]
    pub fn reducer(&self) -> Option<&Reducer> {
        match &self.state {
            State::Running(reducer) => Some(reducer),
            State::Unstarted | State::Exited => None,
        }
    }

    /// When Core's own timer is next due, while it runs.
    #[must_use]
    pub fn next_due(&self) -> Option<u64> {
        self.reducer()?.next_due().map(|due| due.at().0)
    }

    /// Takes the run of `take` and `key` lines at `places` Core's thread
    /// was woken with, in order, given what the replayed readers wrote to
    /// Core's pipes, by the place of each message's `receive`.
    pub fn woken(&mut self, places: &[usize], received: &mut BTreeMap<usize, Input>) {
        let Some(first) = places.first() else {
            return;
        };
        self.world.borrow_mut().enter(self.thread, *first);
        for place in places {
            let kind = self
                .world
                .borrow()
                .process()
                .lines
                .get(*place)
                .map(|line| line.kind.clone());
            match kind {
                Some(Kind::Key(record)) => {
                    if let Err(differs) = self.keys.decide(&record) {
                        self.miss(format_args!("a key decided otherwise: {differs}"));
                    }
                }
                Some(Kind::Take(take)) => {
                    // The loop checks its timer before each input; for a
                    // message, before its `take` is written, so the check
                    // was made where a clock read comes just before it.
                    let checked = match &take {
                        Take::Line(number) => {
                            !self.received(number.get()) || self.world.borrow().clock_before(*place)
                        }
                        Take::Key { .. } | Take::Pass { .. } | Take::Off { .. } => true,
                    };
                    if checked && matches!(self.state, State::Running(_)) {
                        let _ = self.due();
                    }
                    let inputs = self.taken(&take, received);
                    self.steps(inputs);
                }
                Some(_) | None => {}
            }
        }
    }

    /// The step of Core's own timer its `due` line at `place` records,
    /// unless the check before an input already made it.
    pub fn due_line(&mut self, place: usize) {
        if self.world.borrow().consumed(self.thread, place) {
            return;
        }
        self.world.borrow_mut().enter(self.thread, place);
        let stepped = self.due();
        if !stepped {
            self.world
                .borrow()
                .departure("a step of Core's timer the replayed Core found not due");
        }
    }

    /// Whether the take of line `number` is of a message from a reader.
    fn received(&self, number: u64) -> bool {
        let world = self.world.borrow();
        let process = world.process();
        process
            .place(number)
            .and_then(|place| process.lines.get(place))
            .is_some_and(|line| matches!(line.kind, Kind::Receive(_)))
    }

    /// Steps `Time` when Core's due has passed, reading the clock only
    /// when Core has a due, as Core's loop does.
    fn due(&mut self) -> bool {
        let Some(due) = self.next_due() else {
            return false;
        };
        let passed = due <= self.world.borrow_mut().now();
        if passed {
            self.steps(vec![Input::Time]);
        }
        passed
    }

    /// The inputs a `take` of Core's thread gives its reducer.
    fn taken(&mut self, take: &Take, received: &mut BTreeMap<usize, Input>) -> Vec<Input> {
        match take {
            Take::Line(number) => {
                let place = self.world.borrow().process().place(number.get());
                let Some(place) = place else {
                    self.miss(format_args!("a take of line {number}, which the log lacks"));
                    return Vec::new();
                };
                let kind = self
                    .world
                    .borrow()
                    .process()
                    .lines
                    .get(place)
                    .map(|line| line.kind.clone());
                match kind {
                    Some(Kind::Receive(receive)) => match received.remove(&place) {
                        Some(input) => vec![input],
                        None => self.unreplayed(&receive),
                    },
                    Some(Kind::Send(verbatim_recording::line::Sent::Hand(json))) => {
                        self.item(json.text())
                    }
                    Some(_) | None => {
                        self.miss(format_args!(
                            "a take of line {number}, which is no hand-off"
                        ));
                        Vec::new()
                    }
                }
            }
            Take::Key { item, .. } => match serde_json::from_str::<Told>(item.text()) {
                Ok(Told::Key(seq)) => {
                    if let (Some(hooked), Some(reducer)) = (self.keys.take(seq), self.reducer()) {
                        verbatim_core_rewrite::hooked(&reducer.core(), &hooked, commands::resolve)
                    } else {
                        self.miss(format_args!(
                            "key {seq}, which the replay's hook gave Core no input of"
                        ));
                        Vec::new()
                    }
                }
                Ok(Told::Handled(number)) => vec![Input::HarnessKey(HarnessNumber::new(number))],
                Ok(Told::WakeRefused(_)) => Vec::new(),
                Err(error) => {
                    self.miss(format_args!(
                        "a hook's post that does not read back: {error}"
                    ));
                    Vec::new()
                }
            },
            Take::Pass { .. } | Take::Off { .. } => {
                self.miss(format_args!("a take Core's thread never makes: {take:?}"));
                Vec::new()
            }
        }
    }

    /// The input of a reader's message no replayed reader wrote: the
    /// recorded one, read back, and listed.
    fn unreplayed(&mut self, receive: &verbatim_recording::line::Receive) -> Vec<Input> {
        self.world.borrow().departure(format_args!(
            "Core took {:?}, which no replayed reader wrote",
            receive.at
        ));
        let child = receive.at.pipe.child;
        let Some(generation) = self.generation_of(child) else {
            return Vec::new();
        };
        let text = receive.item.text();
        let read = match child {
            LogId::Reader {
                role: ReaderRole::Listener,
                ..
            } => serde_json::from_str(text).map(|message| Input::Listener(generation, message)),
            LogId::Reader {
                role: ReaderRole::Outpost,
                ..
            } => serde_json::from_str(text).map(|message| Input::Outpost(generation, message)),
            LogId::Guardian | LogId::Core { .. } => return Vec::new(),
        };
        match read {
            Ok(input) => vec![input],
            Err(error) => {
                self.miss(format_args!(
                    "a reader's message that does not read back: {error}"
                ));
                Vec::new()
            }
        }
    }

    /// The generation of the child whose log is `child`.
    fn generation_of(&self, child: LogId) -> Option<PeerGeneration> {
        self.children
            .iter()
            .find(|(_, each)| **each == child)
            .map(|(generation, _)| *generation)
    }

    /// The inputs of an item Core's inbox took, read back from its
    /// hand-off's content.
    fn item(&mut self, text: &str) -> Vec<Input> {
        if let Ok(reducing) = serde_json::from_str::<Reducing>(text) {
            self.start(&reducing);
            return Vec::new();
        }
        let item = match serde_json::from_str::<Item>(text) {
            Ok(item) => item,
            Err(error) => {
                self.miss(format_args!(
                    "an item that does not read back: {error}: {text}"
                ));
                return Vec::new();
            }
        };
        match item {
            Item::Launched(ticket, (pid, kind)) => self.launched(ticket, pid, kind),
            Item::LaunchFailed(ticket) => match self.ticket(ticket) {
                Some(ticket) => vec![Input::LaunchFailed(ticket)],
                None => Vec::new(),
            },
            Item::Exited(generation) => self.exited(generation),
            Item::Spoke(progress) => vec![Input::SpeechProgress(progress)],
            Item::Hooked => vec![Input::Hooked],
            Item::Control(control) => self.control(&control),
            Item::Stop(Stop::Quit) | Item::Quit => vec![Input::Quit(Leaving::Quit)],
            Item::Stop(Stop::Replaced) => vec![Input::Quit(Leaving::Replaced)],
            Item::ErrorLogged => Vec::new(),
            Item::Strayed(_) | Item::ReleaseHeldKeys(_) => {
                self.miss(format_args!("an item the replay does not take: {text}"));
                Vec::new()
            }
        }
    }

    /// Starts Core's reducer, as Core's thread does before its loop.
    fn start(&mut self, reducing: &Reducing) {
        let Reducing {
            settings,
            own,
            announcement,
        } = reducing;
        let now = self.world.borrow_mut().now();
        let mut reducer = Reducer::new(Time(now), settings, *own);
        if let Some(said) = announcement {
            reducer.announce_recording(*said);
        }
        self.state = State::Running(Box::new(reducer));
        self.steps(vec![Input::Time]);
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

    fn launched(&mut self, number: u64, pid: u32, kind: ChildKind) -> Vec<Input> {
        let Some(ticket) = self.ticket(number) else {
            return Vec::new();
        };
        let generation = ticket.generation();
        if let (Some(pid), Some(core)) = (NonZeroU32::new(pid), self.log.generation()) {
            self.children.insert(
                generation,
                LogId::Reader {
                    role: match kind {
                        ChildKind::Listener => ReaderRole::Listener,
                        ChildKind::Outpost => ReaderRole::Outpost,
                    },
                    pid,
                    generation: core,
                    peer: generation.0.0,
                },
            );
        }
        vec![Input::Launched(ticket.launched(stray), Pid(pid))]
    }

    /// A child's exit, with the code Core's `exit` line read of it.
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
        let code = self.world.borrow().process().lines.iter().find_map(|line| {
            let Kind::Exit(exit) = &line.kind else {
                return None;
            };
            (exit.pid == pid).then_some(exit.code)
        });
        match code {
            Some(Got::Read(code)) => vec![Input::Exited(generation, ChildEnd::parse(code))],
            Some(Got::Failed { .. }) => vec![Input::Exited(generation, ChildEnd::Unread)],
            None => {
                self.miss(format_args!(
                    "an exit of process {pid}, whose code Core's log lacks"
                ));
                Vec::new()
            }
        }
    }

    /// The inputs of a control request, with a reply whose answer the
    /// replay keeps.
    fn control(&mut self, control: &Control) -> Vec<Input> {
        match *control {
            Control::Read(_) | Control::OpenMenu => Vec::new(),
            Control::AwaitIdle { after, within } => {
                let replies = self.replies.clone();
                vec![Input::Control(ControlInput::AwaitIdle {
                    after: after.map(HarnessNumber::new),
                    within,
                    reply: Reply::new(move |answered| {
                        // The receiver lives as long as the replay.
                        let _ = replies.send(format!("{answered:?}"));
                    }),
                })]
            }
            Control::DumpTree { locations } => {
                let replies = self.replies.clone();
                vec![Input::Control(ControlInput::DumpTree {
                    locations,
                    reply: Reply::new(move |answered| {
                        // The receiver lives as long as the replay.
                        let _ = replies.send(format!("{answered:?}"));
                    }),
                })]
            }
            Control::Quit => vec![Input::Quit(Leaving::Quit)],
        }
    }

    /// Steps the reducer with `inputs` and what each effect gives at once,
    /// in order, each at the clock read its step makes.
    fn steps(&mut self, inputs: Vec<Input>) {
        let mut queue = VecDeque::from(inputs);
        while let Some(input) = queue.pop_front() {
            // Core reads its clock only for a step: none after its exit.
            if !matches!(self.state, State::Running(_)) {
                return;
            }
            let now = Time(self.world.borrow_mut().now());
            let strayed = STRAYED.get();
            let State::Running(reducer) = &mut self.state else {
                return;
            };
            let effects = reducer.step(input, now);
            let mut inline = Vec::new();
            for effect in effects {
                self.apply(effect, &mut inline);
            }
            // The count is modular by intent: only its change is read.
            if STRAYED.get() != strayed {
                self.miss("Core dropped a launched child's open pipe undischarged");
            }
            queue.extend(inline);
        }
    }

    /// Does an effect as Core's shell does.
    fn apply(&mut self, effect: Effect, inline: &mut Vec<Input>) {
        match effect {
            Effect::Send(sending) => {
                let (generation, message, window) = sending.into_parts();
                if let (Some(number), Some(window)) = (message.asks(), window)
                    && self.windows.hung(window)
                {
                    inline.push(Input::RefusedHung(number));
                    return;
                }
                self.write(generation, message);
            }
            // The child's exit comes as recorded.
            Effect::ClosePipe(open) => drop(open.close()),
            Effect::Launch(ticket, _) => {
                self.tickets.insert(ticket.generation(), ticket);
            }
            Effect::Open(generation, run) => {
                let answer = self.world.borrow_mut().answer(
                    "open run",
                    vec![Raw::Uint(u64::from(run.pid.0)), Raw::Uint(run.created)],
                );
                // A miss is answered as a run that has gone, and listed.
                let opened = answer
                    .as_ref()
                    .and_then(RunOpened::parse)
                    .unwrap_or(RunOpened::Gone);
                inline.push(opened.input(generation, run));
            }
            Effect::Check(windows) => {
                inline.push(verbatim_core_shell_logic::check(&self.windows, windows));
            }
            Effect::Work(work) => inline.push(Input::Worked(verbatim_core_shell_logic::work(
                &self.windows,
                work,
                |_| {},
            ))),
            Effect::Say(utterance, key, speech, unsaid) => {
                let now = self.world.borrow_mut().now();
                let _ = unsaid.said(Time(now));
                let content = serde_json::json!([utterance.id().0, speech.segments(), key.get()]);
                self.spoken
                    .push(Spoken::Say(utterance.id().0, without_trace_ids(content)));
            }
            Effect::StopAllSpeech => self.spoken.push(Spoken::StopAll),
            Effect::DropStaleSpeech(utterances) => self.spoken.push(Spoken::DropStale(
                utterances.iter().map(|each| each.0).collect(),
            )),
            Effect::Answer(answer) => answer.give(),
            Effect::AnswerAfterSpeech(answer) => answer.give(),
            Effect::Exit(_) => self.state = State::Exited,
            Effect::Log(_, decision) => self.decisions.push(decision),
            Effect::SendKeys(_) | Effect::Press(_) => {
                self.miss("Core sent keys, which no key held or command makes yet");
            }
            Effect::EndChild(_)
            | Effect::Profiles(_)
            | Effect::AbandonWork(_)
            | Effect::Ready
            | Effect::OutpostEnded(..)
            | Effect::ShowMenu => {}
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
}

/// `value` with every trace id taken out: a trace id is minted from a
/// count the replay's processes share, so it is not an output compared.
#[must_use]
pub fn without_trace_ids(value: serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Object(map) => serde_json::Value::Object(
            map.into_iter()
                .filter(|(key, _)| key != "trace_id")
                .map(|(key, value)| (key, without_trace_ids(value)))
                .collect(),
        ),
        serde_json::Value::Array(items) => {
            serde_json::Value::Array(items.into_iter().map(without_trace_ids).collect())
        }
        other @ (serde_json::Value::Null
        | serde_json::Value::Bool(_)
        | serde_json::Value::Number(_)
        | serde_json::Value::String(_)) => other,
    }
}

/// The settings Core started with, from its log's `settings file` read,
/// parsed as Core parsed them.
///
/// # Errors
///
/// The log holds no such read, or one Core does not write.
pub fn settings(process: &Process) -> Result<Settings, String> {
    let (place, args) = process
        .lines
        .iter()
        .enumerate()
        .find_map(|(place, line)| {
            if let Kind::Call(call) = &line.kind
                && call.kind == "settings file"
            {
                Some((place, &call.args))
            } else {
                None
            }
        })
        .ok_or("Core's log holds no settings file read")?;
    let answer = process
        .answer_of(place)
        .and_then(|at| process.lines.get(at));
    let Some(Kind::Answer(answer)) = answer.map(|line| &line.kind) else {
        return Err("Core's settings file read has no answer".to_owned());
    };
    let Some(Raw::Str(path)) = args.first() else {
        return Err(format!("the settings file read names no path: {args:?}"));
    };
    let path = std::path::PathBuf::from(path.lossy());
    let root = path
        .parent()
        .ok_or_else(|| format!("the settings file {} has no folder", path.display()))?;
    let read = start::read_of(&answer.result)?;
    Ok(start::settings_of(root, read).0)
}
