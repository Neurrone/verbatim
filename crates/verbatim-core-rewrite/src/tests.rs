//! Core's machinery against scripted peers. [`Rig`] stands in for Core's
//! shell and for every peer, each with its [`Side`] of the protocol, so a
//! request or a cancel that breaks it fails whichever test sent it.

mod behaviours;
mod caret;
mod commands;
mod control;
mod cx;
mod drain;
mod events;
mod focus;
mod foreground;
mod front;
mod gives_up;
mod keys;
mod kinds;
mod latency;
mod msaa;
mod own_program;
mod peers;
mod pool;
mod programs;
mod pump;
mod queue;
mod requests;
mod results;
mod review;
mod say_all;
mod settings;
mod sleep;
mod stale_speech;
mod startup;
mod status;
mod things;

use crate::commands::Resolved;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::panic::Location;
use std::rc::Rc;
use std::sync::mpsc::channel;
use std::time::Duration;

use verbatim_model::objects::FollowGroup;
use verbatim_model::objects::RuntimeId;
use verbatim_model::objects::{HeldIds, MsaaIds};
use verbatim_model::objects::{Probe, ProviderAnswer};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::stroke::SentTransition;
use verbatim_model::{KeySeq, Pid, ReaderSettings, SegmentContent, UtteranceId, WindowHandle};
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::batch::{
    Activate, Ancestry, CaretAt, Done, NodeRead, Op, Results, StepOutcome, Subject, Vitals, WalkEnd,
};
use verbatim_protocol::peer::end::{ChildEnd, ReaderEnd};
use verbatim_protocol::peer::fixtures::focus_subject;
use verbatim_protocol::peer::fixtures::{Of, Side};
use verbatim_protocol::peer::step::Found;
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{
    Answer, Ask, BaselineRef, FromListener, FromOutpost, HeldView, Id, ListenerAsk, ListenerResult,
    MsaaNodeRef, NamesIds, NodeRef, NodeWindow, NonEmpty, Outcome, OutpostAsk, OutpostResult,
    PeerGeneration, PlainMsaaNodeRef, Plan, ProcessKey, ProcessRun, ProgramOf, RequestNumber,
    ServedBy, Spent, Time, ToAssignedOutpost, ToListener, ToUnassignedOutpost, WindowNodeRef,
    fixtures, step,
};
use verbatim_protocol::peer::{Checked, PropertyRead, PropertyReads, PropertySet, Told};
use verbatim_protocol::peer::{ListenerTell, OutpostTell, UiaFocusTell};

use crate::features::{ControlRead, EnteredRead};
use crate::machinery::pump::PUMP_MAX_DELAY;
use crate::machinery::reducer::SILENT_FOR;
use crate::machinery::settings::{ProfileName, Stack};
use crate::machinery::tickets::{Wake, after};
use crate::probe::{Focused, Job, Nothing};
use crate::{
    AppOutpost, Core, Cx, Decision, Defect, Effect, GaveUp, InUse, Input, Integrity, KeySpeech,
    LaunchTicket, Leaving, Peer, Press, Reducer, Speech, ToChild, probe,
};

/// The process of every child Core's shell launches.
const CHILD: Pid = Pid(1000);

/// The integrity level Core's shell reads of every program.
const INTEGRITY: u32 = 0x2000;

/// Core's own process, whose outpost runs from its start.
const OWN: ProcessRun = run(7);

/// Core's shell watches Core's own process, the one program Core knows
/// from its start (`docs/design/protocol.md`, change 4).
const WATCHES_OWN: &str = "watch 7 created 1";

/// The application the tests read, and another, each by its outpost.
const APP: AppOutpost = AppOutpost::of(fixtures::RUN);
const OTHER: AppOutpost = AppOutpost::of(run(50));

/// The run of process `pid`, created first: every run a test names but
/// where two runs of one process are told apart.
const fn run(pid: u32) -> ProcessRun {
    ProcessRun {
        pid: Pid(pid),
        created: 1,
    }
}

/// Core with its shell and its peers scripted.
struct Rig {
    reducer: Reducer,
    now: Time,
    peers: BTreeMap<PeerGeneration, Side>,
    /// Every request sent, in order.
    asked: Vec<(PeerGeneration, RequestNumber)>,
    /// What the step under way has done so far.
    did: Vec<String>,
    /// The steps whose effects went unasserted, which the rig's end fails.
    unasserted: Ledger,
    /// The decisions logged and not yet read, which the rig's end fails
    /// on: every one but a list's run.
    decisions: Vec<Decision>,
    /// Each program whose outpost Core said ended, with why, in order, not
    /// yet read, which the rig's end fails on.
    outposts_ended: Vec<(ProcessRun, ChildEnd)>,
    /// What the events' lists ran, in order.
    ran: Vec<Decision>,
    /// The defects a test expects, the next last, which the rig's end fails
    /// on if any never came.
    defects: Vec<Defect>,
    /// Whether the next message a peer sends answers or follows a request
    /// that has ended, as a test says ([`Rig::late`]).
    late: bool,
    /// The peers that answer no ping by themselves.
    silent: BTreeSet<PeerGeneration>,
    /// The listeners that do not answer by themselves the `Barrier` that
    /// follows their desktop registration, which is shown.
    deaf: BTreeSet<PeerGeneration>,
    /// The listeners asked that `Barrier` already: every later one is the
    /// harness's.
    registering: BTreeSet<PeerGeneration>,
    /// What the others have yet to answer.
    owed: Vec<(PeerGeneration, Said)>,
    /// What Core's shell has yet to step, the first first.
    shell: VecDeque<Input>,
    /// The programs whose opening the shell finds gone.
    unopenable: BTreeSet<u32>,
    /// The children whose exit the shell does not step by itself once their
    /// pipe is closed.
    lingering: BTreeSet<PeerGeneration>,
    /// The outposts launched with no program, whose launch the shell steps
    /// by itself unless `hold_pool`.
    pooled: BTreeSet<PeerGeneration>,
    /// The launches the shell has not stepped, by their generations.
    launches: BTreeMap<PeerGeneration, LaunchTicket>,
    /// Whether the shell leaves the pool's launches unstepped.
    hold_pool: bool,
    /// What the last batch sent names, and the window it is judged by.
    named: Vec<Id>,
    judged: Option<WindowHandle>,
    /// Each request's deadline, in the order sent.
    deadlines: Vec<Option<Time>>,
    /// Where the last walk up the tree asked for stops.
    until: Option<String>,
    /// The last walk down the tree asked: its subject and its walk.
    descended: Option<String>,
    /// The verdicts the last walk sent was given.
    verdicts: Option<String>,
    /// The last read step asked, as it shows.
    read: Option<String>,
    /// The requests each check asked about.
    checked: Vec<Vec<RequestNumber>>,
    /// The check the shell has yet to answer.
    asked_of: Option<Vec<(RequestNumber, WindowHandle)>>,
    /// The windows that are hung.
    hung: Vec<WindowHandle>,
    /// The last blocking work.
    work: Option<RequestNumber>,
    /// Whether the shell answers no check by itself.
    stalled: bool,
    /// The last utterance's `latest_key`.
    latest_key: KeySeq,
    /// What each utterance's saying job handed speech, in order.
    unsaid: Vec<crate::Unsaid>,
    /// The trace of each decision logged, in order.
    traces: Vec<crate::Traced>,
    /// The last step's time, which the next may not precede, as no clock's
    /// can.
    stepped: Time,
    /// What is in use.
    front: Option<InUse>,
    /// What the shell answers the foreground steps' read of the window in
    /// front with, at once; `None` leaves the work begun for the test to
    /// answer.
    in_front: Option<crate::machinery::work::FocusWindowRead>,
    /// Each foreground steps' read that gave no object, in order.
    no_foreground: Vec<crate::machinery::reducer::NoObject>,
}

impl Rig {
    /// Core as it starts, whose shell finds its own program gone as it
    /// opens it, so that no outpost of its own runs and it keeps no outposts
    /// with no program: the tests of anything but the pool and readiness
    /// see only the children they run.
    fn new() -> Self {
        let mut rig = Self::starting();
        rig.unopenable.insert(OWN.pid.0);
        let did = ["launch Listener", "open 7", WATCHES_OWN];
        assert_eq!(rig.step(Input::Time), did);
        let own = Decision::NotOpened(
            Peer::Outpost(OWN),
            PeerGeneration(fixtures::request(3)),
            crate::Unopened::Gone,
        );
        assert_eq!(std::mem::take(&mut rig.decisions), [own]);
        rig
    }

    /// The same, with each of `apps`' outposts up, in order.
    #[track_caller]
    fn with(apps: &[AppOutpost]) -> Self {
        let mut rig = Self::new();
        for app in apps {
            rig.up(*app);
        }
        rig
    }

    /// The same, with the listener up before the outposts.
    #[track_caller]
    fn listening_with(apps: &[AppOutpost]) -> Self {
        let mut rig = Self::new();
        rig.listening();
        for app in apps {
            rig.up(*app);
            rig.records(*app);
        }
        rig
    }

    /// Core records `app`'s program, as the listener's `Process` or the
    /// drain's read of one of its windows records it, and has its exit
    /// watched.
    #[track_caller]
    fn records(&mut self, app: AppOutpost) {
        let process = FromListener::Process(ProcessKey::Run(app.run()));
        let watched = format!("watch {} created {}", app.run().pid.0, app.run().created);
        assert_eq!(self.tells(process), [watched]);
    }

    /// Core as it starts, its own outpost and its two outposts with no
    /// program up, each ready as it is launched.
    fn pooled() -> Self {
        let mut rig = Self::starting();
        let did = [
            "launch Listener",
            "open 7",
            WATCHES_OWN,
            "launch Outpost",
            "assign 7",
            "launch Outpost",
            "launch Outpost",
        ];
        assert_eq!(rig.step(Input::Time), did);
        assert_eq!(rig.reducer.pool(), (2, 2));
        rig
    }

    fn starting() -> Self {
        Self {
            reducer: Reducer::new(Time(0), &ReaderSettings::default(), OWN),
            now: Time(0),
            peers: BTreeMap::new(),
            asked: Vec::new(),
            did: Vec::new(),
            unasserted: Ledger::default(),
            decisions: Vec::new(),
            outposts_ended: Vec::new(),
            ran: Vec::new(),
            defects: Vec::new(),
            late: false,
            silent: BTreeSet::new(),
            deaf: BTreeSet::new(),
            registering: BTreeSet::new(),
            owed: Vec::new(),
            shell: VecDeque::new(),
            unopenable: BTreeSet::new(),
            lingering: BTreeSet::new(),
            pooled: BTreeSet::new(),
            launches: BTreeMap::new(),
            hold_pool: false,
            named: Vec::new(),
            judged: None,
            deadlines: Vec::new(),
            until: None,
            descended: None,
            verdicts: None,
            read: None,
            checked: Vec::new(),
            asked_of: None,
            hung: Vec::new(),
            work: None,
            stalled: false,
            latest_key: KeySeq::NONE_YET,
            unsaid: Vec::new(),
            traces: Vec::new(),
            stepped: Time(0),
            front: None,
            in_front: Some(crate::machinery::work::FocusWindowRead::Gone),
            no_foreground: Vec::new(),
        }
    }

    /// What the step under way did.
    #[track_caller]
    fn done(&mut self) -> Did {
        Did {
            lines: std::mem::take(&mut self.did),
            asserted: Cell::new(false),
            at: Location::caller(),
            unasserted: Rc::clone(&self.unasserted.0),
        }
    }

    /// Hands Core `input`.
    #[track_caller]
    fn step(&mut self, input: Input) -> Did {
        self.run(input);
        self.done()
    }

    /// Hands Core `input`, as part of the step under way.
    ///
    /// # Panics
    ///
    /// When the step dropped a launched child's open pipe undischarged
    /// ([`stray`]).
    fn run(&mut self, input: Input) {
        assert!(self.now >= self.stepped, "a step earlier than the last");
        self.stepped = self.now;
        let strayed = STRAYED.get();
        for effect in self.reducer.step(input, self.now) {
            if let Some(line) = self.effect(effect) {
                self.did.push(line);
            }
        }
        // The count is modular by intent: only its change is read.
        let dropped = STRAYED.get().wrapping_sub(strayed);
        assert_eq!(
            dropped, 0,
            "Core dropped a launched child's open pipe undischarged"
        );
        while let Some((peer, said)) = self.owed.pop() {
            self.sending(peer, said);
        }
        while let Some(input) = self.shell.pop_front() {
            self.run(input);
        }
        if !self.stalled {
            self.answer_check();
        }
    }

    /// The shell answers the check asked of it.
    fn answer_check(&mut self) {
        if let Some(windows) = self.asked_of.take() {
            let hung = windows.into_iter();
            let hung = hung.filter(|(_, window)| self.hung.contains(window));
            let hung = hung.map(|(number, _)| number).collect();
            self.run(Input::Checked(hung, self.front));
        }
    }

    /// Lets time pass, waking Core when it asked. Only a peer run again at
    /// once, after the wake that ended it, wakes it twice at one time.
    #[track_caller]
    fn pass(&mut self, time: Duration) -> Did {
        self.passing(time);
        self.done()
    }

    /// Lets time pass, as part of the step under way.
    fn passing(&mut self, time: Duration) {
        let end = after(self.now, time);
        let mut woken = None;
        while let Some(at) = self
            .reducer
            .next_due()
            .map(Wake::at)
            .filter(|at| *at <= end)
        {
            assert!(at >= self.now, "a wake in the past");
            self.now = at;
            let did = self.did.len();
            self.run(Input::Time);
            if woken.replace(at) == Some(at) {
                let mut did = self.did[did..].iter();
                let served = did.any(|it| it.starts_with("open ") || it.starts_with("launch "));
                // A due's job asks for a pump, whose timer is later.
                let later = self.reducer.next_due().is_none_or(|due| due.at() > at);
                assert!(served || later, "a needless wake");
            }
        }
        self.now = end;
    }

    fn effect(&mut self, effect: Effect) -> Option<String> {
        Some(match effect {
            Effect::Send(sending) => {
                let (to, message, judged) = sending.into_parts();
                return self.sent(to, message, judged);
            }
            effect @ (Effect::ClosePipe(_)
            | Effect::Launch(..)
            | Effect::Open(..)
            | Effect::EndChild(_)) => self.child(effect),
            Effect::Watch(runs) => format!("watch {}", watched(&runs)),
            Effect::StopAllSpeech => "stop all speech".to_owned(),
            Effect::Ready => "ready".to_owned(),
            Effect::Answer(answer) => {
                let said = format!("answer {}", answer.shown());
                answer.give();
                said
            }
            Effect::AnswerAfterSpeech(answer) => {
                answer.give();
                "answer idle after speech".to_owned()
            }
            Effect::ShowMenu => "show menu".to_owned(),
            Effect::Exit(Leaving::Quit) => "exit with the exit sound".to_owned(),
            Effect::Exit(Leaving::Replaced) => "exit silently".to_owned(),
            Effect::OutpostEnded(run, end) => {
                self.outposts_ended.push((run, end));
                return None;
            }
            Effect::DropStaleSpeech(utterances) => dropped_stale(&utterances),
            Effect::Profiles(stack) => profiles(&stack),
            Effect::Say(_, latest_key, speech, unsaid) => {
                self.latest_key = latest_key;
                self.unsaid.push(unsaid);
                format!("say {}", text(&speech))
            }
            Effect::Press(chord) => format!("press {chord:?}"),
            Effect::SendKeys(keys) => {
                let keys = keys.iter().map(|key| match key {
                    SentTransition::Held(held) => {
                        format!("held {}", held.stroke.vk)
                    }
                    SentTransition::Deferred { stroke, pressed } => {
                        format!("{} {}", if *pressed { "down" } else { "up" }, stroke.vk)
                    }
                });
                format!("keys {}", keys.collect::<Vec<_>>().join(", "))
            }
            Effect::Check(windows) => {
                let checked = windows.iter().map(|(number, _)| *number);
                self.checked.push(checked.collect());
                let unanswered = self.asked_of.replace(windows);
                assert_eq!(unanswered, None, "the last check is answered");
                return None;
            }
            Effect::Work(work) => {
                let number = work.number();
                let work = work.work();
                let foreground = crate::ShellWork::FocusWindow(crate::StartWindow::Foreground);
                if let (true, Some(read)) = (*work == foreground, self.in_front.clone()) {
                    let done = crate::WorkDone::FocusWindow(read);
                    self.shell.push_back(Input::worked(number, Some(done)));
                } else {
                    self.work = Some(number);
                }
                format!("work {work:?}")
            }
            Effect::AbandonWork(number) => {
                assert_eq!(self.work, Some(number), "the work begun last");
                "abandon work".to_owned()
            }
            Effect::Log(traced, decision) => {
                self.traces.push(traced);
                match decision {
                    Decision::Defect(defect) => assert_eq!(self.defects.pop(), Some(defect)),
                    Decision::Entry { .. }
                    | Decision::Runs { .. }
                    | Decision::Unmade { .. }
                    | Decision::Refocused(_) => self.ran.push(decision),
                    Decision::Late(_)
                    | Decision::Malformed(..)
                    | Decision::Untaken(_)
                    | Decision::Replaced(_)
                    | Decision::WatchEnded(..)
                    | Decision::Aborted(..)
                    | Decision::Left(_)
                    | Decision::GaveUp(..)
                    | Decision::NotFocused(_)
                    | Decision::Ended(..)
                    | Decision::NotOpened(..)
                    | Decision::Exited(..)
                    | Decision::ManyHeld(..)
                    | Decision::Unusable(_)
                    | Decision::Refused(_)
                    | Decision::NoObject(_)
                    | Decision::Dropped(_)
                    | Decision::Capped
                    | Decision::Repeat
                    | Decision::Skipped
                    | Decision::Faked
                    | Decision::NoDialogText(_) => self.decisions.push(decision),
                    Decision::NoForeground(why) => self.no_foreground.push(why),
                }
                return None;
            }
        })
    }

    /// What Core's shell does of a message to a child: the child reads it
    /// by its side of the protocol, a ping or a listener's first `Barrier`
    /// it answers by itself unless it is silent or deaf, and the rest is a
    /// line.
    fn sent(
        &mut self,
        to: PeerGeneration,
        message: ToChild,
        judged: Option<WindowHandle>,
    ) -> Option<String> {
        let peer = self.name(to);
        let side = self.peers.entry(to).or_default();
        let read = match &message {
            ToChild::Listener(ToListener::Cancel(cancel))
            | ToChild::Assigned(ToAssignedOutpost::Cancel(cancel)) => {
                let cancelled: Vec<_> =
                    cancel.cancelled.iter().map(|(number, _)| *number).collect();
                side.read(&cancel.held, None, &cancelled)
            }
            ToChild::Listener(ToListener::HeldView(held))
            | ToChild::Assigned(ToAssignedOutpost::HeldView(held)) => side.read(held, None, &[]),
            ToChild::Unassigned(ToUnassignedOutpost::Handled(handled)) => {
                side.handled(*handled);
                Ok(())
            }
            ToChild::Listener(ToListener::Ask(_) | ToListener::Exited(_))
            | ToChild::Unassigned(
                ToUnassignedOutpost::Assign(_) | ToUnassignedOutpost::Ping { .. },
            )
            | ToChild::Assigned(ToAssignedOutpost::Ask(_)) => Ok(()),
        };
        read.expect("the protocol's rules are kept");
        Some(match message {
            ToChild::Listener(ToListener::Ask(mut ask)) => {
                let asked = match &ask.ask {
                    ListenerAsk::Steps(batch) => self.steps(batch.steps()),
                    ListenerAsk::Ping => Asked::Ping,
                    ListenerAsk::Barrier if self.registering.insert(to) => Asked::Registration,
                    ListenerAsk::Barrier => Asked::Barrier,
                };
                return self.ask(to, &peer, &mut ask, listener_names, &asked, judged);
            }
            ToChild::Assigned(ToAssignedOutpost::Ask(mut ask)) => {
                let asked = match &ask.ask {
                    OutpostAsk::Steps(batch) => self.steps(batch.steps()),
                    OutpostAsk::Follow(_) => Asked::Follow,
                    OutpostAsk::Ping => Asked::Ping,
                    OutpostAsk::Barrier => Asked::Barrier,
                };
                return self.ask(to, &peer, &mut ask, outpost_names, &asked, judged);
            }
            ToChild::Unassigned(ToUnassignedOutpost::Ping {
                number,
                deadline,
                handled,
            }) => {
                let mut ping = Ask {
                    number,
                    deadline,
                    held: HeldView {
                        handled,
                        ids: BTreeSet::new(),
                    },
                    ask: (),
                };
                return self.ask(to, &peer, &mut ping, |unit| unit, &Asked::Ping, judged);
            }
            ToChild::Listener(ToListener::Cancel(cancel))
            | ToChild::Assigned(ToAssignedOutpost::Cancel(cancel)) => {
                format!("cancel {peer} {}", reasons(&cancel))
            }
            ToChild::Listener(ToListener::HeldView(_))
            | ToChild::Assigned(ToAssignedOutpost::HeldView(_))
            | ToChild::Unassigned(ToUnassignedOutpost::Handled(_)) => format!("held view {peer}"),
            ToChild::Unassigned(ToUnassignedOutpost::Assign(assigned)) => {
                format!("assign {}", assigned.program.pid.0)
            }
            ToChild::Listener(ToListener::Exited(run)) => format!("exited {peer} {}", run.pid.0),
        })
    }

    /// A request asked of `to`, its `asked`, which names `names`: its side
    /// opens it; a ping or a listener's first `Barrier` it answers by itself
    /// unless it is silent or deaf, and the rest is a line.
    fn ask<A>(
        &mut self,
        to: PeerGeneration,
        peer: &str,
        ask: &mut Ask<A>,
        names: fn(&mut A) -> &mut dyn NamesIds,
        asked: &Asked,
        judged: Option<WindowHandle>,
    ) -> Option<String> {
        let side = self.peers.entry(to).or_default();
        side.read(&ask.held, Some((ask.number, names(&mut ask.ask))), &[])
            .expect("the protocol's rules are kept");
        let answered = match asked {
            Asked::Registration if !self.deaf.contains(&to) => Some(Reply::Idle),
            Asked::Ping if !self.silent.contains(&to) => Some(vitals(false, 0)),
            Asked::Steps(_)
            | Asked::Registration
            | Asked::Ping
            | Asked::Follow
            | Asked::Barrier => None,
        };
        if let Some(answered) = answered {
            let said = reply(to, self, ask.number, answered);
            self.owed.push((to, said));
            return None;
        }
        self.named.clear();
        names(&mut ask.ask).names_ids(&mut |named| self.named.push(named.id()));
        self.judged = judged;
        self.deadlines.push(ask.deadline);
        self.asked.push((to, ask.number));
        Some(format!("ask {peer} {asked}"))
    }

    /// Steps asked, as the rig shows them; the last walks up and down the
    /// tree are noted.
    fn steps(&mut self, steps: &[Op]) -> Asked {
        for step in steps {
            if let Op::Ancestors(walk) = step {
                self.until = Some(format!("{:?}", walk.until));
                self.verdicts = Some(format!("{:?}", walk.verdicts));
            }
            if let Op::Read(read) = step {
                self.read = Some(format!("{read:?}"));
            }
            if let Op::Descendants(walk) = step {
                self.descended = Some(format!("{:?} {:?}", walk.subject, walk.walk));
            }
        }
        let kinds = steps.iter().map(Op::kind);
        let kinds: Vec<_> = kinds.map(|kind| format!("{kind:?}")).collect();
        Asked::Steps(kinds.join(" "))
    }

    fn name(&self, generation: PeerGeneration) -> String {
        let peers = [Peer::Listener, APP.peer(), OTHER.peer(), Peer::Outpost(OWN)];
        let peer = peers
            .into_iter()
            .find(|peer| self.reducer.serving(*peer) == Some(generation));
        match peer {
            Some(Peer::Outpost(run)) => run.pid.0.to_string(),
            Some(peer) => format!("{peer:?}"),
            None if self.pooled.contains(&generation) => "unassigned".to_owned(),
            None => "gone".to_owned(),
        }
    }

    /// What Core's shell does of an effect on a child: its pipe closed, the
    /// child exits, unless it lingers; a program opened is opened, unless it
    /// is to be found gone.
    fn child(&mut self, effect: Effect) -> String {
        match effect {
            Effect::ClosePipe(open) => {
                let peer = open.close();
                if !self.lingering.contains(&peer) {
                    let closed = ChildEnd::Deliberate(ReaderEnd::PipeClosed);
                    self.shell.push_back(Input::Exited(peer, closed));
                }
                format!("close {}", self.name(peer))
            }
            Effect::Launch(ticket, kind) => {
                let generation = ticket.generation();
                let own = self.reducer.serving(Peer::Outpost(OWN)) == Some(generation);
                let pooled = self.reducer.pooled(generation);
                if pooled {
                    self.pooled.insert(generation);
                }
                if own || (pooled && !self.hold_pool) {
                    self.shell
                        .push_back(Input::Launched(ticket.launched(stray), CHILD));
                } else {
                    self.launches.insert(generation, ticket);
                }
                format!("launch {kind:?}")
            }
            Effect::Open(generation, run) => {
                let opened = if self.unopenable.contains(&run.pid.0) {
                    Input::Unopened(generation, crate::Unopened::Gone)
                } else {
                    Input::Opened(generation, run, Integrity::Level(INTEGRITY))
                };
                self.shell.push_back(opened);
                format!("open {}", run.pid.0)
            }
            Effect::EndChild(peer) => format!("end {}", self.name(peer)),
            effect @ (Effect::Send(..)
            | Effect::Watch(_)
            | Effect::Say(..)
            | Effect::Profiles(_)
            | Effect::StopAllSpeech
            | Effect::DropStaleSpeech(_)
            | Effect::SendKeys(_)
            | Effect::Press(_)
            | Effect::Check(_)
            | Effect::Work(..)
            | Effect::AbandonWork(_)
            | Effect::Ready
            | Effect::OutpostEnded(..)
            | Effect::Answer(_)
            | Effect::AnswerAfterSpeech(_)
            | Effect::ShowMenu
            | Effect::Exit(_)
            | Effect::Log(..)) => panic!("{effect:?} is no effect on a child"),
        }
    }

    /// Queues a probe that runs `script`.
    #[track_caller]
    fn probe<F: Future<Output = Result<(), GaveUp>> + 'static>(
        &mut self,
        script: impl FnOnce(Cx) -> F + Send + 'static,
    ) -> Did {
        self.step(Input::Probe(Job::new("probe", script)))
    }

    /// Runs a probe that only changes Core's records.
    #[track_caller]
    fn change(&mut self, change: impl FnOnce(&mut Core) + Send + 'static) -> Did {
        self.does(move |cx| cx.change(change))
    }

    /// Runs a probe that only reads Core's records, and does nothing else.
    #[track_caller]
    fn read<T: Send + 'static>(&mut self, read: impl FnOnce(&mut Core) -> T + Send + 'static) -> T {
        let (made, result) = channel();
        let did = self.does(move |cx| {
            cx.change(move |core| {
                let _ = made.send(read(core));
            });
        });
        did.nothing();
        result.try_recv().expect("the read was made")
    }

    /// Runs a probe that never waits.
    #[track_caller]
    fn does(&mut self, script: impl FnOnce(&mut Cx) + Send + 'static) -> Did {
        self.doing(script);
        self.done()
    }

    /// Runs a probe that never waits, as part of the step under way.
    fn doing<T: Send + 'static>(
        &mut self,
        script: impl FnOnce(&mut Cx) -> T + Send + 'static,
    ) -> T {
        let (made, result) = channel();
        self.run(Input::Probe(Job::new("probe", move |mut cx| async move {
            let _ = made.send(script(&mut cx));
            Ok(())
        })));
        result.try_recv().expect("the queue is free")
    }

    /// The listener tells the event of `kind` on the element it keeps as
    /// `token`.
    #[track_caller]
    fn tell(&mut self, kind: EventKind, token: u64) -> Did {
        self.heard(fixtures::tell(kind, token))
    }

    /// The shell answers the acceptance work last begun with the facts of
    /// `windows`, each found.
    #[track_caller]
    fn accepts(&mut self, windows: impl IntoIterator<Item = Box<WindowFacts>>) -> Did {
        let work = self.work.expect("a work was begun");
        let reads = windows.into_iter().map(|facts| {
            let handle = facts.window.handle;
            let program = ProcessKey::Run(fixtures::RUN);
            (handle, crate::WindowRead::Found { facts, program })
        });
        let done = crate::WorkDone::Acceptance(reads.collect());
        self.step(Input::worked(work, Some(done)))
    }

    /// What `did` did, and then what the pump its step asked for did once
    /// its delay passed: a job a result, a time or another job queued waits
    /// for that pump (`queueHandler.py`'s `queueFunction` asks for a delayed
    /// pump).
    #[track_caller]
    fn pumped(&mut self, did: Did) -> Did {
        did.and(self.pass(PUMP_MAX_DELAY))
    }

    /// The listener tells an event of `kind`, which is no focus, about
    /// element `token`: it waits for the pump's delay, and this is what the
    /// pump then did.
    #[track_caller]
    fn tell_pumped(&mut self, kind: EventKind, token: u64) -> Did {
        self.tell(kind, token).nothing();
        self.pass(PUMP_MAX_DELAY)
    }

    /// The listener tells `tell`, which is no focus: it waits for the
    /// pump's delay, and this is what the pump then did.
    #[track_caller]
    fn heard_pumped(&mut self, tell: ListenerTell) -> Did {
        self.heard(tell).nothing();
        self.pass(PUMP_MAX_DELAY)
    }

    /// The listener tells `tell`.
    #[track_caller]
    fn heard(&mut self, tell: ListenerTell) -> Did {
        self.tells(FromListener::Event(Box::new(tell)))
    }

    /// The listener writes `message`.
    #[track_caller]
    fn tells(&mut self, message: FromListener) -> Did {
        self.send(self.generation(Peer::Listener), message)
    }

    /// `app`'s outpost tells `tell`, an event of its follow `follow`: it
    /// waits for the pump's delay, and this is what the pump then did.
    #[track_caller]
    fn followed_pumped(
        &mut self,
        app: AppOutpost,
        follow: RequestNumber,
        tell: OutpostTell,
    ) -> Did {
        self.followed(app, follow, tell).nothing();
        self.pass(PUMP_MAX_DELAY)
    }

    /// `app`'s outpost tells `tell`, an event of its follow `follow`.
    #[track_caller]
    fn followed(&mut self, app: AppOutpost, follow: RequestNumber, tell: OutpostTell) -> Did {
        let followed = app.follow_event(&self.reducer, follow, tell);
        let (from, event) = followed.expect("it is served");
        self.send(from, event)
    }

    /// The user goes to the first of `windows`, which the others own, nearest
    /// first.
    fn goes_to(&mut self, windows: &[u64]) {
        let root_owner = fixtures::window(windows[windows.len() - 1]).handle;
        let thread = fixtures::window(windows[0]).thread;
        self.front = Some(InUse::new(root_owner, thread));
    }

    /// The last request sent to `peer`.
    fn last(&self, peer: impl Into<Peer>) -> RequestNumber {
        let generation = self.reducer.serving(peer.into());
        let mut asked = self.asked.iter().rev();
        let last = asked.find(|(to, _)| Some(*to) == generation);
        last.expect("a request was sent").1
    }

    /// `from` sends `said`, as its side of the protocol allows.
    #[track_caller]
    fn send(&mut self, from: PeerGeneration, said: impl Into<Said>) -> Did {
        self.sending(from, said.into());
        self.done()
    }

    /// `from` sends `said`, as part of the step under way: of a request
    /// still open unless the test said it is late ([`Self::late`]).
    #[track_caller]
    fn sending(&mut self, from: PeerGeneration, said: Said) {
        let side = self.peers.entry(from).or_default();
        let late = std::mem::take(&mut self.late);
        let (open, input) = match said {
            Said::Listener(mut message) => {
                let of = Of::listener(&message);
                (side.send(&mut message, of), Input::Listener(from, message))
            }
            Said::Outpost(mut message) => {
                let of = Of::outpost(&message);
                (side.send(&mut message, of), Input::Outpost(from, message))
            }
        };
        assert_eq!(
            open, !late,
            "a message of a request open only when the test does not call it late"
        );
        self.run(input);
    }

    /// The next message a peer sends answers or follows a request that has
    /// ended, as one crossing Core's cancel does.
    fn late(&mut self) -> &mut Self {
        self.late = true;
        self
    }

    /// The decisions logged since this was last asked, every one but a
    /// list's run, each as a line ([`decision`]).
    fn decided(&mut self) -> Vec<String> {
        let decisions = std::mem::take(&mut self.decisions);
        decisions.iter().map(decision).collect()
    }

    /// The outposts Core said ended since this was last asked, each as a
    /// line ([`outpost_ended`]).
    fn ended(&mut self) -> Vec<String> {
        let ended = std::mem::take(&mut self.outposts_ended);
        ended.iter().map(outpost_ended).collect()
    }

    /// The generation that serves `peer`.
    fn generation(&self, peer: impl Into<Peer>) -> PeerGeneration {
        self.reducer.serving(peer.into()).expect("it is served")
    }

    /// `peer` answers the request last sent to it.
    #[track_caller]
    fn answer(&mut self, peer: impl Into<Peer>, reply: impl Into<Reply>) -> Did {
        self.answering(peer.into(), reply.into());
        self.done()
    }

    /// `peer` answers the request `number`, whichever peer it was sent to
    /// and whether or not it has ended.
    #[track_caller]
    fn answers(
        &mut self,
        peer: impl Into<Peer>,
        number: RequestNumber,
        reply: impl Into<Reply>,
    ) -> Did {
        let from = self.generation(peer);
        let said = self::reply(from, self, number, reply.into());
        self.send(from, said)
    }

    /// `peer` answers the request last sent to it, as part of the step
    /// under way.
    #[track_caller]
    fn answering(&mut self, peer: Peer, reply: Reply) {
        let number = self.last(peer);
        let from = self.generation(peer);
        let said = self::reply(from, self, number, reply);
        self.sending(from, said);
    }

    /// Has Core's shell run `app`'s outpost, ready at once: opened, launched
    /// and assigned its program, or given an outpost of the pool, which is
    /// replaced.
    #[track_caller]
    fn up(&mut self, app: AppOutpost) {
        self.doing(move |cx| cx.serve(app.peer()));
        let generation = self.generation(app);
        let pid = app.run().pid.0;
        if self.pooled.contains(&generation) {
            let taken = [
                format!("open {pid}"),
                format!("assign {pid}"),
                "launch Outpost".to_owned(),
            ];
            assert_eq!(self.done(), taken);
            return;
        }
        let launched = self.launched(generation);
        self.run(launched);
        let did_start = [
            format!("open {pid}"),
            "launch Outpost".to_owned(),
            format!("assign {pid}"),
        ];
        assert_eq!(self.done(), did_start);
    }

    /// Has a job ask for `app`'s outpost, as a request about its program
    /// would.
    #[track_caller]
    fn serve(&mut self, app: AppOutpost) -> Did {
        self.does(move |cx| cx.serve(app.peer()))
    }

    /// Core's shell says `peer`'s process runs, and it answers its first
    /// `Ping` at once.
    #[track_caller]
    fn ready(&mut self, peer: impl Into<Peer>) -> Did {
        let launched = self.launched(self.generation(peer));
        self.step(launched)
    }

    /// Core's shell says the child `generation`, whose launch it holds,
    /// runs.
    #[track_caller]
    fn launched(&mut self, generation: PeerGeneration) -> Input {
        let ticket = self.launches.remove(&generation);
        Input::Launched(ticket.expect("its launch is held").launched(stray), CHILD)
    }

    /// Core's shell says the launch of `generation`, which it holds,
    /// failed.
    #[track_caller]
    fn launch_failed(&mut self, generation: PeerGeneration) -> Did {
        let ticket = self.launches.remove(&generation);
        self.step(Input::LaunchFailed(ticket.expect("its launch is held")))
    }

    /// Brings the listener, launched at the start, up and ready at once: it
    /// is asked the `Barrier` that follows its desktop registration, which
    /// only a listener that does not answer it by itself shows.
    #[track_caller]
    fn listening(&mut self) {
        self.listening_asking([]);
    }

    /// The same, with `after` done in the same step.
    #[track_caller]
    fn listening_asking<const N: usize>(&mut self, after: [&str; N]) {
        self.doing(|cx| cx.serve(Peer::Listener));
        let generation = self.generation(Peer::Listener);
        let launched = self.launched(generation);
        self.run(launched);
        let did = self.done();
        let registration = self
            .deaf
            .contains(&generation)
            .then(|| "ask Listener Barrier".to_owned());
        let expected: Vec<String> = registration
            .into_iter()
            .chain(after.map(str::to_owned))
            .collect();
        assert_eq!(did, expected);
    }

    /// The ids `peer` keeps, as of a message sent to it now.
    #[track_caller]
    fn kept(&mut self, peer: impl Into<Peer>) -> Vec<Id> {
        let peer = peer.into();
        let to = self.generation(peer);
        self.silent.insert(to);
        self.passing(SILENT_FOR);
        self.answering(peer, vitals(false, 0));
        self.asked.pop();
        self.silent.remove(&to);
        let did = self.done();
        assert_eq!(did, [format!("ask {} Ping", self.name(to))]);
        self.keeps(peer)
    }

    /// The ids `peer` keeps, as of the last message sent to it.
    fn keeps(&self, peer: impl Into<Peer>) -> Vec<Id> {
        let kept = &self.peers[&self.generation(peer)].kept;
        kept.keys().copied().collect()
    }

    /// What woke the probe's record, since this was last asked.
    #[track_caller]
    fn woke(&mut self) -> Vec<crate::probe::Woke> {
        self.read(|core| core.features.probe.take_woke())
    }

    /// Commits a focus on node 9 of the application, in window 1, found and
    /// watched, through the fixture writer: the focus a caret key acts on.
    /// The tests of the jobs that run after a focus start from it, so that
    /// what they assert does not depend on the focus job's reads and speech;
    /// the tests of the focus job drive it with [`first`] and [`gains`].
    fn focus_app(&mut self) {
        let asked = self.probe(|mut cx| async move {
            let read =
                step::Read::<Nothing>::of(focus_subject::<verbatim_protocol::peer::NodeRef>());
            let found = cx.ask(&at(APP, 1), read.with_node()).await?;
            let Found { node, window, .. } = found;
            cx.watch(&node, FollowGroup::Base, probe::watched)
                .keep(move |core, watch| core.commit_focus_fixture(Some((node, watch)), window));
            Ok(())
        });
        assert_eq!(asked, ["ask 40 Read"]);
        assert_eq!(self.answer(APP, node_found(9)), ["ask 40 Follow"]);
    }

    /// Whether no job runs or waits.
    fn idle(&self) -> bool {
        let dump = self.reducer.dump();
        dump.front().is_none() && dump.waiting() == 0 && dump.paused().is_empty()
    }
}

impl Drop for Rig {
    /// The test's end: every decision and outpost ending was read, and
    /// every defect expected came.
    #[expect(
        clippy::disallowed_methods,
        reason = "a test that already failed is not failed again: a second panic would abort every test"
    )]
    fn drop(&mut self) {
        if std::thread::panicking() {
            return;
        }
        let decisions: Vec<_> = self.decisions.iter().map(decision).collect();
        let ended: Vec<_> = self.outposts_ended.iter().map(outpost_ended).collect();
        let unread = (decisions, ended, &self.defects);
        assert!(
            unread.0.is_empty() && unread.1.is_empty() && unread.2.is_empty(),
            "decisions, outpost endings and expected defects no test read: {unread:#?}"
        );
    }
}

/// The effects of a step of the [`Rig`], each as a line, in order, which a
/// test asserts (`books/dev/src/reference/testing.md`, "Reducer tests
/// assert every effect an input produces"). A step dropped with effects no
/// assertion read is noted in the rig's [`Ledger`], which fails the test
/// at the rig's end.
#[must_use = "a step's effects are asserted"]
struct Did {
    lines: Vec<String>,
    asserted: Cell<bool>,
    /// The test's line that made the step.
    at: &'static Location<'static>,
    unasserted: Rc<RefCell<Vec<String>>>,
}

impl Did {
    /// Asserts the step did nothing.
    #[track_caller]
    fn nothing(self) {
        assert_eq!(self, [""; 0]);
    }

    /// This step's effects followed by `then`'s, to be asserted together.
    fn and(self, then: Did) -> Did {
        self.asserted.set(true);
        then.asserted.set(true);
        let mut lines = self.lines.clone();
        lines.extend_from_slice(&then.lines);
        drop(then);
        Did {
            lines,
            asserted: Cell::new(false),
            at: self.at,
            unasserted: Rc::clone(&self.unasserted),
        }
    }

    /// Adds `then`'s effects after this step's, to be asserted together.
    fn push(&mut self, then: Did) {
        then.asserted.set(true);
        self.lines.extend_from_slice(&then.lines);
        drop(then);
    }

    /// Whether the step did exactly `expected`; it counts as asserted.
    fn is(&self, expected: &[&str]) -> bool {
        self.asserted.set(true);
        self.lines
            .iter()
            .map(String::as_str)
            .eq(expected.iter().copied())
    }
}

thread_local! {
    /// How many launched children's open pipes were dropped undischarged on
    /// this thread ([`stray`]).
    static STRAYED: Cell<u64> = const { Cell::new(0) };
}

/// The rig's [`crate::Open`] drop hook: counts the drop, which the step
/// under way fails on ([`Rig::run`]). A test's end drops what Core holds, as
/// Core's process ends without closing its pipes, and is not checked.
fn stray(_: PeerGeneration) {
    // The count is modular by intent: only whether it moved is read.
    STRAYED.set(STRAYED.get().wrapping_add(1));
}

impl Drop for Did {
    fn drop(&mut self) {
        if self.asserted.get() {
            return;
        }
        if self.lines.is_empty() {
            return;
        }
        let line = format!("{}: {:?}", self.at, self.lines);
        self.unasserted.borrow_mut().push(line);
    }
}

impl fmt::Debug for Did {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.lines.fmt(f)
    }
}

impl<const N: usize> PartialEq<[&str; N]> for Did {
    fn eq(&self, expected: &[&str; N]) -> bool {
        self.is(expected)
    }
}

impl<const N: usize> PartialEq<[String; N]> for Did {
    fn eq(&self, expected: &[String; N]) -> bool {
        self.is(&expected.iter().map(String::as_str).collect::<Vec<_>>())
    }
}

impl PartialEq<Vec<String>> for Did {
    fn eq(&self, expected: &Vec<String>) -> bool {
        self.is(&expected.iter().map(String::as_str).collect::<Vec<_>>())
    }
}

impl PartialEq<[&str]> for Did {
    fn eq(&self, expected: &[&str]) -> bool {
        self.is(expected)
    }
}

impl PartialEq<&[&str]> for Did {
    fn eq(&self, expected: &&[&str]) -> bool {
        self.is(expected)
    }
}

impl PartialEq<Vec<&str>> for Did {
    fn eq(&self, expected: &Vec<&str>) -> bool {
        self.is(expected)
    }
}

/// The steps of a rig whose effects no assertion read, which fail the test
/// at the rig's end.
#[derive(Default)]
struct Ledger(Rc<RefCell<Vec<String>>>);

impl Drop for Ledger {
    #[expect(
        clippy::disallowed_methods,
        reason = "a test that already failed is not failed again: a second panic would abort every test"
    )]
    fn drop(&mut self) {
        let unasserted = self.0.borrow();
        assert!(
            std::thread::panicking() || unasserted.is_empty(),
            "steps whose effects no assertion read: {unasserted:#?}"
        );
    }
}

/// A request's number, as a line shows it.
fn number(number: RequestNumber) -> u64 {
    number.0.get()
}

/// A decision Core logged, as a line: a peer by its name, a job that gave
/// up by its name and whether it had waited, with no line of code.
fn decision(decision: &Decision) -> String {
    let generation = |generation: &PeerGeneration| number(generation.0);
    let peer_name = |peer: &Peer| match peer {
        Peer::Outpost(run) => run.pid.0.to_string(),
        Peer::Listener | Peer::UnassignedOutpost => format!("{peer:?}"),
    };
    match decision {
        Decision::Late(of) => format!("late {}", number(*of)),
        Decision::Malformed(by, why) => format!("malformed {} {why:?}", generation(by)),
        Decision::Untaken(of) => format!("untaken {}", number(*of)),
        Decision::Replaced(teller) => format!("replaced {teller:?}"),
        Decision::WatchEnded(of, end) => format!("watch {} ended {end:?}", number(*of)),
        Decision::Aborted(of) => format!("aborted {}", number(*of)),
        Decision::Left(of) => format!("left {}", number(*of)),
        Decision::GaveUp(job, waited, why) => {
            let waited = if waited.is_some() {
                " after waiting"
            } else {
                ""
            };
            format!("gave up {job}{waited}: {why:?}")
        }
        Decision::NotFocused(kept) => format!("not focused {kept:?}"),
        Decision::Ended(peer, by) => format!("ended {} {}", peer_name(peer), generation(by)),
        Decision::NotOpened(peer, by, why) => {
            format!("not opened {} {} {why:?}", peer_name(peer), generation(by))
        }
        Decision::Exited(by, end) => format!("exited {} {end:?}", generation(by)),
        Decision::ManyHeld(by, count) => format!("many held {} {count}", generation(by)),
        Decision::Unusable(property) => format!("unusable {property:?}"),
        Decision::Refused(why) => format!("refused {why:?}"),
        Decision::NoObject(why) => format!("no object {why:?}"),
        Decision::NoForeground(why) => format!("no foreground {why:?}"),
        Decision::Dropped(why) => format!("dropped {why:?}"),
        Decision::Capped => "capped".to_owned(),
        Decision::Repeat => "repeat".to_owned(),
        Decision::Skipped => "skipped".to_owned(),
        Decision::Faked => "faked".to_owned(),
        Decision::NoDialogText(why) => format!("no dialog text {why:?}"),
        Decision::Entry { .. }
        | Decision::Runs { .. }
        | Decision::Unmade { .. }
        | Decision::Refocused(_)
        | Decision::Defect(_) => panic!("{decision:?} is a list's run or a defect"),
    }
}

/// An outpost Core said ended, as a line: its program's process and why.
fn outpost_ended((run, end): &(ProcessRun, ChildEnd)) -> String {
    format!("{} {end:?}", run.pid.0)
}

/// Decisions a test expects, as [`Rig::decided`] gives them.
fn lines(decisions: &[Decision]) -> Vec<String> {
    decisions.iter().map(decision).collect()
}

/// The stack told to speech, as a line.
fn profiles(stack: &Stack) -> String {
    let names = stack.names().iter().map(ProfileName::as_str);
    format!("profiles {}", names.collect::<Vec<_>>().join(" "))
}

/// This file, where the rig's jobs, such as [`ask`], wait.
const RIG_FILE: &str = file!();

/// The longest time shorter than `time`.
fn just_under(time: Duration) -> Duration {
    time.saturating_sub(Duration::from_micros(1))
}

/// Dropping stale speech, as a line.
fn dropped_stale(utterances: &[UtteranceId]) -> String {
    let ids = utterances.iter().map(|it| it.0.to_string());
    format!("drop stale {}", ids.collect::<Vec<_>>().join(" "))
}

fn text(speech: &Speech) -> String {
    let pieces = speech.segments().iter().filter_map(|segment| {
        let piece = match &segment.content {
            // Text is said as written, joined to the text beside it.
            SegmentContent::Text(text) => return Some((true, text.clone())),
            SegmentContent::Label(text)
            | SegmentContent::Value(text)
            | SegmentContent::Description(text)
            | SegmentContent::Shortcut(text)
            | SegmentContent::SpelledCapital(text)
            | SegmentContent::Character(text)
            | SegmentContent::CharacterDescription(text) => text.clone(),
            SegmentContent::Phrase(phrase) => format!("{phrase:?}"),
            SegmentContent::Message(message) => format!("{message:?}"),
            SegmentContent::Role(role) => format!("{role:?}"),
            SegmentContent::State(state) => format!("{state:?}"),
            SegmentContent::NegatedState(state) => format!("not {state:?}"),
            SegmentContent::Position { position, set_size } => match set_size {
                Some(size) => format!("{position} of {size}"),
                None => format!("{position}"),
            },
            SegmentContent::Level(level) => format!("level {level}"),
            SegmentContent::Row(row) => format!("row {row}"),
            SegmentContent::Column(column) => format!("column {column}"),
            SegmentContent::Mark(_) | SegmentContent::Format(_) => return None,
        };
        Some((false, piece))
    });
    // Each part of the speech but text is a word of its own.
    let mut said = String::new();
    let mut last_text = true;
    for (is_text, piece) in pieces.filter(|(_, piece)| !piece.is_empty()) {
        if !(said.is_empty() || is_text && last_text) {
            said.push(' ');
        }
        said.push_str(&piece);
        last_text = is_text;
    }
    said
}

/// Window `handle` of `app`'s application.
fn at(app: AppOutpost, handle: u64) -> NodeWindow {
    let run = app.run();
    NodeWindow {
        process: ServedBy::Process(ProcessKey::Run(run)),
        program: ProgramOf::Owner(fixtures::program(run)),
        ..fixtures::window(handle)
    }
}

/// Watches `node`, of window 1, and commits it as the focus through the
/// fixture writer, as the focus job would.
fn commit(cx: &mut Cx, node: NodeRef) {
    cx.watch(&node, FollowGroup::Base, probe::watched)
        .keep(move |core, watch| {
            core.commit_focus_fixture(Some((node, watch)), fixtures::window(1));
        });
}

/// A batch of one step.
fn plan() -> (Plan, verbatim_protocol::peer::Handle<Activate>) {
    let mut plan = Plan::new();
    let activate = plan.add(Activate {
        subject: focus_subject(),
    });
    (plan, activate)
}

/// What a scripted child writes, of its pair's.
#[derive(Debug)]
enum Said {
    /// The listener's.
    Listener(FromListener),
    /// An outpost's.
    Outpost(FromOutpost),
}

impl From<FromListener> for Said {
    fn from(message: FromListener) -> Self {
        Self::Listener(message)
    }
}

impl From<FromOutpost> for Said {
    fn from(message: FromOutpost) -> Self {
        Self::Outpost(message)
    }
}

/// What a scripted child answers a request with, of whichever pair.
#[derive(Debug)]
enum Reply {
    /// The steps' outcome, or the ending of any request.
    Steps(Outcome<Results>),
    /// How it is.
    Pong(Vitals),
    /// It is idle.
    Idle,
}

impl From<Outcome<Results>> for Reply {
    fn from(outcome: Outcome<Results>) -> Self {
        Self::Steps(outcome)
    }
}

/// `reply` to the request `number`, as the child `from` writes it: the
/// listener, if it is the rig's listener, or else an outpost.
fn reply(from: PeerGeneration, rig: &Rig, number: RequestNumber, reply: Reply) -> Said {
    let listener = rig.reducer.serving(Peer::Listener) == Some(from);
    match (listener, reply) {
        (true, Reply::Steps(outcome)) => {
            let outcome = fixtures::answered_as_read(outcome);
            fixtures::listener(fixtures::ended(number, outcome)).into()
        }
        (false, Reply::Steps(outcome)) => {
            let outcome = fixtures::answered_as_read(outcome);
            fixtures::outpost(fixtures::ended(number, outcome)).into()
        }
        (true, Reply::Pong(vitals)) => {
            listened(number, Outcome::Result(ListenerResult::Pong(vitals)))
        }
        (false, Reply::Pong(vitals)) => {
            let outcome = Outcome::Result(OutpostResult::Pong(vitals));
            FromOutpost::Answer(Answer {
                number,
                outcome,
                spent: Spent::NoWorker,
            })
            .into()
        }
        (true, Reply::Idle) => listened(number, Outcome::Result(ListenerResult::Idle)),
        (false, Reply::Idle) => {
            let outcome = Outcome::Result(OutpostResult::Idle);
            FromOutpost::Answer(Answer {
                number,
                outcome,
                spent: Spent::NoWorker,
            })
            .into()
        }
    }
}

/// The listener's answer `outcome` to the request `number`.
fn listened(number: RequestNumber, outcome: Outcome<ListenerResult>) -> Said {
    FromListener::Answer(Answer {
        number,
        outcome,
        spent: Spent::NoWorker,
    })
    .into()
}

/// What a listener's ask names.
fn listener_names(ask: &mut ListenerAsk) -> &mut dyn NamesIds {
    match ask {
        ListenerAsk::Steps(batch) => batch,
        // Nothing, a value of no size, which leaks nothing.
        ListenerAsk::Ping | ListenerAsk::Barrier => Box::leak(Box::new(())),
    }
}

/// What an outpost's ask names.
fn outpost_names(ask: &mut OutpostAsk) -> &mut dyn NamesIds {
    match ask {
        OutpostAsk::Steps(batch) => batch,
        OutpostAsk::Follow(follow) => follow,
        OutpostAsk::Ping | OutpostAsk::Barrier => Box::leak(Box::new(())),
    }
}

/// What Core asked, as the rig shows it.
#[derive(Debug)]
enum Asked {
    /// Steps, by their kinds.
    Steps(String),
    /// A follow.
    Follow,
    /// How the child is.
    Ping,
    /// A listener's first `Barrier`, which follows its desktop
    /// registration.
    Registration,
    /// Whether it is idle: a line, which the test answers in its turn
    /// behind what it has that reader say first, as a reader's pipe orders
    /// them.
    Barrier,
}

impl fmt::Display for Asked {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Steps(kinds) => formatter.write_str(kinds),
            Self::Follow => formatter.write_str("Follow"),
            Self::Ping => formatter.write_str("Ping"),
            Self::Registration | Self::Barrier => formatter.write_str("Barrier"),
        }
    }
}
/// A failed call's failure, as a reader answers a timed-out call.
const TIMED_OUT: verbatim_protocol::peer::Failure =
    verbatim_protocol::peer::Failure::Call(verbatim_protocol::peer::AppFailure::TimedOut);

/// A reader's answer of `steps`, in order.
fn answered(steps: impl IntoIterator<Item = StepOutcome>) -> Outcome<Results> {
    let steps = steps.into_iter().collect();
    Outcome::Result(Results { steps })
}

/// A walk's answer: `ancestors`, nearest first, ending at `end`, with no
/// window probed on the way. A focus's line is walked with [`EnteredRead`],
/// so an ancestor given as a reader answers [`ControlRead`] is answered with
/// that set's values ([`entered`]).
fn walk(ancestors: Vec<NodeRead>, end: WalkEnd) -> Done {
    let probes = Vec::new();
    Done::Ancestors(Ancestry {
        ancestors: ancestors.into_iter().map(entered).collect(),
        end,
        probes,
    })
}

/// `read`, when it answers [`ControlRead`], as the reader answers
/// [`EnteredRead`] of the same control: its values of that set, a list's
/// shortcut none since no test's ancestor is a list with one. A value the
/// smaller set does not read must be none, so that no test gives an
/// ancestor a fact its read no longer reads.
pub(super) fn entered(mut read: NodeRead) -> NodeRead {
    let set = ControlRead::PROPERTIES.len();
    let ids: Vec<_> = read.values.0.iter().map(|answer| answer.id).collect();
    if ids.get(..set) != Some(ControlRead::PROPERTIES) {
        return read;
    }
    let mut given = std::mem::take(&mut read.values.0);
    let identity = given.split_off(set);
    let dropped = given
        .iter()
        .filter(|answer| !EnteredRead::PROPERTIES.contains(&answer.id));
    let valued: Vec<_> = dropped.filter(|answer| answer.value != Ok(None)).collect();
    assert_eq!(
        valued,
        Vec::<&PropertyRead>::new(),
        "a value the line's read does not read"
    );
    given.retain(|answer| EnteredRead::PROPERTIES.contains(&answer.id));
    read.values = answers::<EnteredRead>(given);
    read.values.0.extend(identity);
    read
}

/// What a reader answers a read of the set `S` with: each of `given`, and
/// no value for every other property of the set, in the set's order, so
/// that a test's read is always one the set parses.
fn answers<S: PropertySet>(given: impl IntoIterator<Item = PropertyRead>) -> PropertyReads {
    let mut given: Vec<_> = given.into_iter().collect();
    let values = S::PROPERTIES.iter().map(|id| {
        let place = given.iter().position(|answer| answer.id == *id);
        place.map_or(
            PropertyRead {
                id: *id,
                value: Ok(None),
            },
            |place| given.remove(place),
        )
    });
    let values = PropertyReads(values.collect());
    assert_eq!(given, [], "values the set does not read");
    values
}

/// A property's answer with a value.
fn has(id: PropertyId, value: PropertyValue) -> PropertyRead {
    let value = Some(value);
    PropertyRead {
        id,
        value: Ok(value),
    }
}

/// The application's control `number`, named after it, as a reader answers
/// its read of [`ControlRead`]: with `given`, and no value for the rest.
fn control_of(number: u64, given: impl IntoIterator<Item = PropertyRead>) -> PropertyReads {
    let name = has(PropertyId::Name, PropertyValue::Text(format!("c{number}")));
    answers::<ControlRead>(std::iter::once(name).chain(given))
}

/// The same in window `window`, with the runtime id `[42, number]` and no
/// other value.
fn control(number: u64, window: u64) -> NodeRead {
    identified(number, window, control_of(number, []))
}

/// `read` as of the MSAA object `ids`: an MSAA node with its address,
/// holding the child the event named. Its runtime id, which a reader does
/// not ask of an MSAA object, is dropped as it is answered
/// ([`fixtures::answered_as_read`]).
fn addressed(mut read: NodeRead, ids: MsaaIds) -> NodeRead {
    read.node = NodeRef::Msaa(MsaaNodeRef::Plain(PlainMsaaNodeRef::sent(
        read.node.id(),
        Some(read.window.clone()),
    )));
    let held = HeldIds {
        event: Some(ids),
        held_child: ids.child,
    };
    read.values.0.push(PropertyRead {
        id: PropertyId::MsaaAddress,
        value: Ok(Some(PropertyValue::MsaaAddress(held))),
    });
    read
}

/// The read of control `number`, its `values` then its identity.
fn identified(number: u64, window: u64, values: PropertyReads) -> NodeRead {
    let mut read = fixtures::node_read(number, window, values);
    let runtime_id = RuntimeId(vec![42, runtime(number)]);
    for answer in &mut read.values.0 {
        if answer.id == PropertyId::RuntimeId {
            answer.value = Ok(Some(PropertyValue::RuntimeId(runtime_id.clone())));
        }
    }
    read
}

/// The second part of control `number`'s runtime id.
fn runtime(number: u64) -> i32 {
    i32::try_from(number).expect("a small number")
}

/// Control `number` in window `window` as a tell names it: by its token and
/// the runtime id `[42, number]`.
fn element(number: u64, window: u64) -> Told {
    Told::Element {
        token: fixtures::sent(number, window),
        runtime_id: fixtures::element_key(&[42, runtime(number)]),
    }
}

/// The listener's probe of window `window`'s provider, which answered
/// `answer`, begun at `began_us`.
fn probe(window: u64, answer: ProviderAnswer, began_us: u64) -> Probe {
    Probe {
        window: WindowHandle(window),
        thread: verbatim_model::ThreadId::new(41).unwrap(),
        answer,
        began_us,
    }
}

/// What the listener checked of a tell: only its probe of the window's
/// provider, when it made one.
fn checked(probe: Option<Probe>) -> Checked {
    Checked {
        worked: fixtures::worked(0, 0, 0),
        probe,
        keyboard_focus: None,
        kept: std::iter::empty().collect(),
    }
}

/// The tell of a UI Automation focus on control `number` of the application,
/// in window `window`, with what the listener `checked`.
fn focus_tell(number: u64, window: u64, checked: Option<Checked>) -> ListenerTell {
    ListenerTell::UiaFocus(focus_of(number, window, checked))
}

/// An outpost's tell, on a follow, of a UI Automation change of the
/// property NVDA names as an event of `kind`, on the element kept as token
/// `token`: a name change to control 1's own name, "c1", so a focus line it
/// updates keeps its name, or a value, state or description change to
/// none.
fn follow_change(kind: EventKind, token: u64) -> OutpostTell {
    let (property, _) = CHANGES
        .into_iter()
        .find(|(_, named)| *named == kind)
        .expect("a property's change");
    let value = (property == PropertyId::Name).then(|| PropertyValue::Text("c1".to_owned()));
    fixtures::followed(fixtures::changed(property, Ok(value)), token)
}

/// The properties whose changes NVDA names as its own events.
const CHANGES: [(PropertyId, EventKind); 4] = [
    (PropertyId::Name, EventKind::NameChange),
    (PropertyId::Value, EventKind::ValueChange),
    (PropertyId::States, EventKind::StateChange),
    (PropertyId::Description, EventKind::DescriptionChange),
];

/// The event NVDA names a watch's item as, by [`CHANGES`].
fn change_named(item: &crate::probe::Watched) -> EventKind {
    use crate::machinery::event::Said;
    use verbatim_protocol::peer::UiaEvent;
    let Said::Uia(UiaEvent::PropertyChanged(change)) = item.said() else {
        return item.kind();
    };
    let id = change.property().id();
    CHANGES
        .into_iter()
        .find(|(property, _)| *property == id)
        .map_or_else(|| item.kind(), |(_, named)| named)
}

/// [`focus_tell`]'s focus.
fn focus_of(number: u64, window: u64, checked: Option<Checked>) -> UiaFocusTell {
    UiaFocusTell {
        element: element(number, window),
        checked: checked.unwrap_or_else(fixtures::checked),
        ..fixtures::focus(number)
    }
}

/// The listener tells of a focus on control `number` in window `window`.
#[track_caller]
fn focuses(rig: &mut Rig, number: u64, window: u64) -> Did {
    let tell = focus_tell(number, window, None);
    rig.heard(tell)
}

/// The listener answers the focus job's read: the element `number` and the
/// ancestors walked, nearest first, to `end`.
#[track_caller]
fn hears(rig: &mut Rig, number: u64, window: u64, ancestors: &[u64], end: WalkEnd) -> Did {
    let ancestors = ancestors.iter().map(|each| control(*each, window));
    let ancestry = walk(ancestors.collect(), end);
    let steps = vec![
        StepOutcome::Done(Done::Read(control(number, window))),
        StepOutcome::Done(ancestry),
    ];
    rig.answer(Peer::Listener, answered(steps))
}

/// The application answers the find: its focused element is control `number`,
/// its node numbered 100 more.
#[track_caller]
fn finds(rig: &mut Rig, number: u64, window: u64) -> Did {
    let mut read = identified(number, window, PropertyReads::default());
    read.node = fixtures::node(number + 100, window);
    let steps = vec![StepOutcome::Done(Done::Read(read))];
    rig.answer(APP, answered(steps))
}

/// A focus on control `number` in window 1, its walk given `ancestors` up to
/// `end`, and the application reporting control `focused`: what Core did.
#[track_caller]
fn gains(rig: &mut Rig, number: u64, (ancestors, end): (&[u64], WalkEnd), focused: u64) -> Did {
    let mut did = focuses(rig, number, 1);
    did.push(hears(rig, number, 1, ancestors, end));
    did.push(finds(rig, focused, 1));
    did
}

/// A focus on control 1 in a window with ancestors 2 and 3, found.
fn first(rig: &mut Rig) {
    let did = gains(rig, 1, (&[2, 3], WalkEnd::Top), 1);
    assert_eq!(did, FOUND);
    reacted(rig);
}

/// What the probe's reactions saw, since this was last asked.
#[track_caller]
fn reacted(rig: &mut Rig) -> Vec<Focused> {
    rig.read(|core| core.features.probe.take_focused())
}

/// A first focus found: watched, the window in front read and speech cut
/// by the foreground steps, and the focus said.
const FOUND: [&str; 6] = [
    "ask Listener Read Ancestors",
    "ask 40 Read",
    "ask 40 Follow",
    "work FocusWindow(Foreground)",
    "stop all speech",
    "say c1",
];

/// A later focus that meets the line: its reads and watch, then the
/// utterances `dropped` as stale, about controls that left the line; then
/// the focus said, `said`, and the old watch dropped. No foreground steps
/// run, so nothing is cut.
fn joined(dropped: &[u64], said: &str) -> Vec<String> {
    let mut did: Vec<String> = JOINED[..3].iter().map(|line| (*line).to_owned()).collect();
    if !dropped.is_empty() {
        let ids: Vec<String> = dropped.iter().map(u64::to_string).collect();
        did.push(format!("drop stale {}", ids.join(" ")));
    }
    did.push(format!("say {said}"));
    did.push(JOINED[3].to_owned());
    did
}

/// The requests of a later focus that meets the line, with no speech.
const JOINED: [&str; 4] = [
    "ask Listener Read Ancestors",
    "ask 40 Read",
    "ask 40 Follow",
    "cancel 40 Withdrawn",
];
/// The read of node `number` in window 1, with no identity.
fn node_found(number: u64) -> Outcome<Results> {
    let read = fixtures::node_read(number, 1, PropertyReads::default());
    answered(vec![StepOutcome::Done(Done::Read(read))])
}

/// `read` as a plain window's, as the focus listener's plain worker
/// reads it: served by no program, in its node's window too.
fn plain(mut read: NodeRead) -> NodeRead {
    read.window.process = verbatim_protocol::peer::ServedBy::Plain;
    read.window.program = verbatim_protocol::peer::ProgramOf::Unreadable;
    let id = read.node.id();
    read.node = NodeRef::Window(WindowNodeRef::sent(id, Some(read.window.clone())));
    read
}

/// Its answer.
fn activated() -> Outcome<Results> {
    answered(vec![StepOutcome::Done(Done::Activate(None))])
}

/// The ids of a reader's objects `numbers`.
fn ids(numbers: &[u64]) -> Vec<Id> {
    let sent = numbers.iter().map(|number| fixtures::node(*number, 1));
    sent.map(|sent| sent.id()).collect()
}

/// A ping's answer.
fn vitals(stalled: bool, abandoned: u32) -> Reply {
    Reply::Pong(Vitals { stalled, abandoned })
}

/// Asks `app` about window `handle`, and says how that ended.
async fn ask(mut cx: Cx, app: AppOutpost, handle: u64) -> Result<(), GaveUp> {
    let (plan, activate) = plan();
    let said = match cx.ask(&at(app, handle), plan).await {
        Ok(mut got) => format!("{:?}", got.get(activate)),
        Err(why) => format!("{why:?}"),
    };
    cx.say(said);
    Ok(())
}

/// Has the application read where the caret of the focus is, which
/// [`Rig::focus_app`] committed.
async fn baseline(cx: &mut Cx) -> BaselineRef {
    let focus = cx
        .read(|core| core.focus().node())
        .expect("a focus is committed");
    let mut question = focus.plan();
    let caret = question
        .about_text(|subject| step::Caret {
            subject,
            char_offset: false,
        })
        .expect("the focus has a text");
    let mut found = cx.ask_focus(question).await.expect("answered");
    found.get(caret).expect("read").held
}

/// Its answer.
fn caret_read() -> Outcome<Results> {
    let caret = CaretAt {
        caret: fixtures::sent(1, 1),
        selection: None,
        held: fixtures::sent(2, 1),
        offsets: None,
        char_offset: None,
    };
    answered(vec![StepOutcome::Done(Done::Caret(caret))])
}

/// A read of the caret of `subject`.
const fn caret_step(subject: Subject<verbatim_protocol::peer::TextNodeRef>) -> step::Caret {
    step::Caret {
        subject,
        char_offset: false,
    }
}

/// Sends its key and asks one pass's read of the caret of the focus, and
/// says how that ended; `_from` is the read before the key.
async fn watch(cx: &mut Cx, _from: BaselineRef) {
    let said = match cx.send_caret_key() {
        Ok(()) => {
            let focus = cx
                .read(|core| core.focus().node())
                .expect("a focus is committed");
            let mut question = focus.plan();
            let caret = question
                .about_text(caret_step)
                .expect("the focus has a text");
            match cx.caret_pass(question).await {
                Ok(mut got) => format!("{:?}", got.get(caret).map(|_at| ())),
                Err(why) => format!("{why:?}"),
            }
        }
        Err(why) => format!("{why:?}"),
    };
    cx.say(said);
}

/// Reads where the caret is, and then watches it.
async fn watches(mut cx: Cx) -> Result<(), GaveUp> {
    let from = baseline(&mut cx).await;
    watch(&mut cx, from).await;
    Ok(())
}

/// A caret key that the hook holds for `script`.
#[track_caller]
fn caret_key<F: Future<Output = Result<(), GaveUp>> + 'static>(
    rig: &mut Rig,
    script: impl FnOnce(Cx) -> F + Send + 'static,
) -> Did {
    keys::press(rig, 1, Job::new("probe", script))
}

/// A press that no key is held for.
#[track_caller]
fn unheld(rig: &mut Rig, job: Job) -> Did {
    let press = Press::new(KeySeq::new(9), None, rig.now, KeySpeech::Untouched, false);
    rig.step(Input::Pressed(press, Resolved::Runs(job.into())))
}

/// A probe that only says `text`.
fn says(text: &'static str) -> Job {
    Job::new(text, move |mut cx: Cx| async move {
        cx.say(text);
        Ok(())
    })
}

/// The answer of the listener's first `Barrier`, once its desktop
/// registration is made.
const fn registered() -> Reply {
    Reply::Idle
}

/// Why each request a cancel names was cancelled.
fn reasons(cancel: &verbatim_protocol::peer::Cancel) -> String {
    let reasons = cancel.cancelled.iter().map(|(_, reason)| reason);
    let reasons: Vec<_> = reasons.map(|it| format!("{it:?}")).collect();
    reasons.join(" ")
}

/// The runs a listener is to watch, as a test names them.
fn watched(runs: &NonEmpty<ProcessRun>) -> String {
    let runs = runs.iter();
    let runs = runs.map(|run| format!("{} created {}", run.pid.0, run.created));
    runs.collect::<Vec<_>>().join(", ")
}

/// The rig's own check: a step whose effects no assertion read fails the
/// test when the rig ends.
#[test]
#[should_panic(expected = "steps whose effects no assertion read")]
fn a_step_whose_effects_went_unasserted_fails_at_the_rigs_end() {
    let mut rig = Rig::with(&[APP]);
    drop(rig.probe(|cx| ask(cx, APP, 1)));
}

/// The rig's own check: a decision no assertion read fails the test when
/// the rig ends.
#[test]
#[should_panic(expected = "decisions, outpost endings and expected defects no test read")]
fn a_decision_no_test_read_fails_at_the_rigs_end() {
    let mut rig = Rig::listening_with(&[]);
    let listener = rig.generation(Peer::Listener);
    assert_eq!(rig.step(Input::PipeEnded(listener)), ["close gone"]);
    assert_eq!(rig.ended(), [""; 0]);
}

/// And an outpost's ending no assertion read.
#[test]
#[should_panic(expected = "decisions, outpost endings and expected defects no test read")]
fn an_outpost_ending_no_test_read_fails_at_the_rigs_end() {
    let mut rig = Rig::with(&[APP]);
    let outpost = rig.generation(APP);
    rig.lingering.insert(outpost);
    assert_eq!(rig.step(Input::PipeEnded(outpost)), ["close gone"]);
    let closed = ChildEnd::Deliberate(ReaderEnd::PipeClosed);
    rig.step(Input::Exited(outpost, closed)).nothing();
    assert_eq!(
        rig.decided(),
        ["ended 40 4", "exited 4 Deliberate(PipeClosed)"]
    );
}

/// And a defect a test expected that never came.
#[test]
#[should_panic(expected = "decisions, outpost endings and expected defects no test read")]
fn an_expected_defect_that_never_came_fails_at_the_rigs_end() {
    let mut rig = Rig::with(&[APP]);
    rig.defects
        .push(Defect::WroteMalformed(rig.generation(APP)));
    assert_eq!(rig.decided(), [""; 0]);
    assert_eq!(rig.ended(), [""; 0]);
}

/// A message of a request no longer open fails unless the test calls it
/// late.
#[test]
#[should_panic(expected = "a message of a request open only when the test does not call it late")]
fn a_late_message_the_test_did_not_call_late_fails() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    assert_eq!(rig.answer(APP, Outcome::NotThere), ["say NotThere"]);
    drop(rig.answer(APP, Outcome::NotThere));
}

/// And a message the test calls late fails when its request is open.
#[test]
#[should_panic(expected = "a message of a request open only when the test does not call it late")]
fn an_open_message_the_test_called_late_fails() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    drop(rig.late().answer(APP, Outcome::NotThere));
}

/// A test's control read answers every property of the set, and parses.
#[test]
fn a_control_read_is_one_its_set_parses() {
    let values = control_of(
        1,
        [has(
            PropertyId::States,
            PropertyValue::States(verbatim_model::StateSet::new()),
        )],
    );
    assert_eq!(values.0.len(), ControlRead::PROPERTIES.len());
    assert!(ControlRead::parse(values).is_ok());
}

/// And a value the set does not read fails the test that gives it.
#[test]
#[should_panic(expected = "values the set does not read")]
fn a_control_read_given_a_value_its_set_does_not_read_fails() {
    drop(control_of(
        1,
        [has(PropertyId::ChildCount, PropertyValue::Count(3))],
    ));
}

/// A step that did nothing needs no assertion.
#[test]
fn a_step_that_did_nothing_needs_no_assertion() {
    let mut rig = Rig::new();
    drop(rig.pass(Duration::ZERO));
}
