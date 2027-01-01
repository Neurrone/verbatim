//! What becomes of a peer that ended, in turn: it is run again, or forgotten
//! with its program. A peer's end has two halves, each queued at its own
//! time.

use verbatim_model::TraceId;
use verbatim_protocol::peer::{PeerGeneration, ProcessKey, ProcessRun, Time};

use super::Shared;
use super::started::About;
use crate::machinery::cx::Cx;
use crate::machinery::jobs::queue::{Entry, Running};
use crate::machinery::processes::links::Peer;
use verbatim_control_protocol::JobPlace;

/// What became of a peer, which the reducer alone says.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct Job(pub(super) Became);

/// The same, as the reducer writes it.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub(super) enum Became {
    /// The half of the peer's generation, at its pipe's end: what it kept is
    /// gone.
    Closed(Peer, PeerGeneration),
    /// The address's half, at its child's exit: the peer's failure is
    /// counted, at the time its pipe ended, and its run again waits.
    Exited(Peer, Time),
    /// The outpost of this run of a program ended or was not run, since
    /// the run is gone: no failure is counted.
    Gone(ProcessRun),
    /// Its wait to be run again is over. Its ticket is in the waiting state, so
    /// this runs only if the peer still waits.
    WaitedOut(Peer),
}
impl From<Job> for crate::features::Job {
    fn from(job: Job) -> Self {
        Self::Peers(job)
    }
}

impl Entry for Job {
    fn name(&self) -> &'static str {
        "peers"
    }

    fn about(&self) -> About {
        let program = match self.0 {
            Became::Closed(peer, _) | Became::Exited(peer, _) | Became::WaitedOut(peer) => {
                peer.program()
            }
            Became::Gone(run) => Some(ProcessKey::Run(run)),
        };
        program.map_or(About::NOTHING, |key| About::place(JobPlace::Program(key)))
    }

    fn run(self, cx: Cx) -> Running {
        Box::pin(async move {
            cx.with_turn(true, |shared, turn| match self.0 {
                Became::Closed(_, generation) => shared.core.holders.reader_ended(generation),
                Became::Exited(peer, ended) => {
                    let trace = turn.borrow().trace();
                    shared.peer_ended(trace, (peer, ended));
                }
                Became::Gone(program) => shared.core.peers.gone(program),
                // The pool is filled by its rule, at the end of the step.
                Became::WaitedOut(Peer::UnassignedOutpost) => {
                    let now = shared.core.now;
                    shared.core.peers.served(Peer::UnassignedOutpost, now);
                }
                Became::WaitedOut(peer) => shared.run_anew(peer),
            });
            Ok(())
        })
    }
}

impl Shared {
    /// `peer`'s child, whose pipe ended at `ended`, exited: it is run again
    /// after a wait from now, if Core wants it, for the job of trace
    /// `trace`.
    pub(super) fn peer_ended(&mut self, trace: TraceId, (peer, ended): (Peer, Time)) {
        if let Some(wait) = self.core.peers.failed(peer, ended) {
            let until = self.queue_after(trace, wait, Job(Became::WaitedOut(peer)).into());
            self.core.peers.wait_out(peer, until);
        }
    }
}
