//! How Core's shell writes the reducer's decisions, each at its severity
//! (`Decision::severity`), and its children's ends
//! (`docs/design/logging-latency.md`, section 3.4): a defect of Verbatim's
//! own on the defect target, which fails an end-to-end scenario.

use verbatim_core_rewrite::{Decision, Severity, Traced};
use verbatim_model::DEFECT_TARGET;
use verbatim_protocol::peer::PeerGeneration;
use verbatim_protocol::peer::end::ChildEnd;

/// Writes `decision` at its severity, with the trace it is about as
/// `trace=`, none for a decision out of any job's turn.
pub fn decision(traced: Traced, decision: &Decision) {
    let trace = match traced {
        Traced::Of(trace) => Some(trace.get()),
        Traced::OutOfTurn => None,
    };
    match decision.severity() {
        Severity::Defect => {
            tracing::error!(target: DEFECT_TARGET, trace, ?decision, "Core found a defect");
        }
        Severity::Warn => tracing::warn!(trace, ?decision, "Core decided"),
        Severity::Info => tracing::info!(trace, ?decision, "Core decided"),
        Severity::Debug => tracing::debug!(trace, ?decision, "Core decided"),
        Severity::Trace => tracing::trace!(trace, ?decision, "Core decided"),
    }
}

/// Whether a child's end is a defect of Verbatim's own: a reader that found
/// Core's frame malformed or a defect in itself, panicked, crashed, or ended
/// with a code no end of a reader's has, since a reader's native crash
/// leaves no line in its own log.
#[must_use]
pub const fn end_is_defect(end: ChildEnd) -> bool {
    end.is_defect()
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
    use super::end_is_defect;
    use verbatim_core_rewrite::{Decision, Defect, Severity};
    use verbatim_protocol::peer::PeerGeneration;
    use verbatim_protocol::peer::end::{ChildEnd, ReaderEnd};

    #[test]
    fn decisions_and_ends_take_their_severities() {
        let generation = PeerGeneration(verbatim_protocol::peer::fixtures::request(1));
        assert_eq!(
            Decision::Defect(Defect::StrayWait).severity(),
            Severity::Defect
        );
        assert_eq!(
            Decision::Malformed(generation, None).severity(),
            Severity::Defect
        );
        assert_eq!(Decision::ManyHeld(generation, 9).severity(), Severity::Warn);
        let exited = Decision::Exited(generation, ChildEnd::EndedByCore);
        assert_eq!(exited.severity(), Severity::Info);
        assert_eq!(Decision::Refocused(None).severity(), Severity::Debug);
        assert!(!end_is_defect(ChildEnd::Deliberate(ReaderEnd::PipeClosed)));
        assert!(!end_is_defect(ChildEnd::Deliberate(ReaderEnd::ProgramGone)));
        assert!(!end_is_defect(ChildEnd::EndedByCore));
        assert!(end_is_defect(ChildEnd::Deliberate(ReaderEnd::Panicked)));
        assert!(end_is_defect(ChildEnd::Crashed(0xC000_0005)));
        assert!(end_is_defect(ChildEnd::Unknown(1)));
    }
}
