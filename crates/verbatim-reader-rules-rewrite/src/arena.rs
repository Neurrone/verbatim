//! What a worker keeps: the objects it read, each behind a key. Nothing
//! else of a worker outlives its job, and only its own jobs release them
//! (`docs/design/rewrite/design.md`, "Reader reducers and workers").

use std::collections::BTreeMap;

use verbatim_model::peer::{IdKind, IdPlace};
use verbatim_model::property::RuntimeId;
use verbatim_model::request::{MsaaIds, NodeWindow};

use crate::crew::WorkerId;
use crate::platform::{Platform, Transit};
use crate::values::Object;

/// A worker's name for an object it keeps, never used twice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key(WorkerId, u64);

impl Key {
    /// The worker that keeps it.
    #[must_use]
    pub const fn worker(self) -> WorkerId {
        self.0
    }
}

/// What tells an object from others, when anything does.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Identity {
    /// A UI Automation element's runtime id.
    Uia(Vec<i32>),
    /// An MSAA object's ids: window, object and child.
    Msaa(u64, i32, i32),
}

impl From<RuntimeId> for Identity {
    fn from(id: RuntimeId) -> Self {
        Self::Uia(id.0)
    }
}

impl From<MsaaIds> for Identity {
    fn from(ids: MsaaIds) -> Self {
        Self::Msaa(ids.window.0, ids.object, ids.child)
    }
}

/// An object a batch answers, before its root gives it an id.
#[derive(Clone, Debug, PartialEq)]
pub struct Made {
    /// What the worker keeps it behind.
    pub key: Key,
    /// What kind of id it takes.
    pub kind: IdKind,
    /// Its nearest window.
    pub window: Option<NodeWindow>,
    /// What tells it from others.
    pub identity: Option<Identity>,
}

/// An element its root keeps, as it lends it to a worker. A root opens and
/// drops none: it sends each to a worker to release.
#[derive(Clone, Debug)]
pub struct Lent<E> {
    /// The element.
    pub element: Transit<E>,
    /// Its nearest window.
    pub window: NodeWindow,
}

/// What an id names to a worker.
#[derive(Clone, Debug)]
pub enum Named<E> {
    /// An object it keeps.
    Kept(Key),
    /// An element its root keeps.
    Lent(Lent<E>),
}

/// The ids a batch names, by their places in it. A place it lacks names an
/// object no longer kept.
pub type Names<E> = BTreeMap<IdPlace, Named<E>>;

/// A node, with its nearest window as it was when the node was read.
#[derive(Debug)]
pub(crate) struct Node<P: Platform> {
    pub(crate) object: Object<P>,
    pub(crate) window: NodeWindow,
    /// Its class, part of what tells an MSAA object's window from a later
    /// one at its handle.
    pub(crate) class: String,
}

/// What a key names.
#[derive(Debug)]
pub(crate) enum Held<P: Platform> {
    Node(Node<P>),
    /// The start of a text that was read.
    Point {
        at: P::Range,
        text: String,
    },
    /// A selection.
    Selection(P::Range),
}

// Derived, these would ask a platform to be cloned.
impl<P: Platform> Clone for Node<P> {
    fn clone(&self) -> Self {
        Self {
            object: self.object.clone(),
            window: self.window,
            class: self.class.clone(),
        }
    }
}

impl<P: Platform> Clone for Held<P> {
    fn clone(&self) -> Self {
        match self {
            Self::Node(node) => Self::Node(node.clone()),
            Self::Point { at, text } => Self::Point {
                at: at.clone(),
                text: text.clone(),
            },
            Self::Selection(range) => Self::Selection(range.clone()),
        }
    }
}

/// A worker's objects.
#[derive(Debug)]
pub struct Arena<P: Platform> {
    worker: WorkerId,
    held: BTreeMap<Key, Held<P>>,
    next: u64,
}

impl<P: Platform> Arena<P> {
    /// A worker's arena, with nothing in it.
    #[must_use]
    pub const fn new(worker: WorkerId) -> Self {
        Self {
            worker,
            held: BTreeMap::new(),
            next: 0,
        }
    }

    pub(crate) fn keep(&mut self, held: Held<P>) -> Key {
        let key = Key(self.worker, self.next);
        self.next += 1;
        self.held.insert(key, held);
        key
    }

    pub(crate) fn get(&self, key: Key) -> Option<&Held<P>> {
        self.held.get(&key)
    }

    /// What an id names.
    pub(crate) fn named(&self, name: &Named<P::Element>) -> Option<Held<P>> {
        match name {
            Named::Kept(key) => self.get(*key).cloned(),
            Named::Lent(lent) => Some(Held::Node(Node {
                object: Object::Uia(lent.element.clone().arrive()),
                window: lent.window,
                class: String::new(),
            })),
        }
    }

    /// Releases the objects behind `keys`.
    pub fn release(&mut self, keys: &[Key]) {
        for key in keys {
            self.held.remove(key);
        }
    }

    /// How many objects it keeps.
    #[must_use]
    pub fn len(&self) -> usize {
        self.held.len()
    }

    /// Whether it keeps none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }
}
