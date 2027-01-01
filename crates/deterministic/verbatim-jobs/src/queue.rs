//! What waits, and what runs next: [`Queue`], the part that is saved, and
//! [`Jobs`], the jobs themselves, which are not.

use std::collections::VecDeque;
use std::sync::mpsc::Sender;

use verbatim_protocol::peer::Time;

use super::Urgency;
use super::pump::{By, Order, Pump, Unsorted};

/// An entry's number, counted up as entries arrive.
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Default,
    serde::Serialize,
    serde::Deserialize,
)]
pub struct EntryId(u64);

impl EntryId {
    /// Before the first entry's.
    pub const NONE_YET: Self = Self(0);
}

/// The round: the entries one pump runs, none of which is replaced.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Round {
    /// The round that runs, to its last entry: none past it runs before a
    /// pump.
    Open { last: EntryId },
    /// Entries joined while nothing ran, claimed for the coming round,
    /// which begins at the pump: none of them is replaced meanwhile.
    Claimed { last: EntryId },
    /// The pump's job is the front: the round closes at its end, holding
    /// what it queued and what joined while it ran.
    Pumping,
}

impl Default for Round {
    fn default() -> Self {
        Self::Open {
            last: EntryId::NONE_YET,
        }
    }
}

impl Round {
    /// Whether `entry` is of the round and may run, as none may yet while it
    /// is claimed or pumped.
    fn runs(self, entry: EntryId) -> bool {
        match self {
            Self::Open { last } => entry <= last,
            Self::Claimed { .. } | Self::Pumping => false,
        }
    }

    /// Whether a newer entry may replace `entry`: only one past it.
    fn past(self, entry: EntryId) -> bool {
        match self {
            Self::Open { last } | Self::Claimed { last } => entry > last,
            Self::Pumping => false,
        }
    }
}

/// The queue's records, which hold no job, so that they can be saved: the
/// numbers, the round, and the pump's request with what it is to sort.
#[derive(Debug)]
pub struct Queue<B, D> {
    last: EntryId,
    /// The round: none of it is replaced, and a paused job waits for all
    /// of it.
    round: Round,
    pump: Pump<B, D>,
    /// The order of the next request for a pump or job ready to run ahead.
    order: Order,
}

impl<B, D> Default for Queue<B, D> {
    fn default() -> Self {
        Self::from_parts(
            EntryId::NONE_YET,
            Round::default(),
            Pump::Idle,
            Order::default(),
        )
    }
}

/// What the pump finds to do.
enum Pumps {
    /// What was heard is to be sorted, by a job.
    Sorts,
    /// Nothing: the round opens on what waits.
    Opens,
    /// None is due.
    NotDue,
}

impl<B, D> Queue<B, D> {
    /// The last entry, the round, the pump's request and the order of the next
    /// one, for its user to save. Their types have no name outside.
    #[must_use]
    pub const fn parts(&self) -> (EntryId, &Round, &Pump<B, D>, &Order) {
        (self.last, &self.round, &self.pump, &self.order)
    }

    /// The queue whose parts [`Self::parts`] gave, restored.
    #[must_use]
    pub const fn from_parts(last: EntryId, round: Round, pump: Pump<B, D>, order: Order) -> Self {
        Self {
            last,
            round,
            pump,
            order,
        }
    }

    /// The next entry's id.
    const fn next_id(&mut self) -> EntryId {
        self.last = EntryId(self.last.0.saturating_add(1));
        self.last
    }

    /// The last entry that joined or began.
    #[must_use]
    pub const fn last(&self) -> EntryId {
        self.last
    }

    /// The timer of a delayed pump that `which` knows fired: it is due now.
    pub fn pump_due(&mut self, which: impl FnOnce(&D) -> bool) {
        let since = self.order.stamp();
        if let Pump::Asked { by, .. } = &mut self.pump
            && let By::At(timer) = by
            && which(timer)
        {
            *by = By::Now { since };
        }
    }

    /// What the next pump is to sort.
    #[must_use]
    pub const fn unsorted(&self) -> Option<&B> {
        match &self.pump {
            Pump::Asked {
                unsorted: Unsorted::Heard(heard),
                ..
            } => Some(heard),
            Pump::Asked { .. } | Pump::Idle => None,
        }
    }

    /// The same, to be written.
    pub const fn unsorted_mut(&mut self) -> Option<&mut B> {
        match &mut self.pump {
            Pump::Asked {
                unsorted: Unsorted::Heard(heard),
                ..
            } => Some(heard),
            Pump::Asked { .. } | Pump::Idle => None,
        }
    }

    /// Takes what the next pump is to sort, which it then finds none of: its
    /// request stands, or is over if the pump's own job takes this.
    pub fn take_unsorted(&mut self) -> Option<B> {
        let Pump::Asked { by, unsorted } = &mut self.pump else {
            return None;
        };
        let taken = std::mem::take(unsorted).heard();
        if matches!(by, By::Pumping) {
            self.pump = Pump::Idle;
        }
        taken
    }

    /// Drops what the next pump is to sort, if `which` says so: what it was.
    /// The request stands.
    pub fn drop_unsorted(&mut self, which: impl FnOnce(&B) -> bool) -> Option<B> {
        let Pump::Asked { unsorted, .. } = &mut self.pump else {
            return None;
        };
        match unsorted {
            Unsorted::Heard(heard) if which(heard) => std::mem::take(unsorted).heard(),
            Unsorted::Heard(_) | Unsorted::Empty => None,
        }
    }

    /// The round opens on all that joined.
    const fn open_round(&mut self) {
        self.round = Round::Open { last: self.last };
    }

    /// Whether the pump due now was asked for before the job that became ready
    /// to run ahead at `ahead`.
    fn pump_before(&self, ahead: Order) -> bool {
        matches!(
            &self.pump,
            Pump::Asked { by: By::Now { since }, .. } if *since < ahead
        )
    }

    /// The pump's job is over: what it left unsorted is for a pump a delay after
    /// its round, as at once would run one that always leaves it without end.
    fn pump_over(&mut self) {
        if let Pump::Asked { by, unsorted } = &mut self.pump
            && matches!(by, By::Pumping)
        {
            match unsorted {
                Unsorted::Heard(_) => *by = By::AfterRound,
                Unsorted::Empty => self.pump = Pump::Idle,
            }
        }
    }

    /// Starts the pump if it is due now that the round has run out. One asked
    /// to come after the round starts its delay, by the timer `timer` makes.
    fn start_pump(&mut self, timer: impl FnOnce() -> D) -> Pumps {
        let Pump::Asked { by, unsorted } = &mut self.pump else {
            return Pumps::NotDue;
        };
        match by {
            By::AfterRound => {
                *by = By::At(timer());
                Pumps::NotDue
            }
            By::At(_) | By::Pumping => Pumps::NotDue,
            By::Now { .. } => match unsorted {
                Unsorted::Heard(_) => {
                    *by = By::Pumping;
                    self.round = Round::Pumping;
                    Pumps::Sorts
                }
                Unsorted::Empty => {
                    self.pump = Pump::Idle;
                    self.open_round();
                    Pumps::Opens
                }
            },
        }
    }
}

/// Where a job stands that replaces a waiting one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stands {
    /// In the place of the one it replaces.
    InItsPlace,
    /// Behind every entry, as one that replaces none.
    Behind,
}

/// An entry waiting in the queue.
#[derive(Debug)]
struct Waiting<J> {
    id: EntryId,
    placed: Placed,
    job: J,
}

/// Where an entry joined.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Placed {
    /// Behind every entry, in a round to come.
    Back,
    /// Ahead of every entry, to run in the round that runs.
    Front,
}

/// The place of the one job that runs.
#[derive(Debug)]
enum Slot<F, O> {
    /// No job runs.
    Empty,
    /// The job is out with its user, which runs it to its next wait, and has
    /// asked this meanwhile.
    Runs(Asks<O>),
    /// It stands at the front, for what it waits for.
    Waits(F, Wait<O>),
    /// It stands at the front, its wait over.
    GoesOn(F, Chain),
}

/// When the chain of waits began that a job's next wait goes on with, if it
/// has one.
type Chain = Option<Time>;

/// What the job that runs asked last, which holds once it stops.
#[derive(Debug)]
enum Asks<O> {
    /// Nothing.
    Nothing(Chain),
    /// To wait.
    Wait(Wait<O>),
    /// To pause until what `runs` names has run, when `resume` is told.
    Pause { resume: Sender<()>, runs: Pause },
}

/// What a job waits for, and when that, or the chain of waits it is of, began.
#[derive(Debug)]
struct Wait<O> {
    on: O,
    began: Time,
}

/// What a pause runs before its job goes on.
#[derive(Debug)]
enum Pause {
    /// What waits as it begins.
    Round,
    /// Only these entries.
    Only(Vec<EntryId>),
}

/// A job paused while what was pending runs, since `since`.
#[derive(Debug)]
struct Paused<F> {
    front: F,
    resume: Sender<()>,
    runs: Runs,
    since: Time,
}

/// What a paused job waits to run.
#[derive(Debug)]
enum Runs {
    /// Every entry of the round, and one that joined first.
    Round,
    /// Only the entries `only`. `before` is the round this pause widened, set
    /// back as the job resumes.
    Only { only: Vec<EntryId>, before: Round },
}

/// The jobs: those that wait, those ready to run ahead of them, the one at the
/// front and those paused under it.
#[derive(Debug)]
pub struct Jobs<J, A, F, O> {
    waiting: VecDeque<Waiting<J>>,
    /// Those ready to run ahead, in the order they became so: NVDA's
    /// `wx.CallLater`, each runs at the next point where no job runs, ahead of
    /// the waiting entries.
    ahead: VecDeque<(Order, A)>,
    front: Slot<F, O>,
    paused: Vec<Paused<F>>,
}

/// A job is out with its user, which says how it stopped with this, to the
/// [`Jobs`] that gave it, since nothing in it says which did. Only
/// [`Jobs::next`] makes one:
///
/// ```compile_fail,E0423
/// let out = verbatim_jobs::Out(());
/// ```
///
/// It is good for one telling:
///
/// ```compile_fail,E0382
/// let mut queue = verbatim_jobs::Queue::<(), ()>::default();
/// let mut jobs = verbatim_jobs::Jobs::<(), (), (), ()>::default();
/// if let Ok((out, _)) = jobs.next(&mut queue, || ()) {
///     jobs.ended(&mut queue, out);
///     jobs.ended(&mut queue, out);
/// }
/// ```
#[derive(Debug)]
#[must_use = "nothing else runs until the job is told of"]
pub struct Out(());

/// Why nothing runs next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Idle {
    /// The front waits.
    Waits,
    /// Nothing is left to run.
    Nothing,
    /// A job is out, and how it stopped was not told: its user's fault.
    StillOut,
}

/// What runs next ([`Jobs::next`]), to its next wait or its end, one that
/// starts once its user has made it what a started job is.
#[derive(Debug)]
pub enum Next<J, A, F> {
    /// The front, whose wait is over.
    GoesOn(F),
    /// The job paused last, all that it waited for having run since `since`.
    Resumes {
        /// The job.
        front: F,
        /// When it paused.
        since: Time,
    },
    /// An entry that waited, as this one.
    Starts(EntryId, J),
    /// A job that was ready to run ahead, as this entry.
    StartsAhead(EntryId, A),
    /// A job of its user's that sorts what was heard ([`Queue::unsorted`]), as
    /// this entry: a pump, whose round opens as that job ends.
    Pumps(EntryId),
}

impl<J, A, F, O> Default for Jobs<J, A, F, O> {
    fn default() -> Self {
        Self {
            waiting: VecDeque::new(),
            ahead: VecDeque::new(),
            front: Slot::Empty,
            paused: Vec::new(),
        }
    }
}

// What runs next, and how it stopped.
impl<J, A, F, O> Jobs<J, A, F, O> {
    /// What runs next. The front runs on alone until it ends or pauses. Then
    /// comes a job ready to run ahead, unless a pump asked for before it is
    /// due and nothing else is left to run before it; then what the job
    /// paused last waits for, and that job; or, with none paused, the open
    /// round, and the pump that opens the next. A delayed pump asked for
    /// during the round starts its delay by the timer `timer` makes.
    ///
    /// # Errors
    ///
    /// Why nothing runs, which changes nothing.
    pub fn next<B, D>(
        &mut self,
        queue: &mut Queue<B, D>,
        timer: impl FnOnce() -> D,
    ) -> Result<(Out, Next<J, A, F>), Idle> {
        match std::mem::replace(&mut self.front, Slot::Empty) {
            Slot::GoesOn(front, chain) => {
                self.front = Slot::Runs(Asks::Nothing(chain));
                return Ok((Out(()), Next::GoesOn(front)));
            }
            waits @ Slot::Waits(..) => {
                self.front = waits;
                return Err(Idle::Waits);
            }
            runs @ Slot::Runs(_) => {
                self.front = runs;
                return Err(Idle::StillOut);
            }
            Slot::Empty => {}
        }
        let next = self.ready(queue).or_else(|| match queue.start_pump(timer) {
            Pumps::Sorts => Some(Next::Pumps(queue.next_id())),
            Pumps::Opens => self.ready(queue),
            Pumps::NotDue => None,
        });
        let Some(next) = next else {
            return Err(Idle::Nothing);
        };
        self.front = Slot::Runs(Asks::Nothing(None));
        Ok((Out(()), next))
    }

    /// What runs before the next pump, with no job at the front.
    fn ready<B, D>(&mut self, queue: &mut Queue<B, D>) -> Option<Next<J, A, F>> {
        let entry = self.runnable(queue.round);
        let only_pump = entry.is_none() && self.paused.is_empty();
        let ahead = self
            .ahead
            .pop_front_if(|(order, _)| !(only_pump && queue.pump_before(*order)));
        if let Some((_, job)) = ahead {
            return Some(Next::StartsAhead(queue.next_id(), job));
        }
        if let Some(entry) = entry.and_then(|at| self.waiting.remove(at)) {
            return Some(Next::Starts(entry.id, entry.job));
        }
        let paused = self.paused.pop()?;
        if let Runs::Only { before, .. } = paused.runs {
            queue.round = before;
        }
        // The job waits at its pause, holding the receiver.
        let _ = paused.resume.send(());
        Some(Next::Resumes {
            front: paused.front,
            since: paused.since,
        })
    }

    /// Where the first entry waits that runs now, the round being `round`:
    /// what the job paused last waits for, or what the round holds. A job
    /// paused inside another's pause began a later round, which held what the
    /// outer one waits for too.
    fn runnable(&self, round: Round) -> Option<usize> {
        let mut waiting = self.waiting.iter();
        match self.paused.last().map(|paused| &paused.runs) {
            Some(Runs::Only { only, .. }) => waiting.position(|entry| only.contains(&entry.id)),
            Some(Runs::Round) | None => {
                waiting.position(|entry| entry.placed == Placed::Front || round.runs(entry.id))
            }
        }
    }

    /// The job that ran ended. If it was the pump's, the round opens on what it
    /// queued and what joined while it ran.
    pub fn ended<B, D>(&mut self, queue: &mut Queue<B, D>, Out(()): Out) {
        if !matches!(self.front, Slot::Runs(_)) {
            return;
        }
        self.front = Slot::Empty;
        if queue.round == Round::Pumping {
            queue.open_round();
        }
        // The pump's job starts with none paused, so it ends with none, and one
        // that ends over a paused job is not the pump's.
        if self.paused.is_empty() {
            queue.pump_over();
        }
    }

    /// The job that ran, `front`, stopped at `now`: it stands at the front
    /// until its wait is over, or goes under it if it asked to pause, until
    /// what waits now and nothing that arrives later has run. One that asked
    /// for neither can never go on: it has ended, and is given back to be let go
    /// of.
    #[must_use = "a job given back can never go on"]
    pub fn stopped<B, D>(
        &mut self,
        queue: &mut Queue<B, D>,
        out: Out,
        front: F,
        now: Time,
    ) -> Option<F> {
        match std::mem::replace(&mut self.front, Slot::Empty) {
            Slot::Runs(Asks::Wait(wait)) => {
                self.front = Slot::Waits(front, wait);
                None
            }
            Slot::Runs(Asks::Pause { resume, runs }) => {
                let runs = match runs {
                    Pause::Round => Runs::Round,
                    Pause::Only(only) => Runs::Only {
                        only,
                        before: queue.round,
                    },
                };
                queue.open_round();
                self.paused.push(Paused {
                    front,
                    resume,
                    runs,
                    since: now,
                });
                None
            }
            other @ (Slot::Runs(Asks::Nothing(_))
            | Slot::Empty
            | Slot::Waits(..)
            | Slot::GoesOn(..)) => {
                self.front = other;
                self.ended(queue, out);
                Some(front)
            }
        }
    }
}

// What the job that runs waits for. With none out there is none to wait, and
// what was asked is given back as the error.
impl<J, A, F, O> Jobs<J, A, F, O> {
    /// The job that runs waits for `on` from `now`, which ends the chain of its
    /// waits.
    ///
    /// # Errors
    ///
    /// `on`, with no job out.
    pub fn waits(&mut self, on: O, now: Time) -> Result<(), O> {
        let Slot::Runs(asked) = &mut self.front else {
            return Err(on);
        };
        *asked = Asks::Wait(Wait { on, began: now });
        Ok(())
    }

    /// The job that runs waits for `on`, in the chain of its last wait or from
    /// `now`: when the chain began.
    ///
    /// # Errors
    ///
    /// `on`, with no job out.
    pub fn waits_on(&mut self, on: O, now: Time) -> Result<Time, O> {
        let Slot::Runs(asked) = &mut self.front else {
            return Err(on);
        };
        let began = if let Asks::Nothing(Some(began)) = asked {
            *began
        } else {
            now
        };
        *asked = Asks::Wait(Wait { on, began });
        Ok(began)
    }

    /// The next wait of the job that runs goes on with the chain that began at
    /// `start`.
    ///
    /// # Errors
    ///
    /// `start`, with no job out, or one that has asked already.
    pub const fn chain_from(&mut self, start: Time) -> Result<(), Time> {
        let Slot::Runs(Asks::Nothing(chain)) = &mut self.front else {
            return Err(start);
        };
        *chain = Some(start);
        Ok(())
    }

    /// The job that runs pauses as it stops, which its user has it do at once,
    /// until what waits has run; `resume` is then told.
    ///
    /// # Errors
    ///
    /// `resume`, with no job out.
    pub fn pause(&mut self, resume: Sender<()>) -> Result<(), Sender<()>> {
        self.pauses(resume, Pause::Round)
    }

    /// The same, until what waits that `which` names has run, and nothing
    /// else.
    ///
    /// # Errors
    ///
    /// `resume`, with no job out.
    pub fn pause_for(
        &mut self,
        resume: Sender<()>,
        which: impl Fn(&J) -> bool,
    ) -> Result<(), Sender<()>> {
        let back = self
            .waiting
            .iter()
            .filter(|entry| entry.placed == Placed::Back);
        let only = back.filter(|entry| which(&entry.job)).map(|entry| entry.id);
        let runs = Pause::Only(only.collect());
        self.pauses(resume, runs)
    }

    fn pauses(&mut self, resume: Sender<()>, runs: Pause) -> Result<(), Sender<()>> {
        let Slot::Runs(asked) = &mut self.front else {
            return Err(resume);
        };
        *asked = Asks::Pause { resume, runs };
        Ok(())
    }

    /// What the front waits for, or is about to, and when that began.
    #[must_use]
    pub const fn awaited(&self) -> Option<(&O, Time)> {
        match &self.front {
            Slot::Waits(_, wait) | Slot::Runs(Asks::Wait(wait)) => Some((&wait.on, wait.began)),
            Slot::Runs(Asks::Nothing(_) | Asks::Pause { .. }) | Slot::Empty | Slot::GoesOn(..) => {
                None
            }
        }
    }

    /// Ends what the front waits for, if `which`, given it and when it began,
    /// says so: both, for its user to hand the job what ended it. Its next wait
    /// goes on with the chain if `chain` says so of it.
    pub fn end_wait(
        &mut self,
        which: impl FnOnce(&O, Time) -> bool,
        chain: impl FnOnce(&O) -> bool,
    ) -> Option<(O, Time)> {
        let (on, began) = self.awaited()?;
        if !which(on, began) {
            return None;
        }
        let chain = chain(on).then_some(began);
        let (slot, wait) = match std::mem::replace(&mut self.front, Slot::Empty) {
            Slot::Waits(front, wait) => (Slot::GoesOn(front, chain), Some(wait)),
            Slot::Runs(Asks::Wait(wait)) => (Slot::Runs(Asks::Nothing(chain)), Some(wait)),
            slot @ (Slot::Runs(_) | Slot::Empty | Slot::GoesOn(..)) => (slot, None),
        };
        self.front = slot;
        wait.map(|wait| (wait.on, wait.began))
    }
}

// What joins, and the pump it asks for.
impl<J, A, F, O> Jobs<J, A, F, O> {
    /// Queues `job` behind every entry.
    pub fn join<B, D>(&mut self, queue: &mut Queue<B, D>, job: J) {
        let id = queue.next_id();
        self.joins(queue, id, self.waiting.len(), job);
    }

    /// Queues `job` ahead of every entry, to run in the round that runs.
    pub fn join_first<B, D>(&mut self, queue: &mut Queue<B, D>, job: J) {
        self.waiting.push_front(Waiting {
            id: queue.next_id(),
            placed: Placed::Front,
            job,
        });
    }

    /// Queues `job`, standing as `stands` says, in place of those that wait
    /// that it `replaces`, none of them of the current round, and gives those.
    /// Either way it is the newer job.
    pub fn join_over<B, D>(
        &mut self,
        queue: &mut Queue<B, D>,
        job: J,
        stands: Stands,
        replaces: impl Fn(&J) -> bool,
    ) -> Vec<J> {
        let round = queue.round;
        let replaced = |entry: &Waiting<J>| round.past(entry.id) && replaces(&entry.job);
        // What waits is looked through only once for one that replaces
        // nothing.
        let Some(at) = self.waiting.iter().position(replaced) else {
            self.join(queue, job);
            return Vec::new();
        };
        let first = self.waiting.get(at).map(|entry| entry.id);
        let waiting = std::mem::take(&mut self.waiting).into_iter();
        let (gone, kept): (VecDeque<_>, _) = waiting.partition(replaced);
        self.waiting = kept;
        match (stands, first) {
            // Every entry before it stayed, so its place is the same.
            (Stands::InItsPlace, Some(id)) => self.joins(queue, id, at, job),
            (Stands::InItsPlace, None) | (Stands::Behind, _) => self.join(queue, job),
        }
        gone.into_iter().map(|entry| entry.job).collect()
    }

    /// Queues `job` as `id`, at `at`. One that joins while nothing runs is
    /// claimed for the coming round, as an idle queue began its round at once,
    /// so the pump's delay adds no merging.
    fn joins<B, D>(&mut self, queue: &mut Queue<B, D>, id: EntryId, at: usize, job: J) {
        if !self.round_runs(queue) {
            queue.round = Round::Claimed { last: queue.last };
        }
        let placed = Placed::Back;
        self.waiting.insert(at, Waiting { id, placed, job });
    }

    /// `job` is ready to run ahead, behind those ready before it.
    pub fn ready_ahead<B, D>(&mut self, queue: &mut Queue<B, D>, job: A) {
        self.ahead.push_back((queue.order.stamp(), job));
    }

    /// Whether a round of `queue` runs: a job at the front or paused, the
    /// pump's, or an entry of the open round waiting. A job that is out with
    /// its user is not at the front.
    fn round_runs<B, D>(&self, queue: &Queue<B, D>) -> bool {
        let mut waiting = self.waiting.iter();
        self.front().is_some()
            || !self.paused.is_empty()
            || queue.round == Round::Pumping
            || waiting.any(|entry| queue.round.runs(entry.id))
    }

    /// A pump is asked for, as `asks` says, NVDA's `requestPump`
    /// (`core.py` 1180 to 1199): at once; or, from no request, at the timer
    /// `timer` makes when nothing runs, and that long after the round's end
    /// when one does. A later delayed request moves no due.
    pub fn ask_pump<B, D>(
        &self,
        queue: &mut Queue<B, D>,
        asks: Urgency,
        timer: impl FnOnce() -> D,
    ) {
        let (by, unsorted) = self.asked(queue, asks, timer);
        queue.pump = Pump::Asked { by, unsorted };
    }

    /// The same, for something heard: `add` is given what the pump is to sort
    /// already, and gives that with what was heard added to it.
    pub fn ask_pump_for<B, D, R>(
        &self,
        queue: &mut Queue<B, D>,
        asks: Urgency,
        timer: impl FnOnce() -> D,
        add: impl FnOnce(Option<B>) -> (B, R),
    ) -> R {
        let (by, unsorted) = self.asked(queue, asks, timer);
        let (heard, added) = add(unsorted.heard());
        let unsorted = Unsorted::Heard(heard);
        queue.pump = Pump::Asked { by, unsorted };
        added
    }

    /// When the pump runs once `asks` asked for it, and what it is to sort,
    /// taken from the request, which is left for the caller to set.
    fn asked<B, D>(
        &self,
        queue: &mut Queue<B, D>,
        asks: Urgency,
        timer: impl FnOnce() -> D,
    ) -> (By<D>, Unsorted<B>) {
        let (by, unsorted) = match std::mem::take(&mut queue.pump) {
            Pump::Idle => (None, Unsorted::Empty),
            Pump::Asked { by, unsorted } => (Some(by), unsorted),
        };
        let by = match (asks, by) {
            (Urgency::Now, Some(now @ By::Now { .. })) => now,
            (Urgency::Now, None | Some(By::At(_) | By::AfterRound | By::Pumping)) => By::Now {
                since: queue.order.stamp(),
            },
            (Urgency::Delayed, None) if !self.round_runs(queue) => By::At(timer()),
            // A request during the pump runs another after it, as NVDA's
            // `Notify` clears its request first (`core.py` 1003 to 1006).
            (Urgency::Delayed, None | Some(By::Pumping)) => By::AfterRound,
            (Urgency::Delayed, Some(by @ (By::Now { .. } | By::At(_) | By::AfterRound))) => by,
        };
        (by, unsorted)
    }

    /// Drops what waits that `which` names.
    pub fn forget(&mut self, which: impl Fn(&J) -> bool) {
        self.waiting.retain(|entry| !which(&entry.job));
    }
}

// What there is, for its user's own questions.
impl<J, A, F, O> Jobs<J, A, F, O> {
    /// What waits, but for what is ready to run ahead.
    pub fn waiting(&self) -> impl Iterator<Item = &J> {
        self.waiting.iter().map(|entry| &entry.job)
    }

    /// What is ready to run ahead.
    pub fn ahead(&self) -> impl Iterator<Item = &A> {
        self.ahead.iter().map(|(_, job)| job)
    }

    /// Whether one that joined first waits.
    #[must_use]
    pub fn first_waits(&self) -> bool {
        let mut waiting = self.waiting.iter();
        waiting.any(|entry| entry.placed == Placed::Front)
    }

    /// The front, while it is not out with its user: what ends a wait may come
    /// with none.
    #[must_use]
    pub const fn front(&self) -> Option<&F> {
        match &self.front {
            Slot::Waits(front, _) | Slot::GoesOn(front, _) => Some(front),
            Slot::Empty | Slot::Runs(_) => None,
        }
    }

    /// The paused jobs, the first to resume first.
    pub fn paused(&self) -> impl Iterator<Item = &F> {
        self.paused.iter().rev().map(|paused| &paused.front)
    }

    /// Whether a job is paused for some of what waited alone
    /// ([`Self::pause_for`]).
    #[must_use]
    pub fn paused_for_some(&self) -> bool {
        let mut paused = self.paused.iter();
        paused.any(|paused| matches!(paused.runs, Runs::Only { .. }))
    }

    /// Takes the front and every paused job out, to be dropped once its user
    /// has let go of the records they use.
    pub fn take_started(&mut self) -> Vec<F> {
        let front = match std::mem::replace(&mut self.front, Slot::Empty) {
            Slot::Waits(front, _) | Slot::GoesOn(front, _) => Some(front),
            none @ (Slot::Empty | Slot::Runs(_)) => {
                self.front = none;
                None
            }
        };
        let paused = self.paused.drain(..).map(|paused| paused.front);
        front.into_iter().chain(paused).collect()
    }
}
