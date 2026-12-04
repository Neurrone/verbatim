//! The driver: Core's one step, which takes an input at once, on the
//! driver's own records, and then runs the queue's jobs until each waits
//! (`docs/design/rewrite/design.md`, "Core's queue and its async rules").

use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{
    Batch, Done, Following, MOST_ABANDONED, Malformed, Results, StepOutcome,
};
use verbatim_model::peer::{
    AbortedBy, Answer, Ask, Asked, Bound, Cancel, CancelReason, Counted, EndReason, Fate, Handled,
    HeldView, Item, Outcome, Part, PeerGeneration, Refusal, RequestNumber, Time, ToPeer,
    Unanswered, WINDOW,
};
use verbatim_model::request::NodeWindow;
use verbatim_model::stroke::{SentTransition, Stroke};
use verbatim_model::tell::{Payload, TellWindow};
use verbatim_model::{HANDLING_DEADLINE, KeySeq, UtteranceId, WindowHandle};

use super::cx::Wanted;
use super::ids::{EntryIds, named_of};
use super::keys::{HeldKey, Press, RELEASE_AFTER};
use super::links::{
    self, Deliver, Delivered, Ending, Generation, Life, Link, Opening, Out, Owner, Peer, Posed,
    State, Unsent,
};
use super::peers;
use super::queue::{Arrival, EndedWaiting, Entry, Foreground, Policy, Stay, Tag, Waits};
use super::speech::{Speech, SpeechItem};
use super::tickets::{Due, Notice, Timed, Timers, Wake, WakeCause};
use super::turn::{Emit, after};
use super::work::{ShellWork, WorkDone};
use crate::core::Core;
use crate::features::{self, Job, RecordKey, Stage, probe};

mod runner;

/// How long a peer may be silent before it is probed.
pub(crate) const SILENT_FOR: Duration = Duration::from_secs(3);

/// How long a probed peer may stay silent before it is judged dead.
pub(crate) const PROBED_FOR: Duration = Duration::from_secs(6);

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
    /// A key was pressed, which this job handles, if any. The job owns the
    /// key if the hook held it.
    Pressed(Press, Option<probe::Job>),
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
    /// Give up on the worker doing this blocking work.
    AbandonWork(RequestNumber),
    /// Wake the driver once, at this time, and at no other.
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
    /// A newer job with this tag replaced a queued one.
    Superseded(Tag),
    /// A waiting entry ended without running.
    EndedWaiting(EndedWaiting),
    /// The front's read, or its blocking work, was aborted.
    Aborted(Stage, AbortedBy),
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
    /// A plan broke a rule of the protocol, so this request was never sent.
    Plan(RequestNumber),
    /// A job read this request's answers through another plan's handle.
    Misread(RequestNumber),
    /// A job acted on what it had read here, which changed across its wait
    /// at this stage.
    #[cfg(feature = "sim")]
    Carried(&'static std::panic::Location<'static>, Option<Stage>),
}

/// Core's driver.
pub struct Driver {
    core: Core,
    wanted: (Sender<Wanted>, Receiver<Wanted>),
    notices: Receiver<Notice>,
    /// The next check for hung windows, while a request is out.
    hang: Option<Due>,
    wake_at: Option<Time>,
    effects: Vec<Effect>,
    /// Whether what jobs have read is changed as each pumps.
    #[cfg(feature = "sim")]
    disturbs: bool,
}

/// What a dump shows of the driver.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dump {
    /// The stage the front entry waits at.
    front: Option<Stage>,
    /// The request it awaits.
    awaited: Option<RequestNumber>,
    /// The stages of the jobs paused under it, the last to resume first.
    paused: Vec<Option<Stage>>,
    /// How many entries wait.
    waiting: usize,
    /// The requests out, whoever owns them, with each batch that is to open a
    /// follow.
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

    /// The request the front entry awaits.
    #[must_use]
    pub const fn awaited(&self) -> Option<RequestNumber> {
        self.awaited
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

    /// The requests out, whoever owns them, with each batch that is to open a
    /// follow.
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
        let (notice, notices) = channel();
        let mut driver = Self {
            core: Core::new(now, Timers::new(notice)),
            wanted: channel(),
            notices,
            hang: None,
            wake_at: None,
            effects: Vec::new(),
            #[cfg(feature = "sim")]
            disturbs: false,
        };
        for peer in [Peer::Supervisor, Peer::Speech] {
            let generation = PeerGeneration(driver.core.mint());
            let state = State::Up(driver.generation(generation));
            driver.core.links.open(generation, Link { peer, state });
        }
        if let Some(speech) = driver.serving(Peer::Speech) {
            driver.post_own(speech, Asked::Listen, Owner::Listen(speech), None);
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
        let front = self.core.queue.front();
        Dump {
            front: front.and_then(|front| front.stage),
            awaited: front.and_then(|front| match front.run.waits {
                Waits::Answer(number) => Some(number),
                Waits::Nothing | Waits::Work(..) => None,
            }),
            paused,
            waiting: self.core.queue.len(),
            requests: self.core.links.awaited(),
            utterances: self.core.utterances.awaited(),
        }
    }

    /// When the earliest timer is due.
    #[must_use]
    pub fn next_due(&self) -> Option<Time> {
        self.core.timers.next()
    }

    /// Has each pump also run a job that changes what the pumping one read.
    #[cfg(feature = "sim")]
    #[must_use]
    pub const fn disturbing(mut self) -> Self {
        self.disturbs = true;
        self
    }

    /// Takes `input` at `now`, and runs what it lets run.
    pub fn step(&mut self, input: Input, now: Time) -> Vec<Effect> {
        self.core.now = now;
        if matches!(input, Input::Time) {
            // The wake asked for has come, so the next one is asked anew.
            self.wake_at = None;
        }
        self.take(input);
        self.take_notices();
        while let Some((timer, timed)) = self.core.timers.fire(now) {
            self.fired(timed, WakeCause::Fired(timer));
            self.take_notices();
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
            Input::Pressed(press, job) => self.pressed(press, job),
            Input::Deferred { stroke, pressed } => {
                let sent = self.core.keys.defer(stroke, pressed);
                self.send_keys(sent);
            }
            Input::KeysReset => self.core.keys.reset(),
            // It was never sent, so there is nothing to cancel.
            Input::RefusedHung(number) => {
                self.settle(number, EndedBy::Shell, Err(Unanswered::NotResponding));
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

    fn pressed(&mut self, press: Press, job: Option<probe::Job>) {
        self.core.queue.pressed(press.key);
        let held = press.held.map(|stroke| {
            let at = after(press.at, RELEASE_AFTER);
            let release = self.core.timers.at(at, Timed::Key(press.key));
            self.core.keys.hold(press.key, stroke, release);
            HeldKey::new(press.key, self.core.timers.drops())
        });
        if let Some(job) = job {
            self.arrive(job.owning(held).into(), EntryIds::default());
        }
    }

    fn send_keys(&mut self, sent: Vec<SentTransition>) {
        if !sent.is_empty() {
            self.effects.push(Effect::SendKeys(sent));
        }
    }

    /// Sends the held key `key`, whose job let it go or whose time ran out.
    fn let_go(&mut self, key: KeySeq) {
        let sent = self.core.keys.let_go(key);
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
        let opens = |(_, out): &(&RequestNumber, &Out)| out.opening == Opening::Asked(number);
        if let Some(follow) = up.out.iter().find(opens).map(|(follow, _)| *follow) {
            self.count(from, Fate::Stepped);
            self.opened(follow, answer.part);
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
                    Part::Final(outcome) => {
                        self.settle(number, EndedBy::Peer(from), ending(outcome));
                    }
                }
            }
        }
    }

    /// The batch that opens `follow` was answered: the follow has its own
    /// ending, unless it was never opened.
    fn opened(&mut self, follow: RequestNumber, part: Part) {
        if let Some(out) = self.core.links.out(follow) {
            out.opening = Opening::Opened;
        }
        let step = match part {
            Part::Final(outcome) => ending(outcome).map(|results| results.steps.into_iter().next()),
            Part::Item { .. } => Err(Unanswered::Refused(Refusal::Malformed)),
        };
        let why = match step {
            Ok(Some(StepOutcome::Done(Done::Follow(Following::Opened)))) => return,
            Ok(Some(StepOutcome::Refused(_))) => Unanswered::Refused(Refusal::Unsupported),
            Ok(Some(StepOutcome::NotThere(_))) => Unanswered::NotThere,
            Ok(Some(StepOutcome::Failed)) => Unanswered::Ended(EndReason::FollowEnded),
            Ok(Some(StepOutcome::Done(_) | StepOutcome::Skipped) | None) => {
                Unanswered::Refused(Refusal::Malformed)
            }
            Err(why) => why,
        };
        self.withdraw(follow, CancelReason::Withdrawn, why);
    }

    /// Judges a probed peer by how its probe ended.
    fn judge(&mut self, probed: PeerGeneration, ending: Ending) {
        let at = after(self.core.now, SILENT_FOR);
        let Some(up) = self.core.links.up(probed) else {
            // Its end is what ended the probe.
            return;
        };
        let step = ending.map(|results| results.steps.into_iter().next());
        match step {
            Ok(Some(StepOutcome::Done(Done::Barrier(vitals))))
                if !vitals.stalled && vitals.abandoned < MOST_ABANDONED =>
            {
                up.life = Life::Heard(self.core.timers.at(at, Timed::Silent(probed)));
            }
            Ok(Some(StepOutcome::Done(Done::Barrier(_)))) | Err(_) => self.kill(probed),
            Ok(_) => {
                self.log(Decision::Malformed(probed, Some(Malformed::Kind)));
                self.kill(probed);
            }
        }
    }

    fn item(&mut self, from: PeerGeneration, number: RequestNumber, mut item: Item) {
        match item {
            // What it is asked waits for its `Ready`.
            Item::Started { .. } => {}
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
                    if let Payload::DesktopSwitch {
                        input_desktop_open: false,
                    } = tell.payload
                    {
                        // The keys held were not for the desktop in front.
                        self.core.keys.reset();
                    }
                }
                match features::told(item) {
                    Some(job) => self.arrive(job, ids),
                    None => self.log(Decision::Untaken(number)),
                }
            }
        }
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
            Arrival::Join(place) => {
                if let (Some(tag), Policy::SupersedeQueued) = (job.tag(), job.policy()) {
                    for _ in 0..self.core.queue.supersede(tag) {
                        self.log(Decision::Superseded(tag));
                    }
                }
                self.core.queue.join(job, ids, place);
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

    fn ended_waiting(&mut self, ended: Vec<EndedWaiting>) {
        let ended = ended.into_iter().map(Decision::EndedWaiting);
        self.effects.extend(ended.map(Effect::Log));
    }

    // Timers and dropped tickets.

    fn fired(&mut self, timed: Timed, cause: WakeCause) {
        match timed {
            Timed::Record(key) => self.wake(key, cause, EntryIds::default()),
            Timed::Request(number) => {
                self.withdraw(number, CancelReason::Withdrawn, Unanswered::NotResponding);
            }
            Timed::Silent(generation) => {
                let at = after(self.core.now, PROBED_FOR);
                let barrier = self.post_own(
                    generation,
                    Asked::Batch(Batch::barrier()),
                    Owner::Barrier(generation),
                    Some(at),
                );
                if let Some(up) = self.core.links.up(generation) {
                    up.life = Life::Probed(barrier);
                }
            }
            Timed::Key(key) => self.let_go(key),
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

    fn take_notices(&mut self) {
        while let Ok(notice) = self.notices.try_recv() {
            match notice {
                Notice::Due(timer) => self.core.timers.cancel(timer),
                Notice::Key(key) => self.let_go(key),
                // Its record has let it go, so there is no one to answer.
                Notice::Call(number) => {
                    if let Some((out, sent_to)) = self.core.links.take(number) {
                        self.cancel(&out, number, sent_to, CancelReason::Withdrawn);
                    }
                }
                Notice::Misread(number) => self.log(Decision::Defect(Defect::Misread(number))),
            }
        }
    }

    // Requests.

    /// Ends the request `number` from Core's side.
    fn withdraw(&mut self, number: RequestNumber, reason: CancelReason, why: Unanswered) {
        self.settle(number, EndedBy::Core(reason), Err(why));
    }

    /// Ends the request `number`, if it is out, and hands its owner that
    /// ending.
    fn settle(&mut self, number: RequestNumber, by: EndedBy, ending: Ending) {
        let Some((out, sent_to)) = self.core.links.take(number) else {
            return;
        };
        let from = match by {
            EndedBy::Peer(from) => {
                if let (Some(window), Some(up)) = (out.window, self.core.links.up(from)) {
                    // A window's requests are answered in their order, so the
                    // calls of those before it have returned.
                    up.withdrawn.retain(|(withdrawn, of)| {
                        *withdrawn > number || of.handle != window.handle
                    });
                }
                Some(from)
            }
            EndedBy::Core(reason) => {
                self.cancel(&out, number, sent_to, reason);
                None
            }
            EndedBy::Shell => None,
        };
        self.deliver(out, number, from, ending);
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
        if let Some(up) = sent_to.and_then(|generation| self.core.links.up(generation)) {
            let in_front = |window: &NodeWindow| {
                let front = self.core.queue.foreground();
                front.is_some_and(|front| front.holds(window))
            };
            let batch = match out.opening {
                Opening::None => Some(number),
                Opening::Asked(batch) => Some(batch),
                Opening::Opened => None,
            };
            let left = out
                .window
                .filter(in_front)
                .and_then(|window| Some((batch?, window)));
            if let (CancelReason::Withdrawn, Some(left)) = (reason, left) {
                up.withdrawn.push(left);
            }
            if let Opening::Asked(batch) = out.opening {
                up.cancels.push((batch, reason));
            }
            up.cancels.push((number, reason));
        }
    }

    /// Hands a request's owner its one ending: the front entry and the driver
    /// at once, a record by its wake.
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
                self.refused(from, deliver(ending).malformed);
                if let Some(front) = self.core.queue.front_mut() {
                    front.run.waits = Waits::Nothing;
                }
            }
            Owner::Record(key, _, deliver) => {
                if let Some(from) = from {
                    ids.bring(number, from, brought);
                }
                let Delivered { outcome, malformed } = deliver(ending);
                self.refused(from, malformed);
                let request = number;
                self.wake(key, WakeCause::Answered { request, outcome }, ids);
            }
            Owner::Serve(generation) => {
                self.log(Decision::ServeEnded(generation));
                // Once it is up, its pipe's end is what ends it.
                if self.core.links.up(generation).is_none() {
                    self.end_generation(generation);
                }
            }
            Owner::Listen(speech) => self.log(Decision::ServeEnded(speech)),
            Owner::Barrier(probed) => self.judge(probed, ending),
        }
    }

    fn refused(&mut self, from: Option<PeerGeneration>, malformed: Option<Malformed>) {
        if let (Some(from), Some(malformed)) = (from, malformed) {
            self.log(Decision::Malformed(from, Some(malformed)));
        }
    }

    /// Asks `peer` what the front entry or a record of its turn posed, whose
    /// outcome `owner` takes.
    fn ask<T>(
        &mut self,
        peer: Peer,
        posed: Posed<T>,
        due: Time,
        owner: impl FnOnce(Deliver<T>) -> Owner,
    ) {
        let serving = self.core.links.serving(peer);
        let asked = serving
            .ok_or(Unanswered::Ended(EndReason::PeerEnded))
            .and_then(|to| Ok((to, links::batch(posed.steps, posed.table, to)?)));
        let follow = posed.number != posed.sent_as;
        let at = (!follow).then_some(due);
        let mut out = Out {
            owner: owner(posed.deliver),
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
            Err(why) => {
                if why == Unanswered::Refused(Refusal::Malformed) {
                    self.log(Decision::Defect(Defect::Plan(posed.sent_as)));
                }
                self.deliver(out, posed.number, None, Err(why));
            }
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
        let Unsent {
            number: ticket,
            sent_as: number,
            bound: due,
            ask,
            out,
        } = unsent;
        let window = out.window.filter(|_| out.opening == Opening::None);
        let held = match window {
            // The shell may refuse to send it, so it tells the peer nothing
            // for certain.
            Some(_) => self.held(generation),
            None => self.tell_held(generation),
        };
        let Some(up) = self.core.links.up(generation) else {
            let ended = Unanswered::Ended(EndReason::PeerEnded);
            self.deliver(out, ticket, None, Err(ended));
            return;
        };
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
        let up = self.core.links.up(generation);
        HeldView {
            handled: up.map_or(Handled::NoneYet, |up| up.counted.through()),
            ids,
        }
    }

    /// The same, in a message sure to be sent.
    fn tell_held(&mut self, generation: PeerGeneration) -> HeldView {
        let held = self.held(generation);
        if let Some(up) = self.core.links.up(generation) {
            up.told = held.handled;
        }
        held
    }

    // Peers.

    fn generation(&mut self, generation: PeerGeneration) -> Generation {
        let at = after(self.core.now, SILENT_FOR);
        Generation {
            out: BTreeMap::new(),
            counted: Counted::default(),
            told: Handled::NoneYet,
            withdrawn: Vec::new(),
            cancels: Vec::new(),
            life: Life::Heard(self.core.timers.at(at, Timed::Silent(generation))),
        }
    }

    fn serve(&mut self, peer: Peer, generation: PeerGeneration) {
        let (Some(role), Some(supervisor)) = (peer.role(), self.serving(Peer::Supervisor)) else {
            return;
        };
        let state = State::Starting {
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
        let why = Unanswered::Ended(EndReason::ProcessExited);
        self.withdraw(generation.0, CancelReason::Withdrawn, why);
    }

    /// The served process takes requests: it is sent what waited for it.
    fn ready(&mut self, generation: PeerGeneration) {
        let Some(Link {
            state: State::Starting { waiting, .. },
            ..
        }) = self.core.links.get(generation)
        else {
            return;
        };
        let waiting = std::mem::take(waiting);
        let up = State::Up(self.generation(generation));
        if let Some(link) = self.core.links.get(generation) {
            link.state = up;
        }
        for unsent in waiting {
            self.post(generation, unsent);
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
        self.arrive(
            peers::Job::Ended(peer, generation).into(),
            EntryIds::default(),
        );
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
                Emit::Push(job, ids) => self.arrive(job, ids),
                Emit::Call(peer, key, ends, posed) => {
                    let due = after(self.core.now, HANDLING_DEADLINE);
                    self.ask(peer, posed, due, |deliver| {
                        Owner::Record(key, ends, deliver)
                    });
                }
                Emit::Serve(peer, generation) => self.serve(peer, generation),
                Emit::Unserve(peer) => {
                    if let Some(generation) = self.serving(peer) {
                        self.unserve(generation);
                    }
                }
                Emit::Pass(key) => {
                    let sent = self.core.keys.pass(key.number());
                    self.send_keys(sent);
                }
            }
        }
    }

    /// Ends the step: sends what is owed the peers, and says when to wake.
    fn write(&mut self) {
        for (generation, cancelled) in self.core.links.take_cancels() {
            let held = self.tell_held(generation);
            let cancel = ToPeer::Cancel(Cancel { cancelled, held });
            self.effects.push(Effect::Send(generation, cancel, None));
        }
        for generation in self.core.links.unacknowledged(WINDOW) {
            let held = self.tell_held(generation);
            self.effects
                .push(Effect::Send(generation, ToPeer::Ack(held), None));
        }
        if self.checked().is_empty() {
            self.hang = None;
        } else if self.hang.is_none() {
            let at = after(self.core.now, HANG_CHECK);
            self.hang = Some(self.core.timers.at(at, Timed::Hang));
        }
        self.take_notices();
        let wake_at = self.core.timers.next();
        if wake_at != self.wake_at {
            self.wake_at = wake_at;
            self.effects.push(Effect::WakeAt(wake_at));
        }
    }
}

/// What ended a request.
#[derive(Clone, Copy)]
enum EndedBy {
    /// Its peer answered it.
    Peer(PeerGeneration),
    /// The shell did not send it.
    Shell,
    /// Core no longer awaits it, for this reason, which its peer is told.
    Core(CancelReason),
}

/// How a request ended, by its outcome.
fn ending(outcome: Outcome) -> Ending {
    match outcome {
        Outcome::Result(results) => Ok(results),
        Outcome::Refused(refusal) => Err(Unanswered::Refused(refusal)),
        Outcome::NotThere => Err(Unanswered::NotThere),
        Outcome::NotResponding => Err(Unanswered::NotResponding),
        Outcome::Ended(reason) => Err(Unanswered::Ended(reason)),
    }
}

/// Why a reader is told that `by` aborted a read.
const fn reason(by: AbortedBy) -> CancelReason {
    match by {
        AbortedBy::ForegroundLeft => CancelReason::ForegroundStop,
        AbortedBy::Command | AbortedBy::Focus => CancelReason::Withdrawn,
    }
}
