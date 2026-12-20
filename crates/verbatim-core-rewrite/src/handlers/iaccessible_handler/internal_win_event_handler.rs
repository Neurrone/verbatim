//! #3831's deferral of the MSAA events while a foreground's window is not yet
//! in front (`IAccessibleHandler/internalWinEventHandler.py` 164 to 182, 233
//! to 263). The hook and its callback's filters are the listener's.

use verbatim_model::WindowHandle;

use crate::WorkFailed;

/// `MAX_FOREGROUND_DEFERS` (`internalWinEventHandler.py` 30).
const MAX_DEFERS: DeferTries = DeferTries::Twice;

/// #3831: the foreground event's window that is not yet in front, which
/// holds the drain back for at most two pumps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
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
