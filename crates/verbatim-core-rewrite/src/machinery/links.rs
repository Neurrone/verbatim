//! The peers Core asks: the driver's link to each, with the requests out to
//! it, and Core's own view of which are served
//! (`docs/design/rewrite/design.md`, "Core").

use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Weak};
use std::time::Duration;

use verbatim_model::Pid;
use verbatim_model::peer::batch::{Batch, BatchStep, MAX_NODES, Malformed, Results};
use verbatim_model::peer::plan::Prepared;
use verbatim_model::peer::{
    Asked, Asks, Bound, CancelReason, Counted, EndsAt, Handled, Id, NamesIds, Object,
    PeerGeneration, Program, Refusal, RequestNumber, Role, Time, Unanswered,
};
use verbatim_model::request::NodeWindow;

use super::tickets::{Due, Notice, Wake};
use super::turn::after;
use crate::core::NotSend;
use crate::features::RecordKey;

/// A process Core asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Peer {
    /// The supervisor.
    Supervisor,
    /// The speech process.
    Speech,
    /// The focus listener.
    Listener,
    /// The outpost of an application.
    Outpost(Pid),
}

impl Peer {
    /// The role the supervisor runs it in; `None` for a process that runs
    /// for as long as Core does.
    pub(super) const fn role(self) -> Option<Role> {
        match self {
            Self::Supervisor | Self::Speech => None,
            Self::Listener => Some(Role::Listener),
            Self::Outpost(pid) => Some(Role::Outpost(pid)),
        }
    }
}

/// How a request ended, with its result not yet parsed.
pub(crate) type Ending = Result<Results, Unanswered>;

/// What a request's ending gave.
pub(crate) struct Delivered<T> {
    /// The outcome, for a record's wake; nothing for a job, which has taken
    /// its own.
    pub(super) outcome: T,
    /// Why its result did not parse.
    pub(super) malformed: Option<Malformed>,
}

/// Parses a request's result and hands its outcome on.
pub(crate) type Deliver<T> = Box<dyn FnOnce(Ending) -> Delivered<T> + Send>;

/// A record's outcome, which its [`Call`](super::tickets::Call) reads.
pub(crate) type AnyOutcome = Box<dyn Any + Send>;

/// The objects a request's steps name; `None` for a reference that is not
/// Core's own, which only a defect could give a job.
pub(super) type Names = Vec<Option<Arc<Object>>>;

/// How many objects of one reader Core holds before it is logged: one full
/// read, the one it replaces, and everything else.
pub(super) const MOST_HELD: u32 = 3 * MAX_NODES;

/// A request made and not yet sent.
pub(crate) struct Posed<T> {
    /// The number its ticket awaits: the follow it opens, or else its own.
    pub(super) number: RequestNumber,
    /// The number it is sent under.
    pub(super) sent_as: RequestNumber,
    pub(super) steps: Vec<BatchStep>,
    pub(super) names: Names,
    /// The window it is judged by: that of the first object it names with
    /// one, or its own.
    pub(super) window: Option<NodeWindow>,
    pub(super) deliver: Deliver<T>,
}

impl<T> Posed<T> {
    /// The request of `asked`, under the first number and opening a follow
    /// under the second, whose outcome `deliver` hands on.
    pub(super) fn new<B: Asks>(
        asked: B,
        (number, opens): (RequestNumber, RequestNumber),
        notices: Sender<Notice>,
        deliver: impl FnOnce(Result<B::Answer, Unanswered>) -> T + Send + 'static,
    ) -> Self {
        let Prepared {
            mut steps,
            window,
            parse,
        } = asked.prepare(opens);
        let mut names = Names::new();
        steps.names_ids(&mut |named| names.push(named.release()));
        let judged_by = names.iter().flatten().find_map(|object| object.window());
        Self {
            number: match B::ENDS_AT {
                EndsAt::Batch => number,
                EndsAt::Follow => opens,
            },
            sent_as: number,
            steps,
            names,
            window: judged_by.or(window),
            deliver: Box::new(move |ending| {
                let mut malformed = None;
                let misread = Box::new(move || {
                    // With the driver gone there is no one to notice.
                    let _ = notices.send(Notice::Misread(number));
                });
                let outcome = ending.and_then(|results| {
                    parse(results, misread).map_err(|why| {
                        malformed = Some(why);
                        Unanswered::Refused(Refusal::Malformed)
                    })
                });
                Delivered {
                    outcome: deliver(outcome),
                    malformed,
                }
            }),
        }
    }
}

/// The batch of `steps`, which name objects of `generation` alone.
///
/// # Errors
///
/// "Not there" for an object of another generation, and refused for a batch
/// that breaks a rule of the protocol.
pub(super) fn batch(
    steps: Vec<BatchStep>,
    names: &Names,
    generation: PeerGeneration,
) -> Result<Batch, Unanswered> {
    let mut names = names.iter();
    if !names.all(|object| {
        object
            .as_ref()
            .is_some_and(|object| object.of() == generation)
    }) {
        return Err(Unanswered::NotThere);
    }
    Batch::new(steps).map_err(|_malformed| Unanswered::Refused(Refusal::Malformed))
}

/// Who awaits a request.
pub(crate) enum Owner {
    /// The front entry.
    Front(Deliver<()>),
    /// A record.
    Record(RecordKey, Deliver<AnyOutcome>),
    /// The driver, of a process it has the supervisor run.
    Serve(PeerGeneration),
    /// The driver, of the speech process.
    Listen(PeerGeneration),
    /// The driver, of a peer it probes.
    Ping(PeerGeneration),
}

/// A follow's opening, whose batch is answered beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Opening {
    /// The request opens no follow.
    None,
    /// The batch that opens it is unanswered.
    Asked(RequestNumber),
    /// It was answered.
    Opened,
}

/// A request out to a peer.
pub(crate) struct Out {
    pub(super) owner: Owner,
    /// The objects it names, which its reader keeps while it is out.
    pub(super) _names: Names,
    /// The program it is about.
    pub(super) program: Option<Program>,
    pub(super) window: Option<NodeWindow>,
    /// When it was sent, which one waiting for its peer has yet to be.
    pub(super) sent: Time,
    pub(super) opening: Opening,
    pub(super) due: Option<Due>,
}

/// What a request's call is about, by which one is in another's way.
#[derive(Clone, Copy, Debug)]
pub(super) struct About {
    pub(super) program: Program,
    pub(super) window: NodeWindow,
}

impl Out {
    /// What its call is about.
    pub(super) fn about(&self) -> Option<About> {
        Some(About {
            program: self.program?,
            window: self.window?,
        })
    }

    /// Its window, unless it opens a follow: a follow has no due, and its
    /// worker absorbs the wait.
    pub(super) fn judged_by(&self) -> Option<NodeWindow> {
        self.window.filter(|_| self.opening == Opening::None)
    }
}

impl fmt::Debug for Out {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self.owner {
            Owner::Front(_) => "Out(front)",
            Owner::Record(..) => "Out(record)",
            Owner::Serve(_) => "Out(serve)",
            Owner::Listen(_) => "Out(listen)",
            Owner::Ping(_) => "Out(ping)",
        })
    }
}

/// How the driver judges that a peer lives.
#[derive(Debug)]
pub(super) enum Life {
    /// It was heard from; it is probed once this comes.
    Heard(Due),
    /// It was probed, by this request.
    Probed(RequestNumber),
}

/// A request waiting for its peer to be ready.
#[derive(Debug)]
pub(super) struct Unsent {
    /// The number its ticket awaits.
    pub(super) number: RequestNumber,
    pub(super) sent_as: RequestNumber,
    pub(super) bound: Bound,
    pub(super) ask: Asked,
    pub(super) out: Out,
}

/// One generation of a peer, with everything out to it.
#[derive(Debug)]
pub(crate) struct Generation {
    pub(super) out: BTreeMap<RequestNumber, Out>,
    pub(super) counted: Counted,
    /// The `handled` of the last message sent to it.
    pub(super) told: Handled,
    pub(super) life: Life,
    /// The requests withdrawn whose calls may not have returned.
    pub(super) withdrawn: Vec<(RequestNumber, About)>,
    /// The requests it is to be told, at the end of the step, that Core no
    /// longer awaits.
    pub(super) cancels: Vec<(RequestNumber, CancelReason)>,
    /// The record of each object it brought, while a reference to it lives.
    pub(super) brought: Vec<Weak<Object>>,
    /// Whether it was logged that Core holds too many.
    pub(super) crowded: bool,
}

impl Generation {
    /// The ids of its objects that Core holds a reference to. One that
    /// arrived twice is held while either of its records lives.
    pub(super) fn held(&self) -> BTreeSet<Id> {
        let live = self.brought.iter().filter_map(Weak::upgrade);
        live.map(|object| object.id()).collect()
    }

    /// It answered the request `number` about `about`. A program's calls are
    /// made one at a time, in order, so those before it have returned.
    pub(super) fn returned(&mut self, number: RequestNumber, about: &About) {
        self.withdrawn
            .retain(|(older, of)| *older > number || of.program != about.program);
    }
}

/// Where a link's process stands.
#[derive(Debug)]
pub(super) enum State {
    /// It is being started.
    Starting {
        /// What it is asked once ready.
        waiting: Vec<Unsent>,
    },
    /// It takes requests.
    Up(Generation),
}

/// The driver's link to one generation of a peer.
#[derive(Debug)]
pub(crate) struct Link {
    pub(super) peer: Peer,
    pub(super) state: State,
}

/// The driver's links, by generation.
#[derive(Debug, Default)]
pub(crate) struct Links {
    links: BTreeMap<PeerGeneration, Link>,
    _not_send: NotSend,
}

impl Links {
    pub(super) fn open(&mut self, generation: PeerGeneration, link: Link) {
        self.links.insert(generation, link);
    }

    pub(super) fn close(&mut self, generation: PeerGeneration) -> Option<Link> {
        self.links.remove(&generation)
    }

    pub(super) fn get(&mut self, generation: PeerGeneration) -> Option<&mut Link> {
        self.links.get_mut(&generation)
    }

    /// The newest generation of `peer`, whose older ones are ending.
    pub(super) fn serving(&self, peer: Peer) -> Option<PeerGeneration> {
        self.links
            .iter()
            .rev()
            .find_map(|(generation, link)| (link.peer == peer).then_some(*generation))
    }

    /// The generation `generation`, once up.
    pub(super) fn up(&mut self, generation: PeerGeneration) -> Option<&mut Generation> {
        match &mut self.links.get_mut(&generation)?.state {
            State::Up(up) => Some(up),
            State::Starting { .. } => None,
        }
    }

    /// Every generation that is up.
    pub(super) fn all_up(&mut self) -> impl Iterator<Item = (PeerGeneration, &mut Generation)> {
        let links = self.links.iter_mut();
        links.filter_map(|(generation, link)| match &mut link.state {
            State::Up(up) => Some((*generation, up)),
            State::Starting { .. } => None,
        })
    }

    /// The requests a check judges, with their windows.
    pub(super) fn judged(&self) -> Vec<(RequestNumber, NodeWindow)> {
        let requests = self.requests().into_iter();
        requests
            .filter_map(|(number, out)| Some((number, out.judged_by()?)))
            .collect()
    }

    /// How many of each generation's objects Core holds.
    pub(super) fn held(&self) -> Vec<(PeerGeneration, usize)> {
        let links = self.links.iter();
        links
            .filter_map(|(generation, link)| match &link.state {
                State::Up(up) => Some((*generation, up.held().len())),
                State::Starting { .. } => None,
            })
            .collect()
    }

    /// Takes what each generation is to be told that Core no longer awaits.
    pub(super) fn take_cancels(
        &mut self,
    ) -> Vec<(PeerGeneration, Vec<(RequestNumber, CancelReason)>)> {
        let links = self.links.iter_mut();
        links
            .filter_map(|(generation, link)| match &mut link.state {
                State::Up(up) if !up.cancels.is_empty() => {
                    Some((*generation, std::mem::take(&mut up.cancels)))
                }
                State::Up(_) | State::Starting { .. } => None,
            })
            .collect()
    }

    /// The generations whose whole window Core has stepped since it last
    /// wrote to them.
    pub(super) fn unacknowledged(&self, window: u64) -> Vec<PeerGeneration> {
        let full = |link: &Link| match &link.state {
            State::Up(up) => up.counted.beyond(up.told) >= window,
            State::Starting { .. } => false,
        };
        self.links
            .iter()
            .filter_map(|(generation, link)| full(link).then_some(*generation))
            .collect()
    }

    /// The request `number`, once sent.
    pub(super) fn out(&mut self, number: RequestNumber) -> Option<&mut Out> {
        self.links
            .values_mut()
            .find_map(|link| match &mut link.state {
                State::Up(up) => up.out.get_mut(&number),
                State::Starting { .. } => None,
            })
    }

    /// Takes the request `number` out of its table, with the generation it
    /// was sent to, `None` for one never sent.
    pub(super) fn take(&mut self, number: RequestNumber) -> Option<(Out, Option<PeerGeneration>)> {
        for (generation, link) in &mut self.links {
            match &mut link.state {
                State::Up(up) => {
                    if let Some(out) = up.out.remove(&number) {
                        return Some((out, Some(*generation)));
                    }
                }
                State::Starting { waiting, .. } => {
                    let at = waiting.iter().position(|unsent| unsent.number == number);
                    if let Some(at) = at {
                        return Some((waiting.remove(at).out, None));
                    }
                }
            }
        }
        None
    }

    /// The number of each, and of each batch that is to open a follow.
    pub(super) fn awaited(&self) -> Vec<RequestNumber> {
        let batch = |out: &Out| match out.opening {
            Opening::Asked(batch) => Some(batch),
            Opening::None | Opening::Opened => None,
        };
        let numbers = |(number, out): (_, &Out)| [Some(number), batch(out)];
        let requests = self.requests().into_iter();
        requests.flat_map(numbers).flatten().collect()
    }

    /// Every request out or waiting to be sent.
    pub(super) fn requests(&self) -> Vec<(RequestNumber, &Out)> {
        let mut requests = Vec::new();
        for link in self.links.values() {
            match &link.state {
                State::Up(up) => requests.extend(up.out.iter().map(|(number, out)| (*number, out))),
                State::Starting { waiting, .. } => {
                    requests.extend(waiting.iter().map(|unsent| (unsent.number, &unsent.out)));
                }
            }
        }
        requests
    }
}

/// Core's view of whether a peer is served, changed only in turn.
#[derive(Debug)]
pub struct Serving {
    state: ServingState,
    /// When the supervisor was last asked to run it.
    since: Time,
    /// Its failures since the count last started again.
    failures: u32,
    _not_send: NotSend,
}

#[derive(Debug)]
enum ServingState {
    /// The supervisor was asked to run this generation of it.
    Served { by: PeerGeneration },
    /// It ended; it is run again once this comes.
    WaitingOut { until: Due },
}

/// How long the second failure's replacement waits, each further one twice
/// as long as the one before.
const FIRST_WAIT: Duration = Duration::from_secs(1);

/// The longest a replacement waits.
const LONGEST_WAIT: Duration = Duration::from_secs(30);

/// How long a peer runs for its failure to count as the first again.
const STAYED_UP: Duration = Duration::from_mins(1);

impl Serving {
    /// Counts the peer's failure at `now`; how long its replacement waits,
    /// nothing after the first.
    fn failed(&mut self, now: Time) -> Duration {
        if now >= after(self.since, STAYED_UP) {
            self.failures = 0;
        }
        self.failures = self.failures.saturating_add(1);
        match self.failures {
            1 => Duration::ZERO,
            failures => {
                let doubled = 2_u32.saturating_pow(failures.saturating_sub(2));
                FIRST_WAIT.saturating_mul(doubled).min(LONGEST_WAIT)
            }
        }
    }
}

/// The peers Core wants run.
#[derive(Debug, Default)]
pub struct Peers {
    serving: BTreeMap<Peer, Serving>,
    _not_send: NotSend,
}

impl Peers {
    /// Whether Core wants the peer run.
    #[must_use]
    pub fn wants(&self, peer: Peer) -> bool {
        self.serving.contains_key(&peer)
    }

    /// The supervisor is asked to run the peer.
    pub(super) fn served(&mut self, peer: Peer, by: PeerGeneration, now: Time) {
        let failures = self.serving.get(&peer).map_or(0, |before| before.failures);
        let serving = Serving {
            state: ServingState::Served { by },
            since: now,
            failures,
            _not_send: NotSend::default(),
        };
        self.serving.insert(peer, serving);
    }

    /// The peer's owner is gone.
    pub(super) fn gone(&mut self, peer: Peer) {
        self.serving.remove(&peer);
    }

    /// This generation of the peer ended; how long its replacement waits,
    /// `None` when Core wants none run or has another already.
    pub(super) fn failed(
        &mut self,
        peer: Peer,
        generation: PeerGeneration,
        now: Time,
    ) -> Option<Duration> {
        let serving = self.serving.get_mut(&peer)?;
        matches!(serving.state, ServingState::Served { by } if by == generation)
            .then(|| serving.failed(now))
    }

    /// The peer is run again once `until` comes.
    pub(super) fn wait_out(&mut self, peer: Peer, until: Due) {
        if let Some(serving) = self.serving.get_mut(&peer) {
            serving.state = ServingState::WaitingOut { until };
        }
    }

    /// Whether `wake` says the peer's wait is over.
    pub(super) fn waited_out(&self, peer: Peer, wake: Wake) -> bool {
        matches!(
            self.serving.get(&peer).map(|serving| &serving.state),
            Some(ServingState::WaitingOut { until }) if until.take_fired(wake).is_some()
        )
    }
}
