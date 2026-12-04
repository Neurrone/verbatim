//! What becomes of a peer, in turn: run again after it ended, and let go of
//! with its application.

use verbatim_model::Pid;
use verbatim_model::peer::PeerGeneration;

use super::cx::Cx;
use super::links::Peer;
use super::queue::{Ended, Entry, Running};
use super::tickets::Wake;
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

    fn run(self, mut cx: Cx) -> Running {
        Box::pin(async move {
            cx.apply(move |core| match self {
                Self::Ended(peer, generation) => {
                    let now = core.now();
                    if let Some(wait) = core.peers.failed(peer, generation, now) {
                        let until = core.due_in(wait, RecordKey::Peer(peer));
                        core.peers.wait_out(peer, until);
                    }
                }
                Self::Exited(pid) => core.unserve(Peer::Outpost(pid)),
            })
            .await;
            Ended::Done
        })
    }
}

/// An ended peer's wait is over.
pub(crate) async fn wake(peer: Peer, wake: Wake, mut cx: Cx) -> Ended {
    cx.apply(move |core| {
        if core.peers.waited_out(peer, wake) {
            core.start(peer);
        }
    })
    .await;
    Ended::Done
}
