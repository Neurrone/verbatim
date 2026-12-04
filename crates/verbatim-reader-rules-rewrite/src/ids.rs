//! The objects Core holds ids of: what each is behind, and when it is
//! released (`docs/design/rewrite/design.md`, "Release by held views").

use std::collections::BTreeMap;

use verbatim_model::peer::batch::Batch;
use verbatim_model::peer::{HeldView, Id, IdKind, Minted, Position};
use verbatim_model::property::RuntimeId;
use verbatim_model::request::NodeWindow;

use crate::arena::{Key, Lent, Made, Named};
use crate::crew::{Slot, WorkerId};
use crate::platform::Transit;
use crate::worker::Job;

/// Where an id's object is.
#[derive(Debug)]
enum Backing<E> {
    /// With the slot's worker.
    Kept(Slot, Key),
    /// With the root, which lends it, and the slot releases it.
    Lent(Slot, Transit<E>),
    /// Gone, with its window or with the worker that had it.
    Lost,
}

#[derive(Debug)]
struct Object<E> {
    backing: Backing<E>,
    window: Option<NodeWindow>,
    runtime_id: Option<RuntimeId>,
    /// The last message that brought it.
    sent: Option<Position>,
    /// How many unsent messages and follows name it.
    pins: u32,
}

impl<E> Object<E> {
    const fn new(
        backing: Backing<E>,
        window: Option<NodeWindow>,
        runtime_id: Option<RuntimeId>,
    ) -> Self {
        Self {
            backing,
            window,
            runtime_id,
            sent: None,
            pins: 0,
        }
    }

    /// Takes its object away, as the job that releases it.
    fn lose(&mut self) -> Option<(Slot, Job<E>)> {
        match std::mem::replace(&mut self.backing, Backing::Lost) {
            Backing::Kept(slot, key) => Some((slot, Job::Release(vec![key], Vec::new()))),
            Backing::Lent(slot, element) => Some((slot, Job::Release(Vec::new(), vec![element]))),
            Backing::Lost => None,
        }
    }
}

impl<E: Clone> Object<E> {
    /// Its element with its window, which one the root keeps always has.
    fn lent(&self, element: &Transit<E>) -> Option<Lent<E>> {
        let element = element.clone();
        self.window.map(|window| Lent { element, window })
    }
}

/// The objects Core holds ids of.
#[derive(Debug)]
pub struct Ids<E> {
    objects: BTreeMap<Id, Object<E>>,
    next: u64,
    /// The releases to be given.
    released: Vec<(Slot, Job<E>)>,
}

impl<E> Default for Ids<E> {
    fn default() -> Self {
        Self {
            objects: BTreeMap::new(),
            next: 1,
            released: Vec::new(),
        }
    }
}

impl<E: Clone> Ids<E> {
    fn mint(&mut self, kind: IdKind, object: Object<E>) -> Minted {
        let id = Id::mint(kind, self.next);
        self.next += 1;
        let window = object.window;
        self.objects.insert(id, object);
        Minted { id, window }
    }

    /// The id of an object a worker made, lost unless `worker`, the slot's
    /// own, made it. A node known already keeps its id, and is read from its
    /// newer object.
    pub(crate) fn bring(&mut self, slot: Slot, worker: Option<WorkerId>, made: Made) -> Minted {
        if worker != Some(made.key.worker()) {
            let object = Object::new(Backing::Lost, made.window, made.runtime_id);
            return self.mint(made.kind, object);
        }
        let backing = Backing::Kept(slot, made.key);
        // PERF(port): a search of every object for each one made.
        let known = self.objects.iter_mut().find(|(id, object)| {
            let nodes = id.kind() == IdKind::Node && made.kind == IdKind::Node;
            let same = made.runtime_id.is_some() && object.runtime_id == made.runtime_id;
            nodes && same && !matches!(object.backing, Backing::Lost)
        });
        if let Some((id, object)) = known {
            self.released.extend(object.lose());
            object.backing = backing;
            object.window = made.window;
            return Minted {
                id: *id,
                window: made.window,
            };
        }
        self.mint(
            made.kind,
            Object::new(backing, made.window, made.runtime_id),
        )
    }

    /// A token for an element its root keeps, which `slot` releases.
    pub fn keep(&mut self, slot: Slot, element: Lent<E>, runtime_id: RuntimeId) -> Minted {
        let window = Some(element.window);
        let backing = Backing::Lent(slot, element.element);
        let object = Object::new(backing, window, Some(runtime_id));
        self.mint(IdKind::Token, object)
    }

    /// The elements kept for tells that have this runtime id.
    #[must_use]
    pub fn kept(&self, runtime_id: &RuntimeId) -> Vec<(Id, Lent<E>)> {
        let objects = self.objects.iter();
        let kept = objects.filter_map(|(id, object)| match &object.backing {
            Backing::Lent(_, element) if object.runtime_id.as_ref() == Some(runtime_id) => {
                Some((*id, object.lent(element)?))
            }
            _ => None,
        });
        kept.collect()
    }

    /// An id as a message brings it, `None` for one released.
    #[must_use]
    pub fn minted(&self, id: Id) -> Option<Minted> {
        let window = self.objects.get(&id)?.window;
        Some(Minted { id, window })
    }

    /// The slot that has what a batch names, `None` when all of it is gone.
    #[must_use]
    pub fn slot(&self, batch: &Batch) -> Option<Slot> {
        let mut named = batch.ids().iter();
        named.find_map(|(_, id)| match self.objects.get(id)?.backing {
            Backing::Kept(slot, _) | Backing::Lent(slot, _) => Some(slot),
            Backing::Lost => None,
        })
    }

    /// What an id names to a worker.
    pub(crate) fn name(&self, id: Id) -> Option<Named<E>> {
        let object = self.objects.get(&id)?;
        match &object.backing {
            Backing::Kept(_, key) => Some(Named::Kept(*key)),
            Backing::Lent(_, element) => object.lent(element).map(Named::Lent),
            Backing::Lost => None,
        }
    }

    /// Every id kept, with whether its object is lost.
    pub(crate) fn all(&self) -> impl Iterator<Item = (Id, bool)> {
        let objects = self.objects.iter();
        objects.map(|(id, object)| (*id, matches!(object.backing, Backing::Lost)))
    }

    /// Keeps an object while a message waits to bring it, or a follow
    /// follows it.
    pub fn pin(&mut self, id: Id) {
        if let Some(object) = self.objects.get_mut(&id) {
            object.pins += 1;
        }
    }

    /// Ends one [`Self::pin`]. An object Core never heard of goes with its
    /// last.
    pub fn unpin(&mut self, id: Id) {
        if let Some(object) = self.objects.get_mut(&id) {
            object.pins = object.pins.saturating_sub(1);
            if object.pins == 0 && object.sent.is_none() {
                self.released.extend(object.lose());
                self.objects.remove(&id);
            }
        }
    }

    /// Notes the message that brought a pinned id.
    pub(crate) fn sent(&mut self, id: Id, at: Position) {
        if let Some(object) = self.objects.get_mut(&id) {
            object.sent = Some(at);
        }
        self.unpin(id);
    }

    /// Releases what Core holds no more.
    pub(crate) fn view(&mut self, view: &HeldView) {
        let released = &mut self.released;
        self.objects.retain(|id, object| {
            let keeps = object.pins > 0 || object.sent.is_none_or(|sent| view.keeps(*id, sent));
            if !keeps {
                released.extend(object.lose());
            }
            keeps
        });
    }

    /// Marks an abandoned worker's objects lost. They end with it.
    pub(crate) fn lose_worker(&mut self, worker: WorkerId) {
        for object in self.objects.values_mut() {
            if matches!(&object.backing, Backing::Kept(_, key) if key.worker() == worker) {
                object.backing = Backing::Lost;
            }
        }
    }

    /// Marks lost, and releases, the objects whose slot or window `gone`
    /// names.
    pub fn lose(&mut self, gone: impl Fn(Slot, Option<&NodeWindow>) -> bool) {
        for object in self.objects.values_mut() {
            if let Backing::Kept(slot, _) | Backing::Lent(slot, _) = object.backing
                && gone(slot, object.window.as_ref())
            {
                self.released.extend(object.lose());
            }
        }
    }

    pub(crate) fn take_released(&mut self) -> Vec<(Slot, Job<E>)> {
        std::mem::take(&mut self.released)
    }
}
