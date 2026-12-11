//! What one reader does that the other never does: the jobs its workers
//! run beside a batch's steps and releases, what they give, and what it
//! asks of its process and is answered. A reader's role is its message to
//! Core, as its message set is its pair's (`docs/design/protocol.md`,
//! change 3), so the listener's root cannot be given what only an outpost's
//! workers find, nor an outpost's what only the listener's do.

use std::fmt::Debug;

use verbatim_protocol::peer::{FromListener, FromOutpost, ProcessRun, RequestNumber};

use crate::arena::Names;
use crate::event::{CheckedEvent, EventCheck, Heard};
use crate::ids::Ids;
use crate::outbox::Outgoing;
use crate::platform::Apis;
use crate::platform::{Call, Opens};
use crate::registration::{FollowHeard, Following};
use crate::run::Run;
use crate::worker::{OpenedFollow, Outcome, OutpostJob, Worker};

/// A reader's role over its elements `E`, named by the message it writes
/// Core.
pub trait Role<E: Debug>: Outgoing + Sized {
    /// The jobs only its workers run.
    type Job: Debug;
    /// What those jobs give.
    type Done: Debug;
    /// What only it asks of its process.
    type Asks: Debug;
    /// What its process answers of those.
    type Answer: Debug;

    /// The request a job of its own is for, `None` for one of no request.
    fn request(job: &Self::Job) -> Option<RequestNumber>;

    /// The elements a job of its own is lent.
    fn lent(job: &Self::Job, ids: &Ids<E>) -> Names<E>
    where
        E: Clone;

    /// The batch a job of its own holds, which is discarded when its request
    /// is taken back before the job runs.
    fn taken_back(job: Self::Job) -> Option<Run>;

    /// Runs a job of its own on `worker`, which is lent `names`.
    fn run<P: Apis<Element = E>>(
        worker: &mut Worker<P>,
        job: Self::Job,
        names: &Names<E>,
    ) -> Outcome<E, Self>
    where
        E: Clone;

    /// Lets go of what a job of its own gave, on its worker's thread.
    fn let_go(done: Self::Done, may_block: &impl Opens<E>);
}

/// What a reader's callbacks hand its root, the handlers of its
/// registrations building it from what they heard.
pub trait Hears<E: Debug>: Role<E> {
    /// What a callback hands the root.
    type Delivered: Debug;
}

impl<E: Debug> Hears<E> for FromListener {
    type Delivered = Heard<E>;
}

impl<E: Debug> Hears<E> for FromOutpost {
    type Delivered = FollowHeard<E>;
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
#[derive(serde::Serialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListenerAnswer {
    /// Whether the desktop's registration was made: its one answer.
    Registered(Call<()>),
    /// A run it awaits exited, or was gone as its wait opened.
    Exited(ProcessRun),
    /// A run it awaits could not be opened to wait on.
    Unopenable(ProcessRun),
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
#[derive(serde::Serialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FollowRegistered {
    /// The follow's request.
    pub number: RequestNumber,
    /// Whether it was made.
    pub made: Call<()>,
}

impl<E: Debug> Role<E> for FromListener {
    type Job = Box<EventCheck<E>>;
    type Done = Box<CheckedEvent<E>>;
    type Asks = ListenerAsks;
    type Answer = ListenerAnswer;

    fn request(_: &Self::Job) -> Option<RequestNumber> {
        None
    }

    fn lent(check: &Self::Job, ids: &Ids<E>) -> Names<E>
    where
        E: Clone,
    {
        ids.kept(&check.runtime_id)
    }

    fn taken_back(_: Self::Job) -> Option<Run> {
        None
    }

    fn run<P: Apis<Element = E>>(
        worker: &mut Worker<P>,
        check: Self::Job,
        names: &Names<E>,
    ) -> Outcome<E, Self>
    where
        E: Clone,
    {
        let may_block = worker.may_block().clone();
        Outcome::Own(Box::new(check.run(&mut worker.platform, names, &may_block)))
    }

    fn let_go(checked: Self::Done, may_block: &impl Opens<E>) {
        drop(checked.element.into_element().open(may_block));
    }
}

impl<E: Debug> Role<E> for FromOutpost {
    type Job = OutpostJob;
    type Done = OpenedFollow<E>;
    type Asks = OutpostAsks<E>;
    type Answer = FollowRegistered;

    fn request(job: &Self::Job) -> Option<RequestNumber> {
        Some(match job {
            OutpostJob::Open(opening) => opening.number,
        })
    }

    fn lent(job: &Self::Job, ids: &Ids<E>) -> Names<E>
    where
        E: Clone,
    {
        match job {
            OutpostJob::Open(opening) => ids.lent(opening.ids()),
        }
    }

    fn taken_back(job: Self::Job) -> Option<Run> {
        match job {
            // A follow's opening holds nothing yet.
            OutpostJob::Open(_) => None,
        }
    }

    fn run<P: Apis<Element = E>>(
        worker: &mut Worker<P>,
        job: Self::Job,
        names: &Names<E>,
    ) -> Outcome<E, Self>
    where
        E: Clone,
    {
        match job {
            OutpostJob::Open(opening) => Outcome::Own(worker.open(&opening, names)),
        }
    }

    fn let_go(opened: Self::Done, may_block: &impl Opens<E>) {
        if let Ok(opened) = opened.opened {
            for followed in opened.elements {
                drop(followed.element.open(may_block));
            }
        }
    }
}
