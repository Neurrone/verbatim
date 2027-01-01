//! The objects Core holds references to: what each is behind, and when it is
//! released (ADR 0007, "The rewrite", "Where state lives").

use std::collections::BTreeMap;

use verbatim_model::objects::ElementKey;
use verbatim_protocol::peer::NodeWindow;
use verbatim_protocol::peer::{HeldView, Id, Keeper, Position, ReaderRef, Token};

use crate::crew::{Slot, WorkerId};
use verbatim_reading::arena::{Lent, Names, ReadIn};
use verbatim_reading::platform::UnopenedElement;

/// An element to keep with the root, not yet told: its id is minted, and
/// it is recorded among the ids Core may hold only as the message that
/// tells it is sent ([`crate::reader::Reader::send_kept`]). Dropped
/// untold, its element is an [`UnopenedElement`] dropped on its way, which strays
/// to its platform: a defect, reported there, with the element released on
/// a thread that may block and its id never held.
#[derive(Debug)]
#[must_use = "a kept element is told Core in this step"]
pub struct Kept<E> {
    id: Id,
    slot: Slot,
    lent: Lent<E>,
    asked_as: Option<ElementKey>,
}

/// An object let go, which its slot's worker releases.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(bound(
    serialize = "E: serde::Serialize",
    deserialize = "E: verbatim_reading::saved::Element"
))]
pub(crate) enum Released<E> {
    /// One the worker keeps, by its id.
    Kept(Id),
    /// An element the root lent.
    Lent(#[serde(with = "verbatim_reading::saved::unopened")] UnopenedElement<E>),
}

/// Where an id's object is, with its nearest window: one that a root lends
/// always has one.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(bound(
    serialize = "E: serde::Serialize",
    deserialize = "E: verbatim_reading::saved::Element"
))]
enum Backing<E> {
    /// With the slot's worker.
    Kept(
        Slot,
        #[serde(with = "verbatim_reading::saved::read_in")] Option<ReadIn>,
    ),
    /// With the root, which lends it, and the slot releases it. The runtime
    /// id is its event's, by which a later focus event's repeat test asks
    /// it; `None` for one no repeat test asks ([`Ids::keep`]).
    Lent(
        Slot,
        #[serde(with = "verbatim_reading::saved::lent")] Lent<E>,
        Option<ElementKey>,
    ),
    /// Gone, with its window or with the worker that had it.
    Lost(#[serde(with = "verbatim_reading::saved::read_in")] Option<ReadIn>),
}

impl<E> Backing<E> {
    /// Its nearest window.
    fn window(&self) -> Option<&NodeWindow> {
        self.read_in().map(ReadIn::window)
    }

    /// The window it was read in.
    const fn read_in(&self) -> Option<&ReadIn> {
        match self {
            Self::Kept(_, window) | Self::Lost(window) => window.as_ref(),
            Self::Lent(_, lent, _) => Some(lent.window()),
        }
    }

    /// The slot that has it, `None` once it is lost.
    const fn slot(&self) -> Option<Slot> {
        match self {
            Self::Kept(slot, _) | Self::Lent(slot, ..) => Some(*slot),
            Self::Lost(_) => None,
        }
    }
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(bound(
    serialize = "E: serde::Serialize",
    deserialize = "E: verbatim_reading::saved::Element"
))]
struct Object<E> {
    backing: Backing<E>,
    /// The last message that brought it.
    sent: Option<Position>,
    /// How many unsent messages name it.
    pins: u32,
}

impl<E> Object<E> {
    const fn new(backing: Backing<E>) -> Self {
        Self {
            backing,
            sent: None,
            pins: 0,
        }
    }

    /// Takes its object, `id`, away, as the job that releases it.
    fn lose(&mut self, id: Id) -> Option<(Slot, Released<E>)> {
        let window = self.backing.read_in().cloned();
        match std::mem::replace(&mut self.backing, Backing::Lost(window)) {
            Backing::Kept(slot, _) => Some((slot, Released::Kept(id))),
            Backing::Lent(slot, lent, _) => Some((slot, Released::Lent(lent.into_element()))),
            Backing::Lost(_) => None,
        }
    }
}

impl<E: Clone> Object<E> {
    /// It as its root lends it, `None` for one no root keeps.
    fn lent(&self) -> Option<Lent<E>> {
        match &self.backing {
            Backing::Lent(_, lent, _) => Some(lent.clone()),
            Backing::Kept(..) | Backing::Lost(_) => None,
        }
    }
}

/// The objects Core holds references to.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(bound(
    serialize = "E: serde::Serialize",
    deserialize = "E: verbatim_reading::saved::Element"
))]
pub struct Ids<E> {
    #[serde(with = "verbatim_reading::saved::pairs")]
    objects: BTreeMap<Id, Object<E>>,
    /// How many elements the root has kept.
    kept: u64,
    /// The releases to be given, saved as nothing: a quiet turn gave
    /// them.
    #[serde(with = "crate::quiet::untaken")]
    released: Vec<(Slot, Released<E>)>,
}

impl<E> Default for Ids<E> {
    fn default() -> Self {
        Self {
            objects: BTreeMap::new(),
            kept: 0,
            released: Vec::new(),
        }
    }
}

impl<E: Clone> Ids<E> {
    /// Takes a worker's object that an answer names, at `slot`; lost unless
    /// `worker`, the slot's own, keeps it.
    pub(crate) fn bring(
        &mut self,
        (slot, worker): (Slot, Option<WorkerId>),
        (id, window): (Id, Option<ReadIn>),
    ) {
        let kept = worker.is_some_and(|worker| id.keeper() == Keeper::Worker(worker));
        let backing = if kept {
            Backing::Kept(slot, window)
        } else {
            Backing::Lost(window)
        };
        self.objects.insert(id, Object::new(backing));
    }

    /// Keeps an event's element with the root, for `slot` to release, once
    /// it is known to be told: the message that tells it is sent in this
    /// step ([`crate::reader::Reader::send_kept`]), which records it, so
    /// that none is kept for a message not sent. A later focus event with the
    /// runtime id `asked_as` asks it for its repeat test ([`Self::kept`]);
    /// `None` for an element that can be no last queued focus, which none
    /// asks.
    pub fn keep(&mut self, slot: Slot, lent: Lent<E>, asked_as: Option<ElementKey>) -> Kept<E> {
        let id = Id::mint(Keeper::Root, self.kept);
        // Each id is unique: a u64 counted once per element kept never
        // wraps in practice.
        self.kept = self.kept.wrapping_add(1);
        Kept {
            id,
            slot,
            lent,
            asked_as,
        }
    }

    /// Records `kept` among the ids Core may hold, as the message that
    /// tells it is sent, and gives the reference that message carries.
    pub(crate) fn hold(&mut self, kept: Kept<E>) -> ReaderRef<Token> {
        let Kept {
            id,
            slot,
            lent,
            asked_as,
        } = kept;
        let window = Some(lent.window().window().clone());
        let backing = Backing::Lent(slot, lent, asked_as);
        self.objects.insert(id, Object::new(backing));
        ReaderRef::sent(id, window)
    }

    /// The elements a repeat test of a focus event with this runtime id
    /// asks.
    pub(crate) fn kept(&self, runtime_id: &ElementKey) -> Names<E> {
        let objects = self.objects.iter();
        let kept = objects.filter_map(|(id, object)| match &object.backing {
            Backing::Lent(_, lent, of) if of.as_ref() == Some(runtime_id) => {
                Some((*id, lent.clone()))
            }
            Backing::Kept(..) | Backing::Lent(..) | Backing::Lost(_) => None,
        });
        kept.collect()
    }

    /// A reference to an object, `None` for one released.
    #[must_use]
    pub fn reference<T>(&self, id: Id) -> Option<ReaderRef<T>> {
        let object = self.objects.get(&id)?;
        Some(ReaderRef::sent(id, object.backing.window().cloned()))
    }

    /// The nearest window of an object.
    #[must_use]
    pub fn window(&self, id: Id) -> Option<NodeWindow> {
        self.objects.get(&id)?.backing.window().cloned()
    }

    /// The window an object kept here was read in; `None` for one released or
    /// read in no window.
    #[must_use]
    pub fn read_in(&self, id: Id) -> Option<&ReadIn> {
        self.objects.get(&id)?.backing.read_in()
    }

    /// The slot that has what `ids` name, `None` when all of it is gone.
    #[must_use]
    pub fn slot(&self, ids: &[Id]) -> Option<Slot> {
        ids.iter()
            .find_map(|id| self.objects.get(id)?.backing.slot())
    }

    /// The elements among `ids` that the root lends, each copied once
    /// however often `ids` names it: a second copy would be let go here,
    /// on the main thread.
    pub(crate) fn lent(&self, ids: &[Id]) -> Names<E> {
        let mut names = Names::new();
        for id in ids {
            if let std::collections::btree_map::Entry::Vacant(entry) = names.entry(*id)
                && let Some(lent) = self.objects.get(id).and_then(Object::lent)
            {
                entry.insert(lent);
            }
        }
        names
    }

    /// Every id kept, with whether its object is lost.
    pub(crate) fn all(&self) -> impl Iterator<Item = (Id, bool)> {
        let objects = self.objects.iter();
        objects.map(|(id, object)| (*id, matches!(object.backing, Backing::Lost(_))))
    }

    /// Keeps an object while a message waits to bring it.
    pub(crate) fn pin(&mut self, id: Id) {
        if let Some(object) = self.objects.get_mut(&id) {
            object.pins = object.pins.saturating_add(1);
        }
    }

    /// Ends one [`Self::pin`]. An object Core never heard of goes with its
    /// last.
    pub(crate) fn unpin(&mut self, id: Id) {
        if let Some(object) = self.objects.get_mut(&id) {
            object.pins = object.pins.saturating_sub(1);
            if object.pins == 0 && object.sent.is_none() {
                self.released.extend(object.lose(id));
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
                released.extend(object.lose(*id));
            }
            keeps
        });
    }

    /// Marks an abandoned worker's objects lost. They end with it.
    pub(crate) fn lose_worker(&mut self, worker: WorkerId) {
        for (id, object) in &mut self.objects {
            if id.keeper() == Keeper::Worker(worker) {
                object.backing = Backing::Lost(object.backing.read_in().cloned());
            }
        }
    }

    /// Marks lost, and releases, the objects whose slot or window `gone`
    /// names.
    pub fn lose(&mut self, gone: impl Fn(Slot, Option<&NodeWindow>) -> bool) {
        for (id, object) in &mut self.objects {
            if let Some(slot) = object.backing.slot()
                && gone(slot, object.backing.window())
            {
                self.released.extend(object.lose(*id));
            }
        }
    }

    pub(crate) fn take_released(&mut self) -> Vec<(Slot, Released<E>)> {
        std::mem::take(&mut self.released)
    }
}

#[cfg(test)]
mod tests {
    use verbatim_protocol::peer::fixtures::window;
    use verbatim_protocol::peer::{FromOutpost, Id, Keeper, WorkerId};

    use verbatim_reading::arena::ReadIn;

    use super::{Ids, Released};
    use crate::crew::Crew;

    /// Losing by a slot or a window marks lost, and releases, only the
    /// objects of that slot or in that window, each once.
    #[test]
    fn objects_are_lost_by_their_slot_or_window_alone() {
        let mut crew = Crew::<String, FromOutpost>::default();
        let (one, other) = (crew.open(), crew.open());
        let worker = WorkerId::mint(1);
        let read_in = |number| ReadIn::of_test(window(number));
        let id = |number| Id::mint(Keeper::Worker(worker), number);
        let mut ids = Ids::<String>::default();
        ids.bring((one, Some(worker)), (id(1), Some(read_in(30))));
        ids.bring((one, Some(worker)), (id(2), Some(read_in(31))));
        ids.bring((other, Some(worker)), (id(3), Some(read_in(30))));

        ids.lose(|slot, _| slot == other);
        let released = |ids: &mut Ids<String>| -> Vec<Id> {
            let taken = ids.take_released().into_iter();
            taken
                .map(|(_, released)| match released {
                    Released::Kept(id) => id,
                    Released::Lent(_) => panic!("no element was lent"),
                })
                .collect()
        };
        assert_eq!(released(&mut ids), vec![id(3)]);

        ids.lose(|_, window| window.is_some_and(|window| window.handle.get() == 31));
        assert_eq!(released(&mut ids), vec![id(2)]);
        ids.lose(|slot, _| slot == other);
        assert_eq!(released(&mut ids), Vec::<Id>::new());
        let lost: Vec<_> = ids.all().collect();
        assert_eq!(lost, vec![(id(1), false), (id(2), true), (id(3), true)]);
    }
}
