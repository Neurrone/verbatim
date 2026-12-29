//! How a test names a child or a request that Core numbered: by whose it is and
//! which of them, so that one more process at start-up renames none.

use std::collections::BTreeMap;

use verbatim_protocol::peer::{PeerGeneration, RequestNumber};

use crate::Peer;

/// The names of the children launched and of the requests sent, so far.
#[derive(Default)]
pub(super) struct Names {
    children: BTreeMap<PeerGeneration, String>,
    requests: BTreeMap<RequestNumber, String>,
    /// How many there are of each.
    counts: BTreeMap<String, usize>,
}

/// A peer, as a line names it: an outpost by its program's process.
fn of_peer(peer: Peer) -> String {
    match peer {
        Peer::Outpost(run) => run.pid.get().to_string(),
        Peer::Listener | Peer::UnassignedOutpost => format!("{peer:?}"),
    }
}

/// Whether the child of this name serves `peer`.
fn is_of(name: &str, peer: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(whose, _)| whose == peer)
}

impl Names {
    /// Which one of `whose` comes now, from 1.
    fn next(&mut self, whose: String) -> usize {
        let count = self.counts.entry(whose).or_default();
        *count += 1;
        *count
    }

    /// `child` serves `peer` from now, unless it does already, and is named by the peer
    /// and its turn among those that served it: `40.2` is the second outpost of process
    /// 40. An outpost of the pool, `UnassignedOutpost.1` from its launch, is named anew
    /// once it is assigned a program.
    pub(super) fn serves(&mut self, child: PeerGeneration, peer: Peer) {
        let peer = of_peer(peer);
        let name = self.children.get(&child);
        if name.is_some_and(|name| is_of(name, &peer)) {
            return;
        }
        let count = self.next(peer.clone());
        self.children.insert(child, format!("{peer}.{count}"));
    }

    /// `number` is asked of `child`, and a test saw it asked.
    pub(super) fn asks(&mut self, number: RequestNumber, child: PeerGeneration) {
        let child = self.child(child);
        let count = self.next(format!("request of {child}"));
        self.names(number, format!("request {count} of {child}"));
    }

    /// `number` is asked of `whom`, which is no child.
    pub(super) fn works(&mut self, whom: &str, number: RequestNumber) {
        let count = self.next(whom.to_owned());
        self.names(number, format!("{whom} {count}"));
    }

    /// `number`, which no request had before, is `name`'s.
    fn names(&mut self, number: RequestNumber, name: String) {
        if let Some(before) = self.requests.insert(number, name) {
            panic!("{number:?} was {before}'s already");
        }
    }

    /// The name of `child`.
    pub(super) fn child(&self, child: PeerGeneration) -> String {
        let name = self.children.get(&child);
        name.unwrap_or_else(|| panic!("{child:?} was never launched"))
            .clone()
    }

    /// The name of the request `number`, where Core minted `last` last. One minted
    /// and never sent is told by the last sent before it was minted, and a number that
    /// is a child's is that child's name.
    pub(super) fn request(&self, number: RequestNumber, last: RequestNumber) -> String {
        if let Some(name) = self.requests.get(&number) {
            return name.clone();
        }
        if let Some(child) = self.children.get(&PeerGeneration(number)) {
            return child.clone();
        }
        if number > last {
            return "a number never minted".to_owned();
        }
        match self.requests.range(..number).next_back() {
            Some((_, before)) => format!("a request never sent, after {before}"),
            None => "a request never sent, the first".to_owned(),
        }
    }

    /// `child`, which Core calls `peer`'s.
    pub(super) fn of(&self, peer: Peer, child: PeerGeneration) -> String {
        let name = self.child(child);
        let peer = of_peer(peer);
        assert!(is_of(&name, &peer), "{name} is {peer}'s");
        name
    }
}
