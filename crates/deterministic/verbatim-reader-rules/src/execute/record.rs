//! What a walk reads of each node it reaches:
//! its `always` set in one
//! read, then each property a matcher asks for and the read did not give,
//! one at a time as the matcher comes to it, then the sets of the matchers
//! that hold. No property is read twice of a node, and no fact of a window for
//! two nodes in it.

use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::walk::NodeReads;
use verbatim_protocol::peer::{AppFailure, Matcher, NodeApi, NodeRef, PropertyReads, ReadSet};
use verbatim_windows_calls::api::uia::UiaPropertyId;

use super::Answered;
use crate::arena::{self, Node};
use crate::node::Taken;
use crate::platform::{Apis, Call, Platform};
use crate::values::{self, Object, Source, WindowsMet, cache_for};

/// What a walk reads of each node, with the UI Automation cache that a hop
/// asks for it.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct WalkReads {
    reads: NodeReads<NodeRef>,
    /// Every property that may be read of an element, since one not cached
    /// cannot be.
    pub(crate) cache: Vec<UiaPropertyId>,
}

impl WalkReads {
    /// What `reads` says, for a walk that tests `tested` of each node.
    pub(crate) fn new<'m>(
        reads: NodeReads<NodeRef>,
        tested: impl IntoIterator<Item = &'m Matcher>,
    ) -> Self {
        let mut all = reads.always.clone();
        for matcher in tested {
            all = all.with(&matcher.reads());
        }
        for (matcher, set) in &reads.when {
            all = all.with(&matcher.reads()).with(set);
        }
        Self {
            cache: cache_for(&all.of_uia()),
            reads,
        }
    }

    /// What is read of every node.
    pub(crate) const fn always(&self) -> &ReadSet<NodeRef> {
        &self.reads.always
    }
}

/// What has been read of one node.
#[derive(Debug)]
pub(crate) struct Record {
    api: NodeApi,
    /// Each property read so far, once.
    values: PropertyReads,
}

impl Record {
    /// `node`, met by a walk or a path, its `always` set read.
    pub(crate) fn read<P: Apis>(
        platform: &mut Platform<P>,
        node: &Taken<P>,
        reads: &WalkReads,
        met: &mut WindowsMet,
    ) -> Call<Self> {
        Ok(Self {
            api: match node {
                Taken::Node(node) => arena::api(node),
                Taken::Plain(..) => NodeApi::Window,
            },
            values: Self::values(platform, node, &reads.reads.always, met)?,
        })
    }

    /// The same of `node`, a child whose `accState`, `state`, a walk to the active one
    /// has read: its states are judged by that, as NVDA judges each child by one read
    /// (`nvda/source/NVDAObjects/IAccessible/qt.py` 28 to 32), and none is read again. A
    /// node of another object, the client of a window whose own object the child was, is
    /// read as any other.
    pub(crate) fn of_tested<P: Apis>(
        platform: &mut Platform<P>,
        (node, state): (&Node<P>, i32),
        reads: &WalkReads,
        met: &mut WindowsMet,
    ) -> Call<Option<Self>> {
        let object = match node.object() {
            // An object that a walk reached has no event's ids, and a window's client has.
            Object::Msaa(object) if object.event_ids().is_none() => object,
            Object::Msaa(_) | Object::Uia(_) => return Ok(None),
        };
        let set = reads
            .always()
            .clone()
            .with(&ReadSet::of(&[PropertyId::States]));
        let source = Source::Stated(object, state, &set);
        Ok(Some(Self {
            api: arena::api(node),
            values: values::read_among(platform, node.window.handle, source, met)?,
        }))
    }

    /// `set` read of `node`, a plain window's from its facts.
    fn values<P: Apis>(
        platform: &mut Platform<P>,
        node: &Taken<P>,
        set: &ReadSet<NodeRef>,
        met: &mut WindowsMet,
    ) -> Call<PropertyReads> {
        match node {
            Taken::Node(node) => {
                let source = Source::Object(node.object(), set);
                values::read_among(platform, node.window.handle, source, met)
            }
            Taken::Plain(window, facts, says_focus) => {
                values::read_plain(platform, window.handle, (facts, *says_focus), set.commons())
            }
        }
    }

    /// Reads of `set` what has not been read yet.
    fn add<P: Apis>(
        &mut self,
        platform: &mut Platform<P>,
        node: &Taken<P>,
        set: &ReadSet<NodeRef>,
        met: &mut WindowsMet,
    ) -> Call<()> {
        let mut missing = set.asked_of(self.api);
        missing.retain(|id| self.values.answer(*id).is_none());
        if !missing.is_empty() {
            let missing = ReadSet::of(&missing);
            let read = Self::values(platform, node, &missing, met)?;
            self.values.0.extend(read.0);
        }
        Ok(())
    }

    /// Whether `node` holds `matcher`. A property whose read failed has no
    /// value for it, as NVDA's getters empty a failed read.
    pub(crate) fn holds<P: Apis>(
        &mut self,
        platform: &mut Platform<P>,
        node: &Taken<P>,
        matcher: &Matcher,
        met: &mut WindowsMet,
    ) -> Answered<bool> {
        matcher.evaluate(self.api, &mut |id: PropertyId| {
            self.add(platform, node, &ReadSet::of(&[id]), met)?;
            let read = self.values.answer(id).map(|answer| &answer.value);
            Ok(match read {
                Some(Ok(value)) => value.clone(),
                Some(Err(AppFailure::TimedOut | AppFailure::Unreadable | AppFailure::Code(_)))
                | None => None::<PropertyValue>,
            })
        })
    }

    /// The node's answer: its `always` set, then each set whose matcher it
    /// holds. What only a matcher read is not in it.
    pub(crate) fn answer<P: Apis>(
        mut self,
        platform: &mut Platform<P>,
        node: &Taken<P>,
        reads: &WalkReads,
        met: &mut WindowsMet,
    ) -> Answered<PropertyReads> {
        let mut answered = reads.reads.always.asked_of(self.api);
        for (matcher, set) in &reads.reads.when {
            if self.holds(platform, node, matcher, met)? {
                self.add(platform, node, set, met)?;
                for id in set.asked_of(self.api) {
                    if !answered.contains(&id) {
                        answered.push(id);
                    }
                }
            }
        }
        let mut values = self.values.0;
        values.retain(|read| answered.contains(&read.id));
        Ok(PropertyReads(values))
    }
}
