//! The ids of a reader's objects: what a reader mints, how a message and a
//! job name them, and how a held view finds every one a record names
//! (`docs/design/rewrite/design.md`, "Release by held views").
//!
//! An answer brings its ids in one table, and its steps name them by their
//! places in it, so registering what an answer brought reads one list.

use std::fmt;
use std::marker::PhantomData;
use std::num::NonZeroU64;

use serde::{Deserialize, Serialize};

use super::message::RequestNumber;
use crate::request::NodeWindow;

/// What kind of object an id names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum IdKind {
    /// A node.
    Node,
    /// A position in a node's text.
    Anchor,
    /// An element kept for a tell.
    Token,
}

/// An id a reader minted, unique in its kind for the reader's life.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Id {
    kind: IdKind,
    number: u64,
}

impl Id {
    /// The reader's own number `number` as an id. Only a reader mints one:
    /// Core's ids come from its messages alone (`xtask/src/sealing.rs`).
    #[must_use]
    pub const fn mint(kind: IdKind, number: u64) -> Self {
        Self { kind, number }
    }

    /// Its kind.
    #[must_use]
    pub const fn kind(self) -> IdKind {
        self.kind
    }

    /// The reader's number for it.
    #[must_use]
    pub const fn number(self) -> u64 {
        self.number
    }
}

/// An id as a message brings it, with the nearest window of its object,
/// which a request naming it is judged by; `None` for an object in no
/// window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Minted {
    /// The id.
    pub id: Id,
    /// Its object's nearest window.
    pub window: Option<NodeWindow>,
}

/// The generation of a peer, the number of the `Serve` that began it, so
/// never used again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PeerGeneration(pub RequestNumber);

/// A kind of id, as a type.
pub trait Kind: 'static {
    /// The kind.
    const KIND: IdKind;
}

macro_rules! kinds {
    ($($(#[$doc:meta])* $kind:ident),+ $(,)?) => {
        $(
            $(#[$doc])*
            #[derive(Debug)]
            pub enum $kind {}

            impl Kind for $kind {
                const KIND: IdKind = IdKind::$kind;
            }
        )+
    };
}

kinds!(
    /// A node's id.
    Node,
    /// A text position's id.
    Anchor,
    /// A kept element's id.
    Token,
);

/// A kept selection's id: an [`Anchor`] that a comparison of selections, or
/// a watch for a caret key, can start from.
#[derive(Debug)]
pub enum Baseline {}

impl Kind for Baseline {
    const KIND: IdKind = IdKind::Anchor;
}

/// Where an id stands in Core's records of the running entry's ids: the
/// request whose answer brought it and its place in that answer's table.
/// A plain value, which names nothing once its place is let go.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct IdPlace {
    /// The request, or the number Core gave an id it took from a record.
    pub of: NonZeroU64,
    /// The place in its table.
    pub at: u16,
}

/// An id a message names, by its place in the running entry's ids record.
/// Neither `Copy` nor `Clone`, so letting it go uses it up.
#[derive(Serialize, Deserialize)]
#[serde(transparent, bound = "")]
pub struct IdRef<K = Node> {
    place: IdPlace,
    #[serde(skip)]
    kind: PhantomData<fn() -> K>,
}

impl<K> IdRef<K> {
    /// The id at `place`: written by a reader into the answer that brings
    /// it, and by Core's driver for an id a record names.
    #[must_use]
    pub const fn at(place: IdPlace) -> Self {
        Self {
            place,
            kind: PhantomData,
        }
    }

    /// Its place.
    #[must_use]
    pub const fn place(&self) -> IdPlace {
        self.place
    }
}

impl<K> fmt::Debug for IdRef<K> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.place.fmt(formatter)
    }
}

impl<K> PartialEq for IdRef<K> {
    fn eq(&self, other: &Self) -> bool {
        self.place == other.place
    }
}

/// How a step names an id the running entry holds. A copy of its [`IdRef`]'s
/// place, which Core resolves when it sends the step and answers "not
/// there" once the place is let go.
#[derive(Serialize, Deserialize)]
#[serde(transparent, bound = "")]
pub struct IdName<K = Node> {
    place: IdPlace,
    #[serde(skip)]
    kind: PhantomData<fn() -> K>,
}

impl<K> IdName<K> {
    /// The place it names.
    #[must_use]
    pub const fn place(&self) -> IdPlace {
        self.place
    }
}

impl<K> From<&IdRef<K>> for IdName<K> {
    fn from(held: &IdRef<K>) -> Self {
        Self {
            place: held.place,
            kind: PhantomData,
        }
    }
}

impl<K> Clone for IdName<K> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K> Copy for IdName<K> {}

impl<K> fmt::Debug for IdName<K> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.place.fmt(formatter)
    }
}

impl<K> PartialEq for IdName<K> {
    fn eq(&self, other: &Self) -> bool {
        self.place == other.place
    }
}

/// Takes each id a record keeps, with its generation.
pub type SeenId<'a> = dyn FnMut(PeerGeneration, Id) + 'a;

/// Takes each place of an id table a message names, with its id's kind.
pub type SeenPlace<'a> = dyn FnMut(IdKind, IdPlace) + 'a;

/// A record's type, which says which ids its values keep. Derived with
/// `#[derive(NamesIds)]`, whose every field's type must say so too;
/// [`names_no_ids!`](crate::names_no_ids) declares a type that names none.
/// An [`IdRef`] is no record's: it names an id only while its entry runs.
pub trait NamesIds {
    /// Calls `seen` for each id this value keeps, with its generation.
    fn names_ids(&self, seen: &mut SeenId<'_>);
}

/// A message's type, which says which places of an id table its values
/// name. Derived with `#[derive(NamesPlaces)]`, as [`NamesIds`] is.
pub trait NamesPlaces {
    /// Calls `seen` for each place this value names, with its id's kind.
    fn names_places(&self, seen: &mut SeenPlace<'_>);
}

impl<K: Kind> NamesPlaces for IdRef<K> {
    fn names_places(&self, seen: &mut SeenPlace<'_>) {
        seen(K::KIND, self.place);
    }
}

impl<K: Kind> NamesPlaces for IdName<K> {
    fn names_places(&self, seen: &mut SeenPlace<'_>) {
        seen(K::KIND, self.place);
    }
}

/// Declares types whose values name no id.
#[macro_export]
macro_rules! names_no_ids {
    ($($type:ty),+ $(,)?) => {
        $(
            impl $crate::peer::NamesIds for $type {
                fn names_ids(&self, _seen: &mut $crate::peer::SeenId<'_>) {}
            }

            impl $crate::peer::NamesPlaces for $type {
                fn names_places(&self, _seen: &mut $crate::peer::SeenPlace<'_>) {}
            }
        )+
    };
}

/// Implements both traits for types that hold others, by each one's items.
macro_rules! names_each {
    ($name:ident, $method:ident, $seen:ident, $(($item:ident) $items:ty),+ $(,)?) => {
        $(
            impl<$item: $name> $name for $items {
                fn $method(&self, seen: &mut $seen<'_>) {
                    for item in self {
                        item.$method(seen);
                    }
                }
            }
        )+

        impl<K: $name, V: $name> $name for std::collections::BTreeMap<K, V> {
            fn $method(&self, seen: &mut $seen<'_>) {
                for (key, value) in self {
                    key.$method(seen);
                    value.$method(seen);
                }
            }
        }

        impl<T: $name + ?Sized> $name for Box<T> {
            fn $method(&self, seen: &mut $seen<'_>) {
                (**self).$method(seen);
            }
        }

        impl<A: $name, B: $name> $name for (A, B) {
            fn $method(&self, seen: &mut $seen<'_>) {
                self.0.$method(seen);
                self.1.$method(seen);
            }
        }
    };
}

names_each!(
    NamesIds,
    names_ids,
    SeenId,
    (T) Option<T>,
    (T) Vec<T>,
    (T) std::collections::VecDeque<T>,
);
names_each!(NamesPlaces, names_places, SeenPlace, (T) Option<T>, (T) Vec<T>);

names_no_ids!(
    (),
    bool,
    u8,
    u16,
    u32,
    u64,
    usize,
    i32,
    i64,
    f64,
    String,
    NonZeroU64,
    RequestNumber,
    PeerGeneration,
    crate::ActionName,
    crate::Backend,
    crate::EditSelection,
    crate::KeySeq,
    crate::LanguageRun,
    crate::FormatRun,
    crate::Pid,
    crate::SelectionDifference,
    crate::TerminalColourRun,
    crate::TextDetails,
    crate::TextMovement,
    crate::TextUnit,
    crate::UtteranceId,
    crate::WindowHandle,
    crate::event_kind::EventKind,
    crate::matcher::Matcher,
    crate::property::PropertyId,
    crate::property::PropertyValues,
    crate::property::RuntimeId,
    crate::request::FollowGroup,
    crate::request::MsaaIds,
    crate::request::NodeWindow,
    crate::request::Probe,
    crate::stroke::HeldStroke,
    crate::stroke::SentTransition,
    crate::stroke::Stroke,
    crate::tell::Payload,
    crate::tell::TellWindow,
);
