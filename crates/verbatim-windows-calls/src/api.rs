//! The API traits at Verbatim's boundary with Windows and applications,
//! each declared once, so that every call is recorded and replayed by
//! construction (`docs/design/recording.md`, "The replay build's
//! amendment").
//!
//! `api!`, this module's own macro, declares an API from one list of its
//! methods. From
//! that list it writes:
//!
//! - the trait, each method exactly one call, deciding nothing;
//! - the API's call enum, one variant per method with its arguments, objects
//!   given as their recording ids;
//! - [`Recorded`]'s implementation, which makes the call through the API it
//!   wraps and has its [`Writes`] write the `typed` and `returned` lines;
//! - [`Replayed`]'s implementation, which answers the call from a
//!   recording's lines.
//!
//! A method's arguments and answer are written as shapes ([`Shape`]): a
//! plain value [`P`], an object ([`El`], [`Rn`], [`Ob`] or [`Pr`]), or an
//! `Option`, `Vec`, `Result` or pair of shapes. A shape names one type for
//! each set of [`Objects`]: the live API's, [`Recorded`]'s, which pairs each
//! object with its recording id, and the recording's own, [`Ids`].
//!
//! The recorder that writes the lines is the recording crate's, behind
//! [`Writes`], so that this module, which the readers' deciding layer on a
//! reducer's path names, reaches no file, thread or clock. Each of its
//! methods takes an [`Only`], which only this module makes, so that only
//! [`Recorded`] and [`Held`] write an input line (the amendment, "How the
//! compiler enforces it").

use std::fmt::{self, Debug};
use std::marker::PhantomData;
use std::num::NonZeroU64;
use std::sync::Arc;

use serde::de::{self, SeqAccess, Visitor};
use serde::ser::SerializeSeq;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use verbatim_model::{Pid, ThreadId, WindowHandle};

use crate::blob::{BlobRef, Hash, Kept};
use crate::json::Json;
use crate::object::ObjectId;
use crate::utf16::Utf16;

/// What writes a recorded API's input lines: the recording crate's
/// recorder, or nothing for a process that does not record.
pub trait Writes: Debug + Sync {
    /// Writes a `typed` line with the call `call` gives, and gives its line
    /// number. Gives none, with `call` not asked, when nothing is recorded;
    /// none too for a call `call` cannot name, an object in it having no
    /// id.
    fn typed(&self, call: &mut dyn FnMut() -> Option<Call>, only: Only) -> Option<NonZeroU64>;

    /// Writes the `returned` line of the call whose `typed` line is `call`;
    /// an answer that could not be written ends the recording, failed.
    fn returned(&self, call: NonZeroU64, answer: Result<Json, serde_json::Error>, only: Only);

    /// A new id for an object just received.
    fn mint(&self, only: Only) -> ObjectRef;

    /// A new id for a new reference to the object `of` names, written as a
    /// `copy` line.
    fn copy(&self, of: ObjectRef, only: Only) -> ObjectRef;

    /// Writes a reference's `release` line.
    fn release(&self, object: ObjectRef, only: Only);

    /// Writes a read of the clock, `us`, as a `clock` line.
    fn clock(&self, us: u64, only: Only);

    /// Writes a `delivered` line: the callback `callback` gives, delivered
    /// to the registration `to`. Writes nothing, with `callback` not asked,
    /// when nothing is recorded or the registration has no id.
    fn delivered(&self, to: ObjectRef, callback: &mut dyn FnMut() -> Callback, only: Only);

    /// Writes a `refused` line: the gate refused a counted call, since its
    /// worker was abandoned.
    fn refused(&self, only: Only);

    /// Stores `bytes` once in the recording's blob store, on the calling
    /// thread, and gives what it made of them: [`BlobRef::Off`] when
    /// nothing is recorded or the store failed, which stops recording, so
    /// that no line names a blob not stored (section 6.6).
    fn store(&self, bytes: &[u8], only: Only) -> BlobRef;
}

/// The proof that a [`Writes`] method is called from this module: its field
/// is private, so no other crate makes one.
#[derive(Debug)]
pub struct Only(());

/// An object's recording id, or none when its process does not record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectRef {
    /// Its process does not record, its recording stopped, or the calling
    /// thread has no number for it.
    Off,
    /// Its id.
    Id(ObjectId),
}

/// The kinds of object an API hands out, one type each.
pub trait Objects {
    /// A UI Automation element.
    type Element: Clone + Debug;
    /// A UI Automation text range.
    type Range: Clone + Debug;
    /// An MSAA object.
    type Object: Clone + Debug;
    /// An `IAccessible2` object, which only [`MsaaApi::ia2_of`] gives, so
    /// that no `IAccessible2` call can be made on a plain MSAA object.
    type Ia2: Clone + Debug;
    /// An open process.
    type Process: Debug;
    /// A UI Automation cache request.
    type Request: Clone + Debug;
    /// A UI Automation tree walker.
    type Walker: Clone + Debug;
    /// A UI Automation condition.
    type Condition: Clone + Debug;
    /// A UI Automation text pattern.
    type Pattern: Clone + Debug;
    /// The GUI's end, asked for and not yet waited for: what
    /// [`MenuApi::end`] answers and [`MenuApi::ended`] waits on, so that no
    /// wait can be written without its end.
    type Ending: Debug;
    /// A blob: a large value the recording keeps once, by its hash, in its
    /// blob store (section 6.6), such as a file's bytes.
    type Blob: Debug;
    /// What a call that cannot be answered gives: nothing a live call can
    /// ([`std::convert::Infallible`]), and the replay's [`Missed`].
    type Miss: Into<Missed> + Debug;
}

/// The recording's objects: each its recording id.
#[derive(Debug)]
pub enum Ids {}

impl Objects for Ids {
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
    type Blob = Hash;
    type Miss = Missed;
}

/// A live API's objects: its blobs are their bytes. Only a live API is
/// recorded, so only its blobs are stored.
pub trait Live: Objects<Blob = Vec<u8>> {}

impl<T: Objects<Blob = Vec<u8>>> Live for T {}

/// The type of an argument or answer, for each set of [`Objects`].
pub trait Shape {
    /// The type with `O`'s objects.
    type At<O: Objects>;

    /// A live answer, each object in it given its recording id and each
    /// blob stored.
    fn held<A: Live>(at: Self::At<A>, recorder: &'static dyn Writes) -> Self::At<Recorded<A>>;

    /// Its form in a line: each object as its id and each blob as its
    /// hash; none when an object has no id or a blob was not stored, which
    /// happens only once its thread's recording stopped, so that no line
    /// names a blob the store does not hold.
    fn wire<A: Objects>(at: &Self::At<Recorded<A>>) -> Option<Self::At<Ids>>;

    /// Adds the objects it names to `out`.
    fn ids(at: &Self::At<Ids>, out: &mut Vec<ObjectId>);

    /// Changes each object it names by `change`.
    fn ids_mut(at: &mut Self::At<Ids>, change: &mut dyn FnMut(&mut ObjectId));

    /// Adds the blobs it names to `out`: the loader's enumerator, which
    /// finds each store file a line needs (section 6.6).
    fn blobs(at: &Self::At<Ids>, out: &mut Vec<Hash>);

    /// Its form in a replay, each blob given its bytes by `blob`; none when
    /// `blob` finds one not, a miss its source lists.
    fn resolved<S>(
        at: Self::At<Ids>,
        blob: &mut dyn FnMut(Hash) -> Option<Arc<[u8]>>,
    ) -> Option<Self::At<Replayed<S>>>;
}

/// The shape of an argument: a plain value, one object, or a list of
/// objects, which the recorded call hands on to the live API.
pub trait Arg: Shape {
    /// The live argument inside a recorded one: itself for a plain value or
    /// an object, and for a list, its objects' live references cloned, since
    /// a list of held objects holds no list of live ones.
    fn inner<A: Objects>(at: &Self::At<Recorded<A>>) -> Lent<'_, Self::At<A>>;

    /// A replayed argument in its line's form.
    fn replayed<S>(at: &Self::At<Replayed<S>>) -> Self::At<Ids>;
}

/// An argument as the live API is lent it ([`Arg::inner`]).
#[derive(Debug)]
pub enum Lent<'a, T> {
    /// The recorded argument's own.
    Borrowed(&'a T),
    /// Made for the call.
    Owned(T),
}

impl<T> std::ops::Deref for Lent<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        match self {
            Self::Borrowed(at) => at,
            Self::Owned(at) => at,
        }
    }
}

/// A plain value: the same type whatever the objects.
pub struct P<T>(PhantomData<T>);

/// A UI Automation element.
pub enum El {}

/// A UI Automation text range.
pub enum Rn {}

/// An MSAA object.
pub enum Ob {}

/// An `IAccessible2` object.
pub enum I2 {}

/// An open process.
pub enum Pr {}

/// A UI Automation cache request.
pub enum Rq {}

/// A UI Automation tree walker.
pub enum Wk {}

/// A UI Automation condition.
pub enum Cd {}

/// A UI Automation text pattern.
pub enum Pt {}

/// The GUI's end, asked for.
pub enum En {}

impl<T: Clone> Shape for P<T> {
    type At<O: Objects> = T;

    fn held<A: Live>(at: T, _: &'static dyn Writes) -> T {
        at
    }

    fn wire<A: Objects>(at: &T) -> Option<T> {
        Some(at.clone())
    }

    fn ids(_: &T, _: &mut Vec<ObjectId>) {}

    fn ids_mut(_: &mut T, _: &mut dyn FnMut(&mut ObjectId)) {}

    fn blobs(_: &T, _: &mut Vec<Hash>) {}

    fn resolved<S>(at: T, _: &mut dyn FnMut(Hash) -> Option<Arc<[u8]>>) -> Option<T> {
        Some(at)
    }
}

impl<T: Clone> Arg for P<T> {
    fn inner<A: Objects>(at: &T) -> Lent<'_, T> {
        Lent::Borrowed(at)
    }

    fn replayed<S>(at: &T) -> T {
        at.clone()
    }
}

/// An object shape: which of the [`Objects`] it is.
macro_rules! object_shape {
    ($shape:ident, $kind:ident) => {
        impl Shape for $shape {
            type At<O: Objects> = O::$kind;

            fn held<A: Live>(at: A::$kind, recorder: &'static dyn Writes) -> Held<A::$kind> {
                Held::minted(at, recorder)
            }

            fn wire<A: Objects>(at: &Held<A::$kind>) -> Option<ObjectId> {
                at.id()
            }

            fn ids(at: &ObjectId, out: &mut Vec<ObjectId>) {
                out.push(*at);
            }

            fn ids_mut(at: &mut ObjectId, change: &mut dyn FnMut(&mut ObjectId)) {
                change(at);
            }

            fn blobs(_: &ObjectId, _: &mut Vec<Hash>) {}

            fn resolved<S>(
                at: ObjectId,
                _: &mut dyn FnMut(Hash) -> Option<Arc<[u8]>>,
            ) -> Option<ObjectId> {
                Some(at)
            }
        }

        impl Arg for $shape {
            fn inner<A: Objects>(at: &Held<A::$kind>) -> Lent<'_, A::$kind> {
                Lent::Borrowed(&at.inner)
            }

            fn replayed<S>(at: &ObjectId) -> ObjectId {
                *at
            }
        }
    };
}

object_shape!(El, Element);
object_shape!(Rn, Range);
object_shape!(Ob, Object);
object_shape!(I2, Ia2);
object_shape!(Pr, Process);
object_shape!(Rq, Request);
object_shape!(Wk, Walker);
object_shape!(Cd, Condition);
object_shape!(Pt, Pattern);
object_shape!(En, Ending);

impl<S: Shape> Shape for Option<S> {
    type At<O: Objects> = Option<S::At<O>>;

    fn held<A: Live>(at: Self::At<A>, recorder: &'static dyn Writes) -> Self::At<Recorded<A>> {
        at.map(|at| S::held::<A>(at, recorder))
    }

    fn wire<A: Objects>(at: &Self::At<Recorded<A>>) -> Option<Self::At<Ids>> {
        match at {
            Some(at) => S::wire::<A>(at).map(Some),
            None => Some(None),
        }
    }

    fn ids(at: &Self::At<Ids>, out: &mut Vec<ObjectId>) {
        if let Some(at) = at {
            S::ids(at, out);
        }
    }

    fn ids_mut(at: &mut Self::At<Ids>, change: &mut dyn FnMut(&mut ObjectId)) {
        if let Some(at) = at {
            S::ids_mut(at, change);
        }
    }

    fn blobs(at: &Self::At<Ids>, out: &mut Vec<Hash>) {
        if let Some(at) = at {
            S::blobs(at, out);
        }
    }

    fn resolved<R>(
        at: Self::At<Ids>,
        blob: &mut dyn FnMut(Hash) -> Option<Arc<[u8]>>,
    ) -> Option<Self::At<Replayed<R>>> {
        match at {
            Some(at) => S::resolved::<R>(at, blob).map(Some),
            None => Some(None),
        }
    }
}

impl<S: Shape> Shape for Vec<S> {
    type At<O: Objects> = Vec<S::At<O>>;

    fn held<A: Live>(at: Self::At<A>, recorder: &'static dyn Writes) -> Self::At<Recorded<A>> {
        at.into_iter()
            .map(|at| S::held::<A>(at, recorder))
            .collect()
    }

    fn wire<A: Objects>(at: &Self::At<Recorded<A>>) -> Option<Self::At<Ids>> {
        at.iter().map(S::wire::<A>).collect()
    }

    fn ids(at: &Self::At<Ids>, out: &mut Vec<ObjectId>) {
        for at in at {
            S::ids(at, out);
        }
    }

    fn ids_mut(at: &mut Self::At<Ids>, change: &mut dyn FnMut(&mut ObjectId)) {
        for at in at {
            S::ids_mut(at, change);
        }
    }

    fn blobs(at: &Self::At<Ids>, out: &mut Vec<Hash>) {
        for at in at {
            S::blobs(at, out);
        }
    }

    fn resolved<R>(
        at: Self::At<Ids>,
        blob: &mut dyn FnMut(Hash) -> Option<Arc<[u8]>>,
    ) -> Option<Self::At<Replayed<R>>> {
        at.into_iter()
            .map(|at| S::resolved::<R>(at, blob))
            .collect()
    }
}

/// A list of ranges, as a remote program imports them.
impl Arg for Vec<Rn> {
    fn inner<A: Objects>(at: &Vec<Held<A::Range>>) -> Lent<'_, Vec<A::Range>> {
        Lent::Owned(at.iter().map(|at| at.inner.clone()).collect())
    }

    fn replayed<S>(at: &Vec<ObjectId>) -> Vec<ObjectId> {
        at.clone()
    }
}

impl<S: Shape, E: Shape> Shape for Result<S, E> {
    type At<O: Objects> = Result<S::At<O>, E::At<O>>;

    fn held<A: Live>(at: Self::At<A>, recorder: &'static dyn Writes) -> Self::At<Recorded<A>> {
        at.map(|at| S::held::<A>(at, recorder))
            .map_err(|at| E::held::<A>(at, recorder))
    }

    fn wire<A: Objects>(at: &Self::At<Recorded<A>>) -> Option<Self::At<Ids>> {
        match at {
            Ok(at) => S::wire::<A>(at).map(Ok),
            Err(at) => E::wire::<A>(at).map(Err),
        }
    }

    fn ids(at: &Self::At<Ids>, out: &mut Vec<ObjectId>) {
        match at {
            Ok(at) => S::ids(at, out),
            Err(at) => E::ids(at, out),
        }
    }

    fn ids_mut(at: &mut Self::At<Ids>, change: &mut dyn FnMut(&mut ObjectId)) {
        match at {
            Ok(at) => S::ids_mut(at, change),
            Err(at) => E::ids_mut(at, change),
        }
    }

    fn blobs(at: &Self::At<Ids>, out: &mut Vec<Hash>) {
        match at {
            Ok(at) => S::blobs(at, out),
            Err(at) => E::blobs(at, out),
        }
    }

    fn resolved<R>(
        at: Self::At<Ids>,
        blob: &mut dyn FnMut(Hash) -> Option<Arc<[u8]>>,
    ) -> Option<Self::At<Replayed<R>>> {
        match at {
            Ok(at) => S::resolved::<R>(at, blob).map(Ok),
            Err(at) => E::resolved::<R>(at, blob).map(Err),
        }
    }
}

impl<S: Shape, T: Shape> Shape for (S, T) {
    type At<O: Objects> = (S::At<O>, T::At<O>);

    fn held<A: Live>(at: Self::At<A>, recorder: &'static dyn Writes) -> Self::At<Recorded<A>> {
        (S::held::<A>(at.0, recorder), T::held::<A>(at.1, recorder))
    }

    fn wire<A: Objects>(at: &Self::At<Recorded<A>>) -> Option<Self::At<Ids>> {
        Some((S::wire::<A>(&at.0)?, T::wire::<A>(&at.1)?))
    }

    fn ids(at: &Self::At<Ids>, out: &mut Vec<ObjectId>) {
        S::ids(&at.0, out);
        T::ids(&at.1, out);
    }

    fn ids_mut(at: &mut Self::At<Ids>, change: &mut dyn FnMut(&mut ObjectId)) {
        S::ids_mut(&mut at.0, change);
        T::ids_mut(&mut at.1, change);
    }

    fn blobs(at: &Self::At<Ids>, out: &mut Vec<Hash>) {
        S::blobs(&at.0, out);
        T::blobs(&at.1, out);
    }

    fn resolved<R>(
        at: Self::At<Ids>,
        blob: &mut dyn FnMut(Hash) -> Option<Arc<[u8]>>,
    ) -> Option<Self::At<Replayed<R>>> {
        Some((S::resolved::<R>(at.0, blob)?, T::resolved::<R>(at.1, blob)?))
    }
}

/// The elements a property's value names, or another value
/// ([`uia::ElementsOr`]).
pub enum Named {}

impl Shape for Named {
    type At<O: Objects> = uia::ElementsOr<O::Element>;

    fn held<A: Live>(at: Self::At<A>, recorder: &'static dyn Writes) -> Self::At<Recorded<A>> {
        match at {
            uia::ElementsOr::Elements(elements) => {
                uia::ElementsOr::Elements(<Vec<El>>::held::<A>(elements, recorder))
            }
            uia::ElementsOr::Value(value) => uia::ElementsOr::Value(value),
        }
    }

    fn wire<A: Objects>(at: &Self::At<Recorded<A>>) -> Option<uia::NamedIds> {
        Some(match at {
            uia::ElementsOr::Elements(elements) => {
                uia::ElementsOr::Elements(<Vec<El>>::wire::<A>(elements)?)
            }
            uia::ElementsOr::Value(value) => uia::ElementsOr::Value(value.clone()),
        })
    }

    fn ids(at: &uia::NamedIds, out: &mut Vec<ObjectId>) {
        if let uia::ElementsOr::Elements(elements) = at {
            out.extend(elements);
        }
    }

    fn ids_mut(at: &mut uia::NamedIds, change: &mut dyn FnMut(&mut ObjectId)) {
        if let uia::ElementsOr::Elements(elements) = at {
            elements.iter_mut().for_each(change);
        }
    }

    fn blobs(_: &uia::NamedIds, _: &mut Vec<Hash>) {}

    fn resolved<R>(
        at: uia::NamedIds,
        _: &mut dyn FnMut(Hash) -> Option<Arc<[u8]>>,
    ) -> Option<uia::NamedIds> {
        Some(at)
    }
}

/// An MSAA object reached from another ([`msaa::Reached`]).
pub enum Reach {}

impl Shape for Reach {
    type At<O: Objects> = msaa::Reached<O::Object>;

    fn held<A: Live>(at: Self::At<A>, recorder: &'static dyn Writes) -> Self::At<Recorded<A>> {
        match at {
            msaa::Reached::Nothing => msaa::Reached::Nothing,
            msaa::Reached::Child(child) => msaa::Reached::Child(child),
            msaa::Reached::Object(object) => msaa::Reached::Object(Ob::held::<A>(object, recorder)),
            msaa::Reached::Other => msaa::Reached::Other,
        }
    }

    fn wire<A: Objects>(at: &Self::At<Recorded<A>>) -> Option<msaa::Reached<ObjectId>> {
        Some(match at {
            msaa::Reached::Nothing => msaa::Reached::Nothing,
            msaa::Reached::Child(child) => msaa::Reached::Child(*child),
            msaa::Reached::Object(object) => msaa::Reached::Object(Ob::wire::<A>(object)?),
            msaa::Reached::Other => msaa::Reached::Other,
        })
    }

    fn ids(at: &msaa::Reached<ObjectId>, out: &mut Vec<ObjectId>) {
        if let msaa::Reached::Object(object) = at {
            out.push(*object);
        }
    }

    fn ids_mut(at: &mut msaa::Reached<ObjectId>, change: &mut dyn FnMut(&mut ObjectId)) {
        if let msaa::Reached::Object(object) = at {
            change(object);
        }
    }

    fn blobs(_: &msaa::Reached<ObjectId>, _: &mut Vec<Hash>) {}

    fn resolved<R>(
        at: msaa::Reached<ObjectId>,
        _: &mut dyn FnMut(Hash) -> Option<Arc<[u8]>>,
    ) -> Option<msaa::Reached<ObjectId>> {
        Some(at)
    }
}

/// A blob (section 6.6): its bytes in a live API, the bytes with what the
/// recorder made of them in a recorded one, its hash in a line, and the
/// bytes the store gave back in a replay. It is an answer's shape only: no
/// call sends a blob out today.
pub enum Bl {}

impl Shape for Bl {
    type At<O: Objects> = O::Blob;

    /// Stored through the recorder, as an object is given its id.
    fn held<A: Live>(at: Vec<u8>, recorder: &'static dyn Writes) -> Kept {
        let stored = recorder.store(&at, Only(()));
        Kept::new(at, stored)
    }

    fn wire<A: Objects>(at: &Kept) -> Option<Hash> {
        match at.stored() {
            BlobRef::Stored(hash) => Some(hash),
            BlobRef::Off => None,
        }
    }

    fn ids(_: &Hash, _: &mut Vec<ObjectId>) {}

    fn ids_mut(_: &mut Hash, _: &mut dyn FnMut(&mut ObjectId)) {}

    fn blobs(at: &Hash, out: &mut Vec<Hash>) {
        out.push(*at);
    }

    fn resolved<R>(at: Hash, blob: &mut dyn FnMut(Hash) -> Option<Arc<[u8]>>) -> Option<Arc<[u8]>> {
        blob(at)
    }
}

/// A live object with its own recording id: each reference its own, so
/// that a clone's release never ends another reference's id (section 3.2).
pub struct Held<T> {
    inner: T,
    id: ObjectRef,
    recorder: &'static dyn Writes,
}

impl<T> Held<T> {
    /// `inner`, just received, with a new id.
    fn minted(inner: T, recorder: &'static dyn Writes) -> Self {
        Self {
            inner,
            id: recorder.mint(Only(())),
            recorder,
        }
    }

    /// Its recording id; none once its thread's recording stopped, or in a
    /// process that does not record.
    #[must_use]
    pub const fn id(&self) -> Option<ObjectId> {
        match self.id {
            ObjectRef::Id(id) => Some(id),
            ObjectRef::Off => None,
        }
    }
}

impl<T: Clone> Clone for Held<T> {
    /// A new reference to the same object, with a new id, written as a
    /// `copy` of the id it was cloned from.
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
            id: self.recorder.copy(self.id, Only(())),
            recorder: self.recorder,
        }
    }
}

impl<T> Drop for Held<T> {
    fn drop(&mut self) {
        self.recorder.release(self.id, Only(()));
    }
}

/// A held object is written in a hand-off's content as its recording id
/// (section 3.3).
impl<T> Serialize for Held<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.id().serialize(serializer)
    }
}

impl<T: Debug> Debug for Held<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Held")
            .field("inner", &self.inner)
            .field("id", &self.id)
            .field("recorder", self.recorder)
            .finish()
    }
}

/// An API whose calls are recorded: each call made through `api`, with its
/// `call` and `answer` lines written around it.
#[derive(Debug)]
pub struct Recorded<A> {
    api: A,
    recorder: &'static dyn Writes,
}

impl<A> Recorded<A> {
    /// `api`, recording into `recorder`.
    #[must_use]
    pub const fn new(api: A, recorder: &'static dyn Writes) -> Self {
        Self { api, recorder }
    }

    /// Ends it, giving back the API it wrapped.
    pub fn into_api(self) -> A {
        self.api
    }
}

impl<A: Objects> Objects for Recorded<A> {
    type Element = Held<A::Element>;
    type Range = Held<A::Range>;
    type Object = Held<A::Object>;
    type Ia2 = Held<A::Ia2>;
    type Process = Held<A::Process>;
    type Request = Held<A::Request>;
    type Walker = Held<A::Walker>;
    type Condition = Held<A::Condition>;
    type Pattern = Held<A::Pattern>;
    type Ending = Held<A::Ending>;
    type Blob = Kept;
    type Miss = A::Miss;
}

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

/// Gives [`Gated`] an API's methods. A `gated` API's are inherent methods,
/// so that none of its calls is made around the gate: one counted as a
/// kind of [`Counted`] asks the gate first and answers [`Unmade`]; one
/// declared `counts nothing`, made in this process, is made straight
/// through. Its kinds' `counted` is the one exhaustive match of what each
/// call counts as, written from the same declarations. An `open` API's
/// calls are never counted: [`Gated`] implements the API itself, straight
/// through.
macro_rules! gate {
    (
        gated, $api:ident, $kinds:ident,
        $( $variant:ident => fn $method:ident($($arg:ident: $arg_shape:ty),*) -> $answer:ty, counts $counted:ident; )*
    ) => {
        impl $kinds {
            /// What a call of this kind counts as, none for one made in
            /// this process (`books/dev/src/reference/performance.md`,
            /// "What counts as a call"). One call counts once, however
            /// many round trips it makes inside it.
            #[must_use]
            pub const fn counted(self) -> Option<$crate::api::Counted> {
                match self {
                    $( Self::$variant => gate!(@counted $counted), )*
                }
            }
        }

        impl<A: $api + $crate::api::LinkApi, C: $crate::api::Count> $crate::api::Gated<A, C> {
            $( gate!(@method $api, $kinds, $variant, $method, ($($arg: $arg_shape),*), $answer, $counted); )*
        }
    };
    (@counted nothing) => { None };
    (@counted $counted:ident) => { Some($crate::api::Counted::$counted) };
    (@method $api:ident, $kinds:ident, $variant:ident, $method:ident, ($($arg:ident: $arg_shape:ty),*), $answer:ty, nothing) => {
        #[doc = concat!(
            "[`", stringify!($api), "::", stringify!($method),
            "`], made in this process, so straight through the gate."
        )]
        ///
        /// # Errors
        ///
        /// Only a replayed call, when the recording does not answer it.
        pub fn $method(
            &mut self,
            $($arg: &<$arg_shape as $crate::api::Shape>::At<A>),*
        ) -> Result<<$answer as $crate::api::Shape>::At<A>, A::Miss> {
            self.api.$method($($arg),*)
        }
    };
    (@method $api:ident, $kinds:ident, $variant:ident, $method:ident, ($($arg:ident: $arg_shape:ty),*), $answer:ty, $counted:ident) => {
        #[doc = concat!(
            "[`", stringify!($api), "::", stringify!($method),
            "`], made only if the gate lets it through, and counted as `",
            stringify!($counted), "`."
        )]
        ///
        /// # Errors
        ///
        /// [`Unmade::Refused`] when the gate refused it, and
        /// [`Unmade::Missed`] for a replayed call the recording does not
        /// answer.
        pub fn $method(
            &mut self,
            $($arg: &<$arg_shape as $crate::api::Shape>::At<A>),*
        ) -> Result<<$answer as $crate::api::Shape>::At<A>, $crate::api::Unmade<A::Miss>> {
            self.admit($crate::api::Counted::$counted)?;
            self.api.$method($($arg),*).map_err($crate::api::Unmade::Missed)
        }
    };
    (
        open, $api:ident, $kinds:ident,
        $( $variant:ident => fn $method:ident($($arg:ident: $arg_shape:ty),*) -> $answer:ty; )*
    ) => {
        impl<A: $api, C> $api for $crate::api::Gated<A, C> {
            $(
                fn $method(
                    &mut self,
                    $($arg: &<$arg_shape as $crate::api::Shape>::At<Self>),*
                ) -> Result<<$answer as $crate::api::Shape>::At<Self>, Self::Miss> {
                    self.api.$method($($arg),*)
                }
            )*
        }
    };
}

/// Declares an API: its trait, its call enum, and the [`Recorded`] and
/// [`Replayed`] implementations, from one list of its methods. It is this
/// module's own, since [`Recorded`]'s implementation makes an [`Only`].
///
/// Each method is written as its call enum's variant, then its signature
/// with a shape for each argument and for its answer (see `WindowsApi`'s
/// declaration below): an argument is a plain value or one object, and the
/// answer any shape.
macro_rules! api {
    (
        $(#[$meta:meta])*
        pub trait $api:ident, calls $calls:ident, kinds $kinds:ident, in $wrap:ident, $gate:tt {
            $(
                $(#[$method_meta:meta])*
                $variant:ident => fn $method:ident($($arg:ident: $arg_shape:ty),* $(,)?) -> $answer:ty $(, counts $counted:ident)?;
            )*
        }
    ) => {
        $(#[$meta])*
        pub trait $api: $crate::api::Objects + Sized {
            $(
                $(#[$method_meta])*
                ///
                /// # Errors
                ///
                /// Only a replayed call, when the recording does not answer it.
                fn $method(
                    &mut self,
                    $($arg: &<$arg_shape as $crate::api::Shape>::At<Self>),*
                ) -> Result<<$answer as $crate::api::Shape>::At<Self>, Self::Miss>;
            )*
        }

        #[doc = concat!("Which method of [`", stringify!($api), "`] a call is, with no arguments.")]
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $kinds {
            $(
                #[doc = concat!("[`", stringify!($api), "::", stringify!($method), "`].")]
                $variant
            ),*
        }

        gate! {
            $gate, $api, $kinds,
            $( $variant => fn $method($($arg: $arg_shape),*) -> $answer $(, counts $counted)?; )*
        }

        #[doc = concat!("A call of [`", stringify!($api), "`], with its arguments.")]
        #[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
        #[serde(rename_all = "snake_case", deny_unknown_fields)]
        pub enum $calls {
            $(
                #[doc = concat!("[`", stringify!($api), "::", stringify!($method), "`].")]
                $variant {
                    $(
                        #[doc = concat!("`", stringify!($arg), "`.")]
                        $arg: <$arg_shape as $crate::api::Shape>::At<$crate::api::Ids>
                    ),*
                }
            ),*
        }

        impl $calls {
            /// The method's name, which a line's call writes after its
            /// API's (`docs/design/recording.md`, section 6.5).
            #[must_use]
            pub fn method(&self) -> &'static str {
                match self {
                    $( Self::$variant { .. } => stringify!($method), )*
                }
            }

            /// Writes its arguments into `seq`, in the method's order.
            ///
            /// # Errors
            ///
            /// An argument cannot be written.
            pub(crate) fn write_args<Q: serde::ser::SerializeSeq>(
                &self,
                seq: &mut Q,
            ) -> Result<(), Q::Error> {
                // An API whose calls take no argument leaves `seq` unwritten.
                let _ = &seq;
                match self {
                    $(
                        Self::$variant { $($arg),* } => {
                            $( seq.serialize_element($arg)?; )*
                        }
                    )*
                }
                Ok(())
            }

            /// The call of `method` whose arguments are `seq`'s next
            /// elements; none when the API has no such method.
            ///
            /// # Errors
            ///
            /// An argument is missing or not of its type.
            pub(crate) fn read_args<'de, Q: serde::de::SeqAccess<'de>>(
                method: &str,
                seq: &mut Q,
            ) -> Result<Option<Self>, Q::Error> {
                let _ = &seq;
                $(
                    if method == stringify!($method) {
                        return Ok(Some(Self::$variant {
                            $(
                                $arg: seq.next_element()?.ok_or_else(|| {
                                    <Q::Error as serde::de::Error>::custom(concat!(
                                        "a call of ", stringify!($method), " lacks its argument ",
                                        stringify!($arg)
                                    ))
                                })?,
                            )*
                        }));
                    }
                )*
                Ok(None)
            }

            /// The objects its arguments name.
            #[must_use]
            pub fn objects(&self) -> Vec<$crate::object::ObjectId> {
                let mut out = Vec::new();
                // An API whose calls take no object leaves `out` untouched.
                let into = &mut out;
                match self {
                    $(
                        Self::$variant { $($arg),* } => {
                            $(<$arg_shape as $crate::api::Shape>::ids($arg, into);)*
                        }
                    )*
                }
                let _ = into;
                out
            }

            /// Changes each object its arguments name by `change`.
            pub fn objects_mut(&mut self, change: &mut dyn FnMut(&mut $crate::object::ObjectId)) {
                // An API whose calls take no object leaves `change` uncalled.
                let _ = &change;
                match self {
                    $(
                        Self::$variant { $($arg),* } => {
                            $(<$arg_shape as $crate::api::Shape>::ids_mut($arg, change);)*
                        }
                    )*
                }
            }

            /// The objects `answer`, its recorded answer, gives.
            ///
            /// # Errors
            ///
            /// The answer is not of the call's answer type.
            pub fn answered(
                &self,
                answer: &$crate::json::Json,
            ) -> Result<Vec<$crate::object::ObjectId>, serde_json::Error> {
                let mut out = Vec::new();
                match self {
                    $(
                        Self::$variant { .. } => {
                            let answer: <$answer as $crate::api::Shape>::At<$crate::api::Ids> =
                                serde_json::from_str(answer.text())?;
                            <$answer as $crate::api::Shape>::ids(&answer, &mut out);
                        }
                    )*
                }
                Ok(out)
            }

            /// The blobs `answer`, its recorded answer, names.
            ///
            /// # Errors
            ///
            /// The answer is not of the call's answer type.
            pub fn answered_blobs(
                &self,
                answer: &$crate::json::Json,
            ) -> Result<Vec<$crate::blob::Hash>, serde_json::Error> {
                let mut out = Vec::new();
                match self {
                    $(
                        Self::$variant { .. } => {
                            let answer: <$answer as $crate::api::Shape>::At<$crate::api::Ids> =
                                serde_json::from_str(answer.text())?;
                            <$answer as $crate::api::Shape>::blobs(&answer, &mut out);
                        }
                    )*
                }
                Ok(out)
            }
        }

        impl<A: $api + $crate::api::Live> $api for $crate::api::Recorded<A> {
            $(
                fn $method(
                    &mut self,
                    $($arg: &<$arg_shape as $crate::api::Shape>::At<Self>),*
                ) -> Result<<$answer as $crate::api::Shape>::At<Self>, Self::Miss> {
                    let (api, recorder) = self.parts();
                    let typed = recorder.typed(
                        &mut || {
                            Some($crate::api::Call::$wrap($calls::$variant {
                                $($arg: <$arg_shape as $crate::api::Shape>::wire::<A>($arg)?),*
                            }))
                        },
                        $crate::api::Only(()),
                    );
                    let result = api
                        .$method($(&*<$arg_shape as $crate::api::Arg>::inner::<A>($arg)),*)
                        .map(|answer| <$answer as $crate::api::Shape>::held::<A>(answer, recorder));
                    // A miss, which only a replayed API gives, has no answer
                    // to write.
                    if let (Some(call), Ok(answer)) = (typed, &result) {
                        if let Some(answer) = <$answer as $crate::api::Shape>::wire::<A>(answer) {
                            recorder.returned(
                                call,
                                $crate::json::Json::of(&answer),
                                $crate::api::Only(()),
                            );
                        }
                    }
                    result
                }
            )*
        }

        impl<S: $crate::api::Source> $api for $crate::api::Replayed<S> {
            $(
                fn $method(
                    &mut self,
                    $($arg: &<$arg_shape as $crate::api::Shape>::At<Self>),*
                ) -> Result<<$answer as $crate::api::Shape>::At<Self>, Self::Miss> {
                    let call = $crate::api::Call::$wrap($calls::$variant {
                        $($arg: <$arg_shape as $crate::api::Arg>::replayed::<S>($arg)),*
                    });
                    self.answer_shaped::<$answer>(&call)
                }
            )*
        }
    };
}

impl<A> Recorded<A> {
    /// The API and the recorder, borrowed apart.
    fn parts(&mut self) -> (&mut A, &'static dyn Writes) {
        (&mut self.api, self.recorder)
    }
}

/// Which ancestor of a window `GetAncestor` reads, written in a line by
/// name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ancestor {
    /// Its parent (`GA_PARENT`).
    Parent,
    /// Its top-level window (`GA_ROOT`).
    Root,
    /// The top of its owner chain (`GA_ROOTOWNER`).
    RootOwner,
}

/// Whose GUI thread `GetGUIThreadInfo` reads: Windows takes thread 0 for
/// the foreground's, so no thread id stands for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GuiThreadOf {
    /// The foreground thread.
    Foreground,
    /// This thread.
    Of(ThreadId),
}

/// A thread's active and focus windows, each none when it has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadWindows {
    /// The active window.
    pub active: Option<WindowHandle>,
    /// The window with the keyboard focus.
    pub focus: Option<WindowHandle>,
}

/// The thread and process that own a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowOwner {
    /// The owning thread.
    pub thread: ThreadId,
    /// The owning process.
    pub process: Pid,
}

api! {
    /// Windows' reads of windows, each one call that sends no application
    /// a message: a window taken as its handle, and answered as none where
    /// Windows answers 0 for none. A read that can fail answers its
    /// failure as `GetLastError`'s code as an `HRESULT`, 0 when the call
    /// failed and set none.
    pub trait WindowsApi, calls WindowsCall, kinds WindowsKind, in Windows, open {
        /// `IsWindow`.
        IsWindow => fn is_window(window: P<WindowHandle>) -> P<bool>;
        /// `GetClassNameW`'s text; every class has a name, so an empty
        /// answer is its failure.
        ClassName => fn class_name(window: P<WindowHandle>) -> P<Result<Utf16, i32>>;
        /// `GetWindowThreadProcessId`: the owning thread and process, none
        /// for no window (Windows' zeros).
        Owner => fn owner(window: P<WindowHandle>) -> P<Option<WindowOwner>>;
        /// The console host serving console client `client`, none when it
        /// cannot be read.
        ConsoleHost => fn console_host(client: P<Pid>) -> P<Option<Pid>>;
        /// `IsWindowVisible`.
        Visible => fn visible(window: P<WindowHandle>) -> P<bool>;
        /// `GetWindowLongW(GWL_EXSTYLE)`; a 0 is its failure only when the
        /// last error it leaves is set.
        ExStyle => fn ex_style(window: P<WindowHandle>) -> P<Result<u32, i32>>;
        /// `GetWindowLongPtrW(GWL_STYLE)`; a 0 is its failure only when the
        /// last error it leaves is set.
        Style => fn style(window: P<WindowHandle>) -> P<Result<isize, i32>>;
        /// `InternalGetWindowText`'s text; an empty text is its failure
        /// only when the last error it leaves is set.
        Text => fn text(window: P<WindowHandle>) -> P<Result<Utf16, i32>>;
        /// `GetAncestor`, none for none.
        Ancestor => fn ancestor(window: P<WindowHandle>, which: P<Ancestor>) -> P<Option<WindowHandle>>;
        /// `GetDesktopWindow`, none for none.
        Desktop => fn desktop() -> P<Option<WindowHandle>>;
        /// `GetForegroundWindow`, none for none.
        Foreground => fn foreground() -> P<Option<WindowHandle>>;
        /// `GetGUIThreadInfo` of a thread: its active and focus windows, or
        /// none when the call failed.
        GuiThread => fn gui_thread(thread: P<GuiThreadOf>) -> P<Option<ThreadWindows>>;
        /// `GhostWindowFromHungWindow`, none for none.
        GhostOf => fn ghost_of(window: P<WindowHandle>) -> P<Option<WindowHandle>>;
        /// `HungWindowFromGhostWindow`, none for none.
        HungOfGhost => fn hung_of_ghost(window: P<WindowHandle>) -> P<Option<WindowHandle>>;
        /// `IsHungAppWindow`.
        HungApp => fn hung_app(window: P<WindowHandle>) -> P<bool>;
        /// Whether `OpenInputDesktop` opens the input desktop now, its
        /// handle closed at once.
        InputDesktopOpens => fn input_desktop_opens() -> P<bool>;
    }
}

/// What a counted call counts as (`books/dev/src/reference/performance.md`,
/// "What counts as a call"): each gated API's kinds say it, by one
/// exhaustive match.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Counted {
    /// A UI Automation call the application's provider answers.
    Uia,
    /// A UI Automation call that also connects to a window by its handle.
    UiaConnecting,
    /// An MSAA call.
    Msaa,
    /// A window message the application's window procedure answers.
    WindowMessage,
}

/// What counts the calls a [`Gated`] lets through.
pub trait Count {
    /// Counts one call let through.
    fn count(&mut self, counted: Counted);
}

/// The gate's state: open until its worker is abandoned, and never open
/// again after (`docs/design/recording.md`, "The call gate and the call
/// counts").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    /// Calls are made.
    Open,
    /// The worker was abandoned: no counted call is made.
    Abandoned,
}

/// Why a gated call was not answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unmade<M> {
    /// The gate refused it: its worker was abandoned, and it was not made.
    Refused,
    /// A replayed call the recording does not answer.
    Missed(M),
}

/// The APIs a deciding layer calls, behind its gate: every counted call is
/// asked of the gate first, through [`LinkApi::abandoned`], and counted
/// once let through. The gated APIs' calls are its inherent methods, so
/// that none is made around the gate; the others are made straight through.
#[derive(Debug)]
pub struct Gated<A, C> {
    api: A,
    gate: Gate,
    count: C,
}

impl<A, C> Gated<A, C> {
    /// `api` behind an open gate, counting into `count`.
    pub const fn new(api: A, count: C) -> Self {
        Self {
            api,
            gate: Gate::Open,
            count,
        }
    }

    /// The gate's state.
    #[must_use]
    pub const fn gate(&self) -> Gate {
        self.gate
    }

    /// The count of the calls let through.
    pub const fn count_mut(&mut self) -> &mut C {
        &mut self.count
    }

    /// Ends it, giving back the APIs it gated.
    pub fn into_api(self) -> A {
        self.api
    }
}

impl<S, C> Gated<Replayed<S>, C> {
    /// The replay's source, to change.
    pub const fn source_mut(&mut self) -> &mut S {
        self.api.source_mut()
    }
}

impl<A: LinkApi, C: Count> Gated<A, C> {
    /// Lets a call counted as `counted` through, or refuses it. Once
    /// refused, every later
    /// counted call is refused without asking again, since a worker
    /// abandoned is never charged again.
    fn admit(&mut self, counted: Counted) -> Result<(), Unmade<A::Miss>> {
        match self.gate {
            Gate::Abandoned => return Err(Unmade::Refused),
            Gate::Open => {}
        }
        if self.api.abandoned().map_err(Unmade::Missed)? {
            self.gate = Gate::Abandoned;
            return Err(Unmade::Refused);
        }
        self.count.count(counted);
        Ok(())
    }
}

impl<A: Objects, C> Objects for Gated<A, C> {
    type Element = A::Element;
    type Range = A::Range;
    type Object = A::Object;
    type Ia2 = A::Ia2;
    type Process = A::Process;
    type Request = A::Request;
    type Walker = A::Walker;
    type Condition = A::Condition;
    type Pattern = A::Pattern;
    type Ending = A::Ending;
    type Blob = A::Blob;
    type Miss = A::Miss;
}

pub mod callback;
pub mod msaa;
pub mod others;
pub mod program;
pub mod uia;

pub use callback::{
    Callback, Handled, HookScope, MsaaCallback, Registration, ReplayedSink, Route, TreeScope,
    UiaCallback, UiaEventApi, UiaSink, WinEventApi, WinEventSink,
};
pub use msaa::{Ia2Api, MsaaApi, MsaaCall, MsaaKind};
pub use others::{
    ClockApi, EntryKind, FilesApi, FilesCall, FolderEntry, FolderRead, LinkApi, MenuApi, MenuAt,
    MenuCall, MenuEnded, MenuKind, MenuPosted, ProcessApi, ProcessCall, ShellApi, ShellCall,
    ShellKind, Signalled, TestFault,
};
pub use uia::{UiaApi, UiaCall, UiaKind};

/// A call of any API, as its `call` line holds it: `[kind, args...]`,
/// the kind its API's name and its method's, such as `"uia focused"`, and
/// the arguments in the method's order (`docs/design/recording.md`,
/// section 6.5).
#[derive(Clone, Debug, PartialEq)]
pub enum Call {
    /// A call of [`WindowsApi`].
    Windows(WindowsCall),
    /// A call of [`UiaApi`].
    Uia(UiaCall),
    /// A call of [`MsaaApi`].
    Msaa(MsaaCall),
    /// A call of [`ProcessApi`].
    Process(ProcessCall),
    /// A call of [`FilesApi`].
    Files(FilesCall),
    /// A call of [`MenuApi`].
    Menu(MenuCall),
    /// A call of [`ShellApi`].
    Shell(ShellCall),
    /// A registration, which takes a sink for its callbacks.
    Registration(Registration),
    /// A call of the test API.
    #[cfg(test)]
    Test(tests::TestCall),
}

impl Call {
    /// Its kind: its API's name and its method's, as its line writes it.
    #[must_use]
    pub fn kind(&self) -> String {
        let (api, method) = match self {
            Self::Windows(call) => ("windows", call.method()),
            Self::Uia(call) => ("uia", call.method()),
            Self::Msaa(call) => ("msaa", call.method()),
            Self::Process(call) => ("process", call.method()),
            Self::Files(call) => ("files", call.method()),
            Self::Menu(call) => ("menu", call.method()),
            Self::Shell(call) => ("shell", call.method()),
            Self::Registration(call) => ("registration", call.method()),
            #[cfg(test)]
            Self::Test(call) => ("test", call.method()),
        };
        format!("{api} {method}")
    }

    /// The objects its arguments name.
    #[must_use]
    pub fn objects(&self) -> Vec<ObjectId> {
        match self {
            Self::Windows(call) => call.objects(),
            Self::Uia(call) => call.objects(),
            Self::Msaa(call) => call.objects(),
            Self::Process(call) => call.objects(),
            Self::Files(call) => call.objects(),
            Self::Menu(call) => call.objects(),
            Self::Shell(call) => call.objects(),
            Self::Registration(registration) => registration.objects(),
            #[cfg(test)]
            Self::Test(call) => call.objects(),
        }
    }

    /// The call with each object named by the reference it was first
    /// received as, following `copies`, so that a call on a clone matches
    /// the replay's call on the object it was cloned from.
    #[must_use]
    pub fn by_origin(&self, copies: &Copies) -> Self {
        let mut call = self.clone();
        call.objects_mut(&mut |id: &mut ObjectId| *id = copies.origin(*id));
        call
    }

    /// Changes each object its arguments name by `change`.
    pub fn objects_mut(&mut self, change: &mut dyn FnMut(&mut ObjectId)) {
        match self {
            Self::Windows(call) => call.objects_mut(change),
            Self::Uia(call) => call.objects_mut(change),
            Self::Msaa(call) => call.objects_mut(change),
            Self::Process(call) => call.objects_mut(change),
            Self::Files(call) => call.objects_mut(change),
            Self::Menu(call) => call.objects_mut(change),
            Self::Shell(call) => call.objects_mut(change),
            Self::Registration(registration) => registration.objects_mut(change),
            #[cfg(test)]
            Self::Test(call) => call.objects_mut(change),
        }
    }

    /// The objects `answer`, its recorded answer, gives.
    ///
    /// # Errors
    ///
    /// The answer is not of the call's answer type.
    pub fn answered(&self, answer: &Json) -> Result<Vec<ObjectId>, serde_json::Error> {
        match self {
            Self::Windows(call) => call.answered(answer),
            Self::Uia(call) => call.answered(answer),
            Self::Msaa(call) => call.answered(answer),
            Self::Process(call) => call.answered(answer),
            Self::Files(call) => call.answered(answer),
            Self::Menu(call) => call.answered(answer),
            Self::Shell(call) => call.answered(answer),
            Self::Registration(registration) => registration.answered(answer),
            #[cfg(test)]
            Self::Test(call) => call.answered(answer),
        }
    }

    /// The blobs `answer`, its recorded answer, names: the loader's
    /// enumerator (section 6.6). A registration's answer names none.
    ///
    /// # Errors
    ///
    /// The answer is not of the call's answer type.
    pub fn answered_blobs(&self, answer: &Json) -> Result<Vec<Hash>, serde_json::Error> {
        match self {
            Self::Windows(call) => call.answered_blobs(answer),
            Self::Uia(call) => call.answered_blobs(answer),
            Self::Msaa(call) => call.answered_blobs(answer),
            Self::Process(call) => call.answered_blobs(answer),
            Self::Files(call) => call.answered_blobs(answer),
            Self::Menu(call) => call.answered_blobs(answer),
            Self::Shell(call) => call.answered_blobs(answer),
            Self::Registration(_) => Ok(Vec::new()),
            #[cfg(test)]
            Self::Test(call) => call.answered_blobs(answer),
        }
    }
}

impl Serialize for Call {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(None)?;
        seq.serialize_element(&self.kind())?;
        match self {
            Self::Windows(call) => call.write_args(&mut seq)?,
            Self::Uia(call) => call.write_args(&mut seq)?,
            Self::Msaa(call) => call.write_args(&mut seq)?,
            Self::Process(call) => call.write_args(&mut seq)?,
            Self::Files(call) => call.write_args(&mut seq)?,
            Self::Menu(call) => call.write_args(&mut seq)?,
            Self::Shell(call) => call.write_args(&mut seq)?,
            Self::Registration(call) => call.write_args(&mut seq)?,
            #[cfg(test)]
            Self::Test(call) => call.write_args(&mut seq)?,
        }
        seq.end()
    }
}

impl<'de> Deserialize<'de> for Call {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_seq(CallVisitor)
    }
}

/// Reads a call's kind, then its arguments by the method the kind names.
struct CallVisitor;

impl<'de> Visitor<'de> for CallVisitor {
    type Value = Call;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a call: its kind, then its arguments")
    }

    fn visit_seq<Q: SeqAccess<'de>>(self, mut seq: Q) -> Result<Call, Q::Error> {
        let kind: String = seq
            .next_element()?
            .ok_or_else(|| de::Error::custom("a call names no kind"))?;
        let Some((api, method)) = kind.split_once(' ') else {
            return Err(de::Error::custom(format!(
                "{kind:?} names no API and method"
            )));
        };
        let call = match api {
            "windows" => WindowsCall::read_args(method, &mut seq)?.map(Call::Windows),
            "uia" => UiaCall::read_args(method, &mut seq)?.map(Call::Uia),
            "msaa" => MsaaCall::read_args(method, &mut seq)?.map(Call::Msaa),
            "process" => ProcessCall::read_args(method, &mut seq)?.map(Call::Process),
            "files" => FilesCall::read_args(method, &mut seq)?.map(Call::Files),
            "menu" => MenuCall::read_args(method, &mut seq)?.map(Call::Menu),
            "shell" => ShellCall::read_args(method, &mut seq)?.map(Call::Shell),
            "registration" => Registration::read_args(method, &mut seq)?.map(Call::Registration),
            #[cfg(test)]
            "test" => tests::TestCall::read_args(method, &mut seq)?.map(Call::Test),
            _ => None,
        };
        // `serde_json` refuses an element left unread, so a call with more
        // arguments than its method takes.
        call.ok_or_else(|| de::Error::custom(format!("{kind:?} is no call's kind")))
    }
}

#[cfg(test)]
pub(crate) mod tests;
