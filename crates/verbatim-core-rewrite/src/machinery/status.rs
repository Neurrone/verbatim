//! Core's status for the control plane, read from the reducer's records with
//! no copy (`docs/design/protocol.md`, change 9).

use std::collections::BTreeMap;

use verbatim_model::Pid;
use verbatim_model::peer::ProcessRun;

use super::links::{ChildState, Launch, Links, Peers};

/// What the control plane's `Status` reports of Core.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    /// One for each program's outpost Core wants run or holds a child of,
    /// in the order of their runs; the outposts with no program are not
    /// listed.
    pub outposts: Vec<OutpostStatus>,
    /// Whether Core has said it is ready (`docs/design/protocol.md`,
    /// change 2).
    pub ready: bool,
}

/// One program's outpost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutpostStatus {
    /// The program it reads.
    pub program: ProcessRun,
    /// Where it stands.
    pub state: OutpostState,
}

/// Where a program's outpost stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutpostState {
    /// Its child is starting: its process, once launched.
    Starting(Option<Pid>),
    /// Its child is up, this process.
    Ready(Pid),
    /// Its child is ending, or it ended and is run again once its exit is
    /// handled and its wait is out.
    Restarting,
}

/// The outposts with a program, from `links`, which holds their children,
/// and `peers`, which says which Core wants run: a child's state where the
/// address holds one, and otherwise `Restarting`, since Core wants it run
/// and it has none.
pub(super) fn outposts(links: &Links, peers: &Peers) -> Vec<OutpostStatus> {
    let mut outposts = BTreeMap::new();
    for program in peers.programs() {
        outposts.insert(program, OutpostState::Restarting);
    }
    for (program, child) in links.programs() {
        let state = match child {
            ChildState::Starting {
                launch: Launch::Launched(launched),
                ..
            } => OutpostState::Starting(Some(launched.child)),
            ChildState::Starting {
                launch: Launch::Opening | Launch::Pending(_),
                ..
            } => OutpostState::Starting(None),
            ChildState::Up { child, .. } => OutpostState::Ready(*child),
            ChildState::Ending(_) => OutpostState::Restarting,
        };
        outposts.insert(program, state);
    }
    let outposts = outposts.into_iter();
    outposts
        .map(|(program, state)| OutpostStatus { program, state })
        .collect()
}
