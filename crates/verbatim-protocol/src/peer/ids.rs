//! References to a reader's objects (`docs/design/rewrite/design.md`,
//! "References and held views").
//!
//! A reference carries its object's own id, wherever it stands. It has two
//! private forms: as it travels, the id with the object's window; as Core
//! holds it, a pointer to the one record its copies share. An answer's are
//! turned into Core's as it arrives ([`Answer::parse`](super::Answer::parse)),
//! and a question's back as it is sent ([`Reference::release`]).

use std::fmt;
use std::sync::{Arc, Weak};

use serde::{Deserialize, Serialize};

use super::message::RequestNumber;
use verbatim_names_ids::NamesIds;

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
struct Wire {
    id: Id,
    /// None in a question, whose reader knows it.
    window: Option<Box<NodeWindow>>,
}

#[derive(Clone)]
enum Form {
    Sent(Wire),
    Held(Arc<Object>),
}

/// A reference to an object of any sort.
#[derive(Clone, Serialize, Deserialize)]
#[serde(from = "Wire", into = "Wire")]
pub struct Reference(Form);

impl From<Wire> for Reference {
    fn from(sent: Wire) -> Self {
        Self(Form::Sent(sent))
    }
}

impl From<Reference> for Wire {
    fn from(reference: Reference) -> Self {
        Self {
            id: reference.id(),
            window: reference.window().map(Box::new),
        }
    }
}

impl Reference {
    /// A reference as a reader sends it, with its object's nearest window.
    fn sent(id: Id, window: Option<NodeWindow>) -> Self {
        Self(Form::Sent(Wire {
            id,
            window: window.map(Box::new),
        }))
    }

    /// The record of its object; `None` unless it is Core's own.
    fn object(&self) -> Option<&Object> {
        match &self.0 {
            Form::Sent(_) => None,
            Form::Held(object) => Some(object),
        }
    }

    /// Whether `other` came of the same keeping of the same object.
    fn is(&self, other: &Self) -> bool {
        let which = |each: &Self| (each.object().map(Object::of), each.id());
        which(self) == which(other)
    }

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
        self.0 = Form::Sent(Wire { id, window: None });
    }

    /// Makes it travel, in a question, and gives up the object that Core
    /// held by it; `None` when it was not Core's own.
    pub fn release(&mut self) -> Option<Arc<Object>> {
        let sent = Wire {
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

/// Declares the reference types: each a newtype over the untyped
/// [`Reference`], so that the newtype alone says what its id names. Its
/// field is private, so only [`sent`](UiaNodeRef::sent), a reader's, and a
/// message's decoding make one, and no reference of one kind is rewrapped
/// as another:
///
/// ```compile_fail,E0423
/// use verbatim_protocol::peer::{Ia2NodeRef, UiaNodeRef};
///
/// fn rewrap(node: UiaNodeRef) -> Ia2NodeRef {
///     Ia2NodeRef(node.0)
/// }
/// ```
///
/// Nor is one passed as another:
///
/// ```compile_fail,E0308
/// use verbatim_protocol::peer::{AnchorRef, UiaNodeRef};
///
/// fn anchor(node: UiaNodeRef) -> AnchorRef {
///     node
/// }
/// ```
macro_rules! references {
    ($( $(#[$doc:meta])* $name:ident; )+) => {
        $(
            $(#[$doc])*
            ///
            /// Its copies share one record, and the reader keeps the object
            /// while Core has any of them. It cannot be compared, since each
            /// read of an object gives a new id. On the wire it is its id,
            /// with the object's nearest window as a reader sends it.
            #[derive(Clone, Serialize, Deserialize)]
            #[serde(transparent)]
            pub struct $name(Reference);

            impl $name {
                /// A reference as a reader sends it, with its object's
                /// nearest window. Only a reader makes one
                /// (`xtask/src/sealing.rs`).
                #[must_use]
                pub fn sent(id: Id, window: Option<NodeWindow>) -> Self {
                    Self(Reference::sent(id, window))
                }

                /// Its object's id.
                #[must_use]
                pub fn id(&self) -> Id {
                    self.0.id()
                }

                /// The record of its object; `None` unless it is Core's own.
                #[must_use]
                pub fn object(&self) -> Option<&Object> {
                    self.0.object()
                }

            }

            impl Sent for $name {
                fn sent(id: Id, window: Option<NodeWindow>) -> Self {
                    Self::sent(id, window)
                }
            }

            impl fmt::Debug for $name {
                fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                    self.0.fmt(formatter)
                }
            }

            impl NamesIds for $name {
                fn names_ids(&mut self, seen: &mut SeenRef<'_>) {
                    seen(&mut self.0);
                }
            }
        )+
    };
}

/// A reference type a reader sends, so that a reader's registry of ids
/// gives one of the type its caller names. Only a reader makes one
/// (`xtask/src/sealing.rs`).
pub trait Sent: Sized {
    /// A reference to `id`, with its object's nearest window.
    fn sent(id: Id, window: Option<NodeWindow>) -> Self;
}

references! {
    /// A UI Automation element.
    UiaNodeRef;
    /// A plain MSAA object, at its own child id or a simple child.
    PlainMsaaNodeRef;
    /// An `IAccessible2` object, which is an MSAA object at its own child
    /// id with an `IAccessible2`.
    Ia2NodeRef;
    /// A window as NVDA's plain `Window`, read by calls to Windows alone.
    WindowNodeRef;
    /// An element a reader kept for an event.
    TokenRef;
    /// A position in a node's text.
    AnchorRef;
    /// A kept selection, which a comparison of selections, or a watch for a
    /// caret key, can start from.
    BaselineRef;
}

/// An MSAA node: plain, or `IAccessible2`, which is a kind of MSAA node, as
/// NVDA's `IAccessible2` objects are its `IAccessible` class with an
/// `IAccessible2` (`NVDAObjects/IAccessible/__init__.py` 1210, 1990, 2000),
/// so that whatever takes an MSAA node takes an `IAccessible2` one.
#[derive(Clone, Debug, Serialize, Deserialize, NamesIds)]
pub enum MsaaNodeRef {
    /// A plain MSAA object.
    Plain(PlainMsaaNodeRef),
    /// An `IAccessible2` object.
    Ia2(Ia2NodeRef),
}

/// A node Core holds a reference to, by its API, which the reader that
/// answered it chose from its object: Core reads the API off the reference
/// and never asks. On the wire the variant's tag carries the API.
#[derive(Clone, Debug, Serialize, Deserialize, NamesIds)]
pub enum NodeRef {
    /// A UI Automation element.
    Uia(UiaNodeRef),
    /// An MSAA object.
    Msaa(MsaaNodeRef),
    /// NVDA's plain `Window`: a window read by calls to Windows alone.
    Window(WindowNodeRef),
}

/// A node with actions and a focus to take: a UI Automation or MSAA one,
/// never a plain window.
#[derive(Clone, Debug, Serialize, Deserialize, NamesIds)]
pub enum ActionNodeRef {
    /// A UI Automation element.
    Uia(UiaNodeRef),
    /// An MSAA object.
    Msaa(MsaaNodeRef),
}

/// A node with a text: a UI Automation element, until the `IAccessible2`
/// text item makes it an enum with [`Ia2NodeRef`].
pub type TextNodeRef = UiaNodeRef;

impl MsaaNodeRef {
    /// Its object's id.
    #[must_use]
    pub fn id(&self) -> Id {
        match self {
            Self::Plain(node) => node.id(),
            Self::Ia2(node) => node.id(),
        }
    }

    /// The record of its object; `None` unless it is Core's own.
    #[must_use]
    pub fn object(&self) -> Option<&Object> {
        match self {
            Self::Plain(node) => node.object(),
            Self::Ia2(node) => node.object(),
        }
    }
}

impl NodeRef {
    /// Its object's id.
    #[must_use]
    pub fn id(&self) -> Id {
        match self {
            Self::Uia(node) => node.id(),
            Self::Msaa(node) => node.id(),
            Self::Window(node) => node.id(),
        }
    }

    /// The record of its object; `None` unless it is Core's own.
    #[must_use]
    pub fn object(&self) -> Option<&Object> {
        match self {
            Self::Uia(node) => node.object(),
            Self::Msaa(node) => node.object(),
            Self::Window(node) => node.object(),
        }
    }
}

impl TokenRef {
    /// Whether `other` came of the same keeping of the same element.
    pub(super) fn is(&self, other: &Self) -> bool {
        self.0.is(&other.0)
    }
}

impl From<Ia2NodeRef> for MsaaNodeRef {
    fn from(node: Ia2NodeRef) -> Self {
        Self::Ia2(node)
    }
}

impl From<PlainMsaaNodeRef> for MsaaNodeRef {
    fn from(node: PlainMsaaNodeRef) -> Self {
        Self::Plain(node)
    }
}

impl From<MsaaNodeRef> for NodeRef {
    fn from(node: MsaaNodeRef) -> Self {
        Self::Msaa(node)
    }
}

impl From<UiaNodeRef> for NodeRef {
    fn from(node: UiaNodeRef) -> Self {
        Self::Uia(node)
    }
}

impl From<Ia2NodeRef> for NodeRef {
    fn from(node: Ia2NodeRef) -> Self {
        Self::Msaa(MsaaNodeRef::Ia2(node))
    }
}

impl From<WindowNodeRef> for NodeRef {
    fn from(node: WindowNodeRef) -> Self {
        Self::Window(node)
    }
}

impl From<UiaNodeRef> for ActionNodeRef {
    fn from(node: UiaNodeRef) -> Self {
        Self::Uia(node)
    }
}

impl From<MsaaNodeRef> for ActionNodeRef {
    fn from(node: MsaaNodeRef) -> Self {
        Self::Msaa(node)
    }
}

impl From<ActionNodeRef> for NodeRef {
    fn from(node: ActionNodeRef) -> Self {
        match node {
            ActionNodeRef::Uia(node) => Self::Uia(node),
            ActionNodeRef::Msaa(node) => Self::Msaa(node),
        }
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
    std::num::NonZeroU8,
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
