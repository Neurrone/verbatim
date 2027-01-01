//! What NVDA's pump sorts: the unsorted events, the MSAA events Core has heard
//! and no pump has yet sorted, in NVDA's limiter with #3831's deferral, both
//! `IAccessibleHandler`'s ([`msaa_events`](super::msaa_events)). When a pump
//! runs is decided by [`order`](crate::machinery::jobs::order), whose request
//! for one holds these, so that none is heard without one.

use std::time::Duration;

use verbatim_protocol::cause::Cause;
use verbatim_protocol::peer::{EventKind, PeerGeneration};

use super::msaa_events::internal_win_event_handler::{Defer, DeferTries, Deferral, InFront};
use super::msaa_events::ordered_win_event_limiter::{Added, Heard, Limiter};
use crate::machinery::reducer::InUse;

/// `PUMP_MAX_DELAY` (`core.py` 55): a delayed pump runs at most this long
/// after its timer starts.
pub(crate) const PUMP_MAX_DELAY: Duration = Duration::from_millis(10);

/// The MSAA events no pump has sorted yet: those of the listener's generation
/// `of`, in NVDA's limiter, with #3831's deferral.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct Unsorted {
    of: PeerGeneration,
    limiter: Limiter,
    defer: Defer,
}

impl Unsorted {
    /// `unsorted`, if any, with `heard`, an MSAA tell of the listener `of`,
    /// added to it, as NVDA's callback adds it to the limiter and then asks
    /// for a pump (`internalWinEventHandler.py` 164 to 193): a foreground sets
    /// #3831's deferral on its window.
    pub(in crate::machinery) fn with(
        unsorted: Option<Self>,
        of: PeerGeneration,
        heard: Heard,
    ) -> (Self, Added) {
        let mut unsorted = unsorted.unwrap_or_else(|| Self {
            of,
            limiter: Limiter::default(),
            defer: Defer::None,
        });
        if heard.tell().event.kind() == EventKind::Foreground {
            unsorted.defer = Defer::Until {
                window: heard.tell().ids.window,
                tries: DeferTries::Never,
            };
        }
        let added = unsorted.limiter.add(heard);
        (unsorted, added)
    }

    /// What began the trace of the oldest, `None` when there is none.
    pub(in crate::machinery) fn oldest(&self) -> Option<Cause> {
        self.limiter.oldest()
    }

    /// What a drain does first about #3831's deferral.
    pub(in crate::machinery) const fn deferral(&self) -> Deferral {
        self.defer.deferral()
    }

    /// The deferral judged with `front` in front ([`Defer::judged`]).
    pub(in crate::machinery) fn judge_defer(&mut self, front: InFront) -> Deferral {
        self.defer.judged(front)
    }

    /// Whether the listener `of` told them.
    pub(in crate::machinery) fn is_of(&self, of: PeerGeneration) -> bool {
        self.of == of
    }

    /// The trace each was heard on.
    pub(in crate::machinery) fn causes(&self) -> Vec<Cause> {
        self.limiter.causes()
    }

    /// The listener that told them, and the limiter that holds them.
    pub(super) fn into_parts(self) -> (PeerGeneration, Limiter) {
        (self.of, self.limiter)
    }

    /// Whether a focus or a foreground heard after the event of `read`, told of
    /// a window that `in_use` holds, is among them.
    pub(in crate::machinery) fn focus_after(&self, read: Cause, in_use: &InUse) -> bool {
        self.limiter
            .focus_told_after(read.stepped(), |tell| in_use.holds_event(tell))
    }
}
