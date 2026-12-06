//! What becomes of a peer that ended, in turn: it is run again, or forgotten
//! with its program.

use verbatim_model::Pid;
use verbatim_model::peer::PeerGeneration;

use super::cx::Cx;
use super::driver::Shared;
use super::links::Peer;
use super::queue::{Entry, Running};

/// What became of a peer, which the driver alone says.
#[derive(Clone, Copy, Debug)]
pub struct Job(pub(super) Became);

/// The same, as the driver writes it.
#[derive(Clone, Copy, Debug)]
pub(super) enum Became {
    /// This run of it ended.
    Ended(Peer, PeerGeneration),
    /// The outpost of this program was not run, since the program is gone or
    /// cannot be opened.
    Gone(Pid),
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

    fn run(self, cx: Cx) -> Running {
        Box::pin(async move {
            cx.with(true, |shared| match self.0 {
                Became::Ended(peer, run) => {
                    shared.core.focus.ended(run);
                    shared.peer_ended(peer);
                }
                Became::Gone(program) => shared.core.peers.gone(program),
                Became::WaitedOut(peer) => shared.run_anew(peer),
            });
            Ok(())
        })
    }
}

impl Shared {
    /// `peer` ended: it is run again after a wait, if Core wants it.
    fn peer_ended(&mut self, peer: Peer) {
        if let Some(wait) = self.core.peers.failed(peer, self.core.now) {
            let until = self.due_in(wait, Job(Became::WaitedOut(peer)).into());
            self.core.peers.wait_out(peer, until);
        }
    }
}
