//! NVDA's limiter of win events
//! (`IAccessibleHandler/orderedWinEventLimiter.py`), which holds the MSAA
//! events Core has heard until a pump sorts them.

use std::collections::BTreeMap;
use std::rc::Rc;

use verbatim_model::objects::{EventIds, MsaaIds};
use verbatim_protocol::cause::Cause;
use verbatim_protocol::peer::{EventKind, EventThread, WinEventTell};

/// `MAX_WINEVENTS_PER_THREAD` (`orderedWinEventLimiter.py` 20): the
/// generic events kept per thread at a flush.
const MAX_PER_THREAD: usize = 10;

/// `maxFocusItems` (`orderedWinEventLimiter.py` 30): the focus events kept
/// at a flush.
const MAX_FOCUS_ITEMS: usize = 4;

/// A `WinEvent` heard, with what began its trace at the step it arrived
/// in, which its fate is logged on.
#[derive(Debug)]
pub(crate) struct Heard {
    tell: WinEventTell,
    cause: Cause,
}

impl Heard {
    /// The event `tell`, heard on the trace of `cause`.
    pub(crate) const fn new(tell: WinEventTell, cause: Cause) -> Self {
        Self { tell, cause }
    }

    /// The event as the listener told it.
    pub(crate) const fn tell(&self) -> &WinEventTell {
        &self.tell
    }

    /// What began the trace its fate is logged on.
    pub(crate) const fn cause(&self) -> Cause {
        self.cause
    }
}

/// An event's place in the limiter: newer places are higher.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Counter(u64);

/// What the limiter keys an event by: its kind, window, object, child and
/// thread, the event's own `idEventThread` (`orderedWinEventLimiter.py` 63
/// to 79), whose 0, a thread Windows did not name, is one key of its own as
/// NVDA's is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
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
/// and the counter.
#[derive(Debug, Default)]
pub(crate) struct Limiter {
    focus: BTreeMap<Key, (Counter, Rc<Heard>)>,
    generic: BTreeMap<Key, (Counter, Rc<Heard>)>,
    menu: Option<(Counter, Rc<Heard>)>,
    next: Counter,
}

/// What became of an event added to the limiter.
#[derive(Debug, Default)]
pub(crate) struct Added {
    menu_bar: bool,
    replaced: Vec<Cause>,
}

impl Added {
    /// Whether it was refused as a focus on a menu bar's own object.
    pub(crate) const fn menu_bar(&self) -> bool {
        self.menu_bar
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
}

impl Flushed {
    /// The events in their order, and the traces of those the caps dropped.
    pub(crate) fn into_parts(self) -> (Vec<Rc<Heard>>, Vec<Cause>) {
        (self.events, self.capped)
    }
}

impl Limiter {
    fn counter(&mut self) -> Counter {
        let counter = self.next;
        self.next = Counter(counter.0.saturating_add(1));
        counter
    }

    /// Adds `heard` (`addEvent`, 41 to 80).
    pub(crate) fn add(&mut self, heard: Heard) -> Added {
        let kind = heard.tell.event.kind();
        let mut added = Added::default();
        let heard = Rc::new(heard);
        let key = Key::of(kind, &heard);
        let mut replaced = |slot: Option<(Counter, Rc<Heard>)>| {
            if let Some((_, older)) = slot {
                // A foreground's two copies are one event.
                if Rc::strong_count(&older) == 1 {
                    added.replaced.push(older.cause);
                }
            }
        };
        if kind == EventKind::MsaaFocus {
            // OBJID_SYSMENU and OBJID_MENU.
            if matches!(key.ids.object, -1 | -3) && key.ids.child == 0 {
                added.menu_bar = true;
                return added;
            }
            let counter = self.counter();
            replaced(self.focus.insert(key, (counter, heard)));
            return added;
        }
        if matches!(
            kind,
            EventKind::MenuStart | EventKind::MenuEnd | EventKind::PopupStart | EventKind::PopupEnd
        ) {
            let counter = self.counter();
            replaced(self.menu.replace((counter, heard)));
            return added;
        }
        if kind == EventKind::Foreground {
            let focus = Key {
                event: EventKind::MsaaFocus,
                ..key
            };
            replaced(self.focus.remove(&focus));
            let counter = self.counter();
            replaced(self.focus.insert(key, (counter, Rc::clone(&heard))));
        } else if matches!(kind, EventKind::Show | EventKind::Hide) {
            let other = if kind == EventKind::Show {
                EventKind::Hide
            } else {
                EventKind::Show
            };
            replaced(self.generic.remove(&Key {
                event: other,
                ..key
            }));
        }
        let counter = self.counter();
        replaced(self.generic.insert(key, (counter, heard)));
        added
    }

    /// Every event, the menu slot's uncapped, the generic ones the newest
    /// ten per thread but for those of `always`, and the newest four focus
    /// events, in their order (`flushEvents`, 82 to 128).
    pub(crate) fn flush(self, always: Option<EventIds>) -> Flushed {
        let mut events: Vec<(Counter, Rc<Heard>)> = self.menu.into_iter().collect();
        let mut capped = Vec::new();
        let mut generic: Vec<_> = self.generic.into_iter().collect();
        generic.sort_by(|(_, (one, _)), (_, (other, _))| other.cmp(one));
        let mut per_thread = BTreeMap::<EventThread, usize>::new();
        for (key, entry) in generic {
            let count = per_thread.entry(key.thread).or_default();
            let before = *count;
            *count = count.saturating_add(1);
            if before >= MAX_PER_THREAD && always != Some(key.ids.event_ids()) {
                capped.push(entry);
                continue;
            }
            events.push(entry);
        }
        let mut focus: Vec<_> = self.focus.into_values().collect();
        focus.sort_by_key(|(counter, _)| *counter);
        let kept = focus.len().saturating_sub(MAX_FOCUS_ITEMS);
        let mut focus = focus.into_iter();
        capped.extend(focus.by_ref().take(kept));
        events.extend(focus);
        events.sort_by_key(|(counter, _)| *counter);
        // A foreground capped in one cache and kept in the other comes out.
        let capped = capped
            .into_iter()
            .filter(|(_, heard)| !events.iter().any(|(_, kept)| Rc::ptr_eq(kept, heard)));
        let mut causes: Vec<Cause> = Vec::new();
        for (_, heard) in capped {
            if !causes.contains(&heard.cause) {
                causes.push(heard.cause);
            }
        }
        Flushed {
            events: events.into_iter().map(|(_, heard)| heard).collect(),
            capped: causes,
        }
    }

    /// Every place it holds, in no order.
    fn places(&self) -> impl Iterator<Item = &(Counter, Rc<Heard>)> {
        self.focus
            .values()
            .chain(self.generic.values())
            .chain(&self.menu)
    }

    /// The oldest event it holds, by the trace it was heard on.
    pub(crate) fn oldest(&self) -> Option<Cause> {
        let oldest = self.places().min_by_key(|(counter, _)| *counter);
        oldest.map(|(_, heard)| heard.cause)
    }

    /// Every event it holds, each once, by the trace it was heard on, the
    /// oldest first.
    pub(crate) fn causes(&self) -> Vec<Cause> {
        let mut places: Vec<_> = self.places().collect();
        places.sort_by_key(|(counter, _)| *counter);
        let mut causes: Vec<Cause> = Vec::new();
        for (_, heard) in places {
            if !causes.contains(&heard.cause) {
                causes.push(heard.cause);
            }
        }
        causes
    }
}

#[cfg(test)]
mod tests;
