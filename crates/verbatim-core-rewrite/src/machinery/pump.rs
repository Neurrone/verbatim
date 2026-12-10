//! NVDA's pump, as Core's: the request for one (`requestPump`, `core.py`
//! 1180 to 1199) and the unsorted events, the MSAA events Core has heard and
//! no pump has yet sorted, in NVDA's limiter (`orderedWinEventLimiter.py`)
//! with #3831's deferral (`IAccessibleHandler/internalWinEventHandler.py`
//! 164 to 182, 233 to 263); `docs/design/jobs-and-pump.md`, "The records".

use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Duration;

use verbatim_model::WindowHandle;
use verbatim_model::cause::Cause;
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::{PeerGeneration, Tell};
use verbatim_model::request::MsaaIds;

use super::failure::WorkFailed;
use super::tickets::Due;

/// `PUMP_MAX_DELAY` (`core.py` 55): a delayed pump runs at most this long
/// after its timer starts.
pub(crate) const PUMP_MAX_DELAY: Duration = Duration::from_millis(10);

/// `MAX_WINEVENTS_PER_THREAD` (`orderedWinEventLimiter.py` 20): the
/// generic events kept per thread at a flush.
const MAX_PER_THREAD: usize = 10;

/// `maxFocusItems` (`orderedWinEventLimiter.py` 30): the focus events kept
/// at a flush.
const MAX_FOCUS_ITEMS: usize = 4;

/// `MAX_FOREGROUND_DEFERS` (`internalWinEventHandler.py` 30).
const MAX_DEFERS: DeferTries = DeferTries::Twice;

/// The pump's request, one value in Core's queue.
#[derive(Debug, Default)]
pub(crate) enum Pump {
    /// No pump asked for, nothing unsorted.
    #[default]
    Idle,
    /// A pump is due, `by` saying when, with the MSAA events it will sort.
    Asked { by: By, unsorted: Unsorted },
}

/// When a pump asked for runs.
#[derive(Debug)]
pub(crate) enum By {
    /// At once, as an immediate request asks, from the step stamped
    /// `since`, against which a ready direct job is ordered.
    Now { since: Order },
    /// At its timer, a delayed request made while the queue was free.
    At(Due),
    /// 10 ms after the round that runs ends, a delayed request made while
    /// it ran (`core.py` 1006, 1047 to 1048).
    AfterRound,
    /// The pump job runs now and drains what is unsorted: no request is
    /// left once it takes them.
    Pumping,
}

/// The order in which Core's inputs asked for a pump or made a direct job
/// ready, by which the two are run (`docs/design/jobs-and-pump.md`, "The
/// capability").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Order(u64);

impl Order {
    /// The order after this one.
    pub(crate) const fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

/// What a request asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Urgency {
    /// A pump at once: a focus, a key or a key's speech cut.
    Now,
    /// A pump within [`PUMP_MAX_DELAY`].
    Delayed,
}

/// The MSAA events no pump has sorted yet.
#[derive(Debug, Default)]
pub(crate) enum Unsorted {
    /// None.
    #[default]
    Empty,
    /// The events of the listener's generation `of`, in NVDA's limiter,
    /// with #3831's deferral.
    Heard {
        of: PeerGeneration,
        limiter: Limiter,
        defer: Defer,
    },
}

/// #3831: the foreground event's window that is not yet in front, which
/// holds the drain back for at most two pumps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Defer {
    /// None.
    None,
    /// Until `window` is in front, deferred `tries` times so far.
    Until {
        window: WindowHandle,
        tries: DeferTries,
    },
}

/// How many times the drain was deferred: 0, 1 or 2 and no other count.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum DeferTries {
    Never,
    Once,
    Twice,
}

impl DeferTries {
    /// One more, `None` past [`MAX_DEFERS`].
    const fn more(self) -> Option<Self> {
        match self {
            Self::Never => Some(Self::Once),
            Self::Once => Some(Self::Twice),
            Self::Twice => None,
        }
    }
}

/// What the shell's read of the window in front found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InFront {
    /// This window, or none.
    Read(Option<WindowHandle>),
    /// The read failed, for this reason.
    Failed(WorkFailed),
}

/// What a drain does about the deferral.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Deferral {
    /// Nothing is deferred: take the events.
    Take,
    /// Read the window in front first, and judge it with [`Defer::judged`].
    Read(WindowHandle),
}

impl Defer {
    /// What a drain does first.
    pub(crate) const fn deferral(self) -> Deferral {
        match self {
            Self::None => Deferral::Take,
            Self::Until { window, .. } => Deferral::Read(window),
        }
    }

    /// The deferral judged by what the read of the window in front found:
    /// counted once more while the window is not yet in front and fewer than
    /// two were counted, so the drain takes nothing; ended otherwise, so it
    /// takes the events (`internalWinEventHandler.py` 233 to 263). A read
    /// that failed ends it: no window is known to wait for.
    pub(crate) fn judged(&mut self, front: InFront) -> Deferral {
        let Self::Until { window, tries } = *self else {
            return Deferral::Take;
        };
        let front = match front {
            InFront::Read(front) => front,
            InFront::Failed(
                WorkFailed::Failed
                | WorkFailed::NotBuilt
                | WorkFailed::NotStarted
                | WorkFailed::Left
                | WorkFailed::Malformed,
            ) => {
                *self = Self::None;
                return Deferral::Take;
            }
        };
        if front != Some(window)
            && tries < MAX_DEFERS
            && let Some(tries) = tries.more()
        {
            *self = Self::Until { window, tries };
            return Deferral::Read(window);
        }
        *self = Self::None;
        Deferral::Take
    }
}

/// An MSAA event heard, by the ids its tell named, with what began its
/// trace at the step it arrived in, which its fate is logged on.
#[derive(Debug)]
pub(crate) struct Heard {
    pub(super) ids: MsaaIds,
    pub(super) tell: Box<Tell>,
    pub(super) cause: Cause,
}

/// An event's place in the limiter: newer places are higher.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Counter(u64);

/// What the limiter keys an event by: its kind, window, object, child and
/// thread (`orderedWinEventLimiter.py` 63 to 79). The thread is its
/// window's owner as the listener read it, `Unread` when the window was
/// not read; NVDA's is the event's own `idEventThread`, which a tell does
/// not carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    event: EventKind,
    window: u64,
    object: i32,
    child: i32,
    thread: Owner,
}

/// The thread an event is counted under at a flush.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Owner {
    /// The owner thread of its window, this one.
    Thread(verbatim_model::peer::ThreadId),
    /// Its window was not read, so its thread is not known.
    Unread,
}

impl Key {
    fn of(event: EventKind, heard: &Heard) -> Self {
        let ids = heard.ids;
        let thread = match &heard.tell.window {
            Ok(Some(facts)) => Owner::Thread(facts.window.thread),
            Ok(None)
            | Err(
                verbatim_model::peer::NoAnswer::Gone
                | verbatim_model::peer::NoAnswer::Failed(_)
                | verbatim_model::peer::NoAnswer::Defect,
            ) => Owner::Unread,
        };
        Self {
            event,
            window: ids.window.0,
            object: ids.object,
            child: ids.child,
            thread,
        }
    }

    /// The object it names, as the always-allowed objects are named.
    const fn object(&self) -> (u64, i32, i32) {
        (self.window, self.object, self.child)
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
    /// Whether it was refused as a focus on a menu bar's own object.
    pub(super) menu_bar: bool,
    /// The events it replaced, each by the trace it was heard on.
    pub(super) replaced: Vec<Cause>,
}

/// A flush: the events in their order, and those the caps dropped.
#[derive(Debug)]
pub(crate) struct Flushed {
    pub(super) events: Vec<Rc<Heard>>,
    pub(super) capped: Vec<Cause>,
}

impl Limiter {
    fn counter(&mut self) -> Counter {
        let counter = self.next;
        self.next = Counter(counter.0.saturating_add(1));
        counter
    }

    /// Adds `heard` (`addEvent`, 41 to 80).
    pub(crate) fn add(&mut self, heard: Heard) -> Added {
        let kind = heard.tell.kind;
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
            if matches!(key.object, -1 | -3) && key.child == 0 {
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
    pub(crate) fn flush(self, always: Option<(u64, i32, i32)>) -> Flushed {
        let mut events: Vec<(Counter, Rc<Heard>)> = self.menu.into_iter().collect();
        let mut capped = Vec::new();
        let mut generic: Vec<_> = self.generic.into_iter().collect();
        generic.sort_by(|(_, (one, _)), (_, (other, _))| other.cmp(one));
        let mut per_thread = BTreeMap::<Owner, usize>::new();
        for (key, entry) in generic {
            let count = per_thread.entry(key.thread).or_default();
            let before = *count;
            *count = count.saturating_add(1);
            if before >= MAX_PER_THREAD && always != Some(key.object()) {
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

    /// Every event it holds, each once, by the trace it was heard on.
    pub(crate) fn causes(&self) -> Vec<Cause> {
        let all = self
            .focus
            .values()
            .chain(self.generic.values())
            .chain(&self.menu);
        let mut causes: Vec<Cause> = Vec::new();
        for (_, heard) in all {
            if !causes.contains(&heard.cause) {
                causes.push(heard.cause);
            }
        }
        causes
    }
}

#[cfg(test)]
mod tests;
