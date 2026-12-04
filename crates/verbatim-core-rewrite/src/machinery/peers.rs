//! What becomes of a peer, in turn: run again after it ended, and let go of
//! with its application.

use verbatim_model::Pid;
use verbatim_model::peer::PeerGeneration;

use super::cx::Cx;
use super::driver::Shared;
use super::links::Peer;
use super::queue::{Ended, Entry, Running};
use super::tickets::{Timed, Wake, after};
use crate::features::RecordKey;

/// What became of a peer.
#[derive(Clone, Copy, Debug)]
pub enum Job {
    /// This generation of it ended.
    Ended(Peer, PeerGeneration),
    /// An application exited.
    Exited(Pid),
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
            cx.with(true, |shared| match self {
                Self::Ended(peer, generation) => shared.peer_ended(peer, generation),
                Self::Exited(pid) => shared.unserve_gone(Peer::Outpost(pid)),
            });
            Ended::Done
        })
    }
}

/// An ended peer's wait is over.
pub(crate) fn wake(peer: Peer, wake: Wake, cx: Cx) -> Running {
    Box::pin(async move {
        cx.with(true, |shared| shared.waited_out(peer, wake));
        Ended::Done
    })
}

impl Shared {
    /// This generation of `peer` ended: it is run again after a wait, if Core
    /// wants it.
    fn peer_ended(&mut self, peer: Peer, generation: PeerGeneration) {
        let core = &mut self.core;
        if let Some(wait) = core.peers.failed(peer, generation, core.now) {
            let timed = Timed::Record(RecordKey::Peer(peer));
            let until = core.timers.at(after(core.now, wait), timed);
            core.peers.wait_out(peer, until);
        }
    }

    /// Runs `peer` anew if `wake` ends its wait.
    fn waited_out(&mut self, peer: Peer, wake: Wake) {
        if self.core.peers.waited_out(peer, wake) {
            self.run_anew(peer);
        }
    }

    /// Ends `peer`, whose application is gone.
    fn unserve_gone(&mut self, peer: Peer) {
        self.core.peers.gone(peer);
        if let Some(generation) = self.core.links.serving(peer) {
            self.unserve(generation);
        }
    }
}
