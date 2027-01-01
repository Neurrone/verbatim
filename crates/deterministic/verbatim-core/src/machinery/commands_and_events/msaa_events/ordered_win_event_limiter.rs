//! NVDA's limiter of win events
//! (`IAccessibleHandler/orderedWinEventLimiter.py`), which holds the MSAA
//! events Core has heard until a pump sorts them.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::Arc;

use verbatim_model::objects::{CHILDID_SELF, EventIds, MsaaIds, objid};
use verbatim_protocol::cause::Cause;
use verbatim_protocol::peer::{EventKind, EventThread, Time, WinEventTell};

use crate::machinery::settings_apps_and_rules::rules::Generation;

/// `MAX_WINEVENTS_PER_THREAD` (`orderedWinEventLimiter.py` 20): the
/// generic events kept per thread at a flush.
const MAX_PER_THREAD: usize = 10;

/// `maxFocusItems` (`orderedWinEventLimiter.py` 30): the focus events kept
/// at a flush.
const MAX_FOCUS_ITEMS: usize = 4;

/// A `WinEvent` heard, with what began its trace at the step it arrived
/// in, which its fate is logged on.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct Heard {
    tell: WinEventTell,
    /// The rules it was heard under, which judge it however long it waits.
    #[serde(with = "crate::machinery::saved::held")]
    rules: Arc<Generation>,
    cause: Cause,
}

impl Heard {
    /// The event `tell`, heard on the trace of `cause`.
    pub(crate) const fn new(tell: WinEventTell, rules: Arc<Generation>, cause: Cause) -> Self {
        Self { tell, rules, cause }
    }

    /// The event as the listener told it.
    pub(crate) const fn tell(&self) -> &WinEventTell {
        &self.tell
    }

    /// The rules it was heard under.
    pub(crate) fn rules(&self) -> Arc<Generation> {
        Arc::clone(&self.rules)
    }

    /// What began the trace its fate is logged on.
    pub(crate) const fn cause(&self) -> Cause {
        self.cause
    }
}

/// An event's place in the limiter: newer places are higher.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
)]
struct Counter(u64);

/// What the limiter keys an event by: its kind, window, object, child and
/// thread, the event's own `idEventThread` (`orderedWinEventLimiter.py` 63
/// to 79), whose 0, a thread Windows did not name, is one key of its own as
/// NVDA's is.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
struct Key {
    event: EventKind,
    ids: MsaaIds,
    thread: EventThread,
}

impl Key {
    const fn of(event: EventKind, heard: &Heard) -> Self {
        Self {
            event,
            ids: heard.tell.ids,
            thread: heard.tell.thread,
        }
    }
}

/// NVDA's `OrderedWinEventLimiter` (`orderedWinEventLimiter.py` 36 to 128):
/// a focus cache, a generic cache, one menu slot for the whole desktop,
/// and the counter. Each event is held once, by the counter of its first
/// place, and the caches hold places: a foreground has one place in each
/// cache, and is replaced or capped only once neither holds it.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Limiter {
    #[serde(with = "crate::machinery::saved::pairs")]
    focus: BTreeMap<Key, Place>,
    #[serde(with = "crate::machinery::saved::pairs")]
    generic: BTreeMap<Key, Place>,
    menu: Option<Place>,
    /// Each event a place holds, by the counter of its first place.
    held: BTreeMap<Counter, Heard>,
    next: Counter,
}

/// A place in a cache: its own counter, and the event's, the counter of
/// the event's first place.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
struct Place {
    at: Counter,
    heard: Counter,
}

/// What became of an event added to the limiter.
#[derive(Debug, Default)]
pub(crate) struct Added {
    menu_bar: bool,
    replaced: Vec<Cause>,
    /// Whether a place that left named an event not held, a defect.
    lost: bool,
}

impl Added {
    /// Whether it was refused as a focus on a menu bar's own object.
    pub(crate) const fn menu_bar(&self) -> bool {
        self.menu_bar
    }

    /// Whether a place that left named an event not held, a defect.
    pub(crate) const fn lost(&self) -> bool {
        self.lost
    }

    /// The events it replaced, each by the trace it was heard on.
    pub(crate) fn into_replaced(self) -> Vec<Cause> {
        self.replaced
    }
}

/// A flush: the events in their order, and those the caps dropped.
#[derive(Debug)]
pub(crate) struct Flushed {
    events: Vec<Rc<Heard>>,
    capped: Vec<Cause>,
    /// Whether a place named an event not held, a defect.
    lost: bool,
}

impl Flushed {
    /// The events in their order, a foreground's two places one event, the
    /// traces of those the caps dropped, and whether a place named an event
    /// not held, a defect.
    pub(crate) fn into_parts(self) -> (Vec<Rc<Heard>>, Vec<Cause>, bool) {
        (self.events, self.capped, self.lost)
    }
}

impl Limiter {
    fn counter(&mut self) -> Counter {
        let counter = self.next;
        self.next = Counter(counter.0.saturating_add(1));
        counter
    }

    /// The place `slot` left `key` in its cache: its event goes once no place
    /// holds it, as one replaced. Another place of it, a foreground's, has the
    /// same key in the other cache.
    fn left(&mut self, key: &Key, slot: Option<Place>, added: &mut Added) {
        let Some(place) = slot else {
            return;
        };
        let places = [self.focus.get(key), self.generic.get(key)];
        if places
            .into_iter()
            .flatten()
            .any(|at| at.heard == place.heard)
        {
            return;
        }
        // Every place's event is held until no place holds it; a miss is
        // a defect, logged by the arrival, as the flush's is by the drain.
        match self.held.remove(&place.heard) {
            Some(older) => added.replaced.push(older.cause),
            None => added.lost = true,
        }
    }

    /// Adds `heard` (`addEvent`, 41 to 80).
    pub(crate) fn add(&mut self, heard: Heard) -> Added {
        let kind = heard.tell.event.kind();
        let mut added = Added::default();
        let key = Key::of(kind, &heard);
        if kind == EventKind::MsaaFocus
            && matches!(key.ids.object, objid::SYSMENU | objid::MENU)
            && key.ids.child == CHILDID_SELF
        {
            added.menu_bar = true;
            return added;
        }
        // Every event takes a place, the first of them now.
        let first = self.counter();
        self.held.insert(first, heard);
        let place = Place {
            at: first,
            heard: first,
        };
        if kind == EventKind::MsaaFocus {
            let older = self.focus.insert(key, place);
            self.left(&key, older, &mut added);
            return added;
        }
        if matches!(
            kind,
            EventKind::MenuStart | EventKind::MenuEnd | EventKind::PopupStart | EventKind::PopupEnd
        ) {
            let older = self.menu.replace(place);
            self.left(&key, older, &mut added);
            return added;
        }
        let generic = if kind == EventKind::Foreground {
            let focus = Key {
                event: EventKind::MsaaFocus,
                ..key
            };
            let older = self.focus.remove(&focus);
            self.left(&focus, older, &mut added);
            let older = self.focus.insert(key, place);
            self.left(&key, older, &mut added);
            Place {
                at: self.counter(),
                heard: first,
            }
        } else {
            if matches!(kind, EventKind::Show | EventKind::Hide) {
                let other = Key {
                    event: if kind == EventKind::Show {
                        EventKind::Hide
                    } else {
                        EventKind::Show
                    },
                    ..key
                };
                let older = self.generic.remove(&other);
                self.left(&other, older, &mut added);
            }
            place
        };
        let older = self.generic.insert(key, generic);
        self.left(&key, older, &mut added);
        added
    }

    /// Every event, the menu slot's uncapped, the generic ones the newest
    /// ten per thread but for those of `always`, and the newest four focus
    /// events, in their order (`flushEvents`, 82 to 128).
    pub(crate) fn flush(self, always: Option<EventIds>) -> Flushed {
        let mut events: Vec<Place> = self.menu.into_iter().collect();
        let mut capped = Vec::new();
        let mut generic: Vec<_> = self.generic.into_iter().collect();
        generic.sort_by_key(|(_, place)| std::cmp::Reverse(place.at));
        let mut per_thread = BTreeMap::<EventThread, usize>::new();
        for (key, place) in generic {
            let count = per_thread.entry(key.thread).or_default();
            let before = *count;
            *count = count.saturating_add(1);
            if before >= MAX_PER_THREAD && always != Some(key.ids.event_ids()) {
                capped.push(place);
                continue;
            }
            events.push(place);
        }
        let mut focus: Vec<_> = self.focus.into_values().collect();
        focus.sort_by_key(|place| place.at);
        let kept = focus.len().saturating_sub(MAX_FOCUS_ITEMS);
        let mut focus = focus.into_iter();
        capped.extend(focus.by_ref().take(kept));
        events.extend(focus);
        events.sort_by_key(|place| place.at);
        // A foreground capped in one cache and kept in the other comes out,
        // and one capped in both is told once.
        let mut told: BTreeSet<Counter> = events.iter().map(|kept| kept.heard).collect();
        capped.retain(|place| told.insert(place.heard));
        // Every place's event is held; a miss is a defect, logged by the
        // drain.
        let mut lost = false;
        let mut causes = Vec::with_capacity(capped.len());
        for place in capped {
            match self.held.get(&place.heard) {
                Some(heard) => causes.push(heard.cause),
                None => lost = true,
            }
        }
        // One event for a foreground's two places.
        let held: BTreeMap<Counter, Rc<Heard>> = self
            .held
            .into_iter()
            .map(|(first, heard)| (first, Rc::new(heard)))
            .collect();
        let mut kept = Vec::with_capacity(events.len());
        for place in events {
            match held.get(&place.heard) {
                Some(heard) => kept.push(Rc::clone(heard)),
                None => lost = true,
            }
        }
        Flushed {
            events: kept,
            capped: causes,
            lost,
        }
    }

    /// The oldest event it holds, by the trace it was heard on: an event's
    /// first place is its oldest, and is held as long as the event is, as a
    /// foreground's two places leave together.
    pub(crate) fn oldest(&self) -> Option<Cause> {
        self.held.first_key_value().map(|(_, heard)| heard.cause)
    }

    /// Whether it holds a focus or a foreground that Core took after `since`
    /// and that `asked` accepts.
    pub(crate) fn focus_told_after(
        &self,
        since: Time,
        asked: impl Fn(&WinEventTell) -> bool,
    ) -> bool {
        self.held.values().any(|heard| {
            let kind = heard.tell.event.kind();
            matches!(kind, EventKind::MsaaFocus | EventKind::Foreground)
                && heard.cause.stepped() > since
                && asked(&heard.tell)
        })
    }

    /// Every event it holds, the oldest first, each by its trace: its own, as a
    /// reader numbers each event it hears once.
    pub(crate) fn causes(&self) -> Vec<Cause> {
        self.held.values().map(|heard| heard.cause).collect()
    }
}

#[cfg(test)]
mod tests;
