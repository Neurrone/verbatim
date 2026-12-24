//! What an API's method may take and answer: each type's shape at the live, the
//! recording and the replayed API, and in a line.

use std::fmt::Debug;
use std::marker::PhantomData;
use std::sync::Arc;

use super::replay::Replayed;
use super::{Recorded, Writes};
use crate::blob::Hash;
use crate::object::ObjectId;

/// A shape's form in a line, the same whatever API makes the call.
pub trait Wire {
    /// The type in a line: each object as its id and each blob as its hash.
    type Line;

    /// Adds the objects it names to `out`.
    fn ids(at: &Self::Line, out: &mut Vec<ObjectId>);

    /// Changes each object it names by `change`.
    fn ids_mut(at: &mut Self::Line, change: &mut dyn FnMut(&mut ObjectId));

    /// Adds the blobs it names to `out`: the loader's enumerator, which
    /// finds each store file a line needs.
    fn blobs(at: &Self::Line, out: &mut Vec<Hash>);
}

/// The type of an argument or answer in the API `O`: a shape has one only
/// in an API that hands out the objects it names.
pub trait Shape<O>: Wire {
    /// The type with `O`'s objects.
    type At;
}

/// The type of the shape `S` in the API `O`.
pub type ShapeIn<S, O> = <S as Shape<O>>::At;

/// A shape that the recorded API over `A` writes.
pub trait Records<A>: Shape<A> + Shape<Recorded<A>> {
    /// A live answer, each object in it given its recording id and each
    /// blob stored.
    fn held(at: ShapeIn<Self, A>, recorder: &'static dyn Writes) -> ShapeIn<Self, Recorded<A>>;

    /// Its form in a line; none when an object has no id or a blob was not
    /// stored, which happens only once its thread's recording stopped, so
    /// that no line names a blob the store does not hold.
    fn wire(at: &ShapeIn<Self, Recorded<A>>) -> Option<Self::Line>;
}

/// A shape that a replay answers.
pub trait Replays<S>: Shape<Replayed<S>> {
    /// Its form in a replay, each blob given its bytes by `blob`; none when
    /// `blob` finds one not, a miss its source lists.
    fn resolved(
        at: Self::Line,
        blob: &mut dyn FnMut(Hash) -> Option<Arc<[u8]>>,
    ) -> Option<ShapeIn<Self, Replayed<S>>>;
}

/// The shape of an argument: a plain value, one object, or a list of
/// objects, which the recorded call hands on to the live API. A replayed
/// argument is its line's form already.
pub trait Arg<A>: Records<A> {
    /// The live argument inside a recorded one: itself for a plain value or
    /// an object, and for a list, its objects' live references cloned, since
    /// a list of held objects holds no list of live ones.
    fn inner(at: &ShapeIn<Self, Recorded<A>>) -> Lent<'_, ShapeIn<Self, A>>;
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

/// Declares the kinds of object one API hands out: the trait an
/// implementation names its handle types in, which the API's trait extends;
/// each kind's shape, by which a method's signature names it; and the types
/// at a recorded, a replayed and a gated API. A kind is written as its
/// shape, its handle type's name, and what the type is beside [`Debug`].
macro_rules! objects {
    (
        $(#[$meta:meta])*
        pub trait $objects:ident {
            $(
                $(#[$kind_meta:meta])*
                $shape:ident => $kind:ident $(: $bound:ident)?;
            )*
        }
    ) => {
        $(#[$meta])*
        pub trait $objects: $crate::api::Misses {
            $(
                $(#[$kind_meta])*
                type $kind: std::fmt::Debug $(+ $bound)?;
            )*
        }

        impl<A: $objects> $objects for $crate::api::Recorded<A> {
            $( type $kind = $crate::api::Held<A::$kind>; )*
        }

        impl<S> $objects for $crate::api::Replayed<S> {
            $( type $kind = $crate::object::ObjectId; )*
        }

        impl<A: $objects, C> $objects for $crate::api::Gated<A, C> {
            $( type $kind = A::$kind; )*
        }

        $(
            $(#[$kind_meta])*
            pub enum $shape {}

            impl $crate::api::Wire for $shape {
                type Line = $crate::object::ObjectId;

                fn ids(at: &Self::Line, out: &mut Vec<$crate::object::ObjectId>) {
                    out.push(*at);
                }

                fn ids_mut(
                    at: &mut Self::Line,
                    change: &mut dyn FnMut(&mut $crate::object::ObjectId),
                ) {
                    change(at);
                }

                fn blobs(_: &Self::Line, _: &mut Vec<$crate::blob::Hash>) {}
            }

            impl<O: $objects> $crate::api::Shape<O> for $shape {
                type At = O::$kind;
            }

            impl<A: $objects> $crate::api::Records<A> for $shape {
                fn held(
                    at: A::$kind,
                    recorder: &'static dyn $crate::api::Writes,
                ) -> $crate::api::Held<A::$kind> {
                    $crate::api::Held::minted(at, recorder)
                }

                fn wire(at: &$crate::api::Held<A::$kind>) -> Option<Self::Line> {
                    at.id()
                }
            }

            impl<S> $crate::api::Replays<S> for $shape {
                fn resolved(
                    at: Self::Line,
                    _: &mut dyn FnMut($crate::blob::Hash) -> Option<std::sync::Arc<[u8]>>,
                ) -> Option<Self::Line> {
                    Some(at)
                }
            }

            impl<A: $objects> $crate::api::Arg<A> for $shape {
                fn inner(at: &$crate::api::Held<A::$kind>) -> $crate::api::Lent<'_, A::$kind> {
                    $crate::api::Lent::Borrowed(&at.inner)
                }
            }
        )*
    };
}

impl<T: Clone> Wire for P<T> {
    type Line = T;

    fn ids(_: &T, _: &mut Vec<ObjectId>) {}

    fn ids_mut(_: &mut T, _: &mut dyn FnMut(&mut ObjectId)) {}

    fn blobs(_: &T, _: &mut Vec<Hash>) {}
}

impl<T: Clone, O> Shape<O> for P<T> {
    type At = T;
}

impl<T: Clone, A> Records<A> for P<T> {
    fn held(at: T, _: &'static dyn Writes) -> T {
        at
    }

    fn wire(at: &T) -> Option<T> {
        Some(at.clone())
    }
}

impl<T: Clone, S> Replays<S> for P<T> {
    fn resolved(at: T, _: &mut dyn FnMut(Hash) -> Option<Arc<[u8]>>) -> Option<T> {
        Some(at)
    }
}

impl<T: Clone, A> Arg<A> for P<T> {
    fn inner(at: &T) -> Lent<'_, T> {
        Lent::Borrowed(at)
    }
}

impl<S: Wire> Wire for Option<S> {
    type Line = Option<S::Line>;

    fn ids(at: &Self::Line, out: &mut Vec<ObjectId>) {
        if let Some(at) = at {
            S::ids(at, out);
        }
    }

    fn ids_mut(at: &mut Self::Line, change: &mut dyn FnMut(&mut ObjectId)) {
        if let Some(at) = at {
            S::ids_mut(at, change);
        }
    }

    fn blobs(at: &Self::Line, out: &mut Vec<Hash>) {
        if let Some(at) = at {
            S::blobs(at, out);
        }
    }
}

impl<S: Shape<O>, O> Shape<O> for Option<S> {
    type At = Option<S::At>;
}

impl<S: Records<A>, A> Records<A> for Option<S> {
    fn held(at: ShapeIn<Self, A>, recorder: &'static dyn Writes) -> ShapeIn<Self, Recorded<A>> {
        at.map(|at| <S as Records<A>>::held(at, recorder))
    }

    fn wire(at: &ShapeIn<Self, Recorded<A>>) -> Option<Self::Line> {
        match at {
            Some(at) => <S as Records<A>>::wire(at).map(Some),
            None => Some(None),
        }
    }
}

impl<S: Replays<R>, R> Replays<R> for Option<S> {
    fn resolved(
        at: Self::Line,
        blob: &mut dyn FnMut(Hash) -> Option<Arc<[u8]>>,
    ) -> Option<ShapeIn<Self, Replayed<R>>> {
        match at {
            Some(at) => <S as Replays<R>>::resolved(at, blob).map(Some),
            None => Some(None),
        }
    }
}

impl<S: Wire> Wire for Vec<S> {
    type Line = Vec<S::Line>;

    fn ids(at: &Self::Line, out: &mut Vec<ObjectId>) {
        for at in at {
            S::ids(at, out);
        }
    }

    fn ids_mut(at: &mut Self::Line, change: &mut dyn FnMut(&mut ObjectId)) {
        for at in at {
            S::ids_mut(at, change);
        }
    }

    fn blobs(at: &Self::Line, out: &mut Vec<Hash>) {
        for at in at {
            S::blobs(at, out);
        }
    }
}

impl<S: Shape<O>, O> Shape<O> for Vec<S> {
    type At = Vec<S::At>;
}

impl<S: Records<A>, A> Records<A> for Vec<S> {
    fn held(at: ShapeIn<Self, A>, recorder: &'static dyn Writes) -> ShapeIn<Self, Recorded<A>> {
        at.into_iter()
            .map(|at| <S as Records<A>>::held(at, recorder))
            .collect()
    }

    fn wire(at: &ShapeIn<Self, Recorded<A>>) -> Option<Self::Line> {
        at.iter().map(<S as Records<A>>::wire).collect()
    }
}

impl<S: Replays<R>, R> Replays<R> for Vec<S> {
    fn resolved(
        at: Self::Line,
        blob: &mut dyn FnMut(Hash) -> Option<Arc<[u8]>>,
    ) -> Option<ShapeIn<Self, Replayed<R>>> {
        at.into_iter()
            .map(|at| <S as Replays<R>>::resolved(at, blob))
            .collect()
    }
}

impl<S: Wire, E: Wire> Wire for Result<S, E> {
    type Line = Result<S::Line, E::Line>;

    fn ids(at: &Self::Line, out: &mut Vec<ObjectId>) {
        match at {
            Ok(at) => S::ids(at, out),
            Err(at) => E::ids(at, out),
        }
    }

    fn ids_mut(at: &mut Self::Line, change: &mut dyn FnMut(&mut ObjectId)) {
        match at {
            Ok(at) => S::ids_mut(at, change),
            Err(at) => E::ids_mut(at, change),
        }
    }

    fn blobs(at: &Self::Line, out: &mut Vec<Hash>) {
        match at {
            Ok(at) => S::blobs(at, out),
            Err(at) => E::blobs(at, out),
        }
    }
}

impl<S: Shape<O>, E: Shape<O>, O> Shape<O> for Result<S, E> {
    type At = Result<S::At, E::At>;
}

impl<S: Records<A>, E: Records<A>, A> Records<A> for Result<S, E> {
    fn held(at: ShapeIn<Self, A>, recorder: &'static dyn Writes) -> ShapeIn<Self, Recorded<A>> {
        at.map(|at| <S as Records<A>>::held(at, recorder))
            .map_err(|at| <E as Records<A>>::held(at, recorder))
    }

    fn wire(at: &ShapeIn<Self, Recorded<A>>) -> Option<Self::Line> {
        match at {
            Ok(at) => <S as Records<A>>::wire(at).map(Ok),
            Err(at) => <E as Records<A>>::wire(at).map(Err),
        }
    }
}

impl<S: Replays<R>, E: Replays<R>, R> Replays<R> for Result<S, E> {
    fn resolved(
        at: Self::Line,
        blob: &mut dyn FnMut(Hash) -> Option<Arc<[u8]>>,
    ) -> Option<ShapeIn<Self, Replayed<R>>> {
        match at {
            Ok(at) => <S as Replays<R>>::resolved(at, blob).map(Ok),
            Err(at) => <E as Replays<R>>::resolved(at, blob).map(Err),
        }
    }
}

impl<S: Wire, T: Wire> Wire for (S, T) {
    type Line = (S::Line, T::Line);

    fn ids(at: &Self::Line, out: &mut Vec<ObjectId>) {
        S::ids(&at.0, out);
        T::ids(&at.1, out);
    }

    fn ids_mut(at: &mut Self::Line, change: &mut dyn FnMut(&mut ObjectId)) {
        S::ids_mut(&mut at.0, change);
        T::ids_mut(&mut at.1, change);
    }

    fn blobs(at: &Self::Line, out: &mut Vec<Hash>) {
        S::blobs(&at.0, out);
        T::blobs(&at.1, out);
    }
}

impl<S: Shape<O>, T: Shape<O>, O> Shape<O> for (S, T) {
    type At = (S::At, T::At);
}

impl<S: Records<A>, T: Records<A>, A> Records<A> for (S, T) {
    fn held(at: ShapeIn<Self, A>, recorder: &'static dyn Writes) -> ShapeIn<Self, Recorded<A>> {
        (
            <S as Records<A>>::held(at.0, recorder),
            <T as Records<A>>::held(at.1, recorder),
        )
    }

    fn wire(at: &ShapeIn<Self, Recorded<A>>) -> Option<Self::Line> {
        Some((
            <S as Records<A>>::wire(&at.0)?,
            <T as Records<A>>::wire(&at.1)?,
        ))
    }
}

impl<S: Replays<R>, T: Replays<R>, R> Replays<R> for (S, T) {
    fn resolved(
        at: Self::Line,
        blob: &mut dyn FnMut(Hash) -> Option<Arc<[u8]>>,
    ) -> Option<ShapeIn<Self, Replayed<R>>> {
        Some((
            <S as Replays<R>>::resolved(at.0, blob)?,
            <T as Replays<R>>::resolved(at.1, blob)?,
        ))
    }
}
