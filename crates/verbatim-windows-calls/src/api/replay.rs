//! The replayed API: each call answered from the recording, or a miss.

use std::fmt::Debug;
use std::sync::Arc;

use serde::Deserialize;

use super::call::Call;
use super::shape::Shape;
use super::{Ids, Objects, callback};
use crate::blob::Hash;
use crate::json::Json;
use crate::object::ObjectId;

/// Where a replayed call finds its recorded answer: the recording's lines
/// of the turn being replayed (section 5.1).
pub trait Source {
    /// The recorded answer to `call`, made now; none for a miss, which the
    /// source lists.
    fn answer(&mut self, call: &Call) -> Option<Json>;

    /// A recorded answer to `call` that its answer's type does not read: a
    /// miss, which the source lists.
    fn unparsed(&mut self, call: &Call, error: &serde_json::Error);

    /// The time a read of the clock now answers: the recording's `clock`
    /// line at this place, or the turn's own time.
    fn now(&mut self) -> u64;

    /// Keeps `sink`, the sink of the hook the recording names `hook`, so
    /// that the replay delivers the hook's recorded callbacks into it.
    fn hooked(&mut self, hook: ObjectId, sink: callback::WinEventSink);

    /// Keeps `sink`, the sink of the UI Automation handler the recording
    /// names `handler`, so that the replay delivers the handler's recorded
    /// invocations into it.
    fn handled(&mut self, handler: ObjectId, sink: callback::ReplayedSink);

    /// Whether the gate refuses now: true exactly where the turn holds a
    /// `refused` line before its next call, which it then uses.
    fn refused(&mut self) -> bool;

    /// How a reader's write to Core made now ended: the error of a write the
    /// recording holds failing as it was made, which its `unwritten` line
    /// after the write's `send` line names; none for one that was made.
    fn unwritten(&mut self) -> Option<std::io::Error>;

    /// The bytes of the blob `hash`, which the answer to `call` names, from
    /// the recording's blob store; none for a miss, which the source lists.
    fn blob(&mut self, call: &Call, hash: Hash) -> Option<Arc<[u8]>>;
}

/// An API answered from a recording.
#[derive(Debug)]
pub struct Replayed<S> {
    source: S,
}

impl<S> Replayed<S> {
    /// An API answered from `source`.
    #[must_use]
    pub const fn new(source: S) -> Self {
        Self { source }
    }

    /// Its source.
    #[must_use]
    pub const fn source(&self) -> &S {
        &self.source
    }

    /// Its source, to change.
    pub const fn source_mut(&mut self) -> &mut S {
        &mut self.source
    }
}

impl<S> Objects for Replayed<S> {
    type Element = ObjectId;
    type Range = ObjectId;
    type Object = ObjectId;
    type Ia2 = ObjectId;
    type Process = ObjectId;
    type Request = ObjectId;
    type Walker = ObjectId;
    type Condition = ObjectId;
    type Pattern = ObjectId;
    type Ending = ObjectId;
    type Blob = Arc<[u8]>;
    type Miss = Missed;
}

/// The `copy` lines of a log: each reference's id, with the id it was
/// cloned from.
#[derive(Clone, Debug, Default)]
pub struct Copies(std::collections::BTreeMap<ObjectId, ObjectId>);

impl Copies {
    /// Adds a `copy` line's reference.
    pub fn add(&mut self, object: ObjectId, of: ObjectId) {
        self.0.insert(object, of);
    }

    /// The id the object `id` names was first received as.
    #[must_use]
    pub fn origin(&self, id: ObjectId) -> ObjectId {
        let mut at = id;
        while let Some(of) = self.0.get(&at) {
            at = *of;
        }
        at
    }
}

/// A replayed call that the recording does not answer, which its source
/// lists. The deciding layer answers it as a failed call, so the replay
/// runs on, never as a default value (`docs/design/recording.md`, "The
/// replay build's amendment", Failures).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Missed;

impl From<std::convert::Infallible> for Missed {
    fn from(never: std::convert::Infallible) -> Self {
        match never {}
    }
}

impl<S: Source> Replayed<S> {
    /// The answer to `call`, read as `T`.
    ///
    /// # Errors
    ///
    /// [`Missed`] when the source has no answer, or one `T` does not read.
    pub fn answer<T: for<'de> Deserialize<'de>>(&mut self, call: &Call) -> Result<T, Missed> {
        let answer = self.source.answer(call).ok_or(Missed)?;
        serde_json::from_str(answer.text()).map_err(|error| {
            self.source.unparsed(call, &error);
            Missed
        })
    }

    /// The answer to `call`, read as its shape `T` and each blob in it
    /// given its bytes from the source's store.
    ///
    /// # Errors
    ///
    /// [`Missed`] as [`answer`](Self::answer) gives it, or when a blob the
    /// answer names is not in the store.
    pub fn answer_shaped<T: Shape>(&mut self, call: &Call) -> Result<T::At<Self>, Missed>
    where
        T::At<Ids>: for<'de> Deserialize<'de>,
    {
        let at: T::At<Ids> = self.answer(call)?;
        let source = &mut self.source;
        T::resolved::<S>(at, &mut |hash| source.blob(call, hash)).ok_or(Missed)
    }
}
