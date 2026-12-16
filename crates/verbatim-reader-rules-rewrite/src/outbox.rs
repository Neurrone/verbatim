//! What a reader has to tell Core, in order, within the window over what
//! Core has stepped (`docs/design/rewrite/design.md`, "Messages").

use std::collections::VecDeque;

use verbatim_protocol::peer::batch::Results;
use verbatim_protocol::peer::{
    Answer, Counted, FromListener, FromOutpost, Handled, ListenerResult, MergeKey, NamesIds,
    Outcome, OutpostResult, RequestNumber, Spent, WINDOW,
};

use crate::ids::Ids;

/// What request a message is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Of {
    /// It answers this request: all before it is sent first.
    Answer(RequestNumber),
    /// It is an event of this follow, an outpost's.
    Follow(RequestNumber),
    /// It is of no request: the listener's events and programs.
    Nothing,
}

/// A message a reader writes Core: the listener's or an outpost's.
pub trait Outgoing: NamesIds + std::fmt::Debug {
    /// The answer of `number`, whose steps ended as `outcome`, with what
    /// was spent on it.
    fn steps(number: RequestNumber, outcome: Outcome<Results>, spent: Spent) -> Self;

    /// What request it is of.
    fn of(&self) -> Of;

    /// What a newer event replaces it by, if it is an event.
    fn merge_key(&self) -> Option<MergeKey>;
}

impl Outgoing for FromListener {
    fn steps(number: RequestNumber, outcome: Outcome<Results>, spent: Spent) -> Self {
        let outcome = outcome.map(ListenerResult::Steps);
        Self::Answer(Answer {
            number,
            outcome,
            spent,
        })
    }

    fn of(&self) -> Of {
        match self {
            Self::Answer(answer) => Of::Answer(answer.number),
            Self::Event(_) | Self::Process(_) => Of::Nothing,
        }
    }

    fn merge_key(&self) -> Option<MergeKey> {
        match self {
            Self::Event(tell) => tell.merge_key(),
            Self::Answer(_) | Self::Process(_) => None,
        }
    }
}

impl Outgoing for FromOutpost {
    fn steps(number: RequestNumber, outcome: Outcome<Results>, spent: Spent) -> Self {
        let outcome = outcome.map(OutpostResult::Steps);
        Self::Answer(Answer {
            number,
            outcome,
            spent,
        })
    }

    fn of(&self) -> Of {
        match self {
            Self::Answer(answer) => Of::Answer(answer.number),
            Self::Event { follow, .. } => Of::Follow(*follow),
        }
    }

    fn merge_key(&self) -> Option<MergeKey> {
        match self {
            Self::Event { tell, .. } => tell.merge_key(),
            Self::Answer(_) => None,
        }
    }
}

/// The messages to Core.
#[derive(Debug)]
pub struct Outbox<M> {
    counted: Counted,
    handled: Handled,
    waiting: VecDeque<M>,
}

impl<M> Default for Outbox<M> {
    fn default() -> Self {
        Self {
            counted: Counted::default(),
            handled: Handled::NoneYet,
            waiting: VecDeque::new(),
        }
    }
}

/// Calls `each` for each object `message` names.
fn ids(message: &mut impl NamesIds, mut each: impl FnMut(verbatim_protocol::peer::Id)) {
    message.names_ids(&mut |named| each(named.id()));
}

impl<M: Outgoing> Outbox<M> {
    /// Takes how far Core has stepped.
    pub(crate) const fn handled(&mut self, handled: Handled) {
        self.handled = handled;
    }

    /// Adds a message; an event in place of the one of its request it
    /// supersedes, never across an answer, which says that all before it is
    /// sent.
    pub(crate) fn add<E: Clone>(&mut self, mut message: M, ids_of: &mut Ids<E>) {
        if let Some(key) = message.merge_key() {
            let of = message.of();
            let waiting = self.waiting.iter().enumerate().rev();
            let mut since = waiting.take_while(|(_, held)| !matches!(held.of(), Of::Answer(_)));
            let older =
                since.find(|(_, held)| held.of() == of && held.merge_key().as_ref() == Some(&key));
            let place = older.map(|(place, _)| place);
            if let Some(mut older) = place.and_then(|place| self.waiting.remove(place)) {
                ids(&mut older, |id| ids_of.unpin(id));
            }
        }
        ids(&mut message, |id| ids_of.pin(id));
        self.waiting.push_back(message);
    }

    /// Drops what waits of a request Core awaits no more: its answer, or a
    /// follow's events.
    pub(crate) fn cancel<E: Clone>(&mut self, number: RequestNumber, ids_of: &mut Ids<E>) {
        self.waiting.retain_mut(|message| {
            let of = matches!(message.of(), Of::Answer(of) | Of::Follow(of) if of == number);
            if of {
                ids(message, |id| ids_of.unpin(id));
            }
            !of
        });
    }

    /// The next message there is room for, its objects marked sent.
    pub(crate) fn next<E: Clone>(&mut self, ids_of: &mut Ids<E>) -> Option<M> {
        if self.counted.beyond(self.handled) >= WINDOW {
            return None;
        }
        let mut message = self.waiting.pop_front()?;
        let at = self.counted.count();
        ids(&mut message, |id| ids_of.sent(id, at));
        Some(message)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::collections::BTreeSet;
    use std::num::NonZeroU64;

    use verbatim_model::property::PropertyId;
    use verbatim_protocol::peer::fixtures::{ended, outpost, request, text, uia, window};
    use verbatim_protocol::peer::{
        FromOutpost, Handled, HeldView, Outcome, Position, PropertyChange, ReaderOutpostTell,
        ReaderRef, ReaderTold, Spent, Token, UiaEvent, UiaProperty, WINDOW,
    };

    use crate::arena::{Lent, Names};
    use crate::crew::{Posted, WorkerId};
    use crate::platform::UnopenedElement;
    use crate::reader::{Effect, Reader};
    use crate::worker::Job;

    /// A stand-in element on its way, which these tests drop freely: they
    /// check what is sent and released, not where.
    fn transit(element: &str) -> UnopenedElement<String> {
        UnopenedElement::straying(element.to_owned(), drop)
    }

    /// An event of follow 1 that is never merged.
    fn unmerged() -> FromOutpost {
        FromOutpost::Event {
            follow: request(1),
            tell: Box::new(ReaderOutpostTell::Uia(uia(UiaEvent::MenuOpened, 1))),
        }
    }

    /// A name change of the element with runtime id 42, 1, kept as `token`.
    fn name_change(token: &ReaderRef<Token>) -> FromOutpost {
        let name = UiaProperty::of(PropertyId::Name).expect("UI Automation reads a name");
        let change = PropertyChange::new(name, Ok(None)).expect("no value is of every kind");
        let mut told = uia(UiaEvent::PropertyChanged(change), 1);
        told.element = ReaderTold::Element {
            token: token.clone(),
            runtime_id: verbatim_protocol::peer::fixtures::element_key(&[42, 1]),
        };
        FromOutpost::Event {
            follow: request(1),
            tell: Box::new(ReaderOutpostTell::Uia(told)),
        }
    }

    /// Core has stepped through `position`.
    fn stepped(position: u64) -> HeldView {
        HeldView {
            handled: Handled::Through(Position(NonZeroU64::new(position).expect("not 0"))),
            ids: BTreeSet::new(),
        }
    }

    /// `count` unmerged events, sent.
    fn events_sent(count: u64) -> Vec<Effect<String, FromOutpost>> {
        (0..count).map(|_| Effect::Send(unmerged())).collect()
    }

    #[test]
    fn an_answer_waits_beyond_the_window_and_core_stepping_lets_it_go() {
        let mut reader = Reader::<String, FromOutpost>::default();
        for _ in 0..WINDOW {
            reader.send(unmerged());
        }
        reader.end(request(1), Outcome::NotThere, Spent::NoWorker);
        assert_eq!(text(&reader.finish()), text(&events_sent(WINDOW)));
        assert_eq!(
            text(&reader.finish()),
            "[]",
            "nothing more while the window is full"
        );
        reader.held(&stepped(1));
        let ending = [Effect::<String, FromOutpost>::Send(outpost(ended(
            request(1),
            Outcome::NotThere,
        )))];
        assert_eq!(text(&reader.finish()), text(&ending));
    }

    #[test]
    fn an_answer_counts_in_the_window() {
        let mut reader = Reader::<String, FromOutpost>::default();
        for _ in 1..WINDOW {
            reader.send(unmerged());
        }
        reader.end(request(1), Outcome::NotThere, Spent::NoWorker);
        reader.send(unmerged());
        let mut sent = events_sent(WINDOW - 1);
        sent.push(Effect::Send(outpost(ended(request(1), Outcome::NotThere))));
        assert_eq!(text(&reader.finish()), text(&sent));
        reader.held(&stepped(WINDOW));
        let rest = [Effect::<String, FromOutpost>::Send(unmerged())];
        assert_eq!(text(&reader.finish()), text(&rest));
    }

    /// A kept element dropped before the message that tells it is sent
    /// strays, as an element dropped on its way does, as it is dropped.
    #[test]
    fn a_kept_element_dropped_untold_strays() {
        thread_local!(static STRAYED: Cell<u32> = const { Cell::new(0) });
        let mut reader = Reader::<String, FromOutpost>::default();
        let slot = reader.crew.open();
        let element = UnopenedElement::straying("kept".to_owned(), |_| {
            STRAYED.with(|strayed| strayed.set(strayed.get() + 1));
        });
        let kept = reader.ids.keep(
            slot,
            Lent::new(element, window(1)),
            verbatim_protocol::peer::fixtures::element_key(&[42, 1]),
        );
        drop(kept);
        assert_eq!(STRAYED.with(Cell::get), 1);
        assert_eq!(reader.ids.all().count(), 0, "its id is never held");
        drop(reader.finish());
    }

    #[test]
    fn a_merged_event_releases_its_element_to_its_slot() {
        let mut reader = Reader::<String, FromOutpost>::default();
        let slot = reader.crew.open();
        let start = [Effect::<String, FromOutpost>::Start(WorkerId::mint(0))];
        assert_eq!(text(&reader.finish()), text(&start));
        let mut keep = |element: &str| {
            let lent = Lent::new(transit(element), window(1));
            {
                let kept = reader.ids.keep(
                    slot,
                    lent,
                    verbatim_protocol::peer::fixtures::element_key(&[42, 1]),
                );
                reader.ids.hold(kept)
            }
        };
        let older = keep("older");
        let newer = keep("newer");
        reader.send(name_change(&older));
        reader.send(name_change(&newer));
        let release = Job::Release(Vec::new(), vec![transit("older")]);
        let effects = [
            Effect::Send(name_change(&newer)),
            Effect::Job(Posted::at(WorkerId::mint(0)), release, Names::new()),
        ];
        assert_eq!(text(&reader.finish()), text(&effects));
        assert!(reader.ids.reference::<Token>(older.id()).is_none());
        assert!(reader.ids.reference::<Token>(newer.id()).is_some());
    }

    /// An event of a follow is never merged across an answer, which says
    /// that all before it is sent, nor with another follow's.
    #[test]
    fn an_event_is_merged_only_with_its_follows_since_the_last_answer() {
        let mut reader = Reader::<String, FromOutpost>::default();
        let slot = reader.crew.open();
        drop(reader.finish());
        let lent = |element: &str| Lent::new(transit(element), window(1));
        let first = {
            let kept = reader.ids.keep(
                slot,
                lent("first"),
                verbatim_protocol::peer::fixtures::element_key(&[42, 1]),
            );
            reader.ids.hold(kept)
        };
        let second = {
            let kept = reader.ids.keep(
                slot,
                lent("second"),
                verbatim_protocol::peer::fixtures::element_key(&[42, 1]),
            );
            reader.ids.hold(kept)
        };
        let third = {
            let kept = reader.ids.keep(
                slot,
                lent("third"),
                verbatim_protocol::peer::fixtures::element_key(&[42, 1]),
            );
            reader.ids.hold(kept)
        };
        reader.send(name_change(&first));
        reader.end(request(2), Outcome::NotThere, Spent::NoWorker);
        reader.send(name_change(&second));
        let FromOutpost::Event { tell, .. } = name_change(&third) else {
            unreachable!()
        };
        let other = FromOutpost::Event {
            follow: request(3),
            tell,
        };
        reader.send(other);
        let effects = reader.finish();
        let sent = effects
            .iter()
            .filter(|effect| matches!(effect, Effect::Send(_)));
        assert_eq!(sent.count(), 4, "{}", text(&effects));
    }
}
