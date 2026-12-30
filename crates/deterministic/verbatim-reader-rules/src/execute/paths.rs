//! The node at the end of a path from a start. The paths of one segment that share
//! their start and their first relations walk those once.

use verbatim_log::{self as log, Category};
use verbatim_model::WindowHandle;
use verbatim_model::objects::MsaaIds;
use verbatim_protocol::peer::batch::{Batch, Done, Redirect, StepPlace};
use verbatim_protocol::peer::walk::{PathFrom, Relation};
use verbatim_protocol::peer::walk_answers::ReaderPathAnswer;
use verbatim_protocol::peer::{AppFailure, Failure, Id, Named};

use super::record::{Record, WalkReads};
use super::walks::given;
use super::{Answered, OWN_WINDOW, Segment, Unanswered};
use crate::arena::Node;
use crate::node::{Crossing, PlainNow, Reached, Relative, Taken};
use crate::platform::{Apis, Platform};
use crate::run::Found;
use crate::values::WindowsMet;

/// What the first relations of a path came to.
#[derive(Debug)]
pub(crate) struct Walked<P: Apis> {
    start: Start,
    /// Those before the last.
    before: Vec<Relation>,
    last: Relation,
    /// `None` where the last of them gives no node.
    to: Option<Relative<P>>,
}

/// What the start of a path names, by which two are the same.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Start {
    Kept(Id),
    Earlier(StepPlace, Option<u32>),
    MsaaEvent(MsaaIds, Redirect),
    UiaWindow(WindowHandle),
    MsaaWindow(WindowHandle),
    Plain(WindowHandle),
    Focus,
}

impl From<&Named<'_>> for Start {
    fn from(named: &Named<'_>) -> Self {
        match named {
            Named::Node(node) => Self::Kept(node.id()),
            Named::Token(token) => Self::Kept(token.id()),
            Named::Earlier { place, item } => Self::Earlier(*place, *item),
            Named::MsaaEvent { ids, redirect } => Self::MsaaEvent(*ids, *redirect),
            Named::UiaWindow(window) => Self::UiaWindow(*window),
            Named::MsaaWindow(window) => Self::MsaaWindow(*window),
            Named::Plain(window) => Self::Plain(*window),
            Named::Focus => Self::Focus,
        }
    }
}

/// Where a relation of a path came to.
struct Hop<P: Apis> {
    to: Relative<P>,
    /// The relations from the start to it.
    way: Vec<Relation>,
    /// Whether another path of the segment came to it, and read it for itself.
    is_shared: bool,
}

impl<P: Apis> Segment<'_, P> {
    /// The node at the end of a path, whose hops are read nothing of.
    pub(super) fn path_from(
        &mut self,
        platform: &mut Platform<P>,
        path: &PathFrom,
        batch: &Batch,
        found: &mut Found,
    ) -> Answered<Done> {
        let PathFrom::Raw {
            start: _,
            path: relations,
            reads,
        } = path;
        let reads = WalkReads::new(reads.clone(), []);
        let missed = |at| Ok(Done::PathFrom(ReaderPathAnswer::Missed { at }));
        let Some((first, rest)) = relations.relations().split_first() else {
            return self.path_of_none(platform, path, &reads, found);
        };
        let mut crossing = self.crossing(batch.verdicts());
        let start = (path.start(), None);
        let Some(mut hop) = self.hop(platform, start, *first, (&mut crossing, &reads))? else {
            return missed(0);
        };
        let mut last = 0;
        for (at, relation) in (1..).zip(rest) {
            if matches!(hop.to, Relative::Msaa(_) | Relative::Unheld(_)) {
                break;
            }
            let from = (path.start(), Some(&hop));
            let Some(next) = self.hop(platform, from, *relation, (&mut crossing, &reads))? else {
                return missed(at);
            };
            (hop, last) = (next, at);
        }
        let Hop { to, is_shared, .. } = hop;
        let mut node = match to {
            Relative::Node(node) => node,
            Relative::Window(window) => {
                let window = self.finder(platform).plain(window);
                let Some((window, facts)) = given(window, "a path's window has gone")? else {
                    return missed(last);
                };
                let plain = Reached::Plain(window, PlainNow::Read(facts));
                let node = self.read(platform, plain, reads.always(), found)?;
                return Ok(Done::PathFrom(ReaderPathAnswer::Node(node)));
            }
            Relative::Msaa(window) => {
                return Ok(Done::PathFrom(ReaderPathAnswer::Msaa { at: last, window }));
            }
            // An object stands there, so the relation is not missed.
            Relative::Unheld(window) => {
                log::handled!(
                    Category::Uia,
                    ?window,
                    "a path enters a window whose element the listener does not hold: it fails"
                );
                return Err(Unanswered::Failed(Failure::Call(AppFailure::Unreadable)));
            }
        };
        if is_shared {
            // The other path had it fetched with what that one reads.
            let read = node.refresh(|element| platform.refresh(element, &reads.cache));
            if given(read, "a path's node has gone")?.is_none() {
                return missed(last);
            }
        }
        self.path_end(platform, node, &reads, found)
    }

    /// The start itself, for a path of no relation, which alone reads it.
    fn path_of_none(
        &mut self,
        platform: &mut Platform<P>,
        path: &PathFrom,
        reads: &WalkReads,
        found: &mut Found,
    ) -> Answered<Done> {
        let node = match self.one_reached(platform, path.start(), &reads.cache)? {
            Reached::Fetched(node) => node,
            reached @ Reached::Plain(..) => {
                let node = self.read(platform, reached, reads.always(), found)?;
                return Ok(Done::PathFrom(ReaderPathAnswer::Node(node)));
            }
            reached @ (Reached::Node(_) | Reached::Window(_)) => {
                let mut node = self.fetch(platform, reached)?;
                node.refresh(|element| platform.refresh(element, &reads.cache))?;
                node
            }
        };
        self.path_end(platform, node, reads, found)
    }

    /// Where `relation` leads of a path from `start`, from where the path is, `None` at
    /// its start; `None` where it gives no node. It is not asked again where a path of
    /// the segment went that way.
    fn hop(
        &mut self,
        platform: &mut Platform<P>,
        (start, from): (Named<'_>, Option<&Hop<P>>),
        relation: Relation,
        (crossing, reads): (&mut Crossing<'_, P>, &WalkReads),
    ) -> Answered<Option<Hop<P>>> {
        let named = Start::from(&start);
        let before = from.map_or(&[][..], |from| &from.way);
        let hop = |to, is_shared| {
            let mut way = before.to_vec();
            way.push(relation);
            Hop { to, way, is_shared }
        };
        let mut walked = self.walked.iter();
        let known = walked
            .find(|known| known.start == named && known.before == before && known.last == relation);
        if let Some(known) = known {
            return Ok(known.to.clone().map(|to| hop(to, true)));
        }
        let begun;
        let from = match from {
            Some(from) => &from.to,
            None => match self.one_reached(platform, start, &OWN_WINDOW)? {
                // A plain window has no relation it reads, the approved
                // difference of `docs/parity/focus-events.md`, "Reads of the
                // focus NVDA makes itself".
                Reached::Plain(..) => return Ok(None),
                reached @ (Reached::Fetched(_) | Reached::Node(_) | Reached::Window(_)) => {
                    begun = Relative::Node(self.fetch(platform, reached)?);
                    &begun
                }
            },
        };
        let cache = &reads.cache[..];
        let mut finder = self.finder(platform);
        let moved = match (from, relation) {
            (Relative::Node(node), Relation::Move(step)) => {
                finder.moved(node, step, crossing, cache)
            }
            (Relative::Node(node), Relation::Names(which)) => {
                finder.named(node, which, crossing, cache)
            }
            (Relative::Window(window), Relation::Move(step)) => {
                finder.window_moved(*window, step, crossing, cache)
            }
            // NVDA's plain `Window` names no child
            // (`NVDAObjects/__init__.py`, `activeChild`).
            (Relative::Window(_) | Relative::Msaa(_) | Relative::Unheld(_), _) => Ok(None),
        };
        let to = given(moved, "a path's relation gives no node")?.flatten();
        self.walked.push(Walked {
            start: named,
            before: before.to_vec(),
            last: relation,
            to: to.clone(),
        });
        Ok(to.map(|to| hop(to, false)))
    }

    /// The answer of a path that ends at `node`.
    fn path_end(
        &mut self,
        platform: &mut Platform<P>,
        node: Node<P>,
        reads: &WalkReads,
        found: &mut Found,
    ) -> Answered<Done> {
        let mut met = WindowsMet::default();
        let node = Taken::Node(node);
        let record = Record::read(platform, &node, reads, &mut met)?;
        let node = self.answer_record(platform, node, record, reads, &mut met, found)?;
        Ok(Done::PathFrom(ReaderPathAnswer::Node(node)))
    }
}
