//! What becomes of a peer that ended, in turn: it is run again, or forgotten
//! with its program.

use verbatim_model::Pid;

use super::cx::Cx;
use super::driver::Shared;
use super::links::Peer;
use super::queue::{Entry, Running};
use super::tickets::{Timed, Wake, after};
use crate::features::RecordKey;

/// What became of a peer, which the driver alone says.
#[derive(Clone, Copy, Debug)]
pub struct Job(pub(super) Became);

/// The same, as the driver writes it.
#[derive(Clone, Copy, Debug)]
pub(super) enum Became {
    /// It ended.
    Ended(Peer),
    /// The outpost of this program was not run, since the program is gone or
    /// cannot be opened.
    Gone(Pid),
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
                Became::Ended(peer) => shared.peer_ended(peer),
                Became::Gone(program) => shared.core.peers.gone(program),
            });
            Ok(())
        })
    }
}

/// An ended peer's wait is over.
pub(crate) fn wake(peer: Peer, wake: Wake, cx: Cx) -> Running {
    Box::pin(async move {
        cx.with(true, |shared| shared.waited_out(peer, wake));
        Ok(())
    })
}

impl Shared {
    /// `peer` ended: it is run again after a wait, if Core wants it.
    fn peer_ended(&mut self, peer: Peer) {
        let core = &mut self.core;
        if let Some(wait) = core.peers.failed(peer, core.now) {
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
}
