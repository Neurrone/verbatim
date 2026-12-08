//! What one reader does that the other never does: the jobs its workers
//! run beside a batch's steps and releases, what they give, and what it
//! asks of its process and is answered. A reader's role is its message to
//! Core, as its message set is its pair's (`docs/design/protocol.md`,
//! change 3), so the listener's root cannot be given what only an outpost's
//! workers find, nor an outpost's what only the listener's do.

use std::fmt::Debug;

use verbatim_model::peer::{FromListener, FromOutpost, ProcessRun, RequestNumber};

use crate::arena::Names;
use crate::event::{CheckedEvent, EventCheck};
use crate::ids::Ids;
use crate::outbox::Outgoing;
use crate::platform::{Call, Platform};
use crate::registration::Following;
use crate::run::Run;
use crate::worker::{OpenedFollow, Outcome, OutpostJob, Worker};

/// A reader's role, named by the message it writes Core.
pub trait Role: Outgoing + Sized {
    /// The jobs only its workers run.
    type Job<E: Debug>: Debug;
    /// What those jobs give.
    type Done<E: Debug>: Debug;
    /// What only it asks of its process.
    type Asks<E: Debug>: Debug;
    /// What its process answers of those.
    type Answer: Debug;

    /// The request a job of its own is for, `None` for one of no request.
    fn request<E: Debug>(job: &Self::Job<E>) -> Option<RequestNumber>;

    /// The elements a job of its own is lent.
    fn lent<E: Clone + Debug>(job: &Self::Job<E>, ids: &Ids<E>) -> Names<E>;

    /// The batch a job of its own holds, which is discarded when its request
    /// is taken back before the job runs.
    fn taken_back<E: Debug>(job: Self::Job<E>) -> Option<Run>;

    /// Runs a job of its own on `worker`, which is lent `names`.
    fn run<P: Platform>(
        worker: &mut Worker<P>,
        job: Self::Job<P::Element>,
        names: &Names<P::Element>,
    ) -> Outcome<P::Element, Self>;

    /// Lets go of what a job of its own gave, on its worker's thread.
    fn let_go<E: Debug>(done: Self::Done<E>);
}

/// What only the listener asks of its process.
#[derive(Debug)]
pub enum ListenerAsks {
    /// Have the registration thread register for the desktop's events,
    /// after everything asked of it before, and answer once it has.
    RegisterDesktop,
    /// Report when a process exits: at once for one that has, even when its
    /// id is another's now.
    Await(ProcessRun),
}

/// What the listener's process answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListenerAnswer {
    /// Whether the desktop's registration was made: its one answer.
    Registered(Call<()>),
    /// A run it awaits exited, or was gone as its wait opened.
    Exited(ProcessRun),
}

/// What only an outpost asks of its process.
#[derive(Debug)]
pub enum OutpostAsks<E> {
    /// Have the registration thread register for a follow's events, after
    /// everything asked of it before, and answer once it has.
    Register(Following<E>),
    /// Have the registration thread remove a follow's registration, after
    /// everything asked of it before, with no answer.
    Unregister(RequestNumber),
}

/// What an outpost's process answers: whether a follow's registration was
/// made, its one answer. Even one that failed may have registered some of
/// its elements, so its follow still owes its removal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FollowRegistered {
    /// The follow's request.
    pub number: RequestNumber,
    /// Whether it was made.
    pub made: Call<()>,
}

impl Role for FromListener {
    type Job<E: Debug> = Box<EventCheck<E>>;
    type Done<E: Debug> = Box<CheckedEvent<E>>;
    type Asks<E: Debug> = ListenerAsks;
    type Answer = ListenerAnswer;

    fn request<E: Debug>(_: &Self::Job<E>) -> Option<RequestNumber> {
        None
    }

    fn lent<E: Clone + Debug>(check: &Self::Job<E>, ids: &Ids<E>) -> Names<E> {
        ids.kept(&check.runtime_id)
    }

    fn taken_back<E: Debug>(_: Self::Job<E>) -> Option<Run> {
        None
    }

    fn run<P: Platform>(
        worker: &mut Worker<P>,
        check: Self::Job<P::Element>,
        names: &Names<P::Element>,
    ) -> Outcome<P::Element, Self> {
        Outcome::Own(Box::new(check.run(&mut worker.platform, names)))
    }

    fn let_go<E: Debug>(checked: Self::Done<E>) {
        drop(checked.element.arrive());
    }
}

impl Role for FromOutpost {
    type Job<E: Debug> = OutpostJob;
    type Done<E: Debug> = OpenedFollow<E>;
    type Asks<E: Debug> = OutpostAsks<E>;
    type Answer = FollowRegistered;

    fn request<E: Debug>(job: &Self::Job<E>) -> Option<RequestNumber> {
        Some(match job {
            OutpostJob::Look(run, _) => run.number,
            OutpostJob::Open(opening) => opening.number,
        })
    }

    fn lent<E: Clone + Debug>(job: &Self::Job<E>, ids: &Ids<E>) -> Names<E> {
        match job {
            OutpostJob::Look(run, _) => ids.lent(run.ids()),
            OutpostJob::Open(opening) => ids.lent(opening.ids()),
        }
    }

    fn taken_back<E: Debug>(job: Self::Job<E>) -> Option<Run> {
        match job {
            OutpostJob::Look(run, _) => Some(run),
            // A follow's opening holds nothing yet.
            OutpostJob::Open(_) => None,
        }
    }

    fn run<P: Platform>(
        worker: &mut Worker<P>,
        job: Self::Job<P::Element>,
        names: &Names<P::Element>,
    ) -> Outcome<P::Element, Self> {
        match job {
            OutpostJob::Look(run, look) => Outcome::Ran(worker.look(run, look, names)),
            OutpostJob::Open(opening) => Outcome::Own(worker.open(&opening, names)),
        }
    }

    fn let_go<E: Debug>(opened: Self::Done<E>) {
        if let Ok(opened) = opened.opened {
            for followed in opened.elements {
                drop(followed.element.arrive());
            }
        }
    }
}
