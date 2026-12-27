//! The report of a turn of Core's thread that ran past the Core activity
//! limit (`verbatim_model::CORE_ACTIVITY_LIMIT`): a budget overrun,
//! logged as a warning under the turn's trace, and never given a longer
//! limit (`books/dev/src/explanation/design/containment.md`, "Keys around a
//! stuck Core").

use std::num::NonZeroU64;

use verbatim_log::{self as log, Category, SpanKind};
use verbatim_model::{CORE_ACTIVITY_LIMIT, CoreThread, Tenths, TraceId};

/// Logs the turn `ended`, as the busy stamp held it when the counter read
/// `counter` at `frequency` counts a second, if it ran past the Core
/// activity limit, under `trace`, the first trace the turn made an effect
/// for.
pub(super) fn report(
    ended: CoreThread,
    (counter, frequency): (u64, NonZeroU64),
    trace: Option<TraceId>,
) {
    let Some(took) = ended
        .busy_for(counter, frequency)
        .filter(|took| *took > CORE_ACTIVITY_LIMIT)
    else {
        return;
    };
    log::under(SpanKind::Effect, trace, || {
        log::warning!(
            Category::Processes,
            took_ms = %Tenths::of(took),
            limit_ms = %Tenths::of(CORE_ACTIVITY_LIMIT),
            "a turn of Core's thread ran past the Core activity limit"
        );
    });
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use verbatim_log::LineKind;
    use verbatim_model::{Origin, TraceId};

    use super::*;

    const FREQUENCY: NonZeroU64 = NonZeroU64::new(10_000_000).unwrap();

    fn trace() -> TraceId {
        TraceId::new(Origin::Core(NonZeroU32::MIN), NonZeroU64::new(12).unwrap())
    }

    /// A turn past the limit is one warning under its trace, saying how
    /// long it took in milliseconds; a turn within it, or none, logs
    /// nothing.
    #[test]
    fn a_turn_past_the_limit_is_one_warning_under_its_trace() {
        let since = CoreThread::of_stamp(100);
        let ((), logged) = verbatim_test_log::logged(|| {
            report(since, (100 + 15_000_000, FREQUENCY), Some(trace()));
            report(since, (100 + 10_000_000, FREQUENCY), Some(trace()));
            report(CoreThread::Waiting, (u64::MAX, FREQUENCY), Some(trace()));
        });
        let logged: Vec<_> = logged
            .iter()
            .map(|line| {
                (
                    line.kind,
                    line.message.as_str(),
                    line.fields.clone(),
                    line.trace,
                )
            })
            .collect();
        assert_eq!(
            logged,
            [(
                LineKind::Warning,
                "a turn of Core's thread ran past the Core activity limit",
                vec![
                    ("took_ms", "1500.0".to_owned()),
                    ("limit_ms", "1000.0".to_owned())
                ],
                Some(trace())
            )]
        );
    }
}
