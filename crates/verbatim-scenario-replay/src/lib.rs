//! Replays a recording of real programs to Verbatim: its real Core, listener
//! and outposts, on one thread and one clock, with no desktop. Its guide is
//! `books/dev/src/reference/crates/verbatim-scenario-replay.md`.

// Unit tests may panic, index, cast and compute freely
// (`docs/design/lints-and-unsafe.md`, section 1).
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used
    )
)]

mod event;
mod keys;
mod reader;
pub mod report;
mod speaker;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt::{Debug, Display};
use std::rc::Rc;

use verbatim_core_rewrite::{
    Decision, Driver, Effect, InUse, Input, Peer, ShellWork, Speech, WorkDone, probe,
};
use verbatim_input::DecisionMachine;
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{Done, Followed, Op, StepOutcome, Vitals};
use verbatim_model::peer::fixtures::{self, Side};
use verbatim_model::peer::{Answer, Asked, Item, PeerGeneration, Role, Time, ToPeer};
use verbatim_model::request::FollowGroup;
use verbatim_model::{GestureParseError, KeySeq, Pid, ReaderSettings, UtteranceId, WindowHandle};
use verbatim_reader_rules_rewrite::bench::Did;
use verbatim_reader_rules_rewrite::crew::WorkerId;
use verbatim_reader_rules_rewrite::platform::{Ancestor, Platform};
use verbatim_reader_rules_rewrite::worker::Outcome;
use verbatim_reader_rules_rewrite::world::{Element, WorldPlatform};
use verbatim_world::format::{EventKind as Recorded, ReaderEvent};
use verbatim_world::{Due, LoadError, Miss, Server, SimTime, What, World};

pub use self::keys::Keyboard;
use self::reader::{Given, Reader};
pub use self::speaker::SpeechMiss;
use self::speaker::{Recording, Speaker, Spoken};

/// How long after a reader's calls began their answer comes, in microseconds
/// (Claude, 2026-12-05).
const CALLS: u64 = 5_000;

/// How long a replay goes on after the last thing recorded, in microseconds.
const AFTER: u64 = 2_000_000;

/// Something Verbatim said.
#[derive(Clone, Debug)]
pub struct Said {
    /// The step it belongs to, none before the first.
    pub step: Option<u32>,
    /// What.
    pub speech: Speech,
    /// The same in words.
    pub words: String,
    /// Whether it was cancelled.
    pub cut: bool,
    utterance: UtteranceId,
}

/// Something on its way to a process.
#[derive(Debug)]
enum Coming {
    /// An input of Core's.
    Core(Input),
    /// A message to a reader.
    Message(PeerGeneration, ToPeer),
    /// What the calls of a reader's worker gave.
    Completed(PeerGeneration, WorkerId, Outcome<Element>),
}

/// What comes next. Of those due together, the first here does.
#[derive(Clone, Copy)]
enum Next {
    Coming,
    Wake,
    Reader(PeerGeneration),
    Speech,
    Release,
    End,
}

/// Why a replay could not begin.
#[derive(Debug)]
pub enum Unstarted {
    /// The recording does not load.
    Load(LoadError),
    /// The recording's reader was never ready.
    NeverReady,
    /// The hook's gesture table does not parse.
    Gesture(GestureParseError),
}

impl Display for Unstarted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Load(error) => write!(f, "{error}"),
            Self::NeverReady => write!(f, "the recording's reader was never ready"),
            Self::Gesture(error) => write!(f, "the hook's gestures: {error}"),
        }
    }
}

/// A replay of a recording.
#[derive(Debug)]
pub struct Replay {
    /// The recorded world.
    pub server: Rc<RefCell<Server>>,
    /// What happened, in order, each line beginning with its time.
    pub trace: Vec<String>,
    /// What Verbatim said.
    pub said: Vec<Said>,
    speaker: Speaker,
    /// What Verbatim said that the recording cannot time, each with the step
    /// it was said in.
    pub speech_misses: Vec<(Option<u32>, SpeechMiss)>,
    /// How many marks and ends of utterances Core was told of.
    heard: u32,
    /// When each key that cancelled speech did, with its number.
    pub cancels: Vec<(SimTime, KeySeq)>,
    /// When Core cut all speech, and at which step.
    pub cuts: Vec<(SimTime, Option<u32>)>,
    /// What the events' lists ran, each with the step it ran in.
    pub ran: Vec<(Option<u32>, Decision)>,
    /// What the hook asks of Core.
    pub keyboard: Keyboard,
    machine: DecisionMachine,
    /// The number of the last key pressed.
    last_key: KeySeq,
    driver: Driver,
    now: SimTime,
    /// The step running.
    step: Option<u32>,
    /// What is on its way, by when it arrives, the first sent first.
    coming: BTreeMap<(SimTime, usize), Coming>,
    /// How many were sent.
    sent: usize,
    wake_at: Option<Time>,
    /// The supervisor and the speech process.
    own: BTreeMap<PeerGeneration, Side>,
    readers: BTreeMap<PeerGeneration, Reader>,
    /// When the recording's last release was.
    released: SimTime,
}

impl Replay {
    /// A replay that has reached the time the recording's own reader was
    /// ready, when Verbatim starts.
    ///
    /// # Errors
    ///
    /// When the recording does not load.
    ///
    /// # Errors
    ///
    /// When the recording does not load, or its reader was never ready.
    pub fn new(world: &str) -> Result<Self, Unstarted> {
        let world = World::load(world).map_err(Unstarted::Load)?;
        let speaker = Speaker::new(Recording::new(world.says(), world.speech()));
        let mut server = Server::new(world);
        let mut now = SimTime(0);
        loop {
            now = now.max(server.next_due(now).ok_or(Unstarted::NeverReady)?);
            if let Some(What::Reader(reader)) = server.next(now).map(|due| due.what)
                && reader.event == ReaderEvent::Ready
            {
                break;
            }
        }
        let driver = Driver::new(Time(now.0), &ReaderSettings::default());
        let own = [Peer::Supervisor, Peer::Speech].map(|peer| driver.serving(peer));
        let own = own.into_iter().flatten();
        let mut replay = Self {
            server: Rc::new(RefCell::new(server)),
            trace: Vec::new(),
            said: Vec::new(),
            speaker,
            speech_misses: Vec::new(),
            heard: 0,
            cancels: Vec::new(),
            cuts: Vec::new(),
            ran: Vec::new(),
            keyboard: Keyboard::default(),
            machine: keys::machine().map_err(Unstarted::Gesture)?,
            last_key: KeySeq::NONE_YET,
            own: own.map(|peer| (peer, Side::default())).collect(),
            driver,
            now,
            step: None,
            coming: BTreeMap::new(),
            sent: 0,
            wake_at: None,
            readers: BTreeMap::new(),
            released: now,
        };
        replay.send(now, Coming::Core(Input::Time));
        Ok(replay)
    }

    /// Core's records, as they stand.
    #[must_use]
    pub fn records(&self) -> std::cell::Ref<'_, verbatim_core_rewrite::Core> {
        self.driver.core()
    }

    /// Has Core run a probe at `at`.
    pub fn probe(&mut self, at: SimTime, job: probe::Job) {
        self.send(at, Coming::Core(Input::Probe(job)));
    }

    /// Core, between its steps.
    #[must_use]
    pub const fn driver(&self) -> &Driver {
        &self.driver
    }

    /// Every read and deed so far that the recording does not answer.
    #[must_use]
    pub fn misses(&self) -> Vec<Miss> {
        self.server.borrow().misses().to_vec()
    }

    /// Goes on until the world releases something, which Verbatim has then
    /// taken; `None` once the replay is over.
    ///
    /// # Panics
    ///
    /// When Verbatim does something no replay supports, or breaks a rule of
    /// its own. The message names it, the time and the step.
    pub fn release(&mut self) -> Option<Due> {
        loop {
            let (at, next) = self.next();
            self.now = at;
            match next {
                Next::Coming => {
                    let Some((_, coming)) = self.coming.pop_first() else {
                        self.stop("nothing was on its way");
                    };
                    match coming {
                        Coming::Core(input) => self.core(input),
                        Coming::Message(to, message) => self.reader(to, Given::Message(message)),
                        Coming::Completed(of, worker, outcome) => {
                            self.reader(of, Given::Completed(worker, outcome));
                        }
                    }
                }
                Next::Wake => {
                    self.wake_at = None;
                    self.core(Input::Time);
                }
                Next::Reader(reader) => self.reader(reader, Given::Due),
                Next::Speech => {
                    let Some(reached) = self.speaker.reached(at) else {
                        self.stop("no mark or end was due");
                    };
                    self.hear(reached);
                }
                Next::Release => {
                    let due = self.server.borrow_mut().next(at);
                    let Some(due) = due else {
                        self.stop("nothing was due for release");
                    };
                    self.released = at;
                    self.take(&due.what);
                    return Some(due);
                }
                Next::End => {
                    self.server.borrow_mut().finish(at);
                    if let Some((utterance, miss)) = self.speaker.past_cut_off() {
                        let said = self.said.iter().find(|said| said.utterance == utterance);
                        let Some(said) = said else {
                            self.stop(format_args!("{utterance:?} was never said"));
                        };
                        self.speech_misses.push((said.step, miss));
                    }
                    // Every focus utterance ended, unless its speech is
                    // still held: its subject goes at its `Ended`.
                    let subjects = self.driver.dump().subjects();
                    if !self.speaker.is_speaking() && subjects > 0 {
                        self.stop(format_args!("{subjects} subjects outlived their speech"));
                    }
                    return None;
                }
            }
        }
    }

    /// What comes next, and when.
    fn next(&self) -> (SimTime, Next) {
        let coming = self.coming.first_key_value();
        let readers = self.readers.iter();
        let readers = readers.filter_map(|(id, reader)| Some((reader.next_due()?, *id)));
        let reader = readers.min();
        let release = self.server.borrow_mut().next_due(self.now);
        // While it has more to release, it goes on.
        let last = match release {
            Some(at) => (at.max(self.now), Next::Release),
            None => (
                SimTime(self.released.0.saturating_add(AFTER)).max(self.now),
                Next::End,
            ),
        };
        let next = [
            (coming.map(|((at, _), _)| *at), Next::Coming),
            (self.wake_at.map(|Time(at)| SimTime(at)), Next::Wake),
            (
                reader.map(|(Time(at), _)| SimTime(at)),
                reader.map_or(Next::End, |(_, id)| Next::Reader(id)),
            ),
            (self.speaker.next_due(), Next::Speech),
        ];
        let next = next.into_iter();
        let next = next.filter_map(|(at, next)| Some((at?.max(self.now), next)));
        // The first of those due together, the release or the end last.
        match next.min_by_key(|(at, _)| *at) {
            Some(next) if next.0 <= last.0 => next,
            _ => last,
        }
    }

    fn send(&mut self, at: SimTime, coming: Coming) {
        self.coming.insert((at, self.sent), coming);
        self.sent = self.sent.saturating_add(1);
    }

    fn note(&mut self, what: impl Display) {
        self.trace.push(format!("{} {what}", self.now.0));
    }

    /// Stops the run, which cannot go on as it would live.
    #[expect(
        clippy::panic,
        reason = "a stop unwinds to the report's catch, the one path that also takes a panic \
                  of Core's, so that each run ends one way however it fails"
    )]
    fn stop(&self, what: impl Debug) -> ! {
        let step = self
            .step
            .map_or("setup".to_owned(), |step| format!("step {step}"));
        panic!("stopped at {} in {step}: {what:?}", self.now.0);
    }

    /// A platform that makes its calls now.
    fn platform(&self) -> WorldPlatform {
        let mut platform = WorldPlatform::new(Rc::clone(&self.server));
        platform.now = self.now;
        platform
    }

    /// Takes what the world released.
    fn take(&mut self, what: &What) {
        let What::Event(number, event) = what else {
            self.note(format_args!("released {what:?}"));
            match what {
                What::Step(step) => self.step = Some(step.n),
                What::Key(key) => self.key(key),
                _ => {}
            }
            return;
        };
        match &event.kind {
            Recorded::Uia { signal, sender, .. } => {
                self.note(format_args!("released {signal:?} of {sender:?}"));
            }
            win @ Recorded::Win { .. } => self.note(format_args!("released {win:?}")),
        }
        for id in Vec::from_iter(self.readers.keys().copied()) {
            let Some(reader) = self.readers.get_mut(&id) else {
                self.stop(format_args!("{id:?} ended"));
            };
            reader.hear((*number, event), self.now);
            self.work(id);
        }
    }

    /// Steps a reader, and does what it asks for.
    fn reader(&mut self, id: PeerGeneration, given: Given) {
        if let Given::Message(ToPeer::Ask(ask)) = &given
            && let Asked::Batch(batch) = &ask.ask
            && let Some(Op::Follow(step)) = batch.steps().first().map(|step| &step.op)
        {
            self.watch(id, &step.of);
        }
        let Some(reader) = self.readers.get_mut(&id) else {
            self.stop(format_args!("{id:?} ended"));
        };
        reader.step(given, self.now);
        self.work(id);
    }

    /// Makes the calls a reader asks for, and sends its messages.
    fn work(&mut self, id: PeerGeneration) {
        let now = self.now;
        let Some(reader) = self.readers.get_mut(&id) else {
            self.stop(format_args!("{id:?} ended"));
        };
        let completed: Vec<_> = std::iter::from_fn(|| reader.bench.run(now.0)).collect();
        for did in reader.bench.did() {
            match did {
                Did::Sent(answer) => self.send(now, Coming::Core(Input::Answer(id, answer))),
                did => self.note(format_args!("{id:?} {did:?}")),
            }
        }
        for (worker, outcome) in completed {
            // A worker that only let go of objects made no call that takes time.
            let calls = if matches!(outcome, Outcome::Done) {
                0
            } else {
                CALLS
            };
            let at = SimTime(now.0.saturating_add(calls));
            self.send(at, Coming::Completed(id, worker, outcome));
        }
    }

    /// Takes the events that a reader is to hear from now on.
    fn watch(&mut self, id: PeerGeneration, of: &Followed) {
        match of {
            Followed::Desktop { filters, .. } | Followed::Filters(filters) => {
                let mut kinds = filters.kinds.iter();
                // Core asks for every desktop switch, and none may come. Which
                // events are the shell's is not told apart.
                let unsupported = kinds.find(|kind| {
                    **kind == EventKind::ShellForeground
                        || event::has_payload(**kind) && **kind != EventKind::DesktopSwitch
                });
                if let Some(kind) = unsupported {
                    self.stop(kind);
                }
                if let Some(reader) = self.readers.get_mut(&id) {
                    reader.hook(&filters.kinds);
                }
            }
            // What its worker registers for says which events it hears.
            Followed::Object {
                group: FollowGroup::Base | FollowGroup::Extended,
                extra: None,
                ..
            } => {}
            Followed::Object { .. } => self.stop(of),
        }
    }

    /// Steps Core, and does what it asks.
    fn core(&mut self, input: Input) {
        self.note(format_args!("Core takes {input:?}"));
        for effect in self.driver.step(input, Time(self.now.0)) {
            self.note(format_args!("Core does {effect:?}"));
            self.effect(effect);
        }
    }

    fn effect(&mut self, effect: Effect) {
        let answer = match effect {
            Effect::Send(to, message, window) => return self.message(to, message, window),
            Effect::Say(utterance, fence, speech) => {
                let segments = speech.segments();
                let spoken = self.speaker.say(self.now, utterance, fence, segments);
                let Spoken { words, cut, miss } = spoken.unwrap_or_else(|why| self.stop(why));
                if let Some(miss) = miss {
                    self.speech_misses.push((self.step, miss));
                }
                self.said.push(Said {
                    step: self.step,
                    speech,
                    words,
                    cut,
                    utterance,
                });
                if cut {
                    self.hear(Item::Ended { utterance });
                }
                return;
            }
            Effect::Check(windows) => {
                let hung = windows.into_iter();
                let hung = hung.filter(|(_, window)| self.is_hung(*window));
                let hung = hung.map(|(number, _)| number).collect();
                Input::Checked(hung, self.in_use())
            }
            Effect::Work(number, work, _) => {
                let done = match work {
                    ShellWork::ForegroundWindow => {
                        WorkDone::Foreground(self.platform().foreground())
                    }
                    ShellWork::Hung(mut windows) => {
                        windows.retain(|window| self.is_hung(*window));
                        WorkDone::Hung(windows)
                    }
                    ShellWork::ReadClipboard
                    | ShellWork::WriteClipboard(_)
                    | ShellWork::Open(_)
                    | ShellWork::KeyState(_)
                    | ShellWork::MovePointer(_) => self.stop(work),
                };
                Input::Worked(number, Some(done))
            }
            Effect::WakeAt(at) => {
                self.wake_at = at;
                return;
            }
            // The replay's speaker reads no profiles; the trace notes the
            // stack told.
            Effect::AbandonWork(_) | Effect::Profiles(_) => return,
            Effect::Cut => return self.cut(),
            Effect::Cull(utterances) => return self.cull(&utterances),
            Effect::SendKeys(keys) => return self.send_keys(keys),
            // No recording holds a chord a command pressed.
            Effect::ClosePipe(_) | Effect::Press(_) => self.stop(effect),
            Effect::Log(decision) => match decision {
                Decision::Defect(_)
                | Decision::Malformed(..)
                | Decision::Untaken(_)
                | Decision::Unusable(_) => self.stop(decision),
                Decision::Entry { .. }
                | Decision::Runs { .. }
                | Decision::Unmade { .. }
                | Decision::Refocused(_) => {
                    let step = self.step;
                    return self.ran.push((step, decision));
                }
                Decision::Late(_)
                | Decision::Replaced(_)
                | Decision::Aborted(..)
                | Decision::Left(_)
                | Decision::GaveUp(..)
                | Decision::Ended(..)
                | Decision::ServeEnded(_)
                | Decision::WatchEnded(..)
                | Decision::NotFocused(_)
                | Decision::ManyHeld(..) => return,
            },
        };
        self.send(self.now, Coming::Core(answer));
    }

    /// A key cancels speech.
    fn cancel(&mut self, key: KeySeq) {
        self.cancels.push((self.now, key));
        let ended = self.speaker.cancel(key);
        self.ended(ended);
    }

    /// Core cuts all speech.
    fn cut(&mut self) {
        self.cuts.push((self.now, self.step));
        let ended = self.speaker.cut();
        self.ended(ended);
    }

    /// Core culls focus speech no longer current.
    fn cull(&mut self, utterances: &[UtteranceId]) {
        let ended = self.speaker.cull(self.now, utterances);
        self.ended(ended);
    }

    /// The utterances cut short end.
    fn ended(&mut self, ended: Vec<UtteranceId>) {
        for utterance in ended {
            let mut said = self.said.iter_mut();
            let Some(said) = said.find(|said| said.utterance == utterance) else {
                self.stop(format_args!("{utterance:?} was never said"));
            };
            said.cut = true;
            self.hear(Item::Ended { utterance });
        }
    }

    /// Tells Core of a mark or an end of an utterance.
    fn hear(&mut self, item: Item) {
        let Some(speech) = self.driver.serving(Peer::Speech) else {
            self.stop("the speech process ended");
        };
        // Core's `Listen` is all it has open.
        let open = self
            .own
            .get(&speech)
            .and_then(|side| side.open.first().copied());
        let Some(listen) = open else {
            self.stop("Core spoke before it listened");
        };
        self.heard = self.heard.saturating_add(1);
        self.answer(speech, fixtures::item(listen, self.heard, item));
    }

    /// Delivers a message of Core's, unless its window is hung.
    fn message(&mut self, to: PeerGeneration, mut message: ToPeer, window: Option<WindowHandle>) {
        if let ToPeer::Ask(ask) = &message
            && window.is_some_and(|window| self.is_hung(window))
        {
            let refused = Input::RefusedHung(ask.number);
            return self.send(self.now, Coming::Core(refused));
        }
        let Some(side) = self.own.get_mut(&to) else {
            return self.send(self.now, Coming::Message(to, message));
        };
        // Each request it has open lasts as long as Core does.
        if let ToPeer::Cancel(cancel) = &message
            && let mut cancelled = cancel.cancelled.iter()
            && cancelled.any(|(number, _)| side.open.contains(number))
        {
            self.stop(message);
        }
        if let Err(how) = side.read(&mut message) {
            self.stop(how);
        }
        let ToPeer::Ask(ask) = message else {
            return;
        };
        let number = ask.number;
        match ask.ask {
            Asked::Serve(role) => {
                let reader = match role {
                    Role::Listener => Reader::listener(&self.server),
                    Role::Outpost(_) => Reader::outpost(&self.server),
                };
                let id = PeerGeneration(number);
                self.readers.insert(id, reader);
                self.reader(id, Given::Due);
                // Core reads no process id of it.
                let started = Item::Started { pid: Pid(0) };
                self.answer(to, fixtures::item(number, 1, started));
                self.answer(to, fixtures::item(number, 2, Item::Ready));
            }
            Asked::Listen => {}
            Asked::Batch(batch) => {
                let [Op::Ping(_)] = batch
                    .steps()
                    .iter()
                    .map(|step| &step.op)
                    .collect::<Vec<_>>()[..]
                else {
                    self.stop(batch);
                };
                let well = Done::Ping(Vitals {
                    stalled: false,
                    abandoned: 0,
                });
                self.answer(to, fixtures::result(number, StepOutcome::Done(well)));
            }
        }
    }

    /// Has the supervisor or the speech process send Core a message.
    fn answer(&mut self, from: PeerGeneration, mut answer: Answer) {
        let Some(side) = self.own.get_mut(&from) else {
            self.stop(format_args!("{from:?} ended"));
        };
        assert!(!side.full(), "Core has taken too few messages of {from:?}");
        side.send(&mut answer);
        self.send(self.now, Coming::Core(Input::Answer(from, answer)));
    }

    fn is_hung(&self, window: WindowHandle) -> bool {
        event::is_hung(&self.server, self.now, window)
    }

    /// What is in use, as Core's shell reads it.
    fn in_use(&self) -> Option<InUse> {
        let mut platform = self.platform();
        let front = platform.foreground()?;
        let facts = platform.window(front)?;
        if facts.class == "Ghost" {
            self.stop("a hung window's ghost in front");
        }
        let focus = platform.foreground_thread()?.focus;
        let focus = focus.and_then(|focus| platform.window(focus));
        let root_owner = platform.ancestor(front, Ancestor::RootOwner)?;
        Some(InUse::new(root_owner, focus.unwrap_or(facts).thread))
    }
}
