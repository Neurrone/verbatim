//! The driver: Core's one step, which takes an input at once, on the
//! driver's own records, and then runs the queue's jobs until each waits
//! (`docs/design/rewrite/design.md`, "Core's queue and its async rules").

use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{Done, Malformed, Results, StepOutcome};
use verbatim_model::peer::{
    Answer, Ask, Asked, Bound, Cancel, CancelReason, Counted, EndCause, EndReason, Fate, Handled,
    HeldView, Item, Outcome, Part, PeerGeneration, Refusal, RequestNumber, Time, ToPeer,
    Unanswered, WINDOW, step,
};
use verbatim_model::stroke::{SentTransition, Stroke};
use verbatim_model::tell::TellWindow;
use verbatim_model::{HANDLING_DEADLINE, KeySeq, UtteranceId, WindowHandle};

use super::cx::Wanted;
use super::ids::{EntryIds, named_of};
use super::keys::{Press, RELEASE_AFTER};
use super::links::{
    self, Delivered, Ending, Generation, Life, Link, Opening, Out, Owner, Peer, Posed, State,
    Unsent,
};
use super::peers;
use super::queue::{Arrival, EndedWaiting, Entry, Foreground, Stay, Waits};
use super::speech::{Speech, SpeechItem};
use super::tickets::{Dropped, Due, Ends, Timed, Timers, Wake, WakeCause};
use super::turn::{Emit, EndCx, after};
use super::work::{ShellWork, WorkDone};
use crate::core::Core;
use crate::features::{self, Job, RecordKey, Stage, probe};

mod runner;

/// How long a peer may be silent before it is probed.
pub(crate) const SILENT_FOR: Duration = Duration::from_secs(3);

/// How long a probed peer may stay silent before it is judged dead.
pub(crate) const PROBED_FOR: Duration = Duration::from_secs(6);

/// How many workers abandoned to calls that never returned end a peer.
pub(crate) const MOST_ABANDONED: u32 = 8;

/// How often the windows of the requests out are checked for a hang.
pub(crate) const HANG_CHECK: Duration = Duration::from_millis(500);

/// What Core's shell hands the driver.
#[derive(Debug)]
pub enum Input {
    /// A peer's message.
    Answer(PeerGeneration, Answer),
    /// A peer's message that did not decode.
    Undecoded(PeerGeneration),
    /// A peer's pipe ended, after every message it wrote.
    PipeEnded(PeerGeneration),
    /// A key was pressed.
    Pressed(Press),
    /// The hook deferred a key behind a held one.
    Deferred {
        /// The key.
        stroke: Stroke,
        /// Whether it was pressed, or else released.
        pressed: bool,
    },
    /// The hook dropped its line of keys.
    KeysReset,
    /// The shell did not send this request, since its window is hung.
    RefusedHung(RequestNumber),
    /// The windows of these requests are hung.
    Hung(Vec<RequestNumber>),
    /// A job's blocking work ended; `None` when it had not started in time.
    Worked(RequestNumber, Option<WorkDone>),
    /// The time of the last [`Effect::WakeAt`] came.
    Time,
    /// A probe to queue.
    Probe(probe::Job),
}

/// What the driver has Core's shell do, in order.
#[derive(Debug, PartialEq)]
pub enum Effect {
    /// Send a peer a message, unless this window of the request is hung.
    Send(PeerGeneration, ToPeer, Option<WindowHandle>),
    /// Close a peer's pipe.
    ClosePipe(PeerGeneration),
    /// Speak.
    Say(UtteranceId, KeySeq, Speech),
    /// Send the program these keys.
    SendKeys(Vec<SentTransition>),
    /// Find which of these requests' windows are hung.
    CheckHung(Vec<(RequestNumber, WindowHandle)>),
    /// Do this blocking work, unless this time has passed.
    Work(RequestNumber, ShellWork, Time),
    /// Wake the driver at this time, and at no other.
    WakeAt(Option<Time>),
    /// Log a decision.
    Log(Decision),
}

/// A decision of the driver's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    /// A peer's message was for a request Core no longer awaits.
    Late(RequestNumber),
    /// A peer's message broke the protocol.
    Malformed(PeerGeneration, Option<Malformed>),
    /// An item no feature takes.
    Untaken(RequestNumber),
    /// An arriving entry was dropped.
    Dropped(&'static str),
    /// A waiting entry ended without running.
    EndedWaiting(EndedWaiting),
    /// The front's request, or its blocking work, was withdrawn.
    Withdrawn(Stage, EndCause),
    /// A peer's generation ended.
    Ended(Peer, PeerGeneration),
    /// A served process ended, for this reason.
    ServeEnded(PeerGeneration),
    /// A defect of Core's own.
    Defect(Defect),
}

/// A defect of Core's own, on which the simulator fails a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Defect {
    /// A job waited on something other than its context; it was ended.
    StrayWait,
    /// A job asked again under a stage whose cause had just ended its
    /// request; it was ended.
    AskedAgain(Stage),
    /// An entry merged with one that was not waiting; it joined the line.
    MergedWithNone,
}

/// Core's driver.
pub struct Driver {
    core: Core,
    wanted: (Sender<Wanted>, Receiver<Wanted>),
    dropped: Receiver<Dropped>,
    /// The next check for hung windows, while a request is out.
    hang: Option<Due>,
    cancels: BTreeMap<PeerGeneration, Vec<(RequestNumber, CancelReason)>>,
    wake_at: Option<Time>,
    effects: Vec<Effect>,
}

/// What a dump shows of the driver.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dump {
    /// The stage the front entry waits at.
    front: Option<Stage>,
    /// The stages of the jobs paused under it, the last to resume first.
    paused: Vec<Option<Stage>>,
    /// How many entries wait.
    waiting: usize,
    /// The requests out, whoever owns them.
    requests: Vec<RequestNumber>,
    /// How many utterances records await.
    utterances: usize,
}

impl Dump {
    /// The stage the front entry waits at.
    #[must_use]
    pub const fn front(&self) -> Option<Stage> {
        self.front
    }

    /// The stages of the jobs paused under it, the last to resume first.
    #[must_use]
    pub fn paused(&self) -> &[Option<Stage>] {
        &self.paused
    }

    /// How many entries wait.
    #[must_use]
    pub const fn waiting(&self) -> usize {
        self.waiting
    }

    /// The requests out, whoever owns them.
    #[must_use]
    pub fn requests(&self) -> &[RequestNumber] {
        &self.requests
    }

    /// How many utterances records await.
    #[must_use]
    pub const fn utterances(&self) -> usize {
        self.utterances
    }
}

impl std::fmt::Debug for Driver {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.dump().fmt(formatter)
    }
}

impl Driver {
    /// Core as it starts, with the supervisor and the speech process up.
    #[must_use]
    pub fn new(now: Time) -> Self {
        let (drops, dropped) = channel();
        let mut driver = Self {
            core: Core::new(now, Timers::new(drops)),
            wanted: channel(),
            dropped,
            hang: None,
            cancels: BTreeMap::new(),
            wake_at: None,
            effects: Vec::new(),
        };
        for peer in [Peer::Supervisor, Peer::Speech] {
            let generation = PeerGeneration(driver.core.mint());
            let state = State::Up(driver.generation(generation));
            driver.core.links.open(generation, Link { peer, state });
        }
        if let Some(speech) = driver.serving(Peer::Speech) {
            driver.post_own(speech, Asked::Listen, Owner::Listen, None);
        }
        driver
    }

    /// The generation that serves `peer`, whose pipe carries its messages.
    #[must_use]
    pub fn serving(&self, peer: Peer) -> Option<PeerGeneration> {
        self.core.links.serving(peer)
    }

    /// Core's records.
    #[must_use]
    pub const fn core(&self) -> &Core {
        &self.core
    }

    /// What a dump shows.
    #[must_use]
    pub fn dump(&self) -> Dump {
        let mut paused = self.core.queue.paused_stages();
        paused.reverse();
        Dump {
            front: self.core.queue.front().and_then(|front| front.stage),
            paused,
            waiting: self.core.queue.len(),
            requests: self.core.links.requests().iter().map(|it| it.0).collect(),
            utterances: self.core.utterances.awaited(),
        }
    }

    /// Takes `input` at `now`, and runs what it lets run.
    pub fn step(&mut self, input: Input, now: Time) -> Vec<Effect> {
        self.core.now = now;
        self.take(input);
        self.take_dropped();
        while let Some((timer, timed)) = self.core.timers.fire(now) {
            self.fired(timed, WakeCause::Fired(timer));
            self.take_dropped();
        }
        self.run();
        self.write();
        std::mem::take(&mut self.effects)
    }

    fn log(&mut self, decision: Decision) {
        self.effects.push(Effect::Log(decision));
    }

    // Inputs.

    fn take(&mut self, input: Input) {
        match input {
            Input::Answer(from, answer) => self.answered(from, answer),
            Input::Undecoded(from) => {
                self.count(from, Fate::Refused);
                self.log(Decision::Malformed(from, None));
            }
            Input::PipeEnded(from) => self.end_generation(from),
            Input::Pressed(press) => self.pressed(press),
            Input::Deferred { stroke, pressed } => {
                let sent = self.core.keys.defer(stroke, pressed);
                self.send_keys(sent);
            }
            Input::KeysReset => self.core.keys.reset(),
            // It was never sent, so there is nothing to cancel.
            Input::RefusedHung(number) => {
                if let Some((out, _)) = self.core.links.take(number) {
                    self.deliver(out, number, None, Err(Unanswered::NotResponding));
                }
            }
            Input::Hung(numbers) => {
                for number in numbers {
                    self.withdraw(number, CancelReason::Withdrawn, Unanswered::NotResponding);
                }
            }
            Input::Worked(number, done) => self.worked(number, done),
            Input::Time => {}
            Input::Probe(job) => self.arrive(job.into(), EntryIds::default()),
        }
    }

    fn pressed(&mut self, press: Press) {
        self.core.queue.pressed(press.key);
        if let Some(stroke) = press.held {
            let at = after(self.core.now, RELEASE_AFTER);
            let release = self.core.timers.at(at, Timed::Key(press.key));
            self.core.keys.hold(press.key, stroke, release);
        }
    }

    fn send_keys(&mut self, sent: Vec<SentTransition>) {
        if !sent.is_empty() {
            self.effects.push(Effect::SendKeys(sent));
        }
    }

    fn pass(&mut self, key: KeySeq) {
        let sent = self.core.keys.pass(key);
        self.send_keys(sent);
    }

    /// Counts a message of `from`'s, which shows that it lives.
    fn count(&mut self, from: PeerGeneration, fate: Fate) {
        let silent = after(self.core.now, SILENT_FOR);
        let probed = after(self.core.now, PROBED_FOR);
        let Some(up) = self.core.links.up(from) else {
            return;
        };
        up.counted.count(fate);
        match &mut up.life {
            Life::Heard(due) => *due = self.core.timers.at(silent, Timed::Silent(from)),
            Life::Probed(barrier) => {
                let due = self.core.timers.at(probed, Timed::Request(*barrier));
                if let Some(out) = up.out.get_mut(barrier) {
                    out.due = Some(due);
                }
            }
        }
    }

    fn answered(&mut self, from: PeerGeneration, answer: Answer) {
        let number = answer.number;
        let Some(up) = self.core.links.up(from) else {
            // Its generation was judged dead, and its pipe closed.
            self.log(Decision::Late(number));
            return;
        };
        let opened = |out: &&mut Out| out.opening == Opening::Asked(number);
        if let Some(out) = up.out.values_mut().find(opened) {
            // The batch that opened a follow: the follow has its own ending.
            out.opening = Opening::Opened;
            self.count(from, Fate::Stepped);
            return;
        }
        if !up.out.contains_key(&number) {
            self.count(from, Fate::Late);
            self.log(Decision::Late(number));
            return;
        }
        match answer.parse() {
            Err(malformed) => {
                self.count(from, Fate::Refused);
                self.log(Decision::Malformed(from, Some(malformed)));
                let refused = Unanswered::Refused(Refusal::Malformed);
                self.withdraw(number, CancelReason::Withdrawn, refused);
            }
            Ok(answer) => {
                self.count(from, Fate::Stepped);
                match answer.part {
                    Part::Item { item, .. } => self.item(from, number, item),
                    Part::Final(outcome) => self.finished(from, number, outcome),
                }
            }
        }
    }

    fn finished(&mut self, from: PeerGeneration, number: RequestNumber, outcome: Outcome) {
        let Some((out, _)) = self.core.links.take(number) else {
            return;
        };
        let ending = match outcome {
            Outcome::Result(results) => Ok(results),
            Outcome::Refused(refusal) => Err(Unanswered::Refused(refusal)),
            Outcome::NotThere => Err(Unanswered::NotThere),
            Outcome::NotResponding => Err(Unanswered::NotResponding),
            Outcome::Ended(reason) => Err(Unanswered::Ended(reason)),
        };
        match out.owner {
            Owner::Front(_) | Owner::Record(..) => self.deliver(out, number, Some(from), ending),
            Owner::Serve(generation) => {
                self.log(Decision::ServeEnded(generation));
                // Once it is up, its pipe's end is what ends it.
                if self.core.links.up(generation).is_none() {
                    self.end_generation(generation);
                }
            }
            Owner::Listen => self.log(Decision::ServeEnded(from)),
            Owner::Barrier => self.judge(from, ending),
        }
    }

    /// Judges a probed peer by its answer.
    fn judge(&mut self, from: PeerGeneration, ending: Ending) {
        let step = ending.map(|results| results.steps.into_iter().next());
        let Ok(Some(StepOutcome::Done(Done::Barrier(vitals)))) = step else {
            self.log(Decision::Malformed(from, Some(Malformed::Kind)));
            self.kill(from);
            return;
        };
        if vitals.stalled || vitals.abandoned >= MOST_ABANDONED {
            self.kill(from);
        } else if let Some(up) = self.core.links.up(from) {
            let at = after(self.core.now, SILENT_FOR);
            up.life = Life::Heard(self.core.timers.at(at, Timed::Silent(from)));
        }
    }

    fn item(&mut self, from: PeerGeneration, number: RequestNumber, mut item: Item) {
        match item {
            Item::Started { pid: started } => {
                if let Some(Link {
                    state: State::Starting { pid, .. },
                    ..
                }) = self.served_by(number)
                {
                    *pid = Some(started);
                }
            }
            Item::Ready => self.ready(PeerGeneration(number)),
            Item::Mark { utterance, mark } => self.spoken(utterance, SpeechItem::Mark(mark)),
            Item::Ended { utterance } => self.spoken(utterance, SpeechItem::Ended),
            Item::Event(_) | Item::Process { .. } | Item::ProcessExited { .. } => {
                let mut ids = EntryIds::default();
                if let Item::Event(tell) = &mut item {
                    ids.bring(number, from, std::mem::take(&mut tell.ids));
                    if tell.kind == EventKind::Foreground
                        && let TellWindow::Found(facts) = &tell.window
                    {
                        let foreground = Foreground {
                            window: facts.window.handle,
                            owners: tell.owners.clone(),
                        };
                        self.foreground(foreground);
                    }
                }
                match features::told(item) {
                    Some(job) => self.arrive(job, ids),
                    None => self.log(Decision::Untaken(number)),
                }
            }
        }
    }

    /// The link of the process the `Serve` `number` asked for.
    fn served_by(&mut self, number: RequestNumber) -> Option<&mut Link> {
        self.core.links.get(PeerGeneration(number))
    }

    fn spoken(&mut self, utterance: UtteranceId, item: SpeechItem) {
        if let Some(key) = self.core.utterances.route(utterance, item) {
            let cause = WakeCause::Spoken { utterance, item };
            self.wake(key, cause, EntryIds::default());
        }
    }

    fn wake(&mut self, key: RecordKey, cause: WakeCause, ids: EntryIds) {
        let now = self.core.now;
        self.core.queue.wake(Wake { key, cause }, ids, now);
    }

    /// Queues `job` as its `arrive` says.
    fn arrive(&mut self, job: Job, ids: EntryIds) {
        match job.arrive(&self.core.queue_view()) {
            Arrival::Join(place) => self.core.queue.join(job, ids, place),
            Arrival::Merge(with) => {
                if let Err((job, ids)) = self.core.queue.merge(job, ids, with) {
                    self.log(Decision::Defect(Defect::MergedWithNone));
                    let back = self.core.queue_view().back();
                    self.core.queue.join(job, ids, back);
                }
            }
            Arrival::Drop(reason) => self.log(Decision::Dropped(reason)),
        }
    }

    /// The foreground changed: each waiting entry is judged by it.
    fn foreground(&mut self, foreground: Foreground) {
        let ended =
            self.core
                .queue
                .end_waiting(|job, _ids| match job.foreground_changed(&foreground) {
                    Stay::Stay => None,
                    Stay::End(reason) => Some(EndedWaiting::Foreground(reason)),
                });
        self.core.queue.foreground_told(foreground);
        self.ended_waiting(ended);
    }

    fn ended_waiting(&mut self, ended: Vec<(Job, EndedWaiting)>) {
        for (job, why) in ended {
            self.log(Decision::EndedWaiting(why));
            let mut passed = Vec::new();
            job.ended_waiting(
                why,
                &mut EndCx {
                    passed: &mut passed,
                },
            );
            for key in passed {
                self.pass(key);
            }
        }
    }

    // Timers and dropped tickets.

    fn fired(&mut self, timed: Timed, cause: WakeCause) {
        match timed {
            Timed::Record(key) => self.wake(key, cause, EntryIds::default()),
            Timed::Request(number) => {
                let barrier = self.core.links.requests().into_iter();
                let barrier = barrier
                    .filter(|(each, out)| *each == number && matches!(out.owner, Owner::Barrier))
                    .count();
                if barrier == 0 {
                    self.withdraw(number, CancelReason::Withdrawn, Unanswered::NotResponding);
                } else if let Some((_, Some(generation))) = self.core.links.take(number) {
                    self.kill(generation);
                }
            }
            Timed::Silent(generation) => {
                let at = after(self.core.now, PROBED_FOR);
                let asked = links::batch(
                    vec![verbatim_model::peer::batch::BatchStep {
                        op: step::Barrier {}.into(),
                        when: None,
                    }],
                    links::Table::new(),
                    generation,
                );
                if let Ok(batch) = asked {
                    let barrier =
                        self.post_own(generation, Asked::Batch(batch), Owner::Barrier, Some(at));
                    if let Some(up) = self.core.links.up(generation) {
                        up.life = Life::Probed(barrier);
                    }
                }
            }
            Timed::Key(key) => self.pass(key),
            Timed::Hang => {
                self.hang = None;
                let windows = self.checked();
                if !windows.is_empty() {
                    self.effects.push(Effect::CheckHung(windows));
                }
            }
        }
    }

    /// The requests out whose windows are checked for a hang: a follow has
    /// no due, and its worker absorbs the wait.
    fn checked(&self) -> Vec<(RequestNumber, WindowHandle)> {
        let requests = self.core.links.requests();
        let checked = requests.into_iter().filter_map(|(number, out)| {
            let window = out.window.filter(|_| out.opening == Opening::None)?;
            Some((number, window.handle))
        });
        checked.collect()
    }

    fn take_dropped(&mut self) {
        while let Ok(dropped) = self.dropped.try_recv() {
            match dropped {
                Dropped::Due(timer) => self.core.timers.cancel(timer),
                Dropped::Call(number) => {
                    if let Some((out, sent_to)) = self.core.links.take(number) {
                        self.cancel(&out, number, sent_to, CancelReason::Withdrawn);
                    }
                }
            }
        }
    }

    // Requests.

    /// Ends the request `number` from Core's side.
    fn withdraw(&mut self, number: RequestNumber, reason: CancelReason, why: Unanswered) {
        if let Some((out, sent_to)) = self.core.links.take(number) {
            self.cancel(&out, number, sent_to, reason);
            self.deliver(out, number, None, Err(why));
        }
    }

    /// Has the peer told, at the end of the step, that Core no longer
    /// awaits `out`.
    fn cancel(
        &mut self,
        out: &Out,
        number: RequestNumber,
        sent_to: Option<PeerGeneration>,
        reason: CancelReason,
    ) {
        if let Some(generation) = sent_to {
            let cancels = self.cancels.entry(generation).or_default();
            if let Opening::Asked(batch) = out.opening {
                cancels.push((batch, reason));
            }
            cancels.push((number, reason));
        }
    }

    /// Hands a request's owner its ending: the front entry at once, a
    /// record by its wake.
    fn deliver(
        &mut self,
        out: Out,
        number: RequestNumber,
        from: Option<PeerGeneration>,
        mut ending: Ending,
    ) {
        let mut ids = EntryIds::default();
        let brought = match &mut ending {
            Ok(Results { ids, .. }) => std::mem::take(ids),
            Err(_) => Vec::new(),
        };
        match out.owner {
            Owner::Front(deliver) => {
                if let (Some(from), Some(front)) = (from, self.core.queue.front_mut()) {
                    front.ids.bring(number, from, brought);
                }
                let delivered = deliver(ending);
                self.refused(from, &delivered);
                if let Some(front) = self.core.queue.front_mut() {
                    front.run.waits = Waits::Nothing;
                    front.run.withdrawn.clear();
                }
            }
            Owner::Record(key, _, deliver) => {
                if let Some(from) = from {
                    ids.bring(number, from, brought);
                }
                let delivered = deliver(ending);
                self.refused(from, &delivered);
                if let Some(outcome) = delivered.outcome {
                    let request = number;
                    self.wake(key, WakeCause::Answered { request, outcome }, ids);
                }
            }
            Owner::Serve(_) | Owner::Listen | Owner::Barrier => {}
        }
    }

    fn refused(&mut self, from: Option<PeerGeneration>, delivered: &Delivered) {
        if let (Some(from), Some(malformed)) = (from, delivered.malformed) {
            self.log(Decision::Malformed(from, Some(malformed)));
        }
    }

    /// Asks `peer` what the front entry or a record of its turn posed.
    fn ask(&mut self, peer: Peer, posed: Posed, due: Time, owned_by: Option<(RecordKey, Ends)>) {
        let serving = self.core.links.serving(peer);
        let asked = serving
            .ok_or(Unanswered::Ended(EndReason::PeerEnded))
            .and_then(|to| Ok((to, links::batch(posed.steps, posed.table, to)?)));
        let follow = posed.number != posed.sent_as;
        let at = (!follow).then_some(due);
        let mut out = Out {
            owner: match owned_by {
                Some((key, ends)) => Owner::Record(key, ends, posed.deliver),
                None => Owner::Front(posed.deliver),
            },
            window: posed.window,
            opening: if follow {
                Opening::Asked(posed.sent_as)
            } else {
                Opening::None
            },
            due: None,
        };
        match asked {
            Ok((generation, batch)) => {
                let due = |at| self.core.timers.at(at, Timed::Request(posed.number));
                out.due = at.map(due);
                let unsent = Unsent {
                    number: posed.number,
                    sent_as: posed.sent_as,
                    bound: at.map_or(Bound::Open, Bound::At),
                    ask: Asked::Batch(batch),
                    out,
                };
                self.post(generation, unsent);
            }
            Err(why) => self.deliver(out, posed.number, None, Err(why)),
        }
    }

    /// Asks for the driver itself.
    fn post_own(
        &mut self,
        generation: PeerGeneration,
        ask: Asked,
        owner: Owner,
        at: Option<Time>,
    ) -> RequestNumber {
        let number = match owner {
            // A served process's generation is its request's number.
            Owner::Serve(served) => served.0,
            _ => self.core.mint(),
        };
        let due = at.map(|at| self.core.timers.at(at, Timed::Request(number)));
        let unsent = Unsent {
            number,
            sent_as: number,
            bound: at.map_or(Bound::Open, Bound::At),
            ask,
            out: Out {
                owner,
                window: None,
                opening: Opening::None,
                due,
            },
        };
        self.post(generation, unsent);
        number
    }

    /// Sends a request, or keeps it until its peer is ready.
    fn post(&mut self, generation: PeerGeneration, unsent: Unsent) {
        if let Some(Link {
            state: State::Starting { waiting, .. },
            ..
        }) = self.core.links.get(generation)
        {
            waiting.push(unsent);
            return;
        }
        let held = self.held(generation);
        let Some(up) = self.core.links.up(generation) else {
            return;
        };
        let Unsent {
            number: ticket,
            sent_as: number,
            bound: due,
            ask,
            out,
        } = unsent;
        let window = out.window.filter(|_| out.opening == Opening::None);
        up.out.insert(ticket, out);
        let ask = Ask {
            number,
            due,
            held,
            ask,
        };
        let window = window.map(|window| window.handle);
        self.effects
            .push(Effect::Send(generation, ToPeer::Ask(ask), window));
    }

    /// What Core's records name of `generation`'s as a message is sent it.
    fn held(&mut self, generation: PeerGeneration) -> HeldView {
        let ids = named_of(&self.core, generation);
        let handled = self.core.links.up(generation).map(|up| {
            up.told = up.counted.through();
            up.told
        });
        HeldView {
            handled: handled.unwrap_or(Handled::NoneYet),
            ids,
        }
    }

    // Peers.

    fn generation(&mut self, generation: PeerGeneration) -> Generation {
        let at = after(self.core.now, SILENT_FOR);
        Generation {
            out: BTreeMap::new(),
            counted: Counted::default(),
            told: Handled::NoneYet,
            life: Life::Heard(self.core.timers.at(at, Timed::Silent(generation))),
        }
    }

    fn serve(&mut self, peer: Peer) {
        let (Some(role), Some(supervisor)) = (peer.role(), self.serving(Peer::Supervisor)) else {
            return;
        };
        let generation = PeerGeneration(self.core.mint());
        let state = State::Starting {
            pid: None,
            waiting: Vec::new(),
        };
        self.core.links.open(generation, Link { peer, state });
        self.post_own(
            supervisor,
            Asked::Serve(role),
            Owner::Serve(generation),
            None,
        );
    }

    /// Ends what a `Serve` runs: its pipe's end then ends its generation,
    /// unless it was never up.
    fn unserve(&mut self, generation: PeerGeneration) {
        if let Some((out, sent_to)) = self.core.links.take(generation.0) {
            self.cancel(&out, generation.0, sent_to, CancelReason::Withdrawn);
        }
        if self.core.links.up(generation).is_none() {
            self.end_generation(generation);
        }
    }

    /// The served process takes requests: it is sent what waited for it.
    fn ready(&mut self, generation: PeerGeneration) {
        let up = State::Up(self.generation(generation));
        let Some(link) = self.core.links.get(generation) else {
            return;
        };
        if let State::Starting { waiting, .. } = std::mem::replace(&mut link.state, up) {
            for unsent in waiting {
                self.post(generation, unsent);
            }
        }
    }

    /// Ends a peer judged dead.
    fn kill(&mut self, generation: PeerGeneration) {
        self.effects.push(Effect::ClosePipe(generation));
        self.end_generation(generation);
        self.unserve(generation);
    }

    /// A peer's generation ended: each request out to it is answered, and
    /// each waiting entry that names its ids ends.
    fn end_generation(&mut self, generation: PeerGeneration) {
        let Some(Link { peer, state }) = self.core.links.close(generation) else {
            return;
        };
        self.log(Decision::Ended(peer, generation));
        self.cancels.remove(&generation);
        let out: Vec<(RequestNumber, Out)> = match state {
            State::Up(up) => up.out.into_iter().collect(),
            State::Starting { waiting, .. } => {
                let unsent = waiting.into_iter();
                unsent.map(|unsent| (unsent.number, unsent.out)).collect()
            }
        };
        for (number, out) in out {
            self.deliver(
                out,
                number,
                None,
                Err(Unanswered::Ended(EndReason::PeerEnded)),
            );
        }
        let ended = self.core.queue.end_waiting(|_job, ids| {
            ids.holds_of(generation)
                .then_some(EndedWaiting::PeerEnded(generation))
        });
        self.ended_waiting(ended);
        self.arrive(Job::Peers(peers::Job::Ended(peer)), EntryIds::default());
    }

    /// Does what a job's change emitted, in order.
    fn emit(&mut self, emitted: Vec<Emit>) {
        for emit in emitted {
            match emit {
                Emit::Say(utterance, speech) => {
                    let front = self.core.queue.front();
                    let fence = front.map_or(KeySeq::NONE_YET, |front| front.fence);
                    self.effects.push(Effect::Say(utterance, fence, speech));
                }
                Emit::Push(job) => self.arrive(job, EntryIds::default()),
                Emit::Call(peer, key, ends, posed) => {
                    let due = after(self.core.now, HANDLING_DEADLINE);
                    self.ask(peer, posed, due, Some((key, ends)));
                }
                Emit::Serve(peer) => self.serve(peer),
                Emit::Unserve(peer) => {
                    if let Some(generation) = self.serving(peer) {
                        self.unserve(generation);
                    }
                }
                Emit::Pass(key) => self.pass(key),
            }
        }
    }

    /// Ends the step: sends what is owed the peers, and says when to wake.
    fn write(&mut self) {
        for (generation, cancelled) in std::mem::take(&mut self.cancels) {
            let held = self.held(generation);
            let cancel = ToPeer::Cancel(Cancel { cancelled, held });
            self.effects.push(Effect::Send(generation, cancel, None));
        }
        for generation in self.core.links.unacknowledged(WINDOW) {
            let held = self.held(generation);
            self.effects
                .push(Effect::Send(generation, ToPeer::Ack(held), None));
        }
        if self.checked().is_empty() {
            self.hang = None;
        } else if self.hang.is_none() {
            let at = after(self.core.now, HANG_CHECK);
            self.hang = Some(self.core.timers.at(at, Timed::Hang));
        }
        self.take_dropped();
        let wake_at = self.core.timers.next();
        if wake_at != self.wake_at {
            self.wake_at = wake_at;
            self.effects.push(Effect::WakeAt(wake_at));
        }
    }
}

/// Why a reader is told that `cause` ended a request.
const fn reason(cause: EndCause) -> CancelReason {
    match cause {
        EndCause::ForegroundLeft => CancelReason::ForegroundStop,
        EndCause::LaterKey | EndCause::PendingFocus => CancelReason::Withdrawn,
    }
}
