//! How a length of time the messages carry is told.

use super::*;

/// A failure message shows a length of time, in microseconds on the wire, in
/// milliseconds to a tenth.
#[test]
fn a_window_not_in_front_is_told_of_with_its_limit_in_milliseconds() {
    assert_eq!(
        ForegroundOutcome::NotInFront {
            limit_us: 5_000_050
        }
        .describe(),
        "SetForegroundWindow accepted it, but it was not in front within 5000.1 ms"
    );
}
