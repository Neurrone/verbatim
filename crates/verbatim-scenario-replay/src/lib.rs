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

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{Debug, Display};
use std::rc::Rc;
use verbatim_core_rewrite::{
    ChildKind, Decision, Effect, FocusWindowRead, InUse, Input, Integrity, LaunchTicket, Reducer,
    ShellWork, Speech, SpeechProgress, ToChild, Wake, WindowRead, WorkDone, probe,
};
use verbatim_input::DecisionMachine;
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::Filters;
use verbatim_model::peer::window::ServingProcess;
use verbatim_model::peer::{
    Follow, FromListener, FromOutpost, Id, ListenerAsk, OutpostAsk, PeerGeneration, ProcessRun,
    Time, ToAssignedOutpost, ToListener,
};
use verbatim_model::request::FollowGroup;
use verbatim_model::{GestureParseError, KeySeq, Pid, ReaderSettings, UtteranceId, WindowHandle};
use verbatim_reader_rules_rewrite::event::acceptance;
use verbatim_reader_rules_rewrite::platform::{Ancestor, Platform as _, Windows};
use verbatim_reader_rules_rewrite::world::WorldPlatform;
use verbatim_world::format::{EventKind as Recorded, ReaderEvent};
use verbatim_world::{Due, LoadError, Miss, Server, SimTime, What, World};

pub use self::keys::Keyboard;
use self::reader::{Back, Done, ListenerGiven, Listening, OutpostGiven, Outposting};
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
    Message(PeerGeneration, ToChild),
    /// What the listener's own threads gave back: its worker's calls, or
    /// its registration thread.
    ListenerBack(PeerGeneration, Back<FromListener>),
    /// What an outpost's own threads gave back.
    OutpostBack(PeerGeneration, Back<FromOutpost>),
}

/// What comes next. Of those due together, the first here does.
#[derive(Clone, Copy)]
enum Next {
    Coming,
    Wake,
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
    reducer: Reducer,
    now: SimTime,
    /// The step running.
    step: Option<u32>,
    /// What is on its way, by when it arrives, the first sent first.
    coming: BTreeMap<(SimTime, usize), Coming>,
    /// How many were sent.
    sent: usize,
    wake_at: Option<Time>,
    /// The listeners, of which one runs at a time.
    listeners: BTreeMap<PeerGeneration, Listening>,
    outposts: BTreeMap<PeerGeneration, Outposting>,
    /// When the recording's last release was.
    released: SimTime,
}

/// Core's own process, which the recording does not hold: its outpost runs
/// beside the pool's, and is asked nothing of the recording's programs.
const OWN: ProcessRun = ProcessRun {
    pid: Pid(u32::MAX),
    created: 1,
};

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
        let reducer = Reducer::new(Time(now.0), &ReaderSettings::default(), OWN);

        let mut replay = Self {
            server: Rc::new(RefCell::new(server)),
            trace: Vec::new(),
            said: Vec::new(),
            speaker,
            speech_misses: Vec::new(),
            cancels: Vec::new(),
            cuts: Vec::new(),
            ran: Vec::new(),
            keyboard: Keyboard::default(),
            machine: keys::machine().map_err(Unstarted::Gesture)?,
            last_key: KeySeq::NONE_YET,

            reducer,
            now,
            step: None,
            coming: BTreeMap::new(),
            sent: 0,
            wake_at: None,
            listeners: BTreeMap::new(),
            outposts: BTreeMap::new(),
            released: now,
        };
        replay.send(now, Coming::Core(Input::Time));
        Ok(replay)
    }

    /// Core's records, as they stand.
    #[must_use]
    pub fn records(&self) -> std::cell::Ref<'_, verbatim_core_rewrite::Core> {
        self.reducer.core()
    }

    /// Has Core run a probe at `at`.
    pub fn probe(&mut self, at: SimTime, job: probe::Job) {
        self.send(at, Coming::Core(Input::Probe(job)));
    }

    /// Core, between its steps.
    #[must_use]
    pub const fn reducer(&self) -> &Reducer {
        &self.reducer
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
                        Coming::Message(to, message) => self.deliver(to, message),
                        Coming::ListenerBack(of, back) => {
                            self.listener(of, ListenerGiven::Back(back));
                        }
                        Coming::OutpostBack(of, back) => {
                            self.outpost(of, OutpostGiven::Back(back));
                        }
                    }
                }
                Next::Wake => {
                    self.wake_at = None;
                    self.core(Input::Time);
                }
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
                    let subjects = self.reducer.dump().subjects();
                    if !self.speaker.is_speaking() && subjects > 0 {
                        self.stop(format_args!("{subjects} subjects outlived their speech"));
                    }
                    self.leaks();
                    return None;
                }
            }
        }
    }

    /// At the end, once all is quiet, Core needs only what its focus record
    /// holds, the last queued focus's element (`Core::queued_focus_id`), the
    /// committed focus's node and its ancestors' (`Focus::held_ids`), and
    /// the elements of the last
    /// two events the probe's record keeps. The replay stops if Core holds
    /// any other reference, which a record that keeps one for ever would,
    /// and then tells each reader what Core holds, as Core's next message to
    /// it would, and stops if the reader keeps any other id.
    fn leaks(&mut self) {
        let core = self.reducer.core();
        let mut needed = core.focus().held_ids();
        needed.extend(core.queued_focus_id());
        let elements = core.features.probe.elements().iter();
        needed.extend(elements.filter_map(|(token, _)| Some((token.object()?.of(), token.id()))));
        drop(core);
        let listeners = self.listeners.keys().copied();
        let generations = Vec::from_iter(listeners.chain(self.outposts.keys().copied()));
        for generation in generations {
            let Some((view, held)) = self.reducer.held_view(generation) else {
                continue;
            };
            let needs = needed.iter().filter(|(of, _)| *of == generation);
            let needs: BTreeSet<Id> = needs.map(|(_, id)| *id).collect();
            if held != needs {
                self.stop(format_args!(
                    "Core holds {held:?} of {generation:?}, where its focus needs {needs:?}"
                ));
            }
            self.deliver(generation, view);
            let kept = match self.listeners.get(&generation) {
                Some(listener) => Some(listener.kept()),
                None => self.outposts.get(&generation).map(Outposting::kept),
            };
            if kept.as_ref() != Some(&held) {
                self.stop(format_args!(
                    "{generation:?} keeps {kept:?}, where Core holds {held:?}"
                ));
            }
        }
    }

    /// What comes next, and when.
    fn next(&self) -> (SimTime, Next) {
        let coming = self.coming.first_key_value();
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
                What::Event(..) | What::End(_) | What::Reader(_) => {}
            }
            return;
        };
        match &event.kind {
            Recorded::Uia { signal, sender, .. } => {
                self.note(format_args!("released {signal:?} of {sender:?}"));
            }
            win @ Recorded::Win { .. } => self.note(format_args!("released {win:?}")),
        }
        let listeners = self.listeners.keys().copied();
        let mut readers = Vec::from_iter(listeners.chain(self.outposts.keys().copied()));
        readers.sort_unstable();
        for id in readers {
            if let Some(listener) = self.listeners.get_mut(&id) {
                if let Err(stopped) = listener.hear((*number, event), self.now) {
                    self.stop(stopped);
                }
                self.work_listener(id);
            } else if let Some(outpost) = self.outposts.get_mut(&id) {
                outpost.hear((*number, event), self.now);
                self.work_outpost(id);
            } else {
                self.stop(format_args!("{id:?} ended"));
            }
        }
    }

    /// Delivers a message of Core's to the reader of its pair.
    fn deliver(&mut self, to: PeerGeneration, message: ToChild) {
        match message {
            ToChild::Listener(message) => {
                if let ToListener::Ask(ask) = &message
                    && let ListenerAsk::SetFilters(filters) = &ask.ask
                {
                    self.filters(to, filters);
                }
                self.listener(to, ListenerGiven::Message(message));
            }
            ToChild::Unassigned(message) => self.outpost(to, OutpostGiven::Unassigned(message)),
            ToChild::Assigned(message) => {
                if let ToAssignedOutpost::Ask(ask) = &message
                    && let OutpostAsk::Follow(follow) = &ask.ask
                {
                    self.follows(follow);
                }
                self.outpost(to, OutpostGiven::Assigned(message));
            }
        }
    }

    /// Steps the listener, and does what it asks for.
    fn listener(&mut self, id: PeerGeneration, given: ListenerGiven) {
        let Some(listener) = self.listeners.get_mut(&id) else {
            self.stop(format_args!(
                "{id:?}, no running listener, was given {given:?}"
            ));
        };
        if let Err(stopped) = listener.step(given, self.now) {
            self.stop(stopped);
        }
        self.work_listener(id);
    }

    /// Steps an outpost, and does what it asks for.
    fn outpost(&mut self, id: PeerGeneration, given: OutpostGiven) {
        let Some(outpost) = self.outposts.get_mut(&id) else {
            self.stop(format_args!(
                "{id:?}, no running outpost, was given {given:?}"
            ));
        };
        if let Err(stopped) = outpost.step(given) {
            self.stop(stopped);
        }
        self.work_outpost(id);
    }

    /// Makes the calls the listener asks for, and sends its messages.
    fn work_listener(&mut self, id: PeerGeneration) {
        let Some(listener) = self.listeners.get_mut(&id) else {
            self.stop(format_args!("{id:?} ended"));
        };
        let done = listener.work(id, self.now);
        self.done(id, done, |back| Coming::ListenerBack(id, back));
    }

    /// Makes the calls an outpost asks for, and sends its messages.
    fn work_outpost(&mut self, id: PeerGeneration) {
        let Some(outpost) = self.outposts.get_mut(&id) else {
            self.stop(format_args!("{id:?} ended"));
        };
        let done = outpost.work(id, self.now);
        self.done(id, done, |back| Coming::OutpostBack(id, back));
    }

    /// Sends what a reader did: its messages to Core, and its own threads'
    /// answers back to it.
    fn done<M: verbatim_reader_rules_rewrite::bench::Pair>(
        &mut self,
        id: PeerGeneration,
        done: Done<M>,
        back: impl Fn(Back<M>) -> Coming,
    ) {
        let now = self.now;
        for did in done.did {
            self.note(format_args!("{id:?} {did}"));
        }
        for message in done.sent {
            self.send(now, Coming::Core(message));
        }
        for (let_go, worked) in done.completed {
            // A worker that only let go of objects made no call that takes time.
            let calls = if let_go { 0 } else { CALLS };
            let at = SimTime(now.0.saturating_add(calls));
            self.send(at, back(worked));
        }
        // A registration is a call into the application, as a job's is.
        let at = SimTime(now.0.saturating_add(CALLS));
        for registered in done.registered {
            self.send(at, back(registered));
        }
    }

    /// Takes the events that the listener is to hear from now on.
    fn filters(&mut self, id: PeerGeneration, filters: &Filters) {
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
        if let Some(listener) = self.listeners.get_mut(&id) {
            listener.hook(&filters.kinds);
        }
    }

    /// Checks that an outpost's follow is one a replay supports: what its
    /// worker registers for says which events it hears.
    fn follows(&self, follow: &Follow) {
        if !matches!(
            follow,
            Follow {
                group: FollowGroup::Base | FollowGroup::Extended,
                extra: None,
                ..
            }
        ) {
            self.stop(follow);
        }
    }

    /// Steps Core, and does what it asks; stops when the step dropped a
    /// launched child's open pipe undischarged ([`stray`]).
    fn core(&mut self, input: Input) {
        self.note(format_args!("Core takes {input:?}"));
        let strayed = STRAYED.get();
        for effect in self.reducer.step(input, Time(self.now.0)) {
            self.note(format_args!("Core does {effect:?}"));
            self.effect(effect);
        }
        // The count is modular by intent: only its change is read.
        if STRAYED.get() != strayed {
            self.stop("Core dropped a launched child's open pipe undischarged");
        }
        // The shell's wait reads Core's next wake after each step.
        self.wake_at = self.reducer.next_due().map(Wake::at);
    }

    fn effect(&mut self, effect: Effect) {
        let answer = match effect {
            Effect::Send(sending) => {
                let (to, message, window) = sending.into_parts();
                return self.message(to, message, window);
            }
            Effect::Say(utterance, latest_key, speech, _) => {
                let utterance = utterance.id();
                let segments = speech.segments();
                let spoken = self.speaker.say(self.now, utterance, latest_key, segments);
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
                    self.hear(SpeechProgress::Ended { utterance });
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
                    ShellWork::Acceptance(windows) => {
                        let mut platform = self.platform();
                        let read = |window| match acceptance(&mut platform, window) {
                            Some(facts) => (window, WindowRead::Found(facts)),
                            None => (window, WindowRead::Gone),
                        };
                        WorkDone::Acceptance(windows.into_iter().map(read).collect())
                    }
                    ShellWork::FocusWindow(relation) => {
                        WorkDone::FocusWindow(self.focus_window(relation))
                    }
                    ShellWork::ReadClipboard
                    | ShellWork::WriteClipboard(_)
                    | ShellWork::Open(_)
                    | ShellWork::KeyState(_)
                    | ShellWork::MovePointer(_) => self.stop(work),
                };
                Input::Worked(number, Some(done))
            }
            // The replay's speaker reads no profiles; the trace notes the
            // stack told. The recording's start is its own readiness, and a
            // replay has no control plane to tell an outpost's end.
            Effect::AbandonWork(_)
            | Effect::Profiles(_)
            | Effect::Ready
            | Effect::OutpostEnded(..) => return,
            Effect::StopAllSpeech => return self.stop_all_speech(),
            Effect::DropStaleSpeech(utterances) => return self.drop_stale_speech(&utterances),
            Effect::SendKeys(keys) => return self.send_keys(keys),
            // No recording holds a chord a command pressed.
            Effect::Launch(ticket, kind) => return self.launch(ticket, kind),
            Effect::Open(generation, run) => {
                // The recording holds no integrity level.
                let opened = Input::Opened(generation, run, Integrity::Unreadable);
                return self.send(self.now, Coming::Core(opened));
            }
            // A replay steps no control request, so Core answers none and
            // never quits; and no recording holds Verbatim's menu yet.
            Effect::ClosePipe(_)
            | Effect::EndChild(_)
            | Effect::Press(_)
            | Effect::Answer(_)
            | Effect::AnswerAfterSpeech(_)
            | Effect::ShowMenu
            | Effect::Exit(_) => self.stop(effect),
            Effect::Log(_, decision) => match decision {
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
                | Decision::Exited(..)
                | Decision::WatchEnded(..)
                | Decision::NotFocused(_)
                | Decision::ManyHeld(..)
                | Decision::Refused(_)
                | Decision::NoObject(_)
                | Decision::NoForeground(_)
                | Decision::Dropped(_)
                | Decision::Capped
                | Decision::Repeat
                | Decision::Skipped
                | Decision::Faked => return,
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
    fn stop_all_speech(&mut self) {
        self.cuts.push((self.now, self.step));
        let ended = self.speaker.stop_all_speech();
        self.ended(ended);
    }

    /// Core drops stale focus speech, no longer current.
    fn drop_stale_speech(&mut self, utterances: &[UtteranceId]) {
        let ended = self.speaker.drop_stale_speech(self.now, utterances);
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
            self.hear(SpeechProgress::Ended { utterance });
        }
    }

    /// Tells Core of a mark or an end of an utterance.
    fn hear(&mut self, progress: SpeechProgress) {
        self.send(self.now, Coming::Core(Input::SpeechProgress(progress)));
    }

    /// Delivers a message of Core's, unless its window is hung.
    fn message(&mut self, to: PeerGeneration, message: ToChild, window: Option<WindowHandle>) {
        if let Some(number) = message.asks()
            && window.is_some_and(|window| self.is_hung(window))
        {
            let refused = Input::RefusedHung(number);
            return self.send(self.now, Coming::Core(refused));
        }
        self.send(self.now, Coming::Message(to, message));
    }

    /// Core's shell launches a child: its reader runs the recording's, and
    /// its process id is its generation's number, since the replay runs no
    /// process.
    fn launch(&mut self, ticket: LaunchTicket, kind: ChildKind) {
        let generation = ticket.generation();
        let Ok(pid) = u32::try_from(generation.0.0.get()) else {
            self.stop(format_args!("{generation:?} has no process id"));
        };
        match kind {
            ChildKind::Listener => {
                let listener = Listening::new(&self.server);
                self.listeners.insert(generation, listener);
            }
            ChildKind::Outpost => {
                let outpost = Outposting::new(&self.server);
                self.outposts.insert(generation, outpost);
                self.outpost(generation, OutpostGiven::Start);
            }
        }
        let launched = Input::Launched(ticket.launched(stray), Pid(pid));
        self.send(self.now, Coming::Core(launched));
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

    /// The window NVDA's `objectWithFocus` starts from, as Core's shell
    /// reads it: the foreground, else the desktop window, then the
    /// foreground thread's focus window.
    fn focus_window(&self, relation: verbatim_core_rewrite::Relation) -> FocusWindowRead {
        let mut platform = self.platform();
        let desktop = platform.desktop();
        let Some(front) = platform.foreground().or(desktop) else {
            return FocusWindowRead::Gone;
        };
        let window = match relation {
            verbatim_core_rewrite::Relation::Focus => {
                let focus = platform.foreground_thread().and_then(|thread| thread.focus);
                focus.unwrap_or(front)
            }
            verbatim_core_rewrite::Relation::Foreground => front,
        };
        if Some(window) == desktop {
            return FocusWindowRead::Desktop(window);
        }
        if platform
            .window(window)
            .is_some_and(|facts| facts.class == "Ghost")
        {
            self.stop("a hung window's ghost in front");
        }
        if self.is_hung(window) {
            return FocusWindowRead::Hung(window);
        }
        let Some(facts) = acceptance(&mut platform, window) else {
            return FocusWindowRead::Gone;
        };
        let pid = match facts.window.process {
            ServingProcess::Process(pid) => pid,
            ServingProcess::UnreadConsole => return FocusWindowRead::ConsoleHostUnread(window),
        };
        match platform.program(pid) {
            Some(program) => FocusWindowRead::Program {
                facts,
                program: program.key,
            },
            // Its process ended since the window was read.
            None => FocusWindowRead::Gone,
        }
    }
}

thread_local! {
    /// How many launched children's open pipes were dropped undischarged on
    /// this thread ([`stray`]).
    static STRAYED: Cell<u64> = const { Cell::new(0) };
}

/// The replay's [`verbatim_core_rewrite::Open`] drop hook: counts the drop,
/// which the step under way stops at ([`Replay::core`]). The replay's end
/// drops what Core holds, as Core's process ends without closing its pipes,
/// and is not checked.
fn stray(_: PeerGeneration) {
    // The count is modular by intent: only whether it moved is read.
    STRAYED.set(STRAYED.get().wrapping_add(1));
}
