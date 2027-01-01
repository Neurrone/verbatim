//! A progress bar: NVDA's `ProgressBar` (`NVDAObjects/behaviors.py` 40 to 86).

use verbatim_model::State;

use crate::control_behaviours::behaviours::Is;
use crate::machinery::commands_and_events::event_data::{On, ValueChange};
use crate::machinery::commands_and_events::events::{Because, Ended, Verdict};
use crate::machinery::cx::Cx;

/// `event_valueChange`, 43 to 86: a value that is a percentage is not said, as
/// NVDA beeps for it unless the user chose words. One that is no number, or of
/// a bar that is invisible or off the screen, is left to the default (46 to 57).
// TODO(port): the beep, the words and the settings that choose between them,
// and the bars that are not the focus (59 to 86; `docs/roadmap/focus.md`).
#[expect(clippy::missing_errors_doc, reason = "it never fails")]
pub async fn value_change(_cx: &mut Cx, _on: &On, change: &ValueChange) -> Result<Verdict, Ended> {
    let states = change.presented().states();
    let hidden = states.contains(State::Invisible) || states.contains(State::Offscreen);
    let number = |value: &str| {
        value
            .trim_matches(['%', '\0'])
            .trim()
            .parse::<f64>()
            .is_ok()
    };
    Ok(
        if !hidden && change.presented().value().is_some_and(number) {
            Verdict::stop(Because::Overridden(Is::ProgressBar))
        } else {
            Verdict::Pass
        },
    )
}
