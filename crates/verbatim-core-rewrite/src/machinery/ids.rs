//! The ids Core's records name, from which every held view is computed
//! (`docs/design/rewrite/design.md`, "Release by held views"), and each
//! entry's own record of the ids it holds.

use std::collections::{BTreeMap, BTreeSet};
use std::marker::PhantomData;

use verbatim_model::peer::{
    Answers, Id, IdPlace, IdRef, Kind, Minted, NamesIds, NamesPlaces, Node, PeerGeneration,
    RequestNumber, SeenId,
};
use verbatim_model::request::NodeWindow;

/// Makes the type that holds it one a job cannot keep across a wait.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NotSend(PhantomData<*const ()>);

verbatim_model::names_no_ids!(NotSend);

/// An id a record holds, which the held views keep for as long.
#[derive(Debug)]
pub struct Named<K = Node> {
    of: PeerGeneration,
    minted: Minted,
    kind: PhantomData<*const K>,
}

impl<K> Named<K> {
    /// The nearest window of its object; `None` for an object in none.
    #[must_use]
    pub const fn window(&self) -> Option<&NodeWindow> {
        self.minted.window.as_ref()
    }
}

impl<K> NamesIds for Named<K> {
    fn names_ids(&self, seen: &mut SeenId<'_>) {
        seen(self.of, self.minted.id);
    }
}

/// The ids an entry holds, waiting or running, each by its place in the
/// answer or tell that brought it, with the reader it came from.
#[derive(Debug, Default)]
pub(crate) struct EntryIds {
    held: BTreeMap<IdPlace, (PeerGeneration, Minted)>,
    not_send: NotSend,
}

impl NamesIds for EntryIds {
    fn names_ids(&self, seen: &mut SeenId<'_>) {
        let Self { held, not_send } = self;
        for (of, minted) in held.values() {
            seen(*of, minted.id);
        }
        not_send.names_ids(seen);
    }
}

impl EntryIds {
    /// Adds the ids a message of `by`'s for `number` brought.
    pub(crate) fn bring(&mut self, number: RequestNumber, by: PeerGeneration, ids: Vec<Minted>) {
        let places = (0..=u16::MAX).map(|at| IdPlace { of: number.0, at });
        let ids = ids.into_iter().map(|minted| (by, minted));
        self.held.extend(places.zip(ids));
    }

    /// The id at `place`; `None` once it is let go.
    pub(crate) fn get(&self, place: IdPlace) -> Option<(PeerGeneration, Minted)> {
        self.held.get(&place).copied()
    }

    /// The ids of these that `job` names, at the same places.
    pub(crate) fn named_by(&self, job: &dyn NamesPlaces) -> Self {
        let mut ids = Self::default();
        job.names_places(&mut |_kind, place| {
            ids.held.extend(self.get(place).map(|id| (place, id)));
        });
        ids
    }

    /// Moves `held` into a record's keeping; `None` once it is let go, as
    /// an id of a whole answer let go is.
    pub(crate) fn name<K: Kind>(&mut self, held: IdPlace) -> Option<Named<K>> {
        let (of, minted) = self.held.remove(&held)?;
        Some(Named {
            of,
            minted,
            kind: PhantomData,
        })
    }

    /// Holds a record's id for the entry too, as `number`'s.
    pub(crate) fn hold<K: Kind>(&mut self, named: &Named<K>, number: RequestNumber) -> IdRef<K> {
        self.bring(number, named.of, vec![named.minted]);
        IdRef::at(IdPlace {
            of: number.0,
            at: 0,
        })
    }

    /// Whether it holds an id of this generation's.
    pub(crate) fn holds_of(&self, generation: PeerGeneration) -> bool {
        self.held.values().any(|(of, _)| *of == generation)
    }
}

/// What a job lets go of: an id, or every id of a plan's answers.
pub trait LetGo: Send + 'static {
    /// Lets go of it.
    #[doc(hidden)]
    fn let_go(self, ids: &mut Held<'_>);
}

/// The running entry's ids, for [`LetGo`].
#[derive(Debug)]
pub struct Held<'a>(pub(super) &'a mut EntryIds);

impl<K: Kind> LetGo for IdRef<K> {
    fn let_go(self, ids: &mut Held<'_>) {
        ids.0.held.remove(&self.place());
    }
}

impl LetGo for Answers {
    fn let_go(self, ids: &mut Held<'_>) {
        ids.0.held.retain(|place, _| place.of != self.number().0);
    }
}

/// Every id of `generation` that `records` name, each once.
pub(crate) fn named_of(records: &dyn NamesIds, generation: PeerGeneration) -> Vec<Id> {
    let mut ids = BTreeSet::new();
    records.names_ids(&mut |of, id| {
        if of == generation {
            ids.insert(id);
        }
    });
    ids.into_iter().collect()
}
