//! What a reader has to tell Core, in order, within the window over what
//! Core has stepped (`docs/design/rewrite/design.md`, "Messages").

use std::collections::{BTreeMap, VecDeque};
use std::num::NonZeroU32;

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::{
    Answer, Counted, Fate, Handled, Item, ItemSeq, Minted, Outcome, Part, RequestNumber, Told,
    WINDOW,
};
use verbatim_model::property::PropertyId;
use verbatim_model::tell::Payload;

use crate::arena::Identity;
use crate::ids::Ids;

/// A message waiting for room.
#[derive(Debug)]
enum Content {
    Item(Item),
    Final(Outcome),
}

impl Content {
    fn ids(&self) -> &[Minted] {
        match self {
            Self::Item(Item::Event(tell)) => &tell.ids,
            Self::Final(Outcome::Result(results)) => &results.ids,
            Self::Item(_) | Self::Final(_) => &[],
        }
    }

    /// What a newer event replaces this one by: the same change of the same
    /// object. NVDA keeps the older of two, and the newer is kept here
    /// (Dickson, 2026-11-28, `docs/parity/backends.md`).
    fn key(&self) -> Option<(EventKind, Option<PropertyId>, Identity)> {
        let Self::Item(Item::Event(tell)) = self else {
            return None;
        };
        // Each of these is spoken, or ends something, by itself.
        let alone = matches!(
            tell.kind,
            EventKind::MsaaFocus
                | EventKind::UiaFocus
                | EventKind::Foreground
                | EventKind::ShellForeground
                | EventKind::MenuStart
                | EventKind::MenuEnd
                | EventKind::PopupStart
                | EventKind::PopupEnd
                | EventKind::SwitchEnd
                | EventKind::DesktopSwitch
                | EventKind::Alert
                | EventKind::Destroy
                | EventKind::UiaMenuOpened
                | EventKind::UiaWindowOpened
                | EventKind::UiaNotification
        );
        let object = match &tell.object {
            Told::Element { runtime_id, .. } | Told::Followed { runtime_id } => {
                runtime_id.clone().into()
            }
            Told::Msaa(ids) => (*ids).into(),
            // The one node of its follow.
            Told::Node(_) => Identity::Uia(Vec::new()),
        };
        let property = match &tell.payload {
            Payload::PropertyChanged { property, .. } => Some(*property),
            _ => None,
        };
        (!alone).then_some((tell.kind, property, object))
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
            if let Some((_, older)) = place.and_then(|place| self.waiting.remove(place)) {
                self.counted.count(Fate::Coalesced);
                for minted in older.ids() {
                    ids.unpin(minted.id);
                }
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

    fn add<E: Clone>(&mut self, number: RequestNumber, content: Content, ids: &mut Ids<E>) {
        for minted in content.ids() {
            ids.pin(minted.id);
        }
        self.waiting.push_back((number, content));
    }

    /// Drops what waits of a request Core awaits no more.
    pub(crate) fn cancel<E: Clone>(&mut self, number: RequestNumber, ids: &mut Ids<E>) {
        self.waiting.retain(|(of, content)| {
            if *of == number {
                for minted in content.ids() {
                    ids.unpin(minted.id);
                }
            }
            *of != number
        });
        self.items.remove(&number);
    }

    /// The next message there is room for, its ids marked sent.
    pub(crate) fn next<E: Clone>(&mut self, ids: &mut Ids<E>) -> Option<Answer> {
        if self.counted.beyond(self.handled) >= WINDOW {
            return None;
        }
        let (number, content) = self.waiting.pop_front()?;
        self.counted.count(Fate::Sent);
        if let Handled::Through(at) = self.counted.through() {
            for minted in content.ids() {
                ids.sent(minted.id, at);
            }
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
