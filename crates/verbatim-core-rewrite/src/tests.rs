//! Core's machinery against scripted peers. [`Rig`] stands in for Core's
//! shell and for every peer: it keeps each peer's side of the protocol, so
//! a request or a cancel that breaks it fails whichever test sent it.

mod keys;
mod peers;
mod queue;
mod requests;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{
    Activate, Batch, Done, Filters, Op, Results, StepOutcome, Subject, Vitals,
};
use verbatim_model::peer::{
    Answer, Asked, Counted, Fate, Handled, HeldView, Id, Item, Minted, Outcome, Part,
    PeerGeneration, Plan, Position, RequestNumber, Time, ToPeer, fixtures, step,
};
use verbatim_model::stroke::SentTransition;
use verbatim_model::{Pid, SegmentContent};

use crate::machinery::turn::after;
use crate::probe::{Job, Stage};
use crate::{Cx, Decision, Defect, Driver, Effect, Ended, Input, Peer, Speech, Turn};

/// The application the tests read, and another.
const APP: Peer = Peer::Outpost(Pid(40));
const OTHER: Peer = Peer::Outpost(Pid(50));

/// A peer's side of its pipe.
#[derive(Default)]
struct Fake {
    /// The requests it has yet to end.
    open: BTreeSet<RequestNumber>,
    /// The ids it keeps, each with the message that sent it.
    kept: BTreeMap<Id, Position>,
    counted: Counted,
}

impl Fake {
    fn read(&mut self, message: &ToPeer) {
        let held = match message {
            ToPeer::Ask(ask) => &ask.held,
            ToPeer::Cancel(cancel) => &cancel.held,
            ToPeer::Ack(held) => held,
        };
        self.kept.retain(|id, sent| held.keeps(*id, *sent));
        match message {
            ToPeer::Ask(ask) => {
                assert!(self.open.insert(ask.number), "a number asked twice");
                if let Asked::Batch(batch) = &ask.ask {
                    for (_, id) in batch.ids() {
                        assert!(self.kept.contains_key(id), "{id:?} was released");
                    }
                    self.open.extend(opened(batch));
                }
            }
            ToPeer::Cancel(cancel) => {
                for (number, _) in &cancel.cancelled {
                    self.open.remove(number);
                }
            }
            ToPeer::Ack(_) => {}
        }
    }
}

/// The follow `batch` opens.
fn opened(batch: &Batch) -> Option<RequestNumber> {
    batch.steps().iter().find_map(|step| match &step.op {
        Op::Follow(follow) => Some(follow.number),
        _ => None,
    })
}

/// Core with its shell and its peers scripted.
struct Rig {
    driver: Driver,
    now: Time,
    peers: BTreeMap<PeerGeneration, Fake>,
    /// Every request sent, in order.
    asked: Vec<(PeerGeneration, RequestNumber)>,
    /// The time Core last asked to be woken.
    wake_at: Option<Time>,
    /// What each step did, until it is read.
    did: Vec<String>,
    decisions: Vec<Decision>,
    /// The defects a test expects.
    defects: Vec<Defect>,
    /// The last held view sent each peer.
    held: BTreeMap<PeerGeneration, HeldView>,
    /// The peers that answer no barrier by themselves.
    silent: BTreeSet<PeerGeneration>,
    /// The barriers the others have yet to answer.
    barriers: Vec<(PeerGeneration, RequestNumber)>,
    /// The last hang check asked, and the last blocking work.
    checked: Vec<RequestNumber>,
    work: Option<RequestNumber>,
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
            held: BTreeMap::new(),
            silent: BTreeSet::new(),
            barriers: Vec::new(),
            checked: Vec::new(),
            work: None,
        };
        rig.step(Input::Time);
        assert_eq!(rig.took(), ["ask Speech Listen"]);
        rig
    }

    /// Hands Core `input`.
    fn step(&mut self, input: Input) {
        for effect in self.driver.step(input, self.now) {
            if let Some(line) = self.effect(effect) {
                self.did.push(line);
            }
        }
        while let Some((peer, barrier)) = self.barriers.pop() {
            self.send(peer, fixtures::ended(barrier, vitals(false, 0)));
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
            Effect::Send(to, message, _) => {
                let peer = self.name(to);
                self.peers.entry(to).or_default().read(&message);
                match message {
                    ToPeer::Ask(ask) => {
                        self.held.insert(to, ask.held);
                        if kind(&ask.ask) == "Barrier" && !self.silent.contains(&to) {
                            self.barriers.push((to, ask.number));
                            return None;
                        }
                        self.asked.push((to, ask.number));
                        format!("ask {peer} {}", kind(&ask.ask))
                    }
                    ToPeer::Cancel(cancel) => {
                        self.held.insert(to, cancel.held);
                        let reasons = cancel.cancelled.iter().map(|(_, reason)| reason);
                        let reasons: Vec<_> = reasons.map(|it| format!("{it:?}")).collect();
                        format!("cancel {peer} {}", reasons.join(" "))
                    }
                    ToPeer::Ack(held) => {
                        self.held.insert(to, held);
                        format!("ack {peer}")
                    }
                }
            }
            Effect::ClosePipe(peer) => format!("close {}", self.name(peer)),
            Effect::Say(_, _, speech) => format!("say {}", text(&speech)),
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
            Effect::CheckHung(windows) => {
                self.checked = windows.iter().map(|(number, _)| *number).collect();
                format!("check {}", windows.len())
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
    fn probe<F: Future<Output = Ended> + Send + 'static>(
        &mut self,
        script: impl FnOnce(Cx) -> F + Send + 'static,
    ) {
        self.step(Input::Probe(Job::new("probe", script)));
    }

    /// Runs a probe that only changes Core's records.
    fn apply<T: Send + 'static>(
        &mut self,
        change: impl FnOnce(&mut Turn<'_>) -> T + Send + 'static,
    ) -> T {
        let (made, result): (Sender<T>, Receiver<T>) = channel();
        self.probe(move |mut cx| async move {
            let _ = made.send(cx.apply(change).await);
            Ended::Done
        });
        result.try_recv().expect("the queue is free")
    }

    /// The listener tells the event of `kind` on the element it keeps as
    /// `token`.
    fn tell(&mut self, follow: RequestNumber, kind: EventKind, token: u64) {
        let tell = fixtures::tell(follow, kind, token);
        self.item(Peer::Listener, follow, Item::Event(Box::new(tell)));
    }

    /// The listener tells that window `handle` is in front.
    fn foreground(&mut self, follow: RequestNumber, handle: u64) {
        let tell = fixtures::foreground(follow, handle, &[]);
        self.item(Peer::Listener, follow, Item::Event(Box::new(tell)));
    }

    /// The last request sent to `peer`.
    fn last(&self, peer: Peer) -> RequestNumber {
        let generation = self.driver.serving(peer);
        let mut asked = self.asked.iter().rev();
        let last = asked.find(|(to, _)| Some(*to) == generation);
        last.expect("a request was sent").1
    }

    /// `from` sends `answer`, as its side of the protocol allows.
    fn send(&mut self, from: PeerGeneration, answer: Answer) {
        let fake = self.peers.entry(from).or_default();
        fake.counted.count(Fate::Sent);
        let Handled::Through(sent) = fake.counted.through() else {
            panic!("a message was counted");
        };
        let ids: &[Minted] = match &answer.part {
            Part::Final(Outcome::Result(results)) => &results.ids,
            Part::Item {
                item: Item::Event(tell),
                ..
            } => &tell.ids,
            _ => &[],
        };
        fake.kept.extend(ids.iter().map(|minted| (minted.id, sent)));
        if matches!(answer.part, Part::Final(_)) {
            fake.open.remove(&answer.number);
        }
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
        self.apply(move |core| core.serve(peer));
        self.ready(peer);
        self.took();
    }

    /// The supervisor says `peer` is ready.
    fn ready(&mut self, peer: Peer) {
        let serve = self.generation(peer).0;
        self.item(Peer::Supervisor, serve, Item::Ready);
    }

    /// The listener with its desktop follow open, whose number this is.
    fn listening(&mut self) -> RequestNumber {
        self.up(Peer::Listener);
        self.apply(|core| {
            let filters = Filters {
                kinds: vec![EventKind::UiaFocus],
                ignored: Vec::new(),
            };
            let follow = step::Follow::desktop(filters);
            let key = crate::features::RecordKey::Probe;
            let call = core.call(Peer::Listener, follow, key, crate::Ends::Never);
            core.features.probe.keep_follow(Some(call));
        });
        assert_eq!(self.took(), ["ask Listener Follow"]);
        let fake = &self.peers[&self.generation(Peer::Listener)];
        *fake.open.iter().max().expect("a follow is open")
    }

    /// What woke the probe's record, since this was last asked.
    fn woke(&mut self) -> Vec<crate::probe::Woke> {
        self.apply(|core| core.features.probe.take_woke())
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

/// A batch of one step, judged by window `handle`.
fn plan(handle: u64) -> (Plan, verbatim_model::peer::Handle<Activate>) {
    let mut plan = Plan::new();
    plan.in_window(fixtures::window(handle));
    let activate = plan.add(Activate {
        subject: Subject::Focus,
    });
    (plan, activate)
}

/// Its answer.
fn activated() -> Outcome {
    Outcome::Result(Results {
        ids: Vec::new(),
        steps: vec![StepOutcome::Done(Done::Activate(None))],
    })
}

/// A barrier's answer.
fn vitals(stalled: bool, abandoned: u32) -> Outcome {
    Outcome::Result(Results {
        ids: Vec::new(),
        steps: vec![StepOutcome::Done(Done::Barrier(Vitals {
            stalled,
            abandoned,
        }))],
    })
}

/// Asks `peer` about window `handle`, and says how that ended.
async fn ask(mut cx: Cx, stage: Stage, peer: Peer, handle: u64) -> Ended {
    let (plan, activate) = plan(handle);
    let said = match cx.ask(stage, peer, plan).await {
        Ok(mut got) => format!("{:?}", got.get(activate)),
        Err(why) => format!("{why:?}"),
    };
    cx.apply(move |core| core.say(said)).await;
    Ended::Done
}

/// A probe that only says `text`.
fn says(text: &'static str) -> Job {
    Job::new(text, move |mut cx: Cx| async move {
        cx.apply(move |core| core.say(text)).await;
        Ended::Done
    })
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
