//! The leak check: told what Core holds, a reader keeps those objects and no
//! others (one of the invariants of `verbatim_core_rewrite::sim`), in its table of
//! the ids Core may hold and with its workers, which hold the objects
//! themselves. An object a reader keeps for nobody is never released in the
//! application it is of, and one it let go of while Core holds it answers nothing
//! Core asks of it.
//!
//! Every replay makes it, at each point where the two sides can be compared
//! from what the recording holds. Each failure is a miss that names the object,
//! the line, and who was to release it or let go of it too soon.
//!
//! - At each message of Core's that says what it holds, once the reader has
//!   taken it: the reader keeps every object it names. Where Core had stepped
//!   all the reader ever sent it, and nothing waits to be sent, the reader keeps
//!   no other either.
//! - At the end, where Core and the reader both still run, as in a dump or a
//!   recording that was stopped: the reader keeps every
//!   object that Core's records hold. What else it keeps, Core's next message
//!   would release.
//! - After each turn of the reader's root that leaves it quiet, with no job given
//!   or waiting: a worker keeps no object that the root's table does not.
//!
//! Limits: a record of Core's that holds an object for ever is not found, since
//! only the record says that it is still needed. The end is not compared for a
//! reader of which Core took a message that its log does not hold, whose objects
//! the replayed reader never had, nor for one that ran on past the end of Core's
//! log, told since of what Core let go. An object the table has and no worker does
//! is not listed, since a paused walk, taken up again, is one.

use std::collections::BTreeSet;

use verbatim_protocol::peer::{HeldView, Id};
use verbatim_reader_rules_rewrite::crew::WorkerId;
use verbatim_reader_rules_rewrite::reader::Dump;

/// What a reader that took Core's word of what it holds, `told`, and is now as
/// `reader` says, keeps otherwise.
pub(crate) fn after_a_message(told: &HeldView, reader: &Dump) -> Vec<String> {
    let kept = kept(reader);
    let mut leaks = lacked(&told.ids, &kept);
    if reader.sent == Some(told.handled) {
        let unheld = kept.difference(&told.ids);
        leaks.extend(unheld.map(|id| {
            format!("the reader still keeps {id:?}, which it was to release: Core holds it no more")
        }));
    }
    leaks
}

/// What of `held`, all that Core's records hold of a reader's as the replay ends,
/// the reader, as `reader` says, does not keep.
pub(crate) fn at_the_end(held: &BTreeSet<Id>, reader: &Dump) -> Vec<String> {
    lacked(held, &kept(reader))
}

/// Each of `held`, what the workers of a quiet reader keep, that the reader's table
/// has not, or has as lost, as `reader` says.
pub(crate) fn of_workers(
    held: impl Iterator<Item = (WorkerId, Id)>,
    reader: &Dump,
) -> Vec<(Id, String)> {
    let live = reader.ids.iter().filter(|(_, lost)| !lost);
    let live: BTreeSet<Id> = live.map(|(id, _)| *id).collect();
    held.filter(|(_, id)| !live.contains(id))
        .map(|(worker, id)| {
            let worker = worker.get();
            let leak = format!(
                "worker {worker} still keeps {id:?}, which its reader does not: nothing will release it"
            );
            (id, leak)
        })
        .collect()
}

/// The objects a reader keeps, or kept until its application lost them.
fn kept(reader: &Dump) -> BTreeSet<Id> {
    reader.ids.iter().map(|(id, _)| *id).collect()
}

/// Each of `held` that is not `kept`.
fn lacked(held: &BTreeSet<Id>, kept: &BTreeSet<Id>) -> Vec<String> {
    let gone = held.difference(kept);
    gone.map(|id| format!("the reader has no {id:?}, which Core still holds: it let it go too soon or never made it"))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;

    use verbatim_protocol::peer::batch::Vitals;
    use verbatim_protocol::peer::{Handled, HeldView, Id, Keeper, Position};
    use verbatim_reader_rules_rewrite::crew::WorkerId;
    use verbatim_reader_rules_rewrite::reader::Dump;

    use super::{after_a_message, at_the_end, of_workers};

    fn id(number: u64) -> Id {
        Id::mint(Keeper::Root, number)
    }

    fn through(position: u64) -> Handled {
        Handled::Through(Position(NonZeroU64::new(position).unwrap()))
    }

    /// A reader that keeps `ids`, the last of them lost, all of what it had to
    /// send sent through `sent`, or some of it waiting.
    fn reader(ids: &[u64], sent: Option<Handled>) -> Dump {
        Dump {
            ids: ids.iter().map(|each| (id(*each), *each == 3)).collect(),
            sent,
            vitals: Vitals { abandoned: 0 },
        }
    }

    fn told(ids: &[u64], handled: Handled) -> HeldView {
        HeldView {
            handled,
            ids: ids.iter().copied().map(id).collect(),
        }
    }

    /// One object more than Core holds is a leak where Core had stepped all the
    /// reader sent, and none where a message, sent or waiting, may name it.
    #[test]
    fn an_object_core_let_go_of_leaks_once_core_stepped_all_the_reader_sent() {
        let core = told(&[1, 3], through(4));
        let none = Vec::<String>::new();
        assert_eq!(
            after_a_message(&core, &reader(&[1, 3], Some(through(4)))),
            none
        );
        let leaks = after_a_message(&core, &reader(&[1, 2, 3], Some(through(4))));
        assert!(
            matches!(leaks.as_slice(), [leak] if leak.contains(&format!("keeps {:?}", id(2)))),
            "{leaks:?}"
        );
        for sent in [None, Some(through(5))] {
            assert_eq!(after_a_message(&core, &reader(&[1, 2, 3], sent)), none);
        }
    }

    /// An object Core holds and the reader let go of is found at any message and
    /// at the end; one the reader alone keeps at the end is Core's next message's
    /// to release.
    #[test]
    fn an_object_core_holds_is_kept_at_every_message_and_at_the_end() {
        let core = told(&[1, 2], through(4));
        for sent in [None, Some(through(4)), Some(through(5))] {
            let gone = after_a_message(&core, &reader(&[1], sent));
            assert!(
                matches!(gone.as_slice(), [gone] if gone.contains(&format!("has no {:?}", id(2)))),
                "{gone:?}"
            );
        }
        assert_eq!(at_the_end(&core.ids, &reader(&[1], None)).len(), 1);
        assert_eq!(
            at_the_end(&core.ids, &reader(&[1, 2, 3], None)),
            Vec::<String>::new()
        );
    }

    /// An object a worker keeps that its reader's table lacks, or lost, is a leak,
    /// named with the worker.
    #[test]
    fn an_object_a_worker_keeps_and_its_reader_does_not_leaks() {
        let worker = WorkerId::mint(6);
        let held = [1, 2, 3].map(|number| (worker, id(number)));
        let leaks = of_workers(held.into_iter(), &reader(&[1, 3, 4], None));
        let leaked: Vec<Id> = leaks.iter().map(|(id, _)| *id).collect();
        assert_eq!(leaked, [id(2), id(3)]);
        let (_, leak) = &leaks[0];
        assert!(
            leak.contains(&format!("worker 6 still keeps {:?}", id(2))),
            "{leak}"
        );
    }
}
