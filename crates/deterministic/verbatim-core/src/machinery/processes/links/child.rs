//! A child's life, one value from its start to its exit, and what is asked of
//! the child in each state. [`Links`](super::Links) alone changes the state.

use verbatim_model::Pid;
use verbatim_protocol::peer::{PeerGeneration, RequestNumber, Time};

use super::Open;
use crate::machinery::jobs::tickets::Due;
use crate::machinery::requests::{Backlog, Ended, Ending, RunRequests, Unended};

/// A child of Core's, of one generation in every state.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) struct Child {
    pub(super) generation: PeerGeneration,
    pub(super) state: ChildState,
}

/// Where a child stands.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) enum ChildState {
    /// It is being started: what it is asked waits for it to be up.
    Starting {
        requests: Backlog,
        /// When it is given up if it is not up.
        deadline: Deadline,
        launch: Launch,
    },
    /// It takes requests.
    Up(Box<ChildProcess>),
    /// Its pipe is closed, and its exit awaited.
    Ending(Closing),
}

/// A time Core gives something up at, with the timer that fires then.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) struct Deadline {
    pub(in crate::machinery) at: Time,
    pub(in crate::machinery) _timer: Due,
}

/// How far a starting child's launch has come.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) enum Launch {
    /// Its program is being opened, the shell's next input.
    Opening,
    /// Its process is being started. Which pair's messages it is written,
    /// and whether it is owed its program, is where it is held: an outpost
    /// at a program's address is written its program as it runs.
    Pending,
    /// Its process runs, and is asked whether it is up: its link holds that
    /// first `Ping`.
    Launched(Box<ChildProcess>),
}

/// A child's process, from its launch until its pipe's end.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) struct ChildProcess {
    /// What it was asked, and its messages, counted from its first.
    pub(in crate::machinery) link: RunRequests,
    /// Its own process.
    pub(in crate::machinery) child: Pid,
    /// Its pipe.
    pub(in crate::machinery) open: Open,
}

/// An ending child.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) struct Closing {
    /// When its pipe ended, the time its failure is counted at.
    pub(in crate::machinery) ended: Time,
    pub(in crate::machinery) bound: Bound,
}

/// What an ending child waits for.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) enum Bound {
    /// Its exit, until the shutdown limit, when it is ended.
    Closed { _until: Due },
    /// Its exit after Core's shell ended it, until a bound past which no
    /// thread of it runs.
    Terminated { _until: Due },
}

impl Child {
    /// Its process, and what waits for it to be up.
    const fn parts(&self) -> (Option<&ChildProcess>, Option<&Backlog>) {
        match &self.state {
            ChildState::Starting {
                requests,
                launch: Launch::Launched(run),
                ..
            } => (Some(run), Some(requests)),
            ChildState::Starting {
                requests,
                launch: Launch::Opening | Launch::Pending,
                ..
            } => (None, Some(requests)),
            ChildState::Up(run) => (Some(run), None),
            ChildState::Ending(_) => (None, None),
        }
    }

    /// The same, to change.
    pub(super) const fn parts_mut(&mut self) -> (Option<&mut ChildProcess>, Option<&mut Backlog>) {
        match &mut self.state {
            ChildState::Starting {
                requests,
                launch: Launch::Launched(run),
                ..
            } => (Some(run), Some(requests)),
            ChildState::Starting {
                requests,
                launch: Launch::Opening | Launch::Pending,
                ..
            } => (None, Some(requests)),
            ChildState::Up(run) => (Some(run), None),
            ChildState::Ending(_) => (None, None),
        }
    }

    pub(in crate::machinery) const fn ending(&self) -> bool {
        matches!(self.state, ChildState::Ending(_))
    }

    pub(super) const fn launching(&self) -> bool {
        matches!(
            self.state,
            ChildState::Starting {
                launch: Launch::Pending,
                ..
            }
        )
    }

    /// Its process, once it is up.
    pub(super) const fn up(&self) -> Option<&ChildProcess> {
        match &self.state {
            ChildState::Up(run) => Some(run),
            ChildState::Starting { .. } | ChildState::Ending(_) => None,
        }
    }

    /// Its process, once launched and until it ends.
    pub(in crate::machinery) fn pid(&self) -> Option<Pid> {
        self.parts().0.map(|run| run.child)
    }

    /// Every request asked of it that has not ended, those sent first.
    pub(super) fn unended(&self) -> impl Iterator<Item = Unended<'_>> {
        let (run, waiting) = self.parts();
        let sent = run.into_iter().flat_map(|run| run.link.unended());
        sent.chain(waiting.into_iter().flat_map(Backlog::unended))
    }

    /// Ends the request `number`, if it is asked of it.
    pub(super) fn end(&mut self, number: RequestNumber, ending: Ending) -> Option<Ended> {
        let (run, waiting) = self.parts_mut();
        run.and_then(|run| run.link.end(number, ending))
            .or_else(|| waiting?.end(number, ending))
    }

    /// Drops the request `number`, which nobody awaits; whether it was asked of it.
    pub(super) fn let_go(&mut self, number: RequestNumber) -> bool {
        let (run, waiting) = self.parts_mut();
        run.is_some_and(|run| run.link.let_go(number))
            || waiting.is_some_and(|waiting| waiting.let_go(number))
    }
}
