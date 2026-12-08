//! Core's machinery against scripted peers. [`Rig`] stands in for Core's
//! shell and for every peer, each with its [`Side`] of the protocol, so a
//! request or a cancel that breaks it fails whichever test sent it.

mod behaviours;
mod caret;
mod commands;
mod cull;
mod cx;
mod events;
mod focus;
mod front;
mod gives_up;
mod keys;
mod kinds;
mod msaa;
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
mod things;

use crate::commands::Resolved;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::panic::Location;
use std::rc::Rc;
use std::sync::mpsc::channel;
use std::time::Duration;

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{
    Activate, CaretAt, CaretWait, Done, EffectTest, Followed, MIN_POLL_US, Op, Results, Sealed,
    StepOutcome, Subject, Vitals,
};
use verbatim_model::peer::end::{ChildEnd, ReaderEnd};
use verbatim_model::peer::fixtures::Side;
use verbatim_model::peer::step::Found;
use verbatim_model::peer::{
    Answer, Asked, Baseline, Id, IdRef, Item, NamesIds as _, Node, NodeWindow, NonEmpty, Outcome,
    PeerGeneration, Plan, ProcessKey, ProcessRun, ProgramOf, RequestNumber, ServedBy, Time, ToPeer,
    fixtures, step,
};
use verbatim_model::property::PropertyValues;
use verbatim_model::request::FollowGroup;
use verbatim_model::stroke::SentTransition;
use verbatim_model::{KeySeq, Pid, ReaderSettings, SegmentContent, UtteranceId, WindowHandle};

use crate::machinery::driver::SILENT_FOR;
use crate::machinery::settings::{ProfileName, Stack};
use crate::machinery::tickets::after;
use crate::probe::{Job, Nothing};
use crate::{
    Core, Cx, Decision, Defect, Driver, Effect, GaveUp, InUse, Input, Integrity, KeySpeech, Peer,
    Press, Speech, probe,
};

/// The process of every child Core's shell launches.
const CHILD: Pid = Pid(1000);

/// The integrity level Core's shell reads of every program.
const INTEGRITY: u32 = 0x2000;

/// Core's own process, whose outpost runs from its start.
const OWN: ProcessRun = ProcessRun {
    pid: Pid(7),
    created: 1,
};

/// A listener up has Core's own process watched, the one program Core
/// knows from its start (`docs/design/protocol.md`, change 4).
const WATCHES_OWN: &str = "watch Listener 7 created 1";

/// The application the tests read, and another.
const APP: Peer = Peer::Outpost(fixtures::RUN);
const OTHER: Peer = Peer::Outpost(ProcessRun {
    pid: Pid(50),
    created: 1,
});

/// Core with its shell and its peers scripted.
struct Rig {
    driver: Driver,
    now: Time,
    peers: BTreeMap<PeerGeneration, Side>,
    /// Every request sent, in order.
    asked: Vec<(PeerGeneration, RequestNumber)>,
    /// The time Core last asked to be woken.
    wake_at: Option<Time>,
    /// What the step under way has done so far.
    did: Vec<String>,
    /// The steps whose effects went unasserted, which the rig's end fails.
    unasserted: Ledger,
    decisions: Vec<Decision>,
    /// What the events' lists ran, in order.
    ran: Vec<Decision>,
    /// The defects a test expects.
    defects: Vec<Defect>,
    /// The peers that answer no ping by themselves.
    silent: BTreeSet<PeerGeneration>,
    /// The listeners that answer no change of filters by themselves, and whose
    /// watch on the desktop is shown.
    deaf: BTreeSet<PeerGeneration>,
    /// The last watch on the desktop opened.
    watch: Option<RequestNumber>,
    /// What the others have yet to answer.
    owed: Vec<(PeerGeneration, Answer)>,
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
    /// Whether the shell leaves the pool's launches unstepped.
    hold_pool: bool,
    /// What the last batch sent names, and the window it is judged by.
    named: Vec<Id>,
    judged: Option<WindowHandle>,
    /// Each request's deadline, in the order sent.
    deadlines: Vec<Option<Time>>,
    /// Where the last walk up the tree asked for stops.
    until: Option<String>,
    /// The verdicts the last walk sent was given.
    verdicts: Option<String>,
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
    /// The last utterance's fence.
    fence: KeySeq,
    /// What is in use.
    front: Option<InUse>,
}

impl Rig {
    /// Core as it starts, whose shell finds its own program gone as it
    /// opens it, so that no outpost of its own runs and it keeps no outposts
    /// with no program: the tests of anything but the pool and readiness
    /// see only the children they run.
    fn new() -> Self {
        let mut rig = Self::starting();
        rig.unopenable.insert(OWN.pid.0);
        let did = ["launch Listener", "open 7"];
        assert_eq!(rig.step(Input::Time), did);
        let own = Decision::Ended(Peer::Outpost(OWN), PeerGeneration(fixtures::request(3)));
        assert_eq!(std::mem::take(&mut rig.decisions), [own]);
        rig
    }

    /// Core as it starts, its own outpost and its two outposts with no
    /// program up, each ready as it is launched.
    fn pooled() -> Self {
        let mut rig = Self::starting();
        let did = [
            "launch Listener",
            "open 7",
            "launch Outpost",
            "assign 7",
            "launch Outpost",
            "launch Outpost",
        ];
        assert_eq!(rig.step(Input::Time), did);
        assert_eq!(rig.driver.pool(), (2, 2));
        rig
    }

    fn starting() -> Self {
        Self {
            driver: Driver::new(Time(0), &ReaderSettings::default(), OWN),
            now: Time(0),
            peers: BTreeMap::new(),
            asked: Vec::new(),
            wake_at: None,
            did: Vec::new(),
            unasserted: Ledger::default(),
            decisions: Vec::new(),
            ran: Vec::new(),
            defects: Vec::new(),
            silent: BTreeSet::new(),
            deaf: BTreeSet::new(),
            watch: None,
            owed: Vec::new(),
            shell: VecDeque::new(),
            unopenable: BTreeSet::new(),
            lingering: BTreeSet::new(),
            pooled: BTreeSet::new(),
            hold_pool: false,
            named: Vec::new(),
            judged: None,
            deadlines: Vec::new(),
            until: None,
            verdicts: None,
            checked: Vec::new(),
            asked_of: None,
            hung: Vec::new(),
            work: None,
            stalled: false,
            fence: KeySeq::NONE_YET,
            front: None,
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
    fn run(&mut self, input: Input) {
        for effect in self.driver.step(input, self.now) {
            if let Some(line) = self.effect(effect) {
                self.did.push(line);
            }
        }
        while let Some((peer, answer)) = self.owed.pop() {
            self.sending(peer, answer);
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
        while let Some(at) = self.wake_at.filter(|at| *at <= end) {
            assert!(at >= self.now, "a wake in the past");
            self.now = at;
            // The shell's wait is over, and it waits again only when told.
            self.wake_at = None;
            let did = self.did.len();
            self.run(Input::Time);
            if woken.replace(at) == Some(at) {
                let mut did = self.did[did..].iter();
                let served = did.any(|it| it.starts_with("open ") || it.starts_with("launch "));
                assert!(served, "a needless wake");
            }
        }
        self.now = end;
    }

    fn effect(&mut self, effect: Effect) -> Option<String> {
        Some(match effect {
            Effect::Send(to, mut message, judged) => {
                let peer = self.name(to);
                let side = self.peers.entry(to).or_default();
                side.read(&mut message)
                    .expect("the protocol's rules are kept");
                match message {
                    ToPeer::Ask(mut ask) => {
                        let of = of_desktop(&ask.ask);
                        if let Some(Followed::Desktop { .. }) = of {
                            self.watch = Some(ask.number);
                        }
                        if let Some(of) = of.filter(|_| !self.deaf.contains(&to)) {
                            if let Followed::Filters(_) = of {
                                self.owed.push((to, fixtures::ended(ask.number, changed())));
                            } else {
                                self.asked.push((to, ask.number));
                            }
                            return None;
                        }
                        let what = of.map_or_else(|| kind(&ask.ask), |of| format!("{of:?}"));
                        let Asked::Batch(batch) = &mut ask.ask;
                        for step in batch.steps() {
                            if let Op::Ancestors(walk) = step {
                                self.until = Some(format!("{:?}", walk.until));
                                self.verdicts = Some(format!("{:?}", walk.verdicts));
                            }
                        }
                        self.named.clear();
                        batch.names_ids(&mut |named| self.named.push(named.id()));
                        self.judged = judged;
                        self.deadlines.push(ask.deadline);
                        if what == "Ping" && !self.silent.contains(&to) {
                            let answer = fixtures::ended(ask.number, vitals(false, 0));
                            self.owed.push((to, answer));
                            return None;
                        }
                        self.asked.push((to, ask.number));
                        format!("ask {peer} {what}")
                    }
                    ToPeer::Cancel(cancel) => format!("cancel {peer} {}", reasons(&cancel)),
                    ToPeer::HeldView(_) => format!("held view {peer}"),
                    ToPeer::Watch(runs) => format!("watch {peer} {}", watched(&runs)),
                    ToPeer::Assign(assigned) => format!("assign {}", assigned.program.pid.0),
                }
            }
            effect @ (Effect::ClosePipe(_)
            | Effect::Launch(..)
            | Effect::Open(..)
            | Effect::EndChild(_)) => self.child(effect),
            Effect::Cut | Effect::Ready => format!("{effect:?}").to_lowercase(),
            Effect::Cull(utterances) => culled(&utterances),
            Effect::Profiles(stack) => profiles(&stack),
            Effect::Say(_, fence, speech) => {
                self.fence = fence;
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
            Effect::Work(number, work, _) => {
                self.work = Some(number);
                format!("work {work:?}")
            }
            Effect::AbandonWork(number) => {
                assert_eq!(self.work, Some(number), "the work begun last");
                "abandon work".to_owned()
            }
            Effect::WakeAt(at) => {
                self.wake_at = at;
                return None;
            }
            Effect::Log(decision) => {
                match decision {
                    Decision::Defect(defect) => assert_eq!(self.defects.pop(), Some(defect)),
                    Decision::Entry { .. }
                    | Decision::Runs { .. }
                    | Decision::Unmade { .. }
                    | Decision::Refocused(_) => self.ran.push(decision),
                    _ => self.decisions.push(decision),
                }
                return None;
            }
        })
    }

    fn name(&self, generation: PeerGeneration) -> String {
        let peers = [Peer::Listener, APP, OTHER, Peer::Outpost(OWN)];
        let peer = peers
            .into_iter()
            .find(|peer| self.driver.serving(*peer) == Some(generation));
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
            Effect::ClosePipe(peer) => {
                if !self.lingering.contains(&peer) {
                    let closed = ChildEnd::Deliberate(ReaderEnd::PipeClosed);
                    self.shell.push_back(Input::Exited(peer, closed));
                }
                format!("close {}", self.name(peer))
            }
            Effect::Launch(generation, kind) => {
                let own = self.driver.serving(Peer::Outpost(OWN)) == Some(generation);
                let pooled = self.driver.pooled(generation);
                if pooled {
                    self.pooled.insert(generation);
                }
                if own || (pooled && !self.hold_pool) {
                    self.shell.push_back(Input::Launched(generation, CHILD));
                }
                format!("launch {kind:?}")
            }
            Effect::Open(generation, run) => {
                let opened = if self.unopenable.contains(&run.pid.0) {
                    Input::Unopened(generation)
                } else {
                    Input::Opened(generation, run, Integrity::Level(INTEGRITY))
                };
                self.shell.push_back(opened);
                format!("open {}", run.pid.0)
            }
            Effect::EndChild(peer) => format!("end {}", self.name(peer)),
            effect => panic!("{effect:?} is no effect on a child"),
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
    fn tell(&mut self, follow: RequestNumber, kind: EventKind, token: u64) -> Did {
        let tell = fixtures::tell(kind, token);
        self.item(Peer::Listener, follow, Item::Event(Box::new(tell)))
    }

    /// The user goes to the first of `windows`, which the others own, nearest
    /// first.
    fn goes_to(&mut self, windows: &[u64]) {
        let root_owner = fixtures::window(windows[windows.len() - 1]).handle;
        let thread = fixtures::window(windows[0]).thread;
        self.front = Some(InUse::new(root_owner, thread));
    }

    /// The last request sent to `peer`.
    fn last(&self, peer: Peer) -> RequestNumber {
        let generation = self.driver.serving(peer);
        let mut asked = self.asked.iter().rev();
        let last = asked.find(|(to, _)| Some(*to) == generation);
        last.expect("a request was sent").1
    }

    /// `from` sends `answer`, as its side of the protocol allows.
    #[track_caller]
    fn send(&mut self, from: PeerGeneration, answer: Answer) -> Did {
        self.sending(from, answer);
        self.done()
    }

    /// `from` sends `answer`, as part of the step under way.
    fn sending(&mut self, from: PeerGeneration, mut answer: Answer) {
        // A test may answer a request that has ended.
        let _ = self.peers.entry(from).or_default().send(&mut answer);
        self.run(Input::Answer(from, answer));
    }

    /// The generation that serves `peer`.
    fn generation(&self, peer: Peer) -> PeerGeneration {
        self.driver.serving(peer).expect("it is served")
    }

    /// `peer` answers the request last sent to it.
    #[track_caller]
    fn answer(&mut self, peer: Peer, outcome: Outcome) -> Did {
        self.answering(peer, outcome);
        self.done()
    }

    /// `peer` answers the request last sent to it, as part of the step
    /// under way.
    fn answering(&mut self, peer: Peer, outcome: Outcome) {
        let number = self.last(peer);
        self.sending(self.generation(peer), fixtures::ended(number, outcome));
    }

    /// `peer` sends an item of `number`.
    #[track_caller]
    fn item(&mut self, peer: Peer, number: RequestNumber, item: Item) -> Did {
        self.send(self.generation(peer), fixtures::item(number, 1, item))
    }

    /// Has Core's shell run `peer`, ready at once: an application's outpost
    /// is opened, launched and assigned its program, or given an outpost of
    /// the pool, which is replaced; and the listener, launched at the start,
    /// opens its watch on the desktop, which only a listener that answers
    /// no change of filters by itself shows.
    #[track_caller]
    fn up(&mut self, peer: Peer) {
        self.doing(move |cx| cx.serve(peer));
        let generation = self.generation(peer);
        if self.pooled.contains(&generation) {
            let Peer::Outpost(run) = peer else {
                panic!("only a program is given an outpost of the pool");
            };
            let pid = run.pid.0;
            let taken = [
                format!("open {pid}"),
                format!("assign {pid}"),
                "launch Outpost".to_owned(),
            ];
            assert_eq!(self.done(), taken);
            return;
        }
        let launched = Input::Launched(generation, CHILD);
        self.run(launched);
        let did = self.done();
        match peer {
            Peer::UnassignedOutpost => panic!("the pool's rule runs the pool"),
            Peer::Outpost(run) => {
                let pid = run.pid.0;
                let did_start = [
                    format!("open {pid}"),
                    "launch Outpost".to_owned(),
                    format!("assign {pid}"),
                ];
                assert_eq!(did, did_start);
            }
            Peer::Listener if self.deaf.contains(&self.generation(peer)) => {
                let filters =
                    "Filters { kinds: {MsaaFocus, DesktopSwitch, UiaFocus}, ignored: {} }";
                let watch = [
                    format!("ask Listener Desktop {{ filters: {filters} }}"),
                    format!("ask Listener Filters({filters})"),
                    WATCHES_OWN.to_owned(),
                ];
                assert_eq!(did, watch);
            }
            Peer::Listener => assert_eq!(did, [WATCHES_OWN]),
        }
    }

    /// Core's shell says `peer`'s process runs, and it answers its first
    /// `Ping` at once.
    #[track_caller]
    fn ready(&mut self, peer: Peer) -> Did {
        let launched = Input::Launched(self.generation(peer), CHILD);
        self.step(launched)
    }

    /// Brings the listener up. The number of its watch on the desktop.
    #[track_caller]
    fn listening(&mut self) -> RequestNumber {
        self.up(Peer::Listener);
        self.watch.expect("it was opened")
    }

    /// The ids `peer` keeps, as of a message sent to it now.
    #[track_caller]
    fn kept(&mut self, peer: Peer) -> Vec<Id> {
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
    fn keeps(&self, peer: Peer) -> Vec<Id> {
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
    fn focus_app(&mut self) {
        let asked = self.probe(|mut cx| async move {
            let read = step::Read::<Nothing>::of(Subject::Focus(Sealed::fixture()));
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
        let dump = self.driver.dump();
        dump.front().is_none() && dump.waiting() == 0 && dump.paused().is_empty()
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

/// A cull, as a line.
fn culled(utterances: &[UtteranceId]) -> String {
    let ids = utterances.iter().map(|it| it.0.to_string());
    format!("cull {}", ids.collect::<Vec<_>>().join(" "))
}

fn text(speech: &Speech) -> String {
    let texts = speech
        .segments()
        .iter()
        .map(|segment| match &segment.content {
            SegmentContent::Text(text) => text.clone(),
            SegmentContent::Phrase(phrase) => format!("{phrase:?}"),
            _ => String::new(),
        });
    texts.collect()
}

/// Window `handle` of `peer`'s application.
fn at(peer: Peer, handle: u64) -> NodeWindow {
    let Peer::Outpost(run) = peer else {
        panic!("{peer:?} reads no one application");
    };
    NodeWindow {
        process: ServedBy::Process(ProcessKey::Run(run)),
        program: ProgramOf::Owner(fixtures::program(run)),
        ..fixtures::window(handle)
    }
}

/// Watches `node`, of window 1, and commits it as the focus through the
/// fixture writer, as the focus job would.
fn commit(cx: &mut Cx, node: IdRef<Node>) {
    cx.watch(&node, FollowGroup::Base, probe::watched)
        .keep(move |core, watch| {
            core.commit_focus_fixture(Some((node, watch)), fixtures::window(1));
        });
}

/// A batch of one step.
fn plan() -> (Plan, verbatim_model::peer::Handle<Activate>) {
    let mut plan = Plan::new();
    let activate = plan.add(Activate {
        subject: Subject::Focus(Sealed::fixture()),
    });
    (plan, activate)
}

/// The read of node `number` in window 1, with no identity.
fn node_found(number: u64) -> Outcome {
    let read = fixtures::node_read(number, 1, PropertyValues::default());
    Outcome::Result(Results {
        steps: vec![StepOutcome::Done(Done::Read(read))],
    })
}

/// Its answer.
fn activated() -> Outcome {
    Outcome::Result(Results {
        steps: vec![StepOutcome::Done(Done::Activate(None))],
    })
}

/// The ids of a reader's objects `numbers`.
fn ids(numbers: &[u64]) -> Vec<Id> {
    let sent = numbers
        .iter()
        .map(|number| fixtures::sent::<Node>(*number, 1));
    sent.map(|sent| sent.id()).collect()
}

/// A ping's answer.
fn vitals(stalled: bool, abandoned: u32) -> Outcome {
    Outcome::Result(Results {
        steps: vec![StepOutcome::Done(Done::Ping(Vitals { stalled, abandoned }))],
    })
}

/// Asks `peer` about window `handle`, and says how that ended.
async fn ask(mut cx: Cx, peer: Peer, handle: u64) -> Result<(), GaveUp> {
    let (plan, activate) = plan();
    let said = match cx.ask(&at(peer, handle), plan).await {
        Ok(mut got) => format!("{:?}", got.get(activate)),
        Err(why) => format!("{why:?}"),
    };
    cx.say(said);
    Ok(())
}

/// Has the application read where the caret of the focus is, which
/// [`Rig::focus_app`] committed.
async fn baseline(cx: &mut Cx) -> IdRef<Baseline> {
    let focus = cx
        .read(|core| core.focus().node())
        .expect("a focus is committed");
    let mut question = focus.plan();
    let caret = question.about(|subject| step::Caret {
        subject,
        adopt: None,
        char_offset: false,
    });
    let mut found = cx.ask_focus(question).await.expect("answered");
    found.get(caret).expect("read").held
}

/// Its answer.
fn caret_read() -> Outcome {
    let caret = CaretAt {
        caret: fixtures::sent(1, 1),
        selection: None,
        held: fixtures::sent(2, 1),
        offsets: None,
        char_offset: None,
    };
    Outcome::Result(Results {
        steps: vec![StepOutcome::Done(Done::Caret(caret))],
    })
}

/// The watch of the application's caret as it moves from `from`.
fn caret_watch(from: IdRef<Baseline>) -> CaretWait {
    CaretWait {
        from,
        line: String::new(),
        offset: 0,
        word: None,
        effect: EffectTest {
            unit: true,
            line: true,
        },
        poll_us: MIN_POLL_US,
        bound_us: 0,
        events: false,
    }
}

/// Sends its key, watches the caret of the focus move from `from`, and says
/// how that ended.
async fn watch(cx: &mut Cx, from: IdRef<Baseline>) {
    let focus = cx
        .read(|core| core.focus().node())
        .expect("a focus is committed");
    let (question, watched) = focus.after_key(caret_watch(from));
    let said = match cx.send_key_then_ask(question).await {
        Ok(mut got) => format!("{:?}", got.get(watched)),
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

/// The answer of a change of filters.
fn changed() -> Outcome {
    Outcome::Result(Results {
        steps: vec![StepOutcome::Done(Done::Follow(()))],
    })
}

/// Why each request a cancel names was cancelled.
fn reasons(cancel: &verbatim_model::peer::Cancel) -> String {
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

/// What `asked` opens or changes of the watch on the desktop.
fn of_desktop(asked: &Asked) -> Option<&Followed> {
    let Asked::Batch(batch) = asked;
    match &batch.steps()[0] {
        Op::Follow(step) if !matches!(step.of, Followed::Object { .. }) => Some(&step.of),
        _ => None,
    }
}

fn kind(asked: &Asked) -> String {
    match asked {
        Asked::Batch(batch) => {
            let kinds = batch.steps().iter().map(Op::kind);
            let kinds: Vec<_> = kinds.map(|kind| format!("{kind:?}")).collect();
            kinds.join(" ")
        }
    }
}

/// The rig's own check: a step whose effects no assertion read fails the
/// test when the rig ends.
#[test]
#[should_panic(expected = "steps whose effects no assertion read")]
fn a_step_whose_effects_went_unasserted_fails_at_the_rigs_end() {
    let mut rig = Rig::new();
    rig.up(APP);
    drop(rig.probe(|cx| ask(cx, APP, 1)));
}

/// A step that did nothing needs no assertion.
#[test]
fn a_step_that_did_nothing_needs_no_assertion() {
    let mut rig = Rig::new();
    drop(rig.pass(Duration::ZERO));
}
