//! Core's status for the control plane, read from the reducer's records with
//! no copy (`docs/design/protocol.md`, change 9).

use std::collections::BTreeMap;

use verbatim_model::Pid;
use verbatim_model::peer::ProcessRun;

use super::links::{ChildState, Launch, Links, Peers};

/// What the control plane's `Status` reports of Core.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    outposts: Vec<OutpostStatus>,
    ready: bool,
}

impl Status {
    /// Core's status: its programs' outposts, read from `links` and
    /// `peers`, and whether it has said it is ready.
    pub(super) fn read(links: &Links, peers: &Peers, ready: bool) -> Self {
        Self {
            outposts: outposts(links, peers),
            ready,
        }
    }

    /// One for each program's outpost Core wants run or holds a child of,
    /// in the order of their runs; the outposts with no program are not
    /// listed.
    #[must_use]
    pub fn outposts(&self) -> &[OutpostStatus] {
        &self.outposts
    }

    /// Whether Core has said it is ready (`docs/design/protocol.md`,
    /// change 2).
    #[must_use]
    pub const fn ready(&self) -> bool {
        self.ready
    }
}

/// One program's outpost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutpostStatus {
    program: ProcessRun,
    standing: Standing,
}

impl OutpostStatus {
    /// The program it reads.
    #[must_use]
    pub const fn program(&self) -> ProcessRun {
        self.program
    }

    /// Where it stands.
    #[must_use]
    pub const fn state(&self) -> OutpostState {
        match self.standing {
            Standing::Starting(_) => OutpostState::Starting,
            Standing::Ready(_) => OutpostState::Ready,
            Standing::Restarting => OutpostState::Restarting,
        }
    }

    /// Its child's process: once launched while it starts, and while it is
    /// up.
    #[must_use]
    pub const fn outpost(&self) -> Option<Pid> {
        match self.standing {
            Standing::Starting(child) => child,
            Standing::Ready(child) => Some(child),
            Standing::Restarting => None,
        }
    }
}

/// Where a program's outpost stands, with its child's process where it has
/// one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Standing {
    /// Its child is starting: its process, once launched.
    Starting(Option<Pid>),
    /// Its child is up, this process.
    Ready(Pid),
    /// Its child is ending, or it ended and is run again once its exit is
    /// handled and its wait is out.
    Restarting,
}

/// Where a program's outpost stands, as the control plane names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutpostState {
    /// Its child is starting.
    Starting,
    /// Its child is up.
    Ready,
    /// Its child is ending, or it ended and is run again once its exit is
    /// handled and its wait is out.
    Restarting,
}

/// The outposts with a program, from `links`, which holds their children,
/// and `peers`, which says which Core wants run: a child's state where the
/// address holds one, and otherwise `Restarting`, since Core wants it run
/// and it has none.
fn outposts(links: &Links, peers: &Peers) -> Vec<OutpostStatus> {
    let mut outposts = BTreeMap::new();
    for program in peers.programs() {
        outposts.insert(program, Standing::Restarting);
    }
    for (program, child) in links.programs() {
        let standing = match child {
            ChildState::Starting {
                launch: Launch::Launched(launched),
                ..
            } => Standing::Starting(Some(launched.child)),
            ChildState::Starting {
                launch: Launch::Opening | Launch::Pending(_),
                ..
            } => Standing::Starting(None),
            ChildState::Up { child, .. } => Standing::Ready(*child),
            ChildState::Ending(_) => Standing::Restarting,
        };
        outposts.insert(program, standing);
    }
    let outposts = outposts.into_iter();
    outposts
        .map(|(program, standing)| OutpostStatus { program, standing })
        .collect()
}
