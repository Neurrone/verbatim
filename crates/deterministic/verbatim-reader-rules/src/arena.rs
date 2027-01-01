//! What a worker keeps: the objects it read, each by the id it gave it.
//! Nothing else of a worker outlives its job, and only its own jobs release
//! them (ADR 0007, "The rewrite", "The processes").

use std::collections::BTreeMap;

use verbatim_log::{self as log, Category};
use verbatim_model::EditSelection;
use verbatim_model::window::RawWindow;
use verbatim_protocol::peer::batch::SelectionEdge;
use verbatim_protocol::peer::{Id, Keeper, ReaderMsaaNodeRef, ReaderNodeRef, ReaderRef};
use verbatim_protocol::peer::{NodeApi, NodeWindow};

use crate::execute::SubtreeWalk;
use crate::platform::{Apis, MsaaObject, UnopenedElement};
use crate::values::Object;
use verbatim_protocol::peer::WorkerId;

/// The window a read found a control in. Only this crate makes one, where it
/// reads: a check of an event ([`crate::event::EventCheck`]) and the outcomes of
/// a batch ([`crate::run::Run::brought`]). A reader's process keeps it beside
/// the object's id, so that it pairs an element with no window nothing was read
/// in ([`Lent::of_kept`]).
///
/// A window alone is not one:
///
/// ```compile_fail,E0423
/// use verbatim_protocol::peer::NodeWindow;
/// use verbatim_reader_rules::arena::ReadIn;
///
/// fn found(window: NodeWindow) -> ReadIn {
///     ReadIn(window)
/// }
/// ```
#[derive(serde::Serialize, Clone, Debug)]
#[serde(transparent)]
pub struct ReadIn(NodeWindow);

impl ReadIn {
    /// `window`, which a read of this crate just found, or a restore reads back.
    pub(crate) const fn found(window: NodeWindow) -> Self {
        Self(window)
    }

    /// `window`, for a test, which reads nothing.
    #[cfg(any(test, feature = "rig"))]
    #[must_use]
    pub const fn of_test(window: NodeWindow) -> Self {
        Self(window)
    }

    /// The window.
    #[must_use]
    pub const fn window(&self) -> &NodeWindow {
        &self.0
    }
}

/// An element its root keeps, as it lends it to a worker. A root opens and
/// drops none: it sends each to a worker to release. Its window is one of
/// two: the one the check that found the element found it in
/// ([`crate::event::CheckedElement`]), or the one a kept node was read in,
/// for an element its follow heard.
///
/// ```
/// use verbatim_reader_rules::arena::{Lent, ReadIn};
/// use verbatim_reader_rules::platform::UnopenedElement;
///
/// fn heard(element: UnopenedElement<String>, followed: &ReadIn) -> Lent<String> {
///     Lent::of_kept(element, followed)
/// }
/// ```
///
/// It is not lent in a window no read found it in:
///
/// ```compile_fail,E0308
/// use verbatim_protocol::peer::NodeWindow;
/// use verbatim_reader_rules::arena::Lent;
/// use verbatim_reader_rules::platform::UnopenedElement;
///
/// fn heard(element: UnopenedElement<String>, any: &NodeWindow) -> Lent<String> {
///     Lent::of_kept(element, any)
/// }
/// ```
///
/// Nor is a read's own pairing made by another crate:
///
/// ```compile_fail,E0624
/// use verbatim_reader_rules::arena::{Lent, ReadIn};
/// use verbatim_reader_rules::platform::UnopenedElement;
///
/// fn heard(element: UnopenedElement<String>, other: ReadIn) -> Lent<String> {
///     Lent::new(element, other)
/// }
/// ```
#[derive(serde::Serialize, Clone, Debug)]
pub struct Lent<E> {
    /// The element.
    pub(crate) element: UnopenedElement<E>,
    /// Its nearest window.
    window: ReadIn,
}

impl<E> Lent<E> {
    /// `element` in `window`, as one read found them.
    pub(crate) const fn new(element: UnopenedElement<E>, window: ReadIn) -> Self {
        Self { element, window }
    }

    /// `element`, heard by the follow of a kept node, in the window `of` that
    /// node was read in.
    #[must_use]
    pub fn of_kept(element: UnopenedElement<E>, of: &ReadIn) -> Self {
        Self::new(element, of.clone())
    }

    /// Its nearest window.
    #[must_use]
    pub const fn window(&self) -> &ReadIn {
        &self.window
    }

    /// Its element, let go of its window.
    #[must_use]
    pub fn into_element(self) -> UnopenedElement<E> {
        self.element
    }
}

/// The elements a batch names that its root lends.
pub type Names<E> = BTreeMap<Id, Lent<E>>;

/// Writes `names` as a list of id and element pairs: an id is no string, so
/// JSON holds the map no other way, and a recorded hand-off of a job with
/// lent elements could not be written.
///
/// # Errors
///
/// What the serializer gives.
pub fn names_as_pairs<E: serde::Serialize, S: serde::Serializer>(
    names: &Names<E>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(names.iter())
}

/// A node, with its nearest window as it was when the node was read. Its
/// object and what tells its window from a later one are written only
/// together, so that each kind of object has its own kind of check.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(bound(
    serialize = "P: crate::saved::SavesObjects",
    deserialize = "P: crate::saved::RestoresObjects"
))]
pub(crate) struct Node<P: Apis> {
    object: Object<P>,
    pub(crate) window: NodeWindow,
    /// What tells the window it was read in from a later one at its handle.
    still: Still,
}

/// What tells a node's window from a later one at its handle, which
/// Windows gives a destroyed window's handle to.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) enum Still {
    /// An MSAA object's: its window's class, with the window's process and
    /// thread.
    Class(RawWindow),
    /// A UI Automation element's: nothing, since a call on an element whose
    /// window is gone fails of itself.
    Element,
}

impl<P: Apis> Node<P> {
    /// `object`, read in `window`, whose real class is `class`: what tells the
    /// window from a later one follows from the kind of object.
    pub(crate) fn read(object: Object<P>, window: NodeWindow, class: RawWindow) -> Self {
        let still = match object {
            Object::Msaa(_) => Still::Class(class),
            Object::Uia(_) => Still::Element,
        };
        Self {
            object,
            window,
            still,
        }
    }

    /// An element its root lends, in its nearest window.
    pub(crate) const fn lent(element: P::Element, window: NodeWindow) -> Self {
        Self {
            object: Object::Uia(element),
            window,
            still: Still::Element,
        }
    }

    /// Its object.
    pub(crate) const fn object(&self) -> &Object<P> {
        &self.object
    }

    /// What tells its window from a later one at its handle.
    pub(crate) const fn still(&self) -> &Still {
        &self.still
    }

    /// Its object and window, the node done with.
    pub(crate) fn into_object(self) -> (Object<P>, NodeWindow) {
        (self.object, self.window)
    }

    /// Replaces a UI Automation element by `refresh`'s read of it; an MSAA
    /// object is kept.
    pub(crate) fn refresh<E>(
        &mut self,
        refresh: impl FnOnce(&P::Element) -> Result<P::Element, E>,
    ) -> Result<(), E> {
        if let Object::Uia(element) = &self.object {
            self.object = Object::Uia(refresh(element)?);
        }
        Ok(())
    }
}

/// A window's own MSAA object, named by its window and not fetched: what
/// a window subject read through MSAA is until a step needs the object, so
/// that a read of the window's facts fetches no object, as NVDA's
/// `isUIAWindow` probes the handle alone.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct WindowNode {
    pub(crate) window: NodeWindow,
    /// Its real class, part of what tells its window from a later one at its
    /// handle.
    pub(crate) class: RawWindow,
}

impl WindowNode {
    /// It with `object`, its own, fetched.
    pub(crate) fn fetched<P: Apis>(&self, object: MsaaObject<P>) -> Node<P> {
        Node::read(
            Object::Msaa(object),
            self.window.clone(),
            self.class.clone(),
        )
    }
}

/// What a worker keeps.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(bound(
    serialize = "P: crate::saved::SavesObjects",
    deserialize = "P: crate::saved::RestoresObjects"
))]
pub(crate) enum Held<P: Apis> {
    /// An object a step may stand on.
    Object(HeldObject<P>),
    /// The start of a text that was read.
    Point { at: P::Range, text: String },
    /// A selection: its range, which the application moves with the text it
    /// holds, as NVDA's `_lastSelectionPos` is, and its two ends, each a
    /// collapsed range made as the caret was read, so that a later read
    /// compares a point with one by no call of the application's. The ends
    /// do not follow an edit as the range does: once "x" is typed over a
    /// selected "hello " in Notepad or in a XAML text box, the range holds
    /// "x" and both points lie before it (a WPF text box moves the end's
    /// point past the "x"), so what a selection was is read from the range.
    Selection {
        range: P::Range,
        start: P::Range,
        end: P::Range,
    },
    /// The start of an edit control's text that was read: its UTF-16
    /// offset, and the text read from it, as NVDA's offsets name a place
    /// (`textInfos/offsets.py` 919 to 920).
    EditPoint { at: u32, text: String },
    /// An edit control's selection, as `EM_GETSEL` gave it.
    EditSelection(EditSelection),
    /// A paused walk of a subtree.
    Walk(Box<SubtreeWalk<P>>),
}

/// An object a worker keeps.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(bound(
    serialize = "P: crate::saved::SavesObjects",
    deserialize = "P: crate::saved::RestoresObjects"
))]
pub(crate) enum HeldObject<P: Apis> {
    Node(Node<P>),
    /// A window's own MSAA object, not fetched.
    Window(WindowNode),
    /// A window as NVDA's plain `Window`, which holds no object, so no step
    /// calls an application through it.
    Plain(NodeWindow),
}

/// Why an id names nothing of the kind asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NotHeld {
    /// It was released, or never kept: a fact about the run, since Core
    /// may name an object its worker has let go.
    Released,
    /// It names something of another kind, which only a defect of Core's
    /// or the reader's can ask; logged as a defect where found.
    WrongKind,
}

// Derived, these would ask a platform to be cloned.
impl<P: Apis> Clone for Node<P> {
    fn clone(&self) -> Self {
        Self {
            object: self.object.clone(),
            window: self.window.clone(),
            still: self.still.clone(),
        }
    }
}

impl<P: Apis> Clone for HeldObject<P> {
    fn clone(&self) -> Self {
        match self {
            Self::Node(node) => Self::Node(node.clone()),
            Self::Window(window) => Self::Window(window.clone()),
            Self::Plain(window) => Self::Plain(window.clone()),
        }
    }
}

/// A worker's objects.
#[derive(Debug)]
pub(crate) struct Arena<P: Apis> {
    worker: WorkerId,
    /// The worker's thread's proof that it may block, which opens what it
    /// is lent.
    may_block: P::MayBlock,
    held: BTreeMap<Id, Held<P>>,
    next: u64,
}

/// An arena's saved form: its worker, what it keeps by id, each object as
/// its recording id, and the next id it gives.
#[derive(serde::Serialize)]
#[serde(bound(serialize = "P: crate::saved::SavesObjects"))]
pub(crate) struct Form<'a, P: Apis> {
    worker: WorkerId,
    held: Vec<(&'a Id, &'a Held<P>)>,
    next: u64,
}

/// The same, read back.
#[derive(serde::Deserialize)]
#[serde(bound(deserialize = "P: crate::saved::RestoresObjects"))]
pub(crate) struct Read<P: Apis> {
    worker: WorkerId,
    #[serde(with = "crate::saved::pairs")]
    held: BTreeMap<Id, Held<P>>,
    next: u64,
}

impl<P: crate::saved::SavesObjects> Arena<P> {
    /// Its saved form.
    pub(crate) fn form(&self) -> Form<'_, P> {
        Form {
            worker: self.worker,
            held: self.held.iter().collect(),
            next: self.next,
        }
    }
}

impl<P: crate::saved::RestoresObjects> Arena<P> {
    /// The arena of worker `worker` read back, on a thread whose proof that
    /// it may block is `may_block`.
    pub(crate) fn restore<E: serde::de::Error>(
        worker: WorkerId,
        may_block: P::MayBlock,
        read: Read<P>,
    ) -> Result<Self, E> {
        if read.worker != worker {
            return Err(E::custom(format!(
                "the part of worker {} restored as worker {}",
                read.worker.get(),
                worker.get()
            )));
        }
        Ok(Self {
            worker,
            may_block,
            held: read.held,
            next: read.next,
        })
    }
}

impl<P: Apis> Arena<P> {
    /// A worker's arena, with nothing in it.
    #[must_use]
    pub const fn new(worker: WorkerId, may_block: P::MayBlock) -> Self {
        Self {
            worker,
            may_block,
            held: BTreeMap::new(),
            next: 0,
        }
    }

    /// Keeps an object, under an id that it alone ever has.
    pub(crate) fn keep(&mut self, held: Held<P>) -> Id {
        let id = Id::mint(Keeper::Worker(self.worker), self.next);
        // Each id is unique: a u64 counted once per object kept never wraps
        // in practice.
        self.next = self.next.wrapping_add(1);
        self.held.insert(id, held);
        id
    }

    /// Its worker's thread's proof that it may block.
    pub(crate) const fn may_block(&self) -> &P::MayBlock {
        &self.may_block
    }

    /// The object an id names: one it keeps, or one of `names`.
    pub(crate) fn object(
        &self,
        id: Id,
        names: &Names<P::Element>,
    ) -> Result<HeldObject<P>, NotHeld> {
        match self.held.get(&id) {
            Some(Held::Object(object)) => Ok(object.clone()),
            Some(
                Held::Point { .. }
                | Held::Selection { .. }
                | Held::EditPoint { .. }
                | Held::EditSelection(_)
                | Held::Walk(_),
            ) => Err(wrong_kind(id, "an object")),
            None => {
                let lent = names.get(&id).ok_or(NotHeld::Released)?;
                let element = lent.element.clone().open(&self.may_block);
                Ok(HeldObject::Node(Node::lent(
                    element,
                    lent.window().window().clone(),
                )))
            }
        }
    }

    /// The object `node` names, of the API its reference names: a reference
    /// of another kind is [`NotHeld::WrongKind`], which only a defect asks.
    pub(crate) fn node(
        &self,
        node: &ReaderNodeRef,
        names: &Names<P::Element>,
    ) -> Result<HeldObject<P>, NotHeld> {
        let held = self.object(node.id(), names)?;
        if same_api(&reference(&held)(node.id(), None), node) {
            Ok(held)
        } else {
            Err(wrong_kind(node.id(), "a node of its reference's API"))
        }
    }

    /// An end of the selection an id names.
    pub(crate) fn selection(&self, id: Id, edge: SelectionEdge) -> Result<P::Range, NotHeld> {
        match self.held.get(&id) {
            Some(Held::Selection { start, end, .. }) => Ok(match edge {
                SelectionEdge::Start => start.clone(),
                SelectionEdge::End => end.clone(),
            }),
            Some(
                Held::Object(_)
                | Held::Point { .. }
                | Held::EditPoint { .. }
                | Held::EditSelection(_)
                | Held::Walk(_),
            ) => Err(wrong_kind(id, "a selection")),
            None => Err(NotHeld::Released),
        }
    }

    /// The range of the selection an id names.
    pub(crate) fn selection_range(&self, id: Id) -> Result<P::Range, NotHeld> {
        match self.held.get(&id) {
            Some(Held::Selection { range, .. }) => Ok(range.clone()),
            Some(
                Held::Object(_)
                | Held::Point { .. }
                | Held::EditPoint { .. }
                | Held::EditSelection(_)
                | Held::Walk(_),
            ) => Err(wrong_kind(id, "a selection")),
            None => Err(NotHeld::Released),
        }
    }

    /// The edit control's selection an id names.
    pub(crate) fn edit_selection(&self, id: Id) -> Result<EditSelection, NotHeld> {
        match self.held.get(&id) {
            Some(Held::EditSelection(selection)) => Ok(*selection),
            Some(
                Held::Object(_)
                | Held::Point { .. }
                | Held::Selection { .. }
                | Held::EditPoint { .. }
                | Held::Walk(_),
            ) => Err(wrong_kind(id, "an edit control's selection")),
            None => Err(NotHeld::Released),
        }
    }

    /// The edit control's point an id names, with the text read from it.
    pub(crate) fn edit_point(&self, id: Id) -> Result<(u32, &str), NotHeld> {
        match self.held.get(&id) {
            Some(Held::EditPoint { at, text }) => Ok((*at, text)),
            Some(
                Held::Object(_)
                | Held::Point { .. }
                | Held::Selection { .. }
                | Held::EditSelection(_)
                | Held::Walk(_),
            ) => Err(wrong_kind(id, "an edit control's point")),
            None => Err(NotHeld::Released),
        }
    }

    /// The text point an id names, with the text read from it.
    pub(crate) fn point(&self, id: Id) -> Result<(P::Range, String), NotHeld> {
        match self.held.get(&id) {
            Some(Held::Point { at, text }) => Ok((at.clone(), text.clone())),
            Some(
                Held::Object(_)
                | Held::Selection { .. }
                | Held::EditPoint { .. }
                | Held::EditSelection(_)
                | Held::Walk(_),
            ) => Err(wrong_kind(id, "a text point")),
            None => Err(NotHeld::Released),
        }
    }

    /// Takes the paused walk an id names, which names nothing from then on.
    pub(crate) fn take_walk(&mut self, id: Id) -> Result<Box<SubtreeWalk<P>>, NotHeld> {
        match self.held.remove(&id) {
            Some(Held::Walk(walk)) => Ok(walk),
            Some(
                held @ (Held::Object(_)
                | Held::Point { .. }
                | Held::Selection { .. }
                | Held::EditPoint { .. }
                | Held::EditSelection(_)),
            ) => {
                self.held.insert(id, held);
                Err(wrong_kind(id, "a paused walk"))
            }
            None => Err(NotHeld::Released),
        }
    }

    /// Releases the objects `ids` name.
    pub fn release(&mut self, ids: &[Id]) {
        for id in ids {
            self.held.remove(id);
        }
    }

    /// The id of each object it keeps, which the leak check of a replay asks.
    #[cfg(feature = "replay")]
    pub(crate) fn ids(&self) -> impl Iterator<Item = Id> {
        self.held.keys().copied()
    }

    /// How many objects it keeps.
    #[must_use]
    pub fn len(&self) -> usize {
        self.held.len()
    }
}

/// How the reference Core is sent for `held` is made, from its id and
/// window: its variant is the object's API, so Core reads the API off the
/// reference and never asks. A window's own MSAA object, not fetched, is a
/// plain MSAA node: whether it is `IAccessible2` is asked only as it is
/// fetched.
pub(crate) fn reference<P: Apis>(
    held: &HeldObject<P>,
) -> fn(Id, Option<NodeWindow>) -> ReaderNodeRef {
    match held {
        HeldObject::Node(node) => match node.object() {
            Object::Uia(_) => |id, window| ReaderNodeRef::Uia(ReaderRef::sent(id, window)),
            Object::Msaa(object) if object.is_ia2() => |id, window| {
                ReaderNodeRef::Msaa(ReaderMsaaNodeRef::Ia2(ReaderRef::sent(id, window)))
            },
            Object::Msaa(_) => plain_msaa,
        },
        HeldObject::Window(_) => plain_msaa,
        HeldObject::Plain(_) => |id, window| ReaderNodeRef::Window(ReaderRef::sent(id, window)),
    }
}

/// The API that reads `node`, as its reference names it ([`reference`]).
pub(crate) fn api<P: Apis>(node: &Node<P>) -> NodeApi {
    match node.object() {
        Object::Uia(_) => NodeApi::Uia,
        Object::Msaa(object) if object.is_ia2() => NodeApi::Ia2,
        Object::Msaa(_) => NodeApi::Msaa,
    }
}

/// A plain MSAA node's reference.
fn plain_msaa(id: Id, window: Option<NodeWindow>) -> ReaderNodeRef {
    ReaderNodeRef::Msaa(ReaderMsaaNodeRef::Plain(ReaderRef::sent(id, window)))
}

/// Whether two references name nodes of one API.
const fn same_api(one: &ReaderNodeRef, other: &ReaderNodeRef) -> bool {
    matches!(
        (one, other),
        (ReaderNodeRef::Uia(_), ReaderNodeRef::Uia(_))
            | (
                ReaderNodeRef::Msaa(ReaderMsaaNodeRef::Plain(_)),
                ReaderNodeRef::Msaa(ReaderMsaaNodeRef::Plain(_))
            )
            | (
                ReaderNodeRef::Msaa(ReaderMsaaNodeRef::Ia2(_)),
                ReaderNodeRef::Msaa(ReaderMsaaNodeRef::Ia2(_))
            )
            | (ReaderNodeRef::Window(_), ReaderNodeRef::Window(_))
    )
}

/// Logs an id named as a kind it does not hold, a defect of Core's or the
/// reader's.
fn wrong_kind(id: Id, wanted: &'static str) -> NotHeld {
    log::defect!(
        Category::Uia,
        ?id,
        wanted,
        "a step named a held id as a kind it does not hold"
    );
    NotHeld::WrongKind
}
