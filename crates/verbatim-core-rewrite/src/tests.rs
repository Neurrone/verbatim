//! Core's machinery against scripted peers. [`Rig`] stands in for Core's
//! shell and for every peer, each with its [`Side`] of the protocol, so a
//! request or a cancel that breaks it fails whichever test sent it.

mod cx;
mod front;
mod gives_up;
mod keys;
mod kinds;
mod peers;
mod queue;
mod requests;
mod results;
mod things;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::channel;
use std::time::Duration;

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{
    Activate, CaretAt, CaretWait, Done, EffectTest, Followed, MIN_POLL_US, Op, Results,
    StepOutcome, Subject, Vitals,
};
use verbatim_model::peer::fixtures::Side;
use verbatim_model::peer::{
    AfterKey, Answer, Asked, Baseline, Bound, Id, IdRef, Item, NamesIds as _, NoAnswer, Node,
    Outcome, PeerGeneration, Plan, RequestNumber, Time, ToPeer, fixtures, step,
};
use verbatim_model::request::NodeWindow;
use verbatim_model::stroke::SentTransition;
use verbatim_model::{KeySeq, Pid, SegmentContent, WindowHandle};

use crate::machinery::driver::SILENT_FOR;
use crate::machinery::tickets::after;
use crate::probe::Job;
use crate::{Core, Cx, Decision, Defect, Driver, Effect, InUse, Input, Peer, Press, Speech};

/// The application the tests read, and another.
const APP: Peer = Peer::Outpost(Pid(40));
const OTHER: Peer = Peer::Outpost(Pid(50));

/// Core with its shell and its peers scripted.
struct Rig {
    driver: Driver,
    now: Time,
    peers: BTreeMap<PeerGeneration, Side>,
    /// Every request sent, in order.
    asked: Vec<(PeerGeneration, RequestNumber)>,
    /// The time Core last asked to be woken.
    wake_at: Option<Time>,
    /// What each step did, until it is read.
    did: Vec<String>,
    decisions: Vec<Decision>,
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
    /// What the last batch sent names, and the window it is judged by.
    named: Vec<Id>,
    judged: Option<WindowHandle>,
    /// How long Core awaits the last request sent.
    bound: Option<Bound>,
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
    fn new() -> Self {
        let mut rig = Self {
            driver: Driver::new(Time(0)),
            now: Time(0),
            peers: BTreeMap::new(),
            asked: Vec::new(),
            wake_at: None,
            did: Vec::new(),
            decisions: Vec::new(),
            defects: Vec::new(),
            silent: BTreeSet::new(),
            deaf: BTreeSet::new(),
            watch: None,
            owed: Vec::new(),
            named: Vec::new(),
            judged: None,
            bound: None,
            checked: Vec::new(),
            asked_of: None,
            hung: Vec::new(),
            work: None,
            stalled: false,
            fence: KeySeq::NONE_YET,
            front: None,
        };
        rig.step(Input::Time);
        let did = ["ask Speech Listen", "ask Supervisor Serve Listener"];
        assert_eq!(rig.took(), did);
        rig
    }

    /// Hands Core `input`.
    fn step(&mut self, input: Input) {
        for effect in self.driver.step(input, self.now) {
            if let Some(line) = self.effect(effect) {
                self.did.push(line);
            }
        }
        while let Some((peer, answer)) = self.owed.pop() {
            self.send(peer, answer);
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
            self.step(Input::Checked(hung, self.front));
        }
    }

    /// Lets time pass, waking Core when it asked. Only a peer run again at
    /// once, after the wake that ended it, wakes it twice at one time.
    fn pass(&mut self, time: Duration) {
        let end = after(self.now, time);
        let mut woken = None;
        while let Some(at) = self.wake_at.filter(|at| *at <= end) {
            assert!(at >= self.now, "a wake in the past");
            self.now = at;
            // The shell's wait is over, and it waits again only when told.
            self.wake_at = None;
            let did = self.did.len();
            self.step(Input::Time);
            if woken.replace(at) == Some(at) {
                let mut did = self.did[did..].iter();
                let served = did.any(|it| it.starts_with("ask Supervisor Serve"));
                assert!(served, "a needless wake");
            }
        }
        self.now = end;
    }

    /// What was done since this was last asked.
    fn took(&mut self) -> Vec<String> {
        std::mem::take(&mut self.did)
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
                        if let Asked::Batch(batch) = &mut ask.ask {
                            self.named.clear();
                            batch.names_ids(&mut |named| self.named.push(named.id()));
                        }
                        self.judged = judged;
                        self.bound = Some(ask.due);
                        if what == "Ping" && !self.silent.contains(&to) {
                            let answer = fixtures::ended(ask.number, vitals(false, 0));
                            self.owed.push((to, answer));
                            return None;
                        }
                        self.asked.push((to, ask.number));
                        format!("ask {peer} {what}")
                    }
                    ToPeer::Cancel(cancel) => {
                        let reasons = cancel.cancelled.iter().map(|(_, reason)| reason);
                        let reasons: Vec<_> = reasons.map(|it| format!("{it:?}")).collect();
                        format!("cancel {peer} {}", reasons.join(" "))
                    }
                    ToPeer::Ack(_) => format!("ack {peer}"),
                }
            }
            Effect::ClosePipe(peer) => format!("close {}", self.name(peer)),
            Effect::Say(_, fence, speech) => {
                self.fence = fence;
                format!("say {}", text(&speech))
            }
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
                    _ => self.decisions.push(decision),
                }
                return None;
            }
        })
    }

    fn name(&self, generation: PeerGeneration) -> String {
        let peers = [Peer::Supervisor, Peer::Speech, Peer::Listener, APP, OTHER];
        let peer = peers
            .into_iter()
            .find(|peer| self.driver.serving(*peer) == Some(generation));
        match peer {
            Some(Peer::Outpost(pid)) => pid.0.to_string(),
            Some(peer) => format!("{peer:?}"),
            None => "gone".to_owned(),
        }
    }

    /// Queues a probe that runs `script`.
    fn probe<F: Future<Output = Result<(), NoAnswer>> + 'static>(
        &mut self,
        script: impl FnOnce(Cx) -> F + Send + 'static,
    ) {
        self.step(Input::Probe(Job::new("probe", script)));
    }

    /// Runs a probe that only changes Core's records.
    fn change<T: Send + 'static>(
        &mut self,
        change: impl FnOnce(&mut Core) -> T + Send + 'static,
    ) -> T {
        let (made, result) = channel();
        self.does(move |cx| {
            cx.change(move |core| {
                let _ = made.send(change(core));
            });
        });
        result.try_recv().expect("the change was made")
    }

    /// Runs a probe that never waits.
    fn does<T: Send + 'static>(&mut self, script: impl FnOnce(&mut Cx) -> T + Send + 'static) -> T {
        let (made, result) = channel();
        self.probe(move |mut cx| async move {
            let _ = made.send(script(&mut cx));
            Ok(())
        });
        result.try_recv().expect("the queue is free")
    }

    /// The listener tells the event of `kind` on the element it keeps as
    /// `token`.
    fn tell(&mut self, follow: RequestNumber, kind: EventKind, token: u64) {
        let tell = fixtures::tell(kind, token);
        self.item(Peer::Listener, follow, Item::Event(Box::new(tell)));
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
    fn send(&mut self, from: PeerGeneration, mut answer: Answer) {
        // A test may answer a request that has ended.
        let _ = self.peers.entry(from).or_default().send(&mut answer);
        self.step(Input::Answer(from, answer));
    }

    /// The generation that serves `peer`.
    fn generation(&self, peer: Peer) -> PeerGeneration {
        self.driver.serving(peer).expect("it is served")
    }

    /// `peer` answers the request last sent to it.
    fn answer(&mut self, peer: Peer, outcome: Outcome) {
        let number = self.last(peer);
        self.send(self.generation(peer), fixtures::ended(number, outcome));
    }

    /// `peer` sends an item of `number`.
    fn item(&mut self, peer: Peer, number: RequestNumber, item: Item) {
        self.send(self.generation(peer), fixtures::item(number, 1, item));
    }

    /// Has the supervisor run `peer`, ready at once.
    fn up(&mut self, peer: Peer) {
        self.does(move |cx| cx.serve(peer));
        self.ready(peer);
        self.took();
    }

    /// The supervisor says `peer` is ready.
    fn ready(&mut self, peer: Peer) {
        let serve = self.generation(peer).0;
        self.item(Peer::Supervisor, serve, Item::Ready);
    }

    /// Brings the listener up. The number of its watch on the desktop.
    fn listening(&mut self) -> RequestNumber {
        self.up(Peer::Listener);
        self.watch.expect("it was opened")
    }

    /// The ids `peer` keeps, as of a message sent to it now.
    fn kept(&mut self, peer: Peer) -> Vec<Id> {
        let to = self.generation(peer);
        self.silent.insert(to);
        self.pass(SILENT_FOR);
        self.answer(peer, vitals(false, 0));
        self.asked.pop();
        self.silent.remove(&to);
        self.keeps(peer)
    }

    /// The ids `peer` keeps, as of the last message sent to it.
    fn keeps(&self, peer: Peer) -> Vec<Id> {
        let kept = &self.peers[&self.generation(peer)].kept;
        kept.keys().copied().collect()
    }

    /// What woke the probe's record, since this was last asked.
    fn woke(&mut self) -> Vec<crate::probe::Woke> {
        self.change(|core| core.features.probe.take_woke())
    }

    /// Whether no job runs or waits.
    fn idle(&self) -> bool {
        let dump = self.driver.dump();
        dump.front().is_none() && dump.waiting() == 0 && dump.paused().is_empty()
    }
}

/// The longest time shorter than `time`.
fn just_under(time: Duration) -> Duration {
    time.saturating_sub(Duration::from_micros(1))
}

fn text(speech: &Speech) -> String {
    let texts = speech
        .segments()
        .iter()
        .map(|segment| match &segment.content {
            SegmentContent::Text(text) => text.as_str(),
            _ => "",
        });
    texts.collect()
}

/// Window `handle` of `peer`'s application.
fn at(peer: Peer, handle: u64) -> NodeWindow {
    let Peer::Outpost(pid) = peer else {
        panic!("{peer:?} reads no one application");
    };
    NodeWindow {
        process: Some(pid),
        ..fixtures::window(handle)
    }
}

/// A batch of one step.
fn plan() -> (Plan, verbatim_model::peer::Handle<Activate>) {
    let mut plan = Plan::new();
    let activate = plan.add(Activate {
        subject: Subject::Focus,
    });
    (plan, activate)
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
async fn ask(mut cx: Cx, peer: Peer, handle: u64) -> Result<(), NoAnswer> {
    let (plan, activate) = plan();
    let said = match cx.ask(&at(peer, handle), plan).await {
        Ok(mut got) => format!("{:?}", got.get(activate)),
        Err(why) => format!("{why:?}"),
    };
    cx.say(said);
    Ok(())
}

/// Has the application read where its caret is.
async fn baseline(cx: &mut Cx) -> IdRef<Baseline> {
    let caret = step::Caret {
        subject: Subject::Focus,
        adopt: None,
        char_offset: false,
    };
    let found = cx.ask(&at(APP, 1), caret).await;
    found.expect("read").held
}

/// Its answer.
fn caret_read() -> Outcome {
    let caret = CaretAt {
        caret: fixtures::sent(1, 1),
        selection: None,
        held: fixtures::sent(2, 1),
        offsets: None,
        reported: true,
        char_offset: None,
    };
    Outcome::Result(Results {
        steps: vec![StepOutcome::Done(Done::Caret(caret))],
    })
}

/// The watch of the application's caret as it moves from `from`.
fn caret_watch(from: IdRef<Baseline>) -> step::WaitForCaret {
    let wait = CaretWait {
        from,
        line: String::new(),
        offset: 0,
        word: None,
        effect: EffectTest {
            unit: true,
            line: true,
        },
        passed_at: Time(0),
        poll_us: MIN_POLL_US,
        bound_us: 0,
        events: false,
    };
    let subject = Subject::Focus;
    step::WaitForCaret { subject, wait }
}

/// Sends its key, watches the application's caret move from `from`, and says
/// how that ended.
async fn watch(cx: &mut Cx, from: IdRef<Baseline>) {
    let (question, watched) = AfterKey::new(caret_watch(from));
    let window = at(APP, 1);
    let said = match cx.send_key_then_ask(&window, question).await {
        Ok(mut got) => format!("{:?}", got.get(watched)),
        Err(why) => format!("{why:?}"),
    };
    cx.say(said);
}

/// Reads where the caret is, and then watches it.
async fn watches(mut cx: Cx) -> Result<(), NoAnswer> {
    let from = baseline(&mut cx).await;
    watch(&mut cx, from).await;
    Ok(())
}

/// A caret key that the hook holds for `script`.
fn caret_key<F: Future<Output = Result<(), NoAnswer>> + 'static>(
    rig: &mut Rig,
    script: impl FnOnce(Cx) -> F + Send + 'static,
) {
    keys::press(rig, 1, Job::new("probe", script));
}

/// A press that no key is held for.
fn unheld(rig: &mut Rig, job: Job) {
    let press = Press::new(KeySeq::new(9), None, rig.now);
    rig.step(Input::Pressed(press, Some(job)));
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

/// What `asked` opens or changes of the watch on the desktop.
fn of_desktop(asked: &Asked) -> Option<&Followed> {
    let Asked::Batch(batch) = asked else {
        return None;
    };
    match &batch.steps()[0].op {
        Op::Follow(step) if !matches!(step.of, Followed::Object { .. }) => Some(&step.of),
        _ => None,
    }
}

fn kind(asked: &Asked) -> String {
    match asked {
        Asked::Batch(batch) => {
            let kinds = batch.steps().iter().map(|step| step.op.kind());
            let kinds: Vec<_> = kinds.map(|kind| format!("{kind:?}")).collect();
            kinds.join(" ")
        }
        Asked::Serve(role) => format!("Serve {role:?}"),
        Asked::Listen => "Listen".to_owned(),
    }
}
