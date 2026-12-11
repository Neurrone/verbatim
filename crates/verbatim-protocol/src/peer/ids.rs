//! References to a reader's objects (`docs/design/rewrite/design.md`,
//! "References and held views").
//!
//! A reference carries its object's own id, wherever it stands. It has two
//! private forms: as it travels, the id with the object's window; as Core
//! holds it, a pointer to the one record its copies share. An answer's are
//! turned into Core's as it arrives ([`Answer::parse`](super::Answer::parse)),
//! and a question's back as it is sent ([`Reference::release`]).

use std::fmt;
use std::marker::PhantomData;
use std::sync::{Arc, Weak};

use serde::{Deserialize, Serialize};

use super::message::RequestNumber;
use super::program::{NodeWindow, ProcessKey};

/// A reader's worker, never numbered twice in the reader's life. Only the
/// reader's crew mints one (`xtask/src/sealing.rs`); a message decodes one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct WorkerId(u64);

impl WorkerId {
    /// Worker `number`: for the reader's crew alone, which numbers each
    /// worker once.
    #[must_use]
    pub const fn mint(number: u64) -> Self {
        Self(number)
    }

    /// Its number, for a log and the crew's own places.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// Who keeps an object in a reader.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Keeper {
    /// The worker that read it, never used again.
    Worker(WorkerId),
    /// The reader's main thread, for an event's element.
    Root,
    /// Not the reader asked, so the id names nothing there.
    Elsewhere,
}

/// An object's id, never used again in its reader's life: who keeps it, and
/// that keeper's count.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Id {
    keeper: Keeper,
    number: u64,
}

impl Id {
    /// The id of object `number` of `keeper`. Only a reader mints one
    /// (`xtask/src/sealing.rs`).
    #[must_use]
    pub const fn mint(keeper: Keeper, number: u64) -> Self {
        Self { keeper, number }
    }

    /// Who keeps the object.
    #[must_use]
    pub const fn keeper(self) -> Keeper {
        self.keeper
    }
}

/// The generation of a peer, the number of the `Serve` that began it, so
/// never used again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PeerGeneration(pub RequestNumber);

/// Of a node.
#[derive(Debug)]
pub enum Node {}

/// Of a position in a node's text.
#[derive(Debug)]
pub enum Anchor {}

/// Of an element kept for an event.
#[derive(Debug)]
pub enum Token {}

/// Of a kept selection, which a comparison of selections, or a watch for a
/// caret key, can start from.
#[derive(Debug)]
pub enum Baseline {}

/// An object as Core knows it: the record its references share. A reader
/// keeps the object while one lives.
#[derive(Debug)]
pub struct Object {
    id: Id,
    window: Option<NodeWindow>,
    of: PeerGeneration,
    program: Option<ProcessKey>,
}

impl Object {
    /// Its id.
    #[must_use]
    pub const fn id(&self) -> Id {
        self.id
    }

    /// Its nearest window, `None` for an object in no window.
    #[must_use]
    pub const fn window(&self) -> Option<&NodeWindow> {
        self.window.as_ref()
    }

    /// The run of the reader that keeps it.
    #[must_use]
    pub const fn of(&self) -> PeerGeneration {
        self.of
    }

    /// The program it was read from; `None` when its reader brought it unasked.
    #[must_use]
    pub const fn program(&self) -> Option<ProcessKey> {
        self.program
    }
}

/// A reference as it travels.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Sent {
    id: Id,
    /// None in a question, whose reader knows it.
    window: Option<Box<NodeWindow>>,
}

#[derive(Clone)]
enum Form {
    Sent(Sent),
    Held(Arc<Object>),
}

/// A reference to an object of any sort.
#[derive(Clone, Serialize, Deserialize)]
#[serde(from = "Sent", into = "Sent")]
pub struct Reference(Form);

impl From<Sent> for Reference {
    fn from(sent: Sent) -> Self {
        Self(Form::Sent(sent))
    }
}

impl From<Reference> for Sent {
    fn from(reference: Reference) -> Self {
        Self {
            id: reference.id(),
            window: reference.window().map(Box::new),
        }
    }
}

impl Reference {
    /// Its object's id.
    #[must_use]
    pub fn id(&self) -> Id {
        match &self.0 {
            Form::Sent(sent) => sent.id,
            Form::Held(object) => object.id,
        }
    }

    /// Its object's nearest window, when it carries one.
    #[must_use]
    pub fn window(&self) -> Option<NodeWindow> {
        match &self.0 {
            Form::Sent(sent) => sent.window.as_deref().cloned(),
            Form::Held(object) => object.window.clone(),
        }
    }

    /// Makes it Core's own, of an object that the reader `of` read from
    /// `program`.
    pub(super) fn hold(&mut self, of: PeerGeneration, program: Option<ProcessKey>) -> Weak<Object> {
        let object = Arc::new(Object {
            id: self.id(),
            window: self.window(),
            of,
            program,
        });
        let held = Arc::downgrade(&object);
        self.0 = Form::Held(object);
        held
    }

    /// Makes it travel, in a question, as an id that names nothing: its object
    /// is not of the reader asked.
    pub fn disown(&mut self) {
        let id = Id {
            keeper: Keeper::Elsewhere,
            number: 0,
        };
        self.0 = Form::Sent(Sent { id, window: None });
    }

    /// Makes it travel, in a question, and gives up the object that Core
    /// held by it; `None` when it was not Core's own.
    pub fn release(&mut self) -> Option<Arc<Object>> {
        let sent = Sent {
            id: self.id(),
            window: None,
        };
        match std::mem::replace(&mut self.0, Form::Sent(sent)) {
            Form::Held(object) => Some(object),
            Form::Sent(_) => None,
        }
    }
}

impl fmt::Debug for Reference {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Form::Sent(sent) => sent.fmt(formatter),
            Form::Held(object) => write!(formatter, "{:?} of {:?}", object.id, object.of),
        }
    }
}

/// A reference to a reader's object of the sort `K`. Its copies share one
/// record, and the reader keeps the object while Core has any of them. It
/// cannot be compared, since each read of an object gives a new id.
#[derive(Serialize, Deserialize)]
#[serde(transparent, bound = "")]
pub struct IdRef<K = Node> {
    reference: Reference,
    #[serde(skip)]
    kind: PhantomData<fn() -> K>,
}

impl<K> IdRef<K> {
    /// A reference as a reader sends it, with its object's nearest window.
    /// Only a reader makes one (`xtask/src/sealing.rs`).
    #[must_use]
    pub fn sent(id: Id, window: Option<NodeWindow>) -> Self {
        Self {
            reference: Reference(Form::Sent(Sent {
                id,
                window: window.map(Box::new),
            })),
            kind: PhantomData,
        }
    }

    /// Its object's id.
    #[must_use]
    pub fn id(&self) -> Id {
        self.reference.id()
    }

    /// The record of its object; `None` unless it is Core's own.
    #[must_use]
    pub fn object(&self) -> Option<&Object> {
        match &self.reference.0 {
            Form::Sent(_) => None,
            Form::Held(object) => Some(object),
        }
    }

    /// Whether `other` came of the same keeping of the same object.
    pub(super) fn is(&self, other: &Self) -> bool {
        let which = |each: &Self| (each.object().map(Object::of), each.id());
        which(self) == which(other)
    }
}

impl<K> Clone for IdRef<K> {
    fn clone(&self) -> Self {
        Self {
            reference: self.reference.clone(),
            kind: PhantomData,
        }
    }
}

impl<K> fmt::Debug for IdRef<K> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.reference.fmt(formatter)
    }
}

/// Takes each reference a message holds.
pub type SeenRef<'a> = dyn FnMut(&mut Reference) + 'a;

/// A message's type, which says which references its values hold. Derived
/// with `#[derive(NamesIds)]`, whose every field's type must say so too;
/// `names_no_ids!` declares a type that holds none.
pub trait NamesIds {
    /// Calls `seen` for each reference this value holds, in order.
    fn names_ids(&mut self, seen: &mut SeenRef<'_>);
}

impl<K> NamesIds for IdRef<K> {
    fn names_ids(&mut self, seen: &mut SeenRef<'_>) {
        seen(&mut self.reference);
    }
}

impl<T: NamesIds> NamesIds for Option<T> {
    fn names_ids(&mut self, seen: &mut SeenRef<'_>) {
        if let Some(item) = self {
            item.names_ids(seen);
        }
    }
}

impl<T: NamesIds> NamesIds for Vec<T> {
    fn names_ids(&mut self, seen: &mut SeenRef<'_>) {
        for item in self {
            item.names_ids(seen);
        }
    }
}

impl<T: NamesIds> NamesIds for Box<T> {
    fn names_ids(&mut self, seen: &mut SeenRef<'_>) {
        (**self).names_ids(seen);
    }
}

impl<T: NamesIds, E: NamesIds> NamesIds for Result<T, E> {
    fn names_ids(&mut self, seen: &mut SeenRef<'_>) {
        match self {
            Ok(item) => item.names_ids(seen),
            Err(error) => error.names_ids(seen),
        }
    }
}

impl<A: NamesIds, B: NamesIds> NamesIds for (A, B) {
    fn names_ids(&mut self, seen: &mut SeenRef<'_>) {
        self.0.names_ids(seen);
        self.1.names_ids(seen);
    }
}

/// Declares types whose values hold no reference.
macro_rules! names_no_ids {
    ($($type:ty),+ $(,)?) => {
        $(
            impl $crate::peer::NamesIds for $type {
                fn names_ids(&mut self, _seen: &mut $crate::peer::SeenRef<'_>) {}
            }
        )+
    };
}
pub(super) use names_no_ids;

names_no_ids!(
    (),
    bool,
    u8,
    u16,
    u32,
    std::num::NonZeroU32,
    i32,
    String,
    RequestNumber,
    verbatim_model::ActionName,
    verbatim_model::Backend,
    verbatim_model::EditSelection,
    verbatim_model::LanguageRun,
    verbatim_model::FormatRun,
    verbatim_model::Pid,
    verbatim_model::SelectionDifference,
    verbatim_model::TerminalColourRun,
    verbatim_model::TextDetails,
    verbatim_model::TextMovement,
    verbatim_model::TextUnit,
    verbatim_model::WindowHandle,
    verbatim_model::event_kind::EventKind,
    verbatim_model::matcher::Matcher,
    verbatim_model::property::PropertyId,
    super::read::PropertyReads,
    super::failure::NoAnswer,
    super::failure::Failure,
    verbatim_model::objects::RuntimeId,
    verbatim_model::objects::FollowGroup,
    verbatim_model::objects::MsaaIds,
    verbatim_model::objects::Probe,
    super::window::WindowFacts,
);
