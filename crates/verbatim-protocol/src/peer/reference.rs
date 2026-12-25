//! References to a reader's objects: [`CoreRef`], which Core holds, and [`ReaderRef`], which
//! travels in a message, both typed by the kind of object they name.
//!
//! An answer's references are turned into Core's once, as Core's step takes
//! it ([`IntoCore`]), and a question's back into ids once, as it is sent
//! ([`Addressed`]).

use std::collections::BTreeSet;
use std::fmt;
use std::marker::PhantomData;
use std::sync::{Arc, Weak};

use serde::{Deserialize, Serialize};
use verbatim_names_ids::NamesIds;

use super::ids::{Id, Keeper, NamesIds, PeerGeneration, SeenRef};
use super::program::{NodeWindow, ProcessKey};

/// The kind of a UI Automation element.
#[derive(Debug)]
pub enum UiaNode {}

/// The kind of a plain MSAA object, at its own child id or a simple child.
#[derive(Debug)]
pub enum PlainMsaaNode {}

/// The kind of an `IAccessible2` object, which is an MSAA object at its own
/// child id with an `IAccessible2`.
#[derive(Debug)]
pub enum Ia2Node {}

/// The kind of a window as NVDA's plain `Window`, read by calls to Windows
/// alone.
#[derive(Debug)]
pub enum PlainWindow {}

/// The kind of an element a reader kept for an event.
#[derive(Debug)]
pub enum Token {}

/// The kind of a position in a node's text.
#[derive(Debug)]
pub enum Anchor {}

/// The kind of a kept selection, which a comparison of selections, or a
/// watch for a caret key, can start from.
#[derive(Debug)]
pub enum Baseline {}

/// An object as Core knows it: the record its references share. A reader
/// keeps the object while one lives. It is data, so Core's checkpoint saves
/// it once for all the references that share it ([`KeptRef`]); it is read
/// back only as one of [`RestoredObjects`], so no record is made from text
/// outside a checkpoint's restore:
///
/// ```compile_fail,E0277
/// fn made(text: &str) -> verbatim_protocol::peer::Object {
///     serde_json::from_str(text).unwrap()
/// }
/// ```
#[derive(Debug, Serialize)]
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

    /// The program it was read from; `None` when the request it answers names
    /// no program.
    #[must_use]
    pub const fn program(&self) -> Option<ProcessKey> {
        self.program
    }
}

/// An [`Object`]'s saved form, read back.
#[derive(Deserialize)]
struct SavedObject {
    id: Id,
    window: Option<NodeWindow>,
    of: PeerGeneration,
    program: Option<ProcessKey>,
}

/// The records a checkpoint saved, read back: what a checkpoint's restore
/// makes its references of ([`KeptRef::restored`]) and its
/// [`HeldObjects`] of ([`HeldObjects::restored`]). It is the one way a
/// record is made but by a reader's message ([`IntoCore`]).
#[derive(Debug)]
pub struct RestoredObjects(Vec<RestoredObject>);

/// One of [`RestoredObjects`]: a record a checkpoint restored, from which
/// alone a reference is restored, so no live reference's record is restored
/// as a reference of another kind.
#[derive(Debug)]
pub struct RestoredObject(Arc<Object>);

impl RestoredObjects {
    /// The record at `at`, in the order they were saved.
    #[must_use]
    pub fn get(&self, at: usize) -> Option<&RestoredObject> {
        self.0.get(at)
    }
}

impl RestoredObject {
    /// The record, for what holds it bare.
    #[must_use]
    pub const fn shared(&self) -> &Arc<Object> {
        &self.0
    }
}

impl<'de> Deserialize<'de> for RestoredObjects {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let saved = Vec::<SavedObject>::deserialize(deserializer)?;
        let restored = saved.into_iter().map(|saved| {
            RestoredObject(Arc::new(Object {
                id: saved.id,
                window: saved.window,
                of: saved.of,
                program: saved.program,
            }))
        });
        Ok(Self(restored.collect()))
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

/// What a [`ReaderRef`] holds, whatever its kind: an id with its window, or
/// the object Core holds, in a question not yet addressed. The second has no
/// form on the wire, so it fails to serialize.
#[derive(Clone)]
pub struct Reference(Form);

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

    /// Turns it into the id the reader `run` is sent, which is
    /// [`Keeper::Elsewhere`]'s unless Core holds the object of that run;
    /// what it held is put in `taken`.
    fn address(&mut self, run: PeerGeneration, taken: &mut Taken) {
        let mut sent = Wire {
            id: Id::mint(Keeper::Elsewhere, 0),
            window: None,
        };
        match &self.0 {
            Form::Held(object) if object.of == run => {
                sent.id = object.id;
                taken.holds.push(Arc::clone(object));
            }
            Form::Held(_) => {}
            Form::Sent(_) => taken.unheld = true,
        }
        self.0 = Form::Sent(sent);
    }
}

impl Serialize for Reference {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match &self.0 {
            Form::Sent(sent) => sent.serialize(serializer),
            Form::Held(_) => Err(serde::ser::Error::custom(
                "a question's reference was not addressed to its reader",
            )),
        }
    }
}

impl<'de> Deserialize<'de> for Reference {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Wire::deserialize(deserializer).map(|sent| Self(Form::Sent(sent)))
    }
}

impl fmt::Debug for Reference {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Form::Sent(sent) => sent.fmt(formatter),
            Form::Held(object) => shown(object, formatter),
        }
    }
}

/// Shows a held reference: its id and the run of its reader.
fn shown(object: &Object, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(formatter, "{:?} of {:?}", object.id, object.of)
}

/// A reference Core holds, to an object of the kind `T`. Its copies share
/// one record, and the reader keeps the object while Core has any of them.
/// It cannot be compared, since each read of an object gives a new id.
///
/// Only [`IntoCore`] makes one, and a checkpoint's restore ([`KeptRef`]),
/// so its record is always there, and it does not travel: a message holds a
/// [`ReaderRef`].
///
/// ```compile_fail,E0277
/// use verbatim_protocol::peer::{CoreRef, UiaNode};
///
/// fn sent(node: &CoreRef<UiaNode>) -> String {
///     serde_json::to_string(node).unwrap()
/// }
/// ```
///
/// ```compile_fail,E0277
/// use verbatim_protocol::peer::{CoreRef, UiaNode};
///
/// fn decoded(text: &str) -> CoreRef<UiaNode> {
///     serde_json::from_str(text).unwrap()
/// }
/// ```
///
/// One of one kind is not passed as another:
///
/// ```compile_fail,E0308
/// use verbatim_protocol::peer::{Anchor, Baseline, CoreRef};
///
/// fn anchor(baseline: CoreRef<Baseline>) -> CoreRef<Anchor> {
///     baseline
/// }
/// ```
///
/// nor restored as another from its record, since a reference is restored
/// only from one of [`RestoredObjects`]:
///
/// ```compile_fail,E0308
/// use std::sync::Arc;
/// use verbatim_protocol::peer::{Anchor, Baseline, CoreRef, KeptRef};
///
/// fn anchor(baseline: &CoreRef<Baseline>) -> Option<CoreRef<Anchor>> {
///     let object = Arc::clone(baseline.shared(&mut Vec::new()));
///     CoreRef::restored(&[], object)
/// }
/// ```
pub struct CoreRef<T>(Arc<Object>, PhantomData<fn() -> T>);

impl<T> CoreRef<T> {
    /// The record of its object.
    #[must_use]
    pub fn object(&self) -> &Object {
        &self.0
    }

    /// Its object's id.
    #[must_use]
    pub fn id(&self) -> Id {
        self.0.id
    }
}

/// A reference Core holds, as Core's checkpoint saves and restores it: by
/// the record its copies share, which the checkpoint saves once, and the
/// variants that lead to that record. A reference itself has no serialized
/// form, so none travels in a message.
pub trait KeptRef: Sized {
    /// Its shared record, once the variants that lead to it, outermost
    /// first, are pushed onto `path`.
    fn shared<'a>(&'a self, path: &mut Vec<&'static str>) -> &'a Arc<Object>;

    /// The reference `path` leads to, holding `object`, a record a
    /// checkpoint restored; `None` when `path` names no variant of it.
    fn restored(path: &[String], object: &RestoredObject) -> Option<Self>;
}

impl<T> KeptRef for CoreRef<T> {
    fn shared<'a>(&'a self, _path: &mut Vec<&'static str>) -> &'a Arc<Object> {
        &self.0
    }

    fn restored(path: &[String], object: &RestoredObject) -> Option<Self> {
        path.is_empty()
            .then(|| Self(Arc::clone(&object.0), PhantomData))
    }
}

impl CoreRef<Token> {
    /// Whether `other` came of the same keeping of the same element.
    pub(super) fn is(&self, other: &Self) -> bool {
        let which = |each: &Self| (each.0.of, each.0.id);
        which(self) == which(other)
    }
}

impl<T> Clone for CoreRef<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0), PhantomData)
    }
}

impl<T> fmt::Debug for CoreRef<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        shown(&self.0, formatter)
    }
}

/// A reference in a message, in either direction, to an object of the kind
/// `T`: as a reader sends it, its id with the object's nearest window; in a
/// question Core is writing, the object Core holds, until the question is
/// [`Addressed`].
///
/// It has no record to ask, since only what Core holds has one:
///
/// ```compile_fail,E0599
/// use verbatim_protocol::peer::{ReaderRef, UiaNode};
///
/// fn object(node: &ReaderRef<UiaNode>) {
///     node.object();
/// }
/// ```
///
/// One of one kind is not passed as another:
///
/// ```compile_fail,E0308
/// use verbatim_protocol::peer::{Anchor, ReaderRef, UiaNode};
///
/// fn anchor(node: ReaderRef<UiaNode>) -> ReaderRef<Anchor> {
///     node
/// }
/// ```
pub struct ReaderRef<T>(Reference, PhantomData<fn() -> T>);

impl<T> ReaderRef<T> {
    /// A reference as a reader sends it, with its object's nearest window.
    /// One that Core puts in a question names nothing there ([`Addressed`]).
    #[must_use]
    pub fn sent(id: Id, window: Option<NodeWindow>) -> Self {
        let window = window.map(Box::new);
        Self(Reference(Form::Sent(Wire { id, window })), PhantomData)
    }

    /// Its object's id.
    #[must_use]
    pub fn id(&self) -> Id {
        self.0.id()
    }

    /// Its object's nearest window, when it carries one.
    #[must_use]
    pub fn window(&self) -> Option<NodeWindow> {
        self.0.window()
    }
}

/// A question's reference to what Core holds, which keeps the object too.
impl<T> From<&CoreRef<T>> for ReaderRef<T> {
    fn from(held: &CoreRef<T>) -> Self {
        Self(Reference(Form::Held(Arc::clone(&held.0))), PhantomData)
    }
}

impl<T> Clone for ReaderRef<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone(), PhantomData)
    }
}

impl<T> fmt::Debug for ReaderRef<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl<T> Serialize for ReaderRef<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

impl<'de, T> Deserialize<'de> for ReaderRef<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Reference::deserialize(deserializer).map(|reference| Self(reference, PhantomData))
    }
}

impl<T> NamesIds for ReaderRef<T> {
    fn names_ids(&mut self, seen: &mut SeenRef<'_>) {
        seen(&mut self.0);
    }
}

/// What a message's value becomes as Core takes it, each of its references
/// one Core holds: the one way from a message's form to Core's.
pub trait IntoCore {
    /// Core's form of it.
    type Core;

    /// Core's form of it, its references held by `by`.
    fn into_core(self, by: &mut Holding<'_>) -> Self::Core;
}

impl<T> IntoCore for ReaderRef<T> {
    type Core = CoreRef<T>;

    fn into_core(self, by: &mut Holding<'_>) -> CoreRef<T> {
        let object = match self.0.0 {
            Form::Sent(sent) => by.hold(sent),
            // Core turns no question; the record is the one it already has.
            Form::Held(object) => object,
        };
        CoreRef(object, PhantomData)
    }
}

/// What Core holds of one run of a reader: the record of each object the
/// run's messages brought, while a reference to it lives. An id brought
/// twice has two records, and is held while either lives.
#[derive(Debug)]
pub struct HeldObjects {
    of: PeerGeneration,
    brought: Vec<Weak<Object>>,
}

impl HeldObjects {
    /// Nothing yet, of the run `run`.
    #[must_use]
    pub const fn of(run: PeerGeneration) -> Self {
        Self {
            of: run,
            brought: Vec::new(),
        }
    }

    /// What holds the references of one message of the run's, read from
    /// `program`, if it says one.
    pub const fn holding(&mut self, program: Option<ProcessKey>) -> Holding<'_> {
        Holding {
            objects: self,
            program,
        }
    }

    /// The ids of the objects Core has a reference to.
    #[must_use]
    pub fn ids(&self) -> BTreeSet<Id> {
        let live = self.brought.iter().filter_map(Weak::upgrade);
        live.map(|object| object.id).collect()
    }

    /// The run whose objects it holds.
    #[must_use]
    pub const fn run(&self) -> PeerGeneration {
        self.of
    }

    /// What Core holds of the run `run` after a checkpoint's restore: each
    /// of `restored`, the records the restore made, that is of that run.
    #[must_use]
    pub fn restored(run: PeerGeneration, restored: &RestoredObjects) -> Self {
        let records = restored.0.iter().map(RestoredObject::shared);
        let of_run = records.filter(|object| object.of == run);
        Self {
            of: run,
            brought: of_run.map(Arc::downgrade).collect(),
        }
    }

    /// Forgets the records no reference has.
    pub fn prune(&mut self) {
        self.brought.retain(|object| object.strong_count() > 0);
    }
}

/// Takes the references of one message into [`HeldObjects`].
#[derive(Debug)]
pub struct Holding<'a> {
    objects: &'a mut HeldObjects,
    program: Option<ProcessKey>,
}

impl Holding<'_> {
    /// The record of the object `sent` names.
    fn hold(&mut self, sent: Wire) -> Arc<Object> {
        let object = Arc::new(Object {
            id: sent.id,
            window: sent.window.map(|window| *window),
            of: self.objects.of,
            program: self.program,
        });
        self.objects.brought.push(Arc::downgrade(&object));
        object
    }
}

/// A question turned to one run of a reader: every reference in it an id
/// that run gave, or one of [`Keeper::Elsewhere`]. Made only by
/// [`Addressed::to`] and by decoding, and a message to a reader takes no
/// other question:
///
/// ```compile_fail,E0308
/// use verbatim_protocol::peer::OutpostAsk;
/// use verbatim_protocol::peer::batch::Batch;
///
/// fn asked(batch: Batch) -> OutpostAsk {
///     OutpostAsk::Steps(batch)
/// }
/// ```
pub struct Addressed<T>(T);

/// What a question held as it was addressed.
#[derive(Debug, Default)]
pub struct Taken {
    /// The objects of the run it was turned to, in the order it names them,
    /// which that reader keeps while one of these lives.
    pub holds: Vec<Arc<Object>>,
    /// Whether a reference was an id already, which nothing says whose it
    /// is: a defect of the question's writer.
    pub unheld: bool,
}

impl<T: NamesIds> Addressed<T> {
    /// `question` as the run `run` is sent it, with what it held. A
    /// reference to an object of another run, or that is an id already,
    /// becomes [`Keeper::Elsewhere`]'s, which the reader answers as an
    /// object not there.
    #[must_use]
    pub fn to(run: PeerGeneration, mut question: T) -> (Self, Taken) {
        let mut taken = Taken::default();
        question.names_ids(&mut |reference| reference.address(run, &mut taken));
        (Self(question), taken)
    }
}

impl<T> Addressed<T> {
    /// The question, for its reader.
    #[must_use]
    pub fn question(self) -> T {
        self.0
    }

    /// The question.
    #[must_use]
    pub const fn as_question(&self) -> &T {
        &self.0
    }

    /// A question of a test's, its ids as a reader gave them.
    #[cfg(any(test, feature = "fixtures"))]
    #[must_use]
    pub const fn fixture(question: T) -> Self {
        Self(question)
    }
}

impl<T: fmt::Debug> fmt::Debug for Addressed<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl<T: Serialize> Serialize for Addressed<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Addressed<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        T::deserialize(deserializer).map(Self)
    }
}

impl<T: NamesIds> NamesIds for Addressed<T> {
    fn names_ids(&mut self, seen: &mut SeenRef<'_>) {
        self.0.names_ids(seen);
    }
}

/// Declares each enum of references twice, as Core holds it and as a
/// message has it, from its one list of variants, with the turn of the
/// message's into Core's and of Core's into a question's.
macro_rules! reference_enums {
    ($(
        $(#[$core_doc:meta])* $core:ident,
        $(#[$reader_doc:meta])* $reader:ident {
            $( $(#[$doc:meta])* $variant:ident($held:ty, $sent:ty), )+
        }
    )+) => {
        $(
            $(#[$core_doc])*
            #[derive(Clone, Debug)]
            pub enum $core {
                $( $(#[$doc])* $variant($held), )+
            }

            $(#[$reader_doc])*
            #[derive(Clone, Debug, Serialize, Deserialize, NamesIds)]
            pub enum $reader {
                $( $(#[$doc])* $variant($sent), )+
            }

            impl $core {
                /// The record of its object.
                #[must_use]
                pub fn object(&self) -> &Object {
                    match self { $( Self::$variant(node) => node.object(), )+ }
                }

                /// Its object's id.
                #[must_use]
                pub fn id(&self) -> Id {
                    self.object().id
                }
            }

            impl $reader {
                /// Its object's id.
                #[must_use]
                pub fn id(&self) -> Id {
                    match self { $( Self::$variant(node) => node.id(), )+ }
                }

                /// Its object's nearest window, when it carries one.
                #[must_use]
                pub fn window(&self) -> Option<NodeWindow> {
                    match self { $( Self::$variant(node) => node.window(), )+ }
                }
            }

            impl KeptRef for $core {
                fn shared<'a>(&'a self, path: &mut Vec<&'static str>) -> &'a Arc<Object> {
                    match self {
                        $( Self::$variant(node) => {
                            path.push(stringify!($variant));
                            node.shared(path)
                        } )+
                    }
                }

                fn restored(path: &[String], object: &RestoredObject) -> Option<Self> {
                    let (variant, rest) = path.split_first()?;
                    $( if variant == stringify!($variant) {
                        return <$held as KeptRef>::restored(rest, object).map(Self::$variant);
                    } )+
                    None
                }
            }

            impl IntoCore for $reader {
                type Core = $core;

                fn into_core(self, by: &mut Holding<'_>) -> $core {
                    match self {
                        $( Self::$variant(node) => $core::$variant(node.into_core(by)), )+
                    }
                }
            }

            impl From<&$core> for $reader {
                fn from(held: &$core) -> Self {
                    match held { $( $core::$variant(node) => Self::$variant(node.into()), )+ }
                }
            }
        )+
    };
}

reference_enums! {
    /// An MSAA node Core holds: plain, or `IAccessible2`, which is a kind of
    /// MSAA node, as NVDA's `IAccessible2` objects are its `IAccessible`
    /// class with an `IAccessible2` (`NVDAObjects/IAccessible/__init__.py`
    /// 1210, 1990, 2000), so that whatever takes an MSAA node takes an
    /// `IAccessible2` one.
    MsaaNodeRef,
    /// A [`MsaaNodeRef`] in a message.
    ReaderMsaaNodeRef {
        /// A plain MSAA object.
        Plain(CoreRef<PlainMsaaNode>, ReaderRef<PlainMsaaNode>),
        /// An `IAccessible2` object.
        Ia2(CoreRef<Ia2Node>, ReaderRef<Ia2Node>),
    }

    /// A node Core holds a reference to, by its API, which the reader that
    /// answered it chose from its object: Core reads the API off the
    /// reference and never asks. A message's node is not one:
    ///
    /// ```compile_fail,E0308
    /// use verbatim_protocol::peer::{NodeRef, ReaderNodeRef};
    ///
    /// fn held(node: ReaderNodeRef) -> NodeRef {
    ///     node
    /// }
    /// ```
    NodeRef,
    /// A [`NodeRef`] in a message, whose variant's tag carries the API. What
    /// Core holds is put in a question by a conversion, never as it is:
    ///
    /// ```compile_fail,E0308
    /// use verbatim_protocol::peer::NodeRef;
    /// use verbatim_protocol::peer::batch::Known;
    ///
    /// fn known(node: NodeRef) -> Known {
    ///     Known::Node(node)
    /// }
    /// ```
    ReaderNodeRef {
        /// A UI Automation element.
        Uia(CoreRef<UiaNode>, ReaderRef<UiaNode>),
        /// An MSAA object.
        Msaa(MsaaNodeRef, ReaderMsaaNodeRef),
        /// NVDA's plain `Window`: a window read by calls to Windows alone.
        Window(CoreRef<PlainWindow>, ReaderRef<PlainWindow>),
    }

    /// A node Core holds with actions and a focus to take: a UI Automation
    /// or MSAA one, never a plain window.
    ActionNodeRef,
    /// An [`ActionNodeRef`] in a message.
    ReaderActionNodeRef {
        /// A UI Automation element.
        Uia(CoreRef<UiaNode>, ReaderRef<UiaNode>),
        /// An MSAA object.
        Msaa(MsaaNodeRef, ReaderMsaaNodeRef),
    }

    /// A node Core holds with a text a step reads: a UI Automation element,
    /// or a plain MSAA object, whose text an edit control's window messages
    /// give, as NVDA's `EditTextInfo` reads it
    /// (`NVDAObjects/window/edit.py` 1037 to 1045). An `IAccessible2` node
    /// is no text subject until the `IAccessible2` text item adds its kind,
    /// so none is written:
    ///
    /// ```compile_fail,E0308
    /// use verbatim_protocol::peer::batch::{Caret, Subject};
    /// use verbatim_protocol::peer::{CoreRef, Ia2Node};
    ///
    /// fn caret(node: &CoreRef<Ia2Node>) -> Caret {
    ///     Caret { subject: Subject::from(node), char_offset: false }
    /// }
    /// ```
    ///
    /// A step only UI Automation answers takes an element alone: a
    /// terminal's colours, read through UI Automation's text, are asked of no
    /// MSAA object, nor of a text's node, which may be one:
    ///
    /// ```compile_fail,E0308
    /// use verbatim_protocol::peer::batch::{ReadColours, StepPlace, Subject};
    /// use verbatim_protocol::peer::{CoreRef, PlainMsaaNode};
    ///
    /// fn colours(edit: &CoreRef<PlainMsaaNode>) -> ReadColours {
    ///     ReadColours { subject: Subject::from(edit), screen: StepPlace(0), top: StepPlace(1) }
    /// }
    /// ```
    ///
    /// ```compile_fail,E0308
    /// use verbatim_protocol::peer::batch::{ReadColours, StepPlace, Subject};
    /// use verbatim_protocol::peer::TextNodeRef;
    ///
    /// fn colours(subject: Subject<TextNodeRef>) -> ReadColours {
    ///     ReadColours { subject, screen: StepPlace(0), top: StepPlace(1) }
    /// }
    /// ```
    ///
    /// Nor is a text with its formatting asked of an MSAA object, whose API
    /// reads none; the same step of an element compiles:
    ///
    /// ```compile_fail,E0308
    /// use std::marker::PhantomData;
    /// use verbatim_model::{FormatSet, TextUnit};
    /// use verbatim_protocol::peer::batch::{Point, Subject};
    /// use verbatim_protocol::peer::step::ReadTextWithFormatting;
    /// use verbatim_protocol::peer::{CoreRef, PlainMsaaNode};
    ///
    /// fn formatted<S>(text: &CoreRef<PlainMsaaNode>) -> ReadTextWithFormatting<S> {
    ///     ReadTextWithFormatting {
    ///         subject: Subject::from(text),
    ///         at: Point::Start,
    ///         unit: TextUnit::Line,
    ///         count: 1,
    ///         formats: FormatSet::NONE,
    ///         char_offset: false,
    ///         set: PhantomData,
    ///     }
    /// }
    /// ```
    ///
    /// ```
    /// use std::marker::PhantomData;
    /// use verbatim_model::{FormatSet, TextUnit};
    /// use verbatim_protocol::peer::batch::{Point, Subject};
    /// use verbatim_protocol::peer::step::ReadTextWithFormatting;
    /// use verbatim_protocol::peer::{CoreRef, UiaNode};
    ///
    /// fn formatted<S>(text: &CoreRef<UiaNode>) -> ReadTextWithFormatting<S> {
    ///     ReadTextWithFormatting {
    ///         subject: Subject::from(text),
    ///         at: Point::Start,
    ///         unit: TextUnit::Line,
    ///         count: 1,
    ///         formats: FormatSet::NONE,
    ///         char_offset: false,
    ///         set: PhantomData,
    ///     }
    /// }
    /// ```
    ///
    /// ```
    /// use verbatim_protocol::peer::batch::{Caret, ReadColours, StepPlace, Subject};
    /// use verbatim_protocol::peer::{CoreRef, PlainMsaaNode, UiaNode};
    ///
    /// fn colours(terminal: &CoreRef<UiaNode>) -> ReadColours {
    ///     ReadColours { subject: Subject::from(terminal), screen: StepPlace(0), top: StepPlace(1) }
    /// }
    ///
    /// fn caret(edit: &CoreRef<PlainMsaaNode>) -> Caret {
    ///     Caret { subject: Subject::from(edit), char_offset: false }
    /// }
    /// ```
    TextNodeRef,
    /// A [`TextNodeRef`] in a message.
    ReaderTextNodeRef {
        /// A UI Automation element.
        Uia(CoreRef<UiaNode>, ReaderRef<UiaNode>),
        /// A plain MSAA object.
        Msaa(CoreRef<PlainMsaaNode>, ReaderRef<PlainMsaaNode>),
    }

    /// A node Core holds with a text whose controls and formatting a step
    /// reads, and each of those controls. UI Automation alone has them today;
    /// another API's joins as a variant, with no change to the references a
    /// recording holds (Claude, 2026-12-25). The step's properties are kept the
    /// same apart, by their lists being the subject's API's alone
    /// (`peer::step::ReadTextWithFormatting`).
    FormattedTextNodeRef,
    /// A [`FormattedTextNodeRef`] in a message.
    ReaderFormattedTextNodeRef {
        /// A UI Automation element.
        Uia(CoreRef<UiaNode>, ReaderRef<UiaNode>),
    }
}

/// Implements each widening of a reference into an enum that takes its
/// kind, once for what Core holds and once for a message's.
macro_rules! widens {
    ($( [$held:ty, $sent:ty] => [$core:ident, $reader:ident]: |$node:ident| $body:expr; )+) => {
        $(
            impl From<$held> for $core {
                fn from($node: $held) -> Self {
                    $body
                }
            }

            impl From<$sent> for $reader {
                fn from($node: $sent) -> Self {
                    $body
                }
            }
        )+
    };
}

widens! {
    [CoreRef<PlainMsaaNode>, ReaderRef<PlainMsaaNode>] => [MsaaNodeRef, ReaderMsaaNodeRef]:
        |node| Self::Plain(node);
    [CoreRef<Ia2Node>, ReaderRef<Ia2Node>] => [MsaaNodeRef, ReaderMsaaNodeRef]:
        |node| Self::Ia2(node);
    [CoreRef<UiaNode>, ReaderRef<UiaNode>] => [NodeRef, ReaderNodeRef]: |node| Self::Uia(node);
    [MsaaNodeRef, ReaderMsaaNodeRef] => [NodeRef, ReaderNodeRef]: |node| Self::Msaa(node);
    [CoreRef<Ia2Node>, ReaderRef<Ia2Node>] => [NodeRef, ReaderNodeRef]:
        |node| Self::Msaa(node.into());
    [CoreRef<PlainWindow>, ReaderRef<PlainWindow>] => [NodeRef, ReaderNodeRef]:
        |node| Self::Window(node);
    [CoreRef<UiaNode>, ReaderRef<UiaNode>] => [ActionNodeRef, ReaderActionNodeRef]:
        |node| Self::Uia(node);
    [MsaaNodeRef, ReaderMsaaNodeRef] => [ActionNodeRef, ReaderActionNodeRef]:
        |node| Self::Msaa(node);
    [ActionNodeRef, ReaderActionNodeRef] => [NodeRef, ReaderNodeRef]: |node| node.widened();
    [CoreRef<UiaNode>, ReaderRef<UiaNode>] => [TextNodeRef, ReaderTextNodeRef]:
        |node| Self::Uia(node);
    [CoreRef<PlainMsaaNode>, ReaderRef<PlainMsaaNode>] => [TextNodeRef, ReaderTextNodeRef]:
        |node| Self::Msaa(node);
    [TextNodeRef, ReaderTextNodeRef] => [NodeRef, ReaderNodeRef]: |node| node.widened();
    [CoreRef<UiaNode>, ReaderRef<UiaNode>] => [FormattedTextNodeRef, ReaderFormattedTextNodeRef]:
        |node| Self::Uia(node);
}

/// Implements what the widening of an action's or a text's node into any
/// node is, whose variants are of two enums.
macro_rules! widened {
    ($($from:ident => $to:ident),+) => {
        $(
            impl $from {
                /// The same node, of any API.
                fn widened(self) -> $to {
                    match self {
                        Self::Uia(node) => $to::Uia(node),
                        Self::Msaa(node) => $to::Msaa(node.into()),
                    }
                }
            }
        )+
    };
}

widened!(
    ActionNodeRef => NodeRef,
    ReaderActionNodeRef => ReaderNodeRef,
    TextNodeRef => NodeRef,
    ReaderTextNodeRef => ReaderNodeRef
);

impl From<FormattedTextNodeRef> for NodeRef {
    fn from(node: FormattedTextNodeRef) -> Self {
        let FormattedTextNodeRef::Uia(node) = node;
        Self::Uia(node)
    }
}

impl From<ReaderFormattedTextNodeRef> for ReaderNodeRef {
    fn from(node: ReaderFormattedTextNodeRef) -> Self {
        let ReaderFormattedTextNodeRef::Uia(node) = node;
        Self::Uia(node)
    }
}
