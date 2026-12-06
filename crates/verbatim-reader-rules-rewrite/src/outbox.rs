//! What a reader has to tell Core, in order, within the window over what
//! Core has stepped (`docs/design/rewrite/design.md`, "Messages").

use std::collections::{BTreeMap, VecDeque};
use std::num::NonZeroU32;

use verbatim_model::peer::{
    Answer, Counted, Fate, Handled, Id, Item, ItemSeq, MergeKey, NamesIds, Outcome, Part,
    RequestNumber, WINDOW,
};

use crate::ids::Ids;

/// A message waiting for room.
#[derive(Debug)]
enum Content {
    Item(Item),
    Final(Outcome),
}

impl Content {
    /// Calls `each` for each object it names.
    fn ids(&mut self, mut each: impl FnMut(Id)) {
        let content: &mut dyn NamesIds = match self {
            Self::Item(item) => item,
            Self::Final(outcome) => outcome,
        };
        content.names_ids(&mut |named| each(named.id()));
    }

    /// What a newer event replaces this one by.
    fn key(&self) -> Option<MergeKey> {
        match self {
            Self::Item(Item::Event(tell)) => tell.merge_key(),
            _ => None,
        }
    }
}

/// The messages to Core.
#[derive(Debug)]
pub struct Outbox {
    counted: Counted,
    handled: Handled,
    waiting: VecDeque<(RequestNumber, Content)>,
    /// The last item's number, of each standing request that sent one.
    items: BTreeMap<RequestNumber, ItemSeq>,
}

impl Default for Outbox {
    fn default() -> Self {
        Self {
            counted: Counted::default(),
            handled: Handled::NoneYet,
            waiting: VecDeque::new(),
            items: BTreeMap::new(),
        }
    }
}

impl Outbox {
    /// Takes how far Core has stepped.
    pub(crate) const fn handled(&mut self, handled: Handled) {
        self.handled = handled;
    }

    /// Adds an item of a standing request, in place of the event it
    /// supersedes.
    pub(crate) fn item<E: Clone>(&mut self, number: RequestNumber, item: Item, ids: &mut Ids<E>) {
        let item = Content::Item(item);
        if let Some(key) = item.key() {
            // Never across an ending, which says that all before it is sent.
            let waiting = self.waiting.iter().enumerate().rev();
            let mut since = waiting.take_while(|(_, (_, held))| !matches!(held, Content::Final(_)));
            let older =
                since.find(|(_, (of, held))| *of == number && held.key().as_ref() == Some(&key));
            let place = older.map(|(place, _)| place);
            if let Some((_, mut older)) = place.and_then(|place| self.waiting.remove(place)) {
                self.counted.count(Fate::Coalesced);
                older.ids(|id| ids.unpin(id));
            }
        }
        self.add(number, item, ids);
    }

    /// Adds a request's one ending.
    pub(crate) fn end<E: Clone>(
        &mut self,
        number: RequestNumber,
        outcome: Outcome,
        ids: &mut Ids<E>,
    ) {
        self.add(number, Content::Final(outcome), ids);
    }

    fn add<E: Clone>(&mut self, number: RequestNumber, mut content: Content, ids: &mut Ids<E>) {
        content.ids(|id| ids.pin(id));
        self.waiting.push_back((number, content));
    }

    /// Drops what waits of a request Core awaits no more.
    pub(crate) fn cancel<E: Clone>(&mut self, number: RequestNumber, ids: &mut Ids<E>) {
        self.waiting.retain_mut(|(of, content)| {
            if *of == number {
                content.ids(|id| ids.unpin(id));
            }
            *of != number
        });
        self.items.remove(&number);
    }

    /// The next message there is room for, its objects marked sent.
    pub(crate) fn next<E: Clone>(&mut self, ids: &mut Ids<E>) -> Option<Answer> {
        if self.counted.beyond(self.handled) >= WINDOW {
            return None;
        }
        let (number, mut content) = self.waiting.pop_front()?;
        self.counted.count(Fate::Sent);
        if let Handled::Through(at) = self.counted.through() {
            content.ids(|id| ids.sent(id, at));
        }
        let part = match content {
            Content::Item(item) => {
                let last = self.items.get(&number);
                let seq = last.map_or(NonZeroU32::MIN, |last| last.0.saturating_add(1));
                let seq = ItemSeq(seq);
                self.items.insert(number, seq);
                Part::Item { seq, item }
            }
            Content::Final(outcome) => {
                self.items.remove(&number);
                Part::Final(outcome)
            }
        };
        Some(Answer { number, part })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::num::NonZeroU64;

    use verbatim_model::event_kind::EventKind;
    use verbatim_model::peer::fixtures::{ended, item, request, tell, text, window};
    use verbatim_model::peer::{
        Handled, HeldView, IdRef, Item, Outcome, Position, Token, Told, WINDOW,
    };
    use verbatim_model::property::RuntimeId;

    use crate::arena::{Lent, Names};
    use crate::crew::WorkerId;
    use crate::platform::Transit;
    use crate::reader::{Effect, Reader};
    use crate::worker::Job;

    /// An event that is never merged.
    fn unmerged() -> Item {
        Item::Event(Box::new(tell(EventKind::MsaaFocus, 1)))
    }

    /// A name change of the element with runtime id 42, 1, kept as `token`.
    fn name_change(token: &IdRef<Token>) -> Item {
        let mut told = tell(EventKind::NameChange, 1);
        told.object = Told::Element {
            token: token.clone(),
            runtime_id: RuntimeId(vec![42, 1]),
        };
        Item::Event(Box::new(told))
    }

    /// Core has stepped through `position`.
    fn stepped(position: u64) -> HeldView {
        HeldView {
            handled: Handled::Through(Position(NonZeroU64::new(position).expect("not 0"))),
            ids: BTreeSet::new(),
        }
    }

    fn window_size() -> u32 {
        u32::try_from(WINDOW).expect("small")
    }

    /// Items 1 to `count` of request 1, sent.
    fn items_sent(count: u32) -> Vec<Effect<String>> {
        let items = (1..=count).map(|seq| Effect::Send(item(request(1), seq, unmerged())));
        items.collect()
    }

    #[test]
    fn a_final_waits_beyond_the_window_and_core_stepping_lets_it_go() {
        let mut reader = Reader::<String>::default();
        for _ in 0..WINDOW {
            reader.tell(request(1), unmerged());
        }
        reader.end(request(1), Outcome::NotThere);
        assert_eq!(text(&reader.finish()), text(&items_sent(window_size())));
        assert_eq!(
            text(&reader.finish()),
            "[]",
            "nothing more while the window is full"
        );
        reader.held(&stepped(1));
        let ending = [Effect::<String>::Send(ended(request(1), Outcome::NotThere))];
        assert_eq!(text(&reader.finish()), text(&ending));
    }

    #[test]
    fn a_final_counts_in_the_window() {
        let mut reader = Reader::<String>::default();
        for _ in 1..WINDOW {
            reader.tell(request(1), unmerged());
        }
        reader.end(request(1), Outcome::NotThere);
        reader.tell(request(2), unmerged());
        let mut sent = items_sent(window_size() - 1);
        sent.push(Effect::Send(ended(request(1), Outcome::NotThere)));
        assert_eq!(text(&reader.finish()), text(&sent));
        reader.held(&stepped(WINDOW));
        let rest = [Effect::<String>::Send(item(request(2), 1, unmerged()))];
        assert_eq!(text(&reader.finish()), text(&rest));
    }

    #[test]
    fn a_merged_event_releases_its_element_to_its_slot() {
        let mut reader = Reader::<String>::default();
        let slot = reader.crew.open();
        let start = [Effect::<String>::Start(WorkerId(0))];
        assert_eq!(text(&reader.finish()), text(&start));
        let mut keep = |element: &str| {
            let lent = Lent {
                element: Transit::of(element.to_owned()),
                window: window(1),
            };
            reader.ids.keep(slot, lent, RuntimeId(vec![42, 1]))
        };
        let older = keep("older");
        let newer = keep("newer");
        reader.tell(request(1), name_change(&older));
        reader.tell(request(1), name_change(&newer));
        let release = Job::Release(Vec::new(), vec![Transit::of("older".to_owned())]);
        let effects = [
            Effect::Send(item(request(1), 1, name_change(&newer))),
            Effect::Job(WorkerId(0), release, Names::new()),
        ];
        assert_eq!(text(&reader.finish()), text(&effects));
        assert!(reader.ids.reference::<Token>(older.id()).is_none());
        assert!(reader.ids.reference::<Token>(newer.id()).is_some());
    }
}
