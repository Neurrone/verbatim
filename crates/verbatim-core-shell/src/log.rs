//! How Core's shell writes what a person reads of Core's work: the
//! reducer's decisions, each as its severity says (`Decision::severity`),
//! its children's ends (`docs/design/logging-latency.md`, section 3.4) and
//! the gestures. A defect of Verbatim's own fails an end-to-end scenario.

use verbatim_core_rewrite::{Decision, Severity, Traced};
use verbatim_core_shell_logic::ExitRead;
use verbatim_input::HookedKey;
use verbatim_live::core_shell::door::run::{ProcessName, ended};
use verbatim_log::{self as log, Category};
use verbatim_protocol::peer::PeerGeneration;
use verbatim_protocol::peer::end::{ChildEnd, ReaderEnd};

/// Writes `decision` at its severity, with the trace it is about, none for a decision out of any job's turn.
pub fn decision(traced: Traced, decision: &Decision) {
    let trace = match traced {
        Traced::Of(trace) => Some(trace.get()),
        Traced::OutOfTurn => None,
    };
    match decision.severity() {
        Severity::Defect => {
            log::defect!(Category::Events, trace, ?decision, "Core found a defect");
        }
        Severity::Warning => {
            log::warning!(Category::Events, trace, ?decision, "Core decided");
        }
        Severity::Info => log::info!(Category::Processes, trace, ?decision, "Core decided"),
        Severity::DebugWarning => {
            log::handled!(Category::Events, trace, ?decision, "Core decided");
        }
        Severity::Debug => log::debug!(Category::Events, trace, ?decision, "Core decided"),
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

/// Writes a child's end when it is a defect; the
/// reducer's `Decision::Exited` writes every end as information.
pub fn child_end(generation: PeerGeneration, end: ChildEnd) {
    if end_is_defect(end) {
        log::defect!(
            Category::Processes,
            ?generation,
            ?end,
            "a child ended at a defect"
        );
    }
}

/// Whether a reader that ended so wrote its log's closing line before it
/// exited (`docs/design/logging-latency.md`, section 3.4): a panic never
/// waits for the log's writer, and a failed start ends before its shell
/// runs.
const fn closes_its_log(end: ChildEnd) -> bool {
    match end {
        ChildEnd::Deliberate(end) => match end {
            ReaderEnd::PipeClosed
            | ReaderEnd::PipeBroke
            | ReaderEnd::Malformed
            | ReaderEnd::Defect
            | ReaderEnd::ProgramGone => true,
            ReaderEnd::StartFailed | ReaderEnd::Panicked => false,
        },
        ChildEnd::EndedByCore | ChildEnd::Crashed(_) | ChildEnd::Unknown(_) | ChildEnd::Unread => {
            false
        }
    }
}

/// Says that the child `name` ended deliberately, when the code `read` of
/// its exit is of an end that closes its log, which the end-to-end harness
/// then looks for.
pub fn exit_read(name: &ProcessName, read: &ExitRead) {
    if let ExitRead::Code(code) = read
        && closes_its_log(ChildEnd::parse(*code))
    {
        ended(name);
    }
}

/// Writes the gesture `key` raised or completed, as NVDA logs one
/// (`nvda/source/inputCore.py`, `executeGesture`), and nothing for a key
/// that is none.
pub fn gesture(key: &HookedKey) {
    let decision = key.decision();
    if key.event().pressed
        && let Some(raised) = decision.emitted().or(decision.observed())
    {
        log::io!(
            Category::Keyboard,
            repeat = raised.repeat,
            "input {}",
            raised.gesture
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{closes_its_log, end_is_defect};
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
        assert_eq!(
            Decision::ManyHeld(generation, 9).severity(),
            Severity::Warning
        );
        let exited = Decision::Exited(generation, ChildEnd::EndedByCore);
        assert_eq!(exited.severity(), Severity::Info);
        assert_eq!(
            Decision::DialogTextTooLong.severity(),
            Severity::DebugWarning
        );
        assert_eq!(Decision::Refocused(None).severity(), Severity::Debug);
        assert!(!end_is_defect(ChildEnd::Deliberate(ReaderEnd::PipeClosed)));
        assert!(!end_is_defect(ChildEnd::Deliberate(ReaderEnd::ProgramGone)));
        assert!(!end_is_defect(ChildEnd::EndedByCore));
        assert!(end_is_defect(ChildEnd::Deliberate(ReaderEnd::Panicked)));
        assert!(end_is_defect(ChildEnd::Crashed(0xC000_0005)));
        assert!(end_is_defect(ChildEnd::Unknown(1)));
    }

    /// The ends whose process calls `log::finish`, and no other: an end by
    /// force, a panic and a failed start leave no closing line.
    #[test]
    fn only_an_end_that_finishes_its_log_is_said_deliberate() {
        let closing: Vec<ReaderEnd> = ReaderEnd::ALL
            .into_iter()
            .filter(|end| closes_its_log(ChildEnd::Deliberate(*end)))
            .collect();
        assert_eq!(
            closing,
            [
                ReaderEnd::PipeClosed,
                ReaderEnd::PipeBroke,
                ReaderEnd::Malformed,
                ReaderEnd::Defect,
                ReaderEnd::ProgramGone,
            ]
        );
        for end in [
            ChildEnd::EndedByCore,
            ChildEnd::Crashed(0xC000_0005),
            ChildEnd::Unknown(1),
            ChildEnd::Unread,
        ] {
            assert!(!closes_its_log(end), "{end:?}");
        }
    }
}
