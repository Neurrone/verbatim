//! What a job holds: its way to Core's records and its waits, each a
//! request the driver answers between two polls.

use std::panic::Location;
use std::pin::Pin;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::task::{Context, Poll};

use verbatim_model::peer::{OneShot, RequestNumber, Unanswered};

use super::links::{Peer, Posed};
use super::tickets::Notice;
use super::turn::Turn;
use super::work::{Blocking, ShellWork, WorkDone};
use crate::core::Core;

/// A read or a change of Core's records.
pub(crate) type Access = Box<dyn FnOnce(&mut Turn<'_>) + Send>;

/// Hands blocking work's ending to the job.
pub(crate) type Worked = Box<dyn FnOnce(Result<WorkDone, Unanswered>) + Send>;

/// Makes a request, given its number with that of the follow it opens, and
/// where a misread of its answers is noticed.
pub(crate) type Pose =
    Box<dyn FnOnce((RequestNumber, RequestNumber), Sender<Notice>) -> Posed<()> + Send>;

/// What a job may read from Core's records.
#[cfg(not(feature = "sim"))]
pub trait Readable: Send + 'static {}
#[cfg(not(feature = "sim"))]
impl<T: Send + 'static> Readable for T {}

/// What a job may read from Core's records. The simulator compares its text
/// with that of what the same read finds later, since references cannot be
/// compared.
#[cfg(feature = "sim")]
pub trait Readable: std::fmt::Debug + Send + 'static {}
#[cfg(feature = "sim")]
impl<T: std::fmt::Debug + Send + 'static> Readable for T {}

/// What a job asks of the driver, with the line of code that waits.
pub(crate) enum Wanted {
    Access(Access),
    #[cfg(feature = "sim")]
    Read(Box<dyn FnOnce(&Core) -> super::reads::Read + Send>),
    Ask(&'static Location<'static>, Peer, Pose),
    Pending(&'static Location<'static>, Sender<()>),
    Work(&'static Location<'static>, ShellWork, Worked),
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
        let at = Location::caller();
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

    /// Asks `peer`, and waits for the answer or the request's other ending:
    /// an error says how it ended with no result.
    #[track_caller]
    pub fn ask<B: OneShot + Send + 'static>(
        &mut self,
        peer: Peer,
        batch: B,
    ) -> impl Future<Output = Result<B::Answer, Unanswered>> {
        let at = Location::caller();
        self.want(move |answer| {
            Wanted::Ask(
                at,
                peer,
                Box::new(move |numbers, notices| {
                    Posed::new(batch, numbers, notices, move |outcome| {
                        let _ = answer.send(outcome);
                    })
                }),
            )
        })
    }

    /// Runs what waits in the queue, as NVDA's event pump does, before
    /// going on.
    #[track_caller]
    pub fn run_pending(&mut self) -> impl Future<Output = ()> {
        let at = Location::caller();
        self.want(move |answer| Wanted::Pending(at, answer))
    }

    /// Waits for blocking work of Core's own side: an error says that it had
    /// not started in time, or that the user left what it was about.
    #[track_caller]
    pub fn blocking<W: Blocking>(
        &mut self,
        work: W,
    ) -> impl Future<Output = Result<W::Done, Unanswered>> {
        let at = Location::caller();
        let work = work.work();
        self.want(move |answer| {
            Wanted::Work(
                at,
                work,
                Box::new(move |outcome| {
                    let malformed = Unanswered::Refused(verbatim_model::peer::Refusal::Malformed);
                    let outcome = outcome.and_then(|done| W::done(done).ok_or(malformed));
                    let _ = answer.send(outcome);
                }),
            )
        })
    }
}
