//! What a walk reads of each node it reaches
//! (`docs/design/typed-protocol.md`, section 4.3): its `always` set in one
//! read, then each property a matcher asks for and the read did not give,
//! one at a time as the matcher comes to it, then the sets of the matchers
//! that hold. No property is read twice of a node.

use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::walk::NodeReads;
use verbatim_protocol::peer::{AppFailure, Matcher, NodeApi, NodeRef, PropertyReads, ReadSet};
use verbatim_windows_calls::api::uia::UiaPropertyId;

use super::Answered;
use crate::arena::{self, Node};
use crate::platform::{Apis, Call, Platform};
use crate::values::{self, Source, cache_for};

/// What a walk reads of each node, with the UI Automation cache that a hop
/// asks for it.
#[derive(Debug)]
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
    /// `node`, its `always` set read.
    pub(crate) fn read<P: Apis>(
        platform: &mut Platform<P>,
        node: &Node<P>,
        reads: &WalkReads,
    ) -> Call<Self> {
        let source = Source::Object(node.object(), &reads.reads.always);
        Ok(Self {
            api: arena::api(node),
            values: values::read(platform, node.window.handle, source)?,
        })
    }

    /// Reads of `set` what has not been read yet.
    fn add<P: Apis>(
        &mut self,
        platform: &mut Platform<P>,
        node: &Node<P>,
        set: &ReadSet<NodeRef>,
    ) -> Call<()> {
        let mut missing = set.asked_of(self.api);
        missing.retain(|id| self.values.answer(*id).is_none());
        if !missing.is_empty() {
            let missing = ReadSet::of(&missing);
            let source = Source::Object(node.object(), &missing);
            let read = values::read(platform, node.window.handle, source)?;
            self.values.0.extend(read.0);
        }
        Ok(())
    }

    /// Whether `node` holds `matcher`. A property whose read failed has no
    /// value for it, as NVDA's getters empty a failed read.
    pub(crate) fn holds<P: Apis>(
        &mut self,
        platform: &mut Platform<P>,
        node: &Node<P>,
        matcher: &Matcher,
    ) -> Answered<bool> {
        matcher.evaluate(self.api, &mut |id: PropertyId| {
            self.add(platform, node, &ReadSet::of(&[id]))?;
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
        node: &Node<P>,
        reads: &WalkReads,
    ) -> Answered<PropertyReads> {
        let mut answered = reads.reads.always.asked_of(self.api);
        for (matcher, set) in &reads.reads.when {
            if self.holds(platform, node, matcher)? {
                self.add(platform, node, set)?;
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
