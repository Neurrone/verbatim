//! The ids Core's records name, from which every held view is computed
//! (`docs/design/rewrite/design.md`, "Release by held views"), and each
//! entry's own record of the ids it holds.

use std::collections::{BTreeMap, BTreeSet};
use std::marker::PhantomData;
use std::num::NonZeroU64;

use verbatim_model::peer::{
    Answers, Id, IdPlace, IdRef, Kind, Minted, NamesIds, Node, PeerGeneration, RequestNumber, Seen,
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
    fn names_ids(&self, seen: &mut dyn FnMut(Seen)) {
        seen(Seen::Held(self.of, self.minted.id));
    }
}

/// The ids one answer or tell brought, by their places in it; `None` for
/// one let go.
#[derive(Debug)]
struct Brought {
    by: PeerGeneration,
    ids: Vec<Option<Minted>>,
}

impl NamesIds for Brought {
    fn names_ids(&self, seen: &mut dyn FnMut(Seen)) {
        for minted in self.ids.iter().flatten() {
            seen(Seen::Held(self.by, minted.id));
        }
    }
}

/// The ids an entry holds, waiting or running, by the request or tell that
/// brought each.
#[derive(Debug, Default, verbatim_names_ids::NamesIds)]
pub(crate) struct EntryIds {
    brought: BTreeMap<NonZeroU64, Brought>,
    not_send: NotSend,
}

impl EntryIds {
    /// Adds the ids a message of `by`'s for `number` brought.
    pub(crate) fn bring(&mut self, number: RequestNumber, by: PeerGeneration, ids: Vec<Minted>) {
        if !ids.is_empty() {
            let ids = ids.into_iter().map(Some).collect();
            self.brought.insert(number.0, Brought { by, ids });
        }
    }

    /// The id at `place`; `None` once it is let go.
    pub(crate) fn get(&self, place: IdPlace) -> Option<(PeerGeneration, Minted)> {
        let brought = self.brought.get(&place.of)?;
        let minted = (*brought.ids.get(usize::from(place.at))?)?;
        Some((brought.by, minted))
    }

    /// Lets go of the id at `place`, returning it.
    fn remove(&mut self, place: IdPlace) -> Option<(PeerGeneration, Minted)> {
        let found = self.get(place)?;
        if let Some(brought) = self.brought.get_mut(&place.of)
            && let Some(id) = brought.ids.get_mut(usize::from(place.at))
        {
            *id = None;
        }
        Some(found)
    }

    /// Moves `held` into a record's keeping; `None` once it is let go, as
    /// an id of a whole answer let go is.
    pub(crate) fn name<K: Kind>(&mut self, held: IdPlace) -> Option<Named<K>> {
        let (of, minted) = self.remove(held)?;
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
        self.brought
            .values()
            .any(|brought| brought.by == generation && brought.ids.iter().any(Option::is_some))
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
        ids.0.remove(self.place());
    }
}

impl LetGo for Answers {
    fn let_go(self, ids: &mut Held<'_>) {
        ids.0.brought.remove(&self.number().0);
    }
}

/// Every id of `generation` that `records` name, each once.
pub(crate) fn named_of(records: &dyn NamesIds, generation: PeerGeneration) -> Vec<Id> {
    let mut ids = BTreeSet::new();
    records.names_ids(&mut |seen| {
        if let Seen::Held(of, id) = seen
            && of == generation
        {
            ids.insert(id);
        }
    });
    ids.into_iter().collect()
}
