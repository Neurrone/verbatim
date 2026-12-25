//! What a step is about, typed by the reference type of the slot it fills:
//! a node Core holds, an
//! earlier step's answer, or a sealed form that only Core's own
//! constructors for that reference type write.

use std::fmt;
use std::marker::PhantomData;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::batch::{Malformed, Redirect, StepPlace};
use super::ids::{NamesIds, SeenRef, names_no_ids};
use super::reference::{
    ActionNodeRef, CoreRef, FormattedTextNodeRef, Ia2Node, IntoCore, MsaaNodeRef, NodeRef,
    PlainMsaaNode, PlainWindow, ReaderActionNodeRef, ReaderFormattedTextNodeRef, ReaderMsaaNodeRef,
    ReaderNodeRef, ReaderRef, ReaderTextNodeRef, TextNodeRef, Token, UiaNode,
};
use verbatim_model::WindowHandle;
use verbatim_model::objects::MsaaIds;

/// Whether a reference type's nodes are read by an API: [`Can<true>`] or
/// [`Can<false>`].
pub struct Can<const YES: bool>;

/// What [`Can`] says.
pub trait Ability {
    /// Whether the API reads the nodes.
    const YES: bool;
}

impl<const YES: bool> Ability for Can<YES> {
    const YES: bool = YES;
}

/// The sealed forms a reference type's subjects may hold: those its
/// constructors write, and those of the types that widen into it.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "one flag per sealed form, a table, not a state"
)]
pub struct Forms {
    token: bool,
    uia_window: bool,
    msaa_event: bool,
    msaa_window: bool,
    plain: bool,
    focus: bool,
}

/// A type of reference a step's slot takes, as Core holds it: what a
/// subject of it may name, and which APIs read its nodes.
pub trait Slot: slot::Sealed + 'static {
    /// The same type in a message.
    type Reader: IntoCore<Core = Self>
        + for<'a> From<&'a Self>
        + Into<ReaderNodeRef>
        + Clone
        + fmt::Debug
        + Serialize
        + DeserializeOwned
        + NamesIds;
    /// The sealed forms its subjects may hold.
    #[doc(hidden)]
    const FORMS: Forms;
    /// Whether UI Automation reads its nodes.
    type Uia: Ability;
    /// Whether MSAA reads its nodes.
    type Msaa: Ability;
    /// Whether `IAccessible2` reads its nodes.
    type Ia2: Ability;
}

mod slot {
    /// What only the reference types are.
    pub trait Sealed {}
}

/// Implements [`Slot`] for a reference type.
macro_rules! slot {
    ($type:ty => $reader:ty, [$($form:ident),*], uia: $uia:literal, msaa: $msaa:literal, ia2: $ia2:literal) => {
        impl slot::Sealed for $type {}

        impl Slot for $type {
            type Reader = $reader;
            const FORMS: Forms = {
                #[allow(unused_mut, reason = "a type with no sealed form sets none")]
                let mut forms = Forms {
                    token: false,
                    uia_window: false,
                    msaa_event: false,
                    msaa_window: false,
                    plain: false,
                    focus: false,
                };
                $( forms.$form = true; )*
                forms
            };
            type Uia = Can<$uia>;
            type Msaa = Can<$msaa>;
            type Ia2 = Can<$ia2>;
        }

        /// A reader's own reference, which nothing turns to a reader: only
        /// a test names one in a question.
        #[cfg(any(test, feature = "fixtures"))]
        impl From<&$reader> for Subject<$type> {
            fn from(node: &$reader) -> Self {
                Self(SubjectOf::Node(node.clone()))
            }
        }
    };
}

slot!(
    CoreRef<UiaNode> => ReaderRef<UiaNode>,
    [token, uia_window, focus],
    uia: true,
    msaa: false,
    ia2: false
);
slot!(
    MsaaNodeRef => ReaderMsaaNodeRef,
    [msaa_event, msaa_window],
    uia: false,
    msaa: true,
    ia2: false
);
slot!(CoreRef<Ia2Node> => ReaderRef<Ia2Node>, [], uia: false, msaa: true, ia2: true);
slot!(CoreRef<PlainWindow> => ReaderRef<PlainWindow>, [plain], uia: false, msaa: false, ia2: false);
slot!(
    ActionNodeRef => ReaderActionNodeRef,
    [token, uia_window, focus, msaa_event, msaa_window],
    uia: true,
    msaa: true,
    ia2: false
);
// A text's node: a UI Automation element, with that kind's sealed forms,
// or a plain MSAA object, with none, since an MSAA window or event subject
// may name an `IAccessible2` object, whose text no step reads yet.
slot!(
    TextNodeRef => ReaderTextNodeRef,
    [token, uia_window, focus],
    uia: true,
    msaa: true,
    ia2: false
);
slot!(
    FormattedTextNodeRef => ReaderFormattedTextNodeRef,
    [token, uia_window, focus],
    uia: true,
    msaa: false,
    ia2: false
);
slot!(
    NodeRef => ReaderNodeRef,
    [token, uia_window, msaa_event, msaa_window, plain, focus],
    uia: true,
    msaa: true,
    ia2: true
);

/// The proof that a [`Subject::focus`] or [`Subject::token`] was written by
/// one of the protocol's own reads, which name the program's focus or an
/// event's element for Core alone. Nothing else makes one:
///
/// ```compile_fail
/// use verbatim_protocol::peer::batch::{SubjectSeal, Subject};
///
/// let _ = Subject::<verbatim_protocol::peer::TextNodeRef>::focus(SubjectSeal(()));
/// ```
///
/// ```compile_fail
/// use verbatim_protocol::peer::batch::SubjectSeal;
///
/// let _: SubjectSeal = Default::default();
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SubjectSeal(());

impl SubjectSeal {
    /// Made only by the protocol's reads.
    pub(super) const fn new() -> Self {
        Self(())
    }

    /// One for a test or a replay. A feature's file that names it fails
    /// the sealing check (`xtask/src/sealing.rs`).
    #[cfg(any(test, feature = "fixtures"))]
    #[must_use]
    pub const fn fixture() -> Self {
        Self(())
    }
}

/// An earlier step's answer, as a later step's subject: every node it
/// answered, or the one at `item` of its list. Made only by a plan, from
/// the handle of a step whose answer holds references of type `R`
/// ([`Plan::earlier`](super::Plan::earlier)), so that a step answering one
/// type of node cannot be named where another is taken:
///
/// ```compile_fail,E0308
/// use verbatim_protocol::peer::batch::{Earlier, Subject};
/// use verbatim_protocol::peer::{NodeRef, TextNodeRef};
///
/// fn caret(earlier: Earlier<NodeRef>) -> Subject<TextNodeRef> {
///     Subject::earlier(earlier)
/// }
/// ```
pub struct Earlier<R> {
    place: StepPlace,
    item: Option<u32>,
    of: PhantomData<fn() -> R>,
}

impl<R> Earlier<R> {
    /// Made only by a plan's handle.
    pub(super) const fn new(place: StepPlace, item: Option<u32>) -> Self {
        Self {
            place,
            item,
            of: PhantomData,
        }
    }

    /// One for a test or a replay. A feature's file that names it fails
    /// the sealing check (`xtask/src/sealing.rs`).
    #[cfg(any(test, feature = "fixtures"))]
    #[must_use]
    pub const fn fixture(place: StepPlace, item: Option<u32>) -> Self {
        Self::new(place, item)
    }

    /// The step.
    #[must_use]
    pub const fn place(&self) -> StepPlace {
        self.place
    }

    /// The node's place in the step's list, `None` for every node it
    /// answered.
    #[must_use]
    pub const fn item(&self) -> Option<u32> {
        self.item
    }

    /// The same, of a type it widens into.
    const fn widen<T>(self) -> Earlier<T> {
        Earlier::new(self.place, self.item)
    }
}

impl<R> Clone for Earlier<R> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<R> Copy for Earlier<R> {}

impl<R> fmt::Debug for Earlier<R> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Earlier")
            .field("place", &self.place)
            .field("item", &self.item)
            .finish()
    }
}

/// An [`Earlier`] as it travels.
#[derive(Serialize, Deserialize)]
struct EarlierFields {
    place: StepPlace,
    item: Option<u32>,
}

impl<R> Serialize for Earlier<R> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        EarlierFields {
            place: self.place,
            item: self.item,
        }
        .serialize(serializer)
    }
}

impl<'de, R> Deserialize<'de> for Earlier<R> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let fields = EarlierFields::deserialize(deserializer)?;
        Ok(Self::new(fields.place, fields.item))
    }
}

/// A form only Core's own constructors write, each by one.
#[derive(Debug)]
enum Sealed {
    /// [`Subject::token`].
    Token(ReaderRef<Token>),
    /// [`Subject::event`].
    MsaaEvent { ids: MsaaIds, redirect: Redirect },
    /// The UI Automation [`Subject::window`].
    UiaWindow(WindowHandle),
    /// The MSAA [`Subject::window`].
    MsaaWindow(WindowHandle),
    /// [`Subject::plain`].
    Plain(WindowHandle),
    /// [`Subject::focus`].
    Focus,
}

impl Sealed {
    /// Whether a subject of type `R` may hold it.
    const fn of<R: Slot>(&self) -> bool {
        let forms = R::FORMS;
        match self {
            Self::Token(_) => forms.token,
            Self::MsaaEvent { .. } => forms.msaa_event,
            Self::UiaWindow(_) => forms.uia_window,
            Self::MsaaWindow(_) => forms.msaa_window,
            Self::Plain(_) => forms.plain,
            Self::Focus => forms.focus,
        }
    }
}

enum SubjectOf<R: Slot> {
    Node(R::Reader),
    Earlier(Earlier<R>),
    Sealed(Sealed),
}

/// What a step is about, by the reference type `R` of its slot, named as
/// Core holds it: a node, kept in the form a message has it, an earlier
/// step's answer, or a sealed form written only by the constructors of `R`'s
/// own type, or of a type that widens into it. A type with no such
/// constructor has no sealed form:
///
/// ```compile_fail,E0599
/// use verbatim_protocol::peer::batch::Subject;
/// use verbatim_protocol::peer::{CoreRef, Ia2Node};
/// use verbatim_model::WindowHandle;
///
/// let _ = Subject::<CoreRef<Ia2Node>>::window(WindowHandle::of::<1>());
/// ```
///
/// A UI Automation window subject reads the window's element, never its
/// MSAA client object:
///
/// ```compile_fail,E0277
/// use verbatim_protocol::peer::batch::Subject;
/// use verbatim_protocol::peer::{CoreRef, MsaaNodeRef, UiaNode};
/// use verbatim_model::WindowHandle;
///
/// fn element(window: WindowHandle) -> Subject<CoreRef<UiaNode>> {
///     Subject::<MsaaNodeRef>::window(window).into()
/// }
/// ```
///
/// ```
/// use verbatim_protocol::peer::batch::Subject;
/// use verbatim_protocol::peer::{CoreRef, UiaNode};
/// use verbatim_model::WindowHandle;
///
/// fn element(window: WindowHandle) -> Subject<CoreRef<UiaNode>> {
///     Subject::<CoreRef<UiaNode>>::window(window)
/// }
/// ```
///
/// On the wire, a sealed form its type does not take does not decode
/// ([`Malformed::Subject`]).
pub struct Subject<R: Slot>(SubjectOf<R>);

impl<R: Slot> fmt::Debug for Subject<R> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            SubjectOf::Node(node) => formatter.debug_tuple("Node").field(node).finish(),
            SubjectOf::Earlier(earlier) => earlier.fmt(formatter),
            SubjectOf::Sealed(sealed) => sealed.fmt(formatter),
        }
    }
}

impl<R: Slot> Subject<R> {
    /// What an earlier step answered.
    #[must_use]
    pub const fn earlier(earlier: Earlier<R>) -> Self {
        Self(SubjectOf::Earlier(earlier))
    }
}

impl Subject<CoreRef<UiaNode>> {
    /// The element a reader kept for an event, `token`. Only the read of an
    /// event's element writes one ([`of_event`](super::plan::of_event)).
    #[must_use]
    pub fn token(token: &CoreRef<Token>, _seal: SubjectSeal) -> Self {
        Self(SubjectOf::Sealed(Sealed::Token(token.into())))
    }

    /// The element of `window`.
    #[must_use]
    pub const fn window(window: WindowHandle) -> Self {
        Self(SubjectOf::Sealed(Sealed::UiaWindow(window)))
    }

    /// The program's focused element, which may not be the one an event
    /// names: a reader reads the focus through UI Automation alone, for a
    /// focus job Core has judged a UI Automation one. Only the read of it
    /// writes one ([`focus_of`](super::plan::focus_of)).
    #[must_use]
    pub const fn focus(_seal: SubjectSeal) -> Self {
        Self(SubjectOf::Sealed(Sealed::Focus))
    }
}

impl Subject<MsaaNodeRef> {
    /// The MSAA object an event names by `ids`, with or without NVDA's
    /// redirect of a focus event.
    #[must_use]
    pub const fn event(ids: MsaaIds, redirect: Redirect) -> Self {
        Self(SubjectOf::Sealed(Sealed::MsaaEvent { ids, redirect }))
    }

    /// The client object of `window`, not fetched until a step needs it.
    #[must_use]
    pub const fn window(window: WindowHandle) -> Self {
        Self(SubjectOf::Sealed(Sealed::MsaaWindow(window)))
    }
}

impl Subject<CoreRef<PlainWindow>> {
    /// `window` as NVDA's plain `Window`, read with calls to Windows alone, by
    /// the focus listener's plain slot.
    #[must_use]
    pub const fn plain(window: WindowHandle) -> Self {
        Self(SubjectOf::Sealed(Sealed::Plain(window)))
    }
}

/// The node Core holds, which the subject keeps too.
impl<R: Slot> From<&R> for Subject<R> {
    fn from(node: &R) -> Self {
        Self(SubjectOf::Node(node.into()))
    }
}

impl From<&CoreRef<UiaNode>> for Subject<NodeRef> {
    fn from(element: &CoreRef<UiaNode>) -> Self {
        Subject::<CoreRef<UiaNode>>::from(element).into()
    }
}

impl From<&CoreRef<UiaNode>> for Subject<TextNodeRef> {
    fn from(element: &CoreRef<UiaNode>) -> Self {
        Subject::<CoreRef<UiaNode>>::from(element).into()
    }
}

impl From<&CoreRef<UiaNode>> for Subject<FormattedTextNodeRef> {
    fn from(element: &CoreRef<UiaNode>) -> Self {
        Subject::<CoreRef<UiaNode>>::from(element).into()
    }
}

/// A plain MSAA object as a text step's subject, which only an edit
/// control's client object answers.
impl From<&CoreRef<PlainMsaaNode>> for Subject<TextNodeRef> {
    fn from(object: &CoreRef<PlainMsaaNode>) -> Self {
        Self(SubjectOf::Node(ReaderTextNodeRef::Msaa(object.into())))
    }
}

/// A reader's own reference to an element, in a wider slot, for a test.
#[cfg(any(test, feature = "fixtures"))]
impl From<&ReaderRef<UiaNode>> for Subject<NodeRef> {
    fn from(element: &ReaderRef<UiaNode>) -> Self {
        Subject::<CoreRef<UiaNode>>::from(element).into()
    }
}

/// The same, for a text step.
#[cfg(any(test, feature = "fixtures"))]
impl From<&ReaderRef<UiaNode>> for Subject<TextNodeRef> {
    fn from(element: &ReaderRef<UiaNode>) -> Self {
        Subject::<CoreRef<UiaNode>>::from(element).into()
    }
}

/// The same, for a text step that reads formatting.
#[cfg(any(test, feature = "fixtures"))]
impl From<&ReaderRef<UiaNode>> for Subject<FormattedTextNodeRef> {
    fn from(element: &ReaderRef<UiaNode>) -> Self {
        Subject::<CoreRef<UiaNode>>::from(element).into()
    }
}

/// A reader's own reference to a plain MSAA object, for a text step in a
/// test.
#[cfg(any(test, feature = "fixtures"))]
impl From<&ReaderRef<PlainMsaaNode>> for Subject<TextNodeRef> {
    fn from(object: &ReaderRef<PlainMsaaNode>) -> Self {
        Self(SubjectOf::Node(ReaderTextNodeRef::Msaa(object.clone())))
    }
}

/// A reader's own reference to a plain MSAA object, in a wider slot, for
/// a test.
#[cfg(any(test, feature = "fixtures"))]
impl From<&ReaderRef<PlainMsaaNode>> for Subject<NodeRef> {
    fn from(object: &ReaderRef<PlainMsaaNode>) -> Self {
        let object = ReaderMsaaNodeRef::Plain(object.clone());
        Subject::<MsaaNodeRef>(SubjectOf::Node(object)).into()
    }
}

/// The same, for an act.
#[cfg(any(test, feature = "fixtures"))]
impl From<&ReaderRef<UiaNode>> for Subject<ActionNodeRef> {
    fn from(element: &ReaderRef<UiaNode>) -> Self {
        Subject::<CoreRef<UiaNode>>::from(element).into()
    }
}

/// A reader's own reference to an event's element, for a test.
#[cfg(any(test, feature = "fixtures"))]
impl From<ReaderRef<Token>> for Subject<CoreRef<UiaNode>> {
    fn from(token: ReaderRef<Token>) -> Self {
        Self(SubjectOf::Sealed(Sealed::Token(token)))
    }
}

impl<R: Slot> From<Earlier<R>> for Subject<R> {
    fn from(earlier: Earlier<R>) -> Self {
        Self::earlier(earlier)
    }
}

/// Implements the widening of a subject of one reference type into one of
/// a type that takes every node and sealed form it holds.
macro_rules! widen {
    ($($from:ty => $to:ty),+ $(,)?) => {
        $(
            impl From<Subject<$from>> for Subject<$to> {
                fn from(subject: Subject<$from>) -> Self {
                    Self(match subject.0 {
                        SubjectOf::Node(node) => SubjectOf::Node(node.into()),
                        SubjectOf::Earlier(earlier) => SubjectOf::Earlier(earlier.widen()),
                        SubjectOf::Sealed(sealed) => SubjectOf::Sealed(sealed),
                    })
                }
            }

            impl From<Earlier<$from>> for Earlier<$to> {
                fn from(earlier: Earlier<$from>) -> Self {
                    earlier.widen()
                }
            }
        )+
    };
}

widen!(
    CoreRef<UiaNode> => NodeRef,
    MsaaNodeRef => NodeRef,
    CoreRef<PlainWindow> => NodeRef,
    CoreRef<Ia2Node> => MsaaNodeRef,
    CoreRef<Ia2Node> => NodeRef,
    CoreRef<UiaNode> => ActionNodeRef,
    MsaaNodeRef => ActionNodeRef,
    ActionNodeRef => NodeRef,
    CoreRef<UiaNode> => TextNodeRef,
    CoreRef<UiaNode> => FormattedTextNodeRef,
);

/// What a subject names, as a reader resolves it: a view that writes no
/// subject back.
#[derive(Clone, Debug)]
pub enum Named<'a> {
    /// A node.
    Node(ReaderNodeRef),
    /// An earlier step's answer: every node of it, or the one at `item`.
    Earlier {
        /// The step.
        place: StepPlace,
        /// The node's place in its list.
        item: Option<u32>,
    },
    /// An element the reader kept for an event.
    Token(&'a ReaderRef<Token>),
    /// An MSAA object an event names, redirected as `redirect` says.
    MsaaEvent {
        /// Its ids.
        ids: MsaaIds,
        /// Which redirect applies.
        redirect: Redirect,
    },
    /// A window's element.
    UiaWindow(WindowHandle),
    /// A window's MSAA client object.
    MsaaWindow(WindowHandle),
    /// A window as NVDA's plain `Window`.
    Plain(WindowHandle),
    /// The program's focused object.
    Focus,
}

impl<R: Slot> Subject<R> {
    /// What it names.
    #[must_use]
    pub fn named(&self) -> Named<'_> {
        match &self.0 {
            SubjectOf::Node(node) => Named::Node(node.clone().into()),
            SubjectOf::Earlier(earlier) => Named::Earlier {
                place: earlier.place,
                item: earlier.item,
            },
            SubjectOf::Sealed(sealed) => match sealed {
                Sealed::Token(token) => Named::Token(token),
                Sealed::MsaaEvent { ids, redirect } => Named::MsaaEvent {
                    ids: *ids,
                    redirect: *redirect,
                },
                Sealed::UiaWindow(window) => Named::UiaWindow(*window),
                Sealed::MsaaWindow(window) => Named::MsaaWindow(*window),
                Sealed::Plain(window) => Named::Plain(*window),
                Sealed::Focus => Named::Focus,
            },
        }
    }
}

/// A subject as it travels: every form flat, its sealed ones checked
/// against its type as it decodes.
#[derive(Serialize)]
#[serde(bound = "")]
enum SubjectWire<'a, R: Slot> {
    Node(&'a R::Reader),
    Earlier(&'a Earlier<R>),
    Token(&'a ReaderRef<Token>),
    MsaaEvent { ids: MsaaIds, redirect: Redirect },
    UiaWindow(WindowHandle),
    MsaaWindow(WindowHandle),
    Plain(WindowHandle),
    Focus,
}

/// A [`SubjectWire`] as it decodes.
#[derive(Deserialize)]
#[serde(bound = "")]
enum SubjectFields<R: Slot> {
    Node(R::Reader),
    Earlier(Earlier<R>),
    Token(ReaderRef<Token>),
    MsaaEvent { ids: MsaaIds, redirect: Redirect },
    UiaWindow(WindowHandle),
    MsaaWindow(WindowHandle),
    Plain(WindowHandle),
    Focus,
}

impl<R: Slot> Serialize for Subject<R> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let wire = match &self.0 {
            SubjectOf::Node(node) => SubjectWire::Node(node),
            SubjectOf::Earlier(earlier) => SubjectWire::Earlier(earlier),
            SubjectOf::Sealed(sealed) => match sealed {
                Sealed::Token(token) => SubjectWire::Token(token),
                Sealed::MsaaEvent { ids, redirect } => SubjectWire::MsaaEvent {
                    ids: *ids,
                    redirect: *redirect,
                },
                Sealed::UiaWindow(window) => SubjectWire::UiaWindow(*window),
                Sealed::MsaaWindow(window) => SubjectWire::MsaaWindow(*window),
                Sealed::Plain(window) => SubjectWire::Plain(*window),
                Sealed::Focus => SubjectWire::Focus,
            },
        };
        wire.serialize(serializer)
    }
}

impl<R: Slot> TryFrom<SubjectFields<R>> for Subject<R> {
    type Error = Malformed;

    fn try_from(fields: SubjectFields<R>) -> Result<Self, Malformed> {
        let sealed = match fields {
            SubjectFields::Node(node) => return Ok(Self(SubjectOf::Node(node))),
            SubjectFields::Earlier(earlier) => return Ok(Self::earlier(earlier)),
            SubjectFields::Token(token) => Sealed::Token(token),
            SubjectFields::MsaaEvent { ids, redirect } => Sealed::MsaaEvent { ids, redirect },
            SubjectFields::UiaWindow(window) => Sealed::UiaWindow(window),
            SubjectFields::MsaaWindow(window) => Sealed::MsaaWindow(window),
            SubjectFields::Plain(window) => Sealed::Plain(window),
            SubjectFields::Focus => Sealed::Focus,
        };
        if sealed.of::<R>() {
            Ok(Self(SubjectOf::Sealed(sealed)))
        } else {
            Err(Malformed::Subject)
        }
    }
}

impl<'de, R: Slot> Deserialize<'de> for Subject<R> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let fields = SubjectFields::<R>::deserialize(deserializer)?;
        Self::try_from(fields).map_err(serde::de::Error::custom)
    }
}

impl<R: Slot> NamesIds for Subject<R> {
    fn names_ids(&mut self, seen: &mut SeenRef<'_>) {
        match &mut self.0 {
            SubjectOf::Node(node) => node.names_ids(seen),
            SubjectOf::Sealed(Sealed::Token(token)) => token.names_ids(seen),
            SubjectOf::Earlier(_)
            | SubjectOf::Sealed(
                Sealed::MsaaEvent { .. }
                | Sealed::UiaWindow(_)
                | Sealed::MsaaWindow(_)
                | Sealed::Plain(_)
                | Sealed::Focus,
            ) => {}
        }
    }
}

names_no_ids!(SubjectSeal);
