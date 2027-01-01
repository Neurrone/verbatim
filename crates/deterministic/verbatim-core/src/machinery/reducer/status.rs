//! Core's status for the control plane, read from the reducer's records with
//! no copy.

use std::collections::BTreeMap;

use verbatim_control_protocol::{OutpostState, OutpostStatus};

use crate::machinery::processes::links::{ChildState, Launch, Links, Peers};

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

    /// Its outposts and whether Core is ready, taken apart. Each field is named, so that a field added does not compile until
    /// the shell writes it to the control protocol.
    #[must_use]
    pub fn into_parts(self) -> (Vec<OutpostStatus>, bool) {
        let Self { outposts, ready } = self;
        (outposts, ready)
    }

    /// One for each program's outpost Core wants run or holds a child of,
    /// in the order of their runs; the outposts with no program are not
    /// listed.
    #[must_use]
    pub fn outposts(&self) -> &[OutpostStatus] {
        &self.outposts
    }

    /// Whether Core has said it is ready.
    #[must_use]
    pub const fn ready(&self) -> bool {
        self.ready
    }
}

/// The outposts with a program, from `links`, which holds their children,
/// and `peers`, which says which Core wants run: a child's state where the
/// address holds one, and otherwise `Restarting`, since Core wants it run
/// and it has none.
fn outposts(links: &Links, peers: &Peers) -> Vec<OutpostStatus> {
    let mut outposts = BTreeMap::new();
    for program in peers.programs() {
        outposts.insert(program, OutpostState::Restarting);
    }
    for (program, child) in links.programs() {
        let state = match child {
            ChildState::Starting {
                launch: Launch::Launched(launched),
                ..
            } => OutpostState::Starting {
                outpost: Some(launched.child),
            },
            ChildState::Starting {
                launch: Launch::Opening | Launch::Pending,
                ..
            } => OutpostState::Starting { outpost: None },
            ChildState::Up { child, .. } => OutpostState::Ready { outpost: *child },
            ChildState::Ending(_) => OutpostState::Restarting,
        };
        outposts.insert(program, state);
    }
    let outposts = outposts.into_iter();
    outposts
        .map(|(program, state)| OutpostStatus { program, state })
        .collect()
}
