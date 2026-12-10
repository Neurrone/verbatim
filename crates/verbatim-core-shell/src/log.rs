//! The levels at which Core's shell writes the reducer's decisions and its
//! children's ends (`docs/design/logging-latency.md`, section 3.4): a
//! defect of Verbatim's own on the defect target, which fails an end-to-end
//! scenario; a lifecycle at info; Core's decisions about requests and
//! entries at debug; its executed entries at trace.

use verbatim_core_rewrite::{Decision, Traced};
use verbatim_model::DEFECT_TARGET;
use verbatim_model::peer::PeerGeneration;
use verbatim_model::peer::end::{ChildEnd, ReaderEnd};

/// How loud a decision is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// A defect, on the defect target.
    Defect,
    /// A reader or the system misbehaving.
    Warn,
    /// A lifecycle.
    Info,
    /// A decision about requests and entries.
    Debug,
    /// An executed entry.
    Trace,
}

/// The level of `decision`.
#[must_use]
pub const fn level(decision: &Decision) -> Level {
    match decision {
        Decision::Defect(_) | Decision::Malformed(..) => Level::Defect,
        Decision::ManyHeld(..) => Level::Warn,
        // Once per start or return to the user's desktop.
        Decision::Ended(..) | Decision::Exited(..) | Decision::NoObject(_) => Level::Info,
        Decision::Entry { .. } | Decision::Runs { .. } => Level::Trace,
        Decision::Late(_)
        | Decision::Untaken(_)
        | Decision::Replaced(_)
        | Decision::WatchEnded(..)
        | Decision::Aborted(..)
        | Decision::Left(_)
        | Decision::GaveUp(..)
        | Decision::NotFocused(_)
        | Decision::Unmade { .. }
        | Decision::Refocused(_)
        | Decision::Unusable(_)
        | Decision::Refused(_)
        | Decision::Dropped(_)
        | Decision::Repeat
        | Decision::Skipped
        | Decision::Faked
        // NVDA's `debugWarning` (`eventHandler.py` 405 to 406).
        | Decision::NoForeground(_)
        // NVDA's limiter logs its cap at debug
        // (`IAccessibleHandler/orderedWinEventLimiter.py` 104 to 105).
        | Decision::Capped => Level::Debug,
    }
}

/// Writes `decision` at its level, with the trace it is about as `trace=`,
/// none for a decision out of any job's turn.
pub fn decision(traced: Traced, decision: &Decision) {
    let trace = match traced {
        Traced::Of(trace) => Some(trace.get()),
        Traced::OutOfTurn => None,
    };
    match level(decision) {
        Level::Defect => {
            tracing::error!(target: DEFECT_TARGET, trace, ?decision, "Core found a defect");
        }
        Level::Warn => tracing::warn!(trace, ?decision, "Core decided"),
        Level::Info => tracing::info!(trace, ?decision, "Core decided"),
        Level::Debug => tracing::debug!(trace, ?decision, "Core decided"),
        Level::Trace => tracing::trace!(trace, ?decision, "Core decided"),
    }
}

/// Whether a child's end is a defect of Verbatim's own: a reader that found
/// Core's frame malformed or a defect in itself, panicked, crashed, or ended
/// with a code no end of a reader's has, since a reader's native crash
/// leaves no line in its own log.
#[must_use]
pub const fn end_is_defect(end: ChildEnd) -> bool {
    matches!(
        end,
        ChildEnd::Deliberate(ReaderEnd::Malformed | ReaderEnd::Defect | ReaderEnd::Panicked)
            | ChildEnd::Crashed(_)
            | ChildEnd::Unknown(_)
    )
}

/// Writes a child's end on the defect target when it is a defect; the
/// reducer's `Decision::Exited` writes every end at info.
pub fn child_end(generation: PeerGeneration, end: ChildEnd) {
    if end_is_defect(end) {
        tracing::error!(target: DEFECT_TARGET, ?generation, ?end, "a child ended at a defect");
    }
}

#[cfg(test)]
mod tests {
    use super::{Level, end_is_defect, level};
    use verbatim_core_rewrite::{Decision, Defect};
    use verbatim_model::peer::PeerGeneration;
    use verbatim_model::peer::end::{ChildEnd, ReaderEnd};

    #[test]
    fn decisions_and_ends_take_their_levels() {
        let generation = PeerGeneration(verbatim_model::peer::fixtures::request(1));
        assert_eq!(level(&Decision::Defect(Defect::StrayWait)), Level::Defect);
        assert_eq!(level(&Decision::Malformed(generation, None)), Level::Defect);
        assert_eq!(level(&Decision::ManyHeld(generation, 9)), Level::Warn);
        let exited = Decision::Exited(generation, ChildEnd::EndedByCore);
        assert_eq!(level(&exited), Level::Info);
        assert_eq!(level(&Decision::Refocused(None)), Level::Debug);
        assert!(!end_is_defect(ChildEnd::Deliberate(ReaderEnd::PipeClosed)));
        assert!(!end_is_defect(ChildEnd::Deliberate(ReaderEnd::ProgramGone)));
        assert!(!end_is_defect(ChildEnd::EndedByCore));
        assert!(end_is_defect(ChildEnd::Deliberate(ReaderEnd::Panicked)));
        assert!(end_is_defect(ChildEnd::Crashed(0xC000_0005)));
        assert!(end_is_defect(ChildEnd::Unknown(1)));
    }
}
