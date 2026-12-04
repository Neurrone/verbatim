//! What a job holds: its way to Core's records and its waits, each a
//! request the driver answers between two polls.

use std::pin::Pin;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::task::{Context, Poll};

use verbatim_model::peer::{OneShot, RequestNumber, Unanswered};

use super::ids::{EntryIds, Held, LetGo};
use super::links::{Peer, Posed};
use super::tickets::Notice;
use super::turn::Turn;
use super::work::{Blocking, ShellWork, WorkDone};
use crate::core::Core;
use crate::features::Stage;

/// A read or a change of Core's records.
pub(crate) type Access = Box<dyn FnOnce(&mut Turn<'_>) + Send>;

/// Hands blocking work's ending to the job.
pub(crate) type Worked = Box<dyn FnOnce(Result<WorkDone, Unanswered>) + Send>;

/// Makes a request, given the entry's ids, the request's number with that of
/// the follow it opens, and where a misread of its answers is noticed.
pub(crate) type Pose =
    Box<dyn FnOnce(&EntryIds, (RequestNumber, RequestNumber), Sender<Notice>) -> Posed + Send>;

/// What a job may read from Core's records. The simulator compares it with
/// what the same read finds later.
#[cfg(not(feature = "sim"))]
pub trait Readable: Send + 'static {}
#[cfg(not(feature = "sim"))]
impl<T: Send + 'static> Readable for T {}

/// What a job may read from Core's records. The simulator compares it with
/// what the same read finds later.
#[cfg(feature = "sim")]
pub trait Readable: PartialEq + Send + 'static {}
#[cfg(feature = "sim")]
impl<T: PartialEq + Send + 'static> Readable for T {}

/// What a job asks of the driver.
pub(crate) enum Wanted {
    Access(Access),
    #[cfg(feature = "sim")]
    Read(Box<dyn FnOnce(&Core) -> super::reads::Read + Send>),
    Ask(Stage, Peer, Pose),
    Pending(Stage, Sender<()>),
    Work(Stage, ShellWork, Worked),
}

/// A job's context.
#[derive(Debug)]
pub struct Cx {
    driver: Sender<Wanted>,
}

/// The driver's answer to what a job wants.
struct Reply<T>(Receiver<T>);

impl<T> Future for Reply<T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, _context: &mut Context<'_>) -> Poll<T> {
        // A job whose driver let go of its answer is ended by the driver,
        // which never polls it again.
        self.0.try_recv().map_or(Poll::Pending, Poll::Ready)
    }
}

impl Cx {
    pub(super) const fn new(driver: Sender<Wanted>) -> Self {
        Self { driver }
    }

    async fn want<T>(&mut self, wanted: impl FnOnce(Sender<T>) -> Wanted) -> T {
        let (answer, answered) = channel();
        // The driver outlives every job it runs.
        let _ = self.driver.send(wanted(answer));
        Reply(answered).await
    }

    /// Reads Core's records.
    #[cfg(not(feature = "sim"))]
    pub async fn read<T: Readable>(&mut self, read: impl Fn(&Core) -> T + Send + 'static) -> T {
        self.apply(move |turn| read(turn)).await
    }

    /// Reads Core's records, keeping the read for the world-change check.
    #[cfg(feature = "sim")]
    #[track_caller]
    pub fn read<T: Readable>(
        &mut self,
        read: impl Fn(&Core) -> T + Send + 'static,
    ) -> impl Future<Output = T> {
        let at = std::panic::Location::caller();
        self.want(move |answer| {
            Wanted::Read(Box::new(move |core| {
                let _ = answer.send(read(core));
                super::reads::Read::new(at, read, core)
            }))
        })
    }

    /// Changes Core's records, and speaks, queues and asks for them.
    pub async fn apply<T: Send + 'static>(
        &mut self,
        change: impl FnOnce(&mut Turn<'_>) -> T + Send + 'static,
    ) -> T {
        self.want(|answer| {
            Wanted::Access(Box::new(move |turn| {
                let _ = answer.send(change(turn));
            }))
        })
        .await
    }

    /// Lets go of an id, or of every id of a plan's answers.
    pub async fn let_go(&mut self, what: impl LetGo) {
        self.apply(|turn| {
            if let Some(ids) = turn.ids() {
                what.let_go(&mut Held(ids));
            }
        })
        .await;
    }

    /// Asks `peer`, waiting at `stage` for the answer or the request's other
    /// ending.
    ///
    /// # Errors
    ///
    /// How it ended with no result.
    pub async fn ask<B: OneShot + Send + 'static>(
        &mut self,
        stage: impl Into<Stage>,
        peer: Peer,
        batch: B,
    ) -> Result<B::Answer, Unanswered> {
        let stage = stage.into();
        self.want(|answer| {
            Wanted::Ask(
                stage,
                peer,
                Box::new(move |ids, numbers, notices| {
                    Posed::new(batch, ids, numbers, notices, move |outcome| {
                        let _ = answer.send(outcome);
                        None
                    })
                }),
            )
        })
        .await
    }

    /// Runs what waits in the queue, as NVDA's event pump does, before
    /// going on.
    pub async fn run_pending(&mut self, stage: impl Into<Stage>) {
        let stage = stage.into();
        self.want(|answer| Wanted::Pending(stage, answer)).await;
    }

    /// Waits for blocking work of Core's own side.
    ///
    /// # Errors
    ///
    /// When it had not started in time, or the foreground left it.
    pub async fn blocking<W: Blocking>(
        &mut self,
        stage: impl Into<Stage>,
        work: W,
    ) -> Result<W::Done, Unanswered> {
        let stage = stage.into();
        let work = work.work();
        self.want(|answer| {
            Wanted::Work(
                stage,
                work,
                Box::new(move |outcome| {
                    let malformed = Unanswered::Refused(verbatim_model::peer::Refusal::Malformed);
                    let outcome = outcome.and_then(|done| W::done(done).ok_or(malformed));
                    let _ = answer.send(outcome);
                }),
            )
        })
        .await
    }
}
