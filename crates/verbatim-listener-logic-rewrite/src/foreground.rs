//! A foreground event whose window is not in front yet. NVDA judges it by
//! the foreground at the time it handles it, which comes later; here the
//! MSAA events wait for the window, for a moment at most
//! (`docs/parity/focus-events.md`).

use verbatim_model::WindowHandle;
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::Time;

/// How long events wait for the window.
pub const FOREGROUND_HOLD_US: u64 = 20_000;

/// The events held behind a foreground event, in order.
#[derive(Debug)]
pub(crate) enum Pending<T> {
    /// None is.
    Clear,
    /// These wait for `front` to come to the foreground.
    Holding {
        front: WindowHandle,
        until: Time,
        held: Vec<T>,
    },
}

impl<T> Pending<T> {
    /// Places an MSAA event, with its window and the foreground window as it
    /// arrived, and gives those to tell now. With no window in front, the
    /// window waited for is not in front, as NVDA's 0 is not it
    /// (`IAccessibleHandler/internalWinEventHandler.py` 234 to 240).
    pub(crate) fn place(
        &mut self,
        (kind, window): (EventKind, WindowHandle),
        in_front: Option<WindowHandle>,
        now: Time,
        event: T,
    ) -> Vec<T> {
        let (held, awaited) = match std::mem::replace(self, Self::Clear) {
            Self::Clear => (Vec::new(), None),
            Self::Holding { front, until, held } => (held, Some((front, until))),
        };
        // A newer foreground event is the one waited for.
        let awaited = if kind == EventKind::Foreground {
            Some((window, Time(now.0.saturating_add(FOREGROUND_HOLD_US))))
        } else {
            awaited
        };
        let mut events = held;
        events.push(event);
        match awaited {
            Some((front, until)) if in_front != Some(front) && now < until => {
                *self = Self::Holding {
                    front,
                    until,
                    held: events,
                };
                Vec::new()
            }
            _ => events,
        }
    }

    /// The events whose wait is over.
    pub(crate) fn due(&mut self, now: Time) -> Vec<T> {
        match std::mem::replace(self, Self::Clear) {
            Self::Holding { until, held, .. } if until <= now => held,
            pending @ (Self::Clear | Self::Holding { .. }) => {
                *self = pending;
                Vec::new()
            }
        }
    }

    /// When the wait is over.
    pub(crate) const fn until(&self) -> Option<Time> {
        match self {
            Self::Clear => None,
            Self::Holding { until, .. } => Some(*until),
        }
    }
}
