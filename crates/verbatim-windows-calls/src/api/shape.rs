//! What an API's method may take and answer: each type's shape at the live, the
//! recording and the replayed API.

use std::fmt::Debug;
use std::marker::PhantomData;
use std::sync::Arc;

use super::replay::Replayed;
use super::{Held, Ids, Live, Objects, Only, Recorded, Writes, msaa, uia};
use crate::blob::{BlobRef, Hash, Kept};
use crate::object::ObjectId;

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
