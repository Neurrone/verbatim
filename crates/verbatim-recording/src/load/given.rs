//! What a log's lines have given so far: every reference to an object, by
//! its number, a first one by the answer or the callback that gave the
//! object and a clone by its `copy` line.

use std::collections::BTreeMap;
use std::num::NonZeroU32;

use crate::ids::{ObjectId, RefId, ThreadNo};
use crate::line::{Copied, Release};

/// Each reference given, with its object: an object was given when its
/// first reference was.
#[derive(Default)]
pub(super) struct Given(BTreeMap<RefId, ObjectId>);

impl Given {
    /// Adds the `objects` an answer or a callback gave.
    pub(super) fn receive(&mut self, objects: impl IntoIterator<Item = ObjectId>) {
        let first = |object| (RefId::first(object), object);
        self.0.extend(objects.into_iter().map(first));
    }

    /// Adds the clone a `copy` line gives; false, with nothing added, when
    /// its number is another reference's.
    pub(super) fn copy(&mut self, copied: Copied) -> bool {
        if self.0.contains_key(&copied.reference) {
            return false;
        }
        self.0.insert(copied.reference, copied.object);
        true
    }

    /// Whether `object` was given.
    pub(super) fn holds(&self, object: ObjectId) -> bool {
        self.0.get(&RefId::first(object)) == Some(&object)
    }

    /// Whether the reference `released` names was given, to its object.
    pub(super) fn gave(&self, released: Release) -> bool {
        self.0.get(&released.reference) == Some(&released.object)
    }

    /// The numbers `thread` gave, each with its place in the thread's count.
    pub(super) fn by(&self, thread: ThreadNo) -> impl Iterator<Item = (RefId, NonZeroU32)> + '_ {
        self.0
            .keys()
            .filter_map(move |reference| Some((*reference, reference.given_by(thread)?)))
    }
}
