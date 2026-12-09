//! Looking for a caret key's effect (`editableText.py` 121 to 152).

use verbatim_model::peer::Failure;
use verbatim_model::peer::batch::{CaretWait, Done, Op, StepOutcome, Waited};
use verbatim_model::{Compared, DEFECT_TARGET, TextUnit, had_effect};

use super::text::text_of;
use super::{Answered, GONE, Segment, Unanswered};
use crate::arena::Held;
use crate::platform::{Abandoned, End, Platform};
use crate::text::{Miss, Selected, Text};
use crate::worker::Look;

/// How often a look reads again when the caret moved as it read.
const TORN_READS: usize = 3;

impl<P: Platform> Segment<'_, P> {
    /// How the wait that is the next step ended, if it did. A read that
    /// fails shows nothing.
    ///
    /// # Errors
    ///
    /// [`Abandoned`] when a call was refused: the run stops.
    pub(crate) fn look(
        mut self,
        platform: &mut P,
        look: Look,
    ) -> Result<Option<StepOutcome>, Abandoned> {
        let batch = std::sync::Arc::clone(&self.run.batch);
        let next = batch.steps().get(self.run.place());
        let Some(Op::WaitForCaret(step)) = next else {
            // The root gives a look only for a run whose next step waits.
            tracing::error!(target: DEFECT_TARGET, "a look for a step that waits for no caret");
            return Ok(Some(StepOutcome::Failed(Failure::Defect)));
        };
        let shown = self.one(platform, &step.subject).and_then(|node| {
            let Some(Held::Selection(start)) = self.held(step.wait.from.id()) else {
                return Err(GONE);
            };
            effect(
                &mut text_of(platform, &node)?,
                &start,
                &step.wait,
                look.word,
            )
        });
        looked(shown, look.last)
    }
}

/// How a look that `shown` ended its wait, if it did: an effect ends it,
/// and a look that saw none, or whose read failed, looks again unless it
/// is the last, which ends at the bound or fails. Every look's failure is
/// taken here, so logged here, once; a defect was logged where it was
/// found.
fn looked(shown: Answered<bool>, last: bool) -> Result<Option<StepOutcome>, Abandoned> {
    Ok(Some(match shown {
        Ok(true) => StepOutcome::Done(Done::WaitForCaret(Waited::Effect)),
        Ok(false) if last => StepOutcome::Done(Done::WaitForCaret(Waited::Bound)),
        Ok(false) => return Ok(None),
        Err(Unanswered::Failed(why)) => {
            if why != Failure::Defect {
                tracing::debug!(?why, last, "a look's read failed");
            }
            if !last {
                return Ok(None);
            }
            StepOutcome::Failed(why)
        }
        Err(unanswered) => unanswered.outcome()?,
    }))
}

/// Whether the caret shows a key's effect, against the selection as it was. A
/// text with no caret now may have one at the next look.
fn effect<P: Platform>(
    text: &mut Text<'_, P>,
    start: &P::Range,
    wait: &CaretWait,
    word: bool,
) -> Answered<bool> {
    for _ in 0..TORN_READS {
        let Some(now) = text.selected()? else {
            return Ok(false);
        };
        if !had_effect(compare(text, (&now, start), wait, word)?, wait.effect) {
            return Ok(false);
        }
        let Some(again) = text.selected()? else {
            return Ok(false);
        };
        if text.order(&again.caret, &now.caret)?.is_eq() && again.empty == now.empty {
            return Ok(true);
        }
    }
    Ok(false)
}

fn compare<P: Platform>(
    text: &mut Text<'_, P>,
    (now, start): (&Selected<P::Range>, &P::Range),
    wait: &CaretWait,
    word: bool,
) -> Result<Compared, Miss> {
    // A comparison the provider refuses is of two texts, so a move.
    let mut moved = |end| !matches!(text.platform.compare(&now.range, end, start, end), Ok(0));
    let caret_moved = moved(End::Start);
    let selection_moved = caret_moved || moved(End::Finish);
    let line = text.unit_at(&now.caret, TextUnit::Line)?;
    let word = if word && wait.word.is_some() {
        Some(text.unit_at(&now.caret, TextUnit::Word)?.text)
    } else {
        None
    };
    Ok(Compared {
        caret_moved,
        selection_moved,
        beside_changed: beside(&line.text, line.offset) != beside(&wait.line, wait.offset),
        unit_changed: word.is_some() && word != wait.word,
        line_changed: line.text != wait.line,
    })
}

/// The characters just before and at an offset of a line.
fn beside(line: &str, offset: u32) -> (Option<&str>, Option<&str>) {
    // An offset past what a string can hold is past the line's end.
    let offset = usize::try_from(offset).unwrap_or(usize::MAX);
    let offset = verbatim_text::floor_boundary(line, offset);
    let (before, after) = line.split_at(offset);
    let last = verbatim_text::graphemes(before).pop();
    let next = verbatim_text::graphemes(after).into_iter().next();
    (
        last.and_then(|range| before.get(range)),
        next.and_then(|range| after.get(range)),
    )
}

#[cfg(test)]
mod tests {
    use verbatim_model::peer::batch::Missing;
    use verbatim_model::peer::{AppFailure, Failure};

    use super::looked;
    use crate::execute::Unanswered;
    use crate::scripted::logged;

    const FAILED: Failure = Failure::Call(AppFailure::TimedOut);

    /// A look that sees the key's effect ends the wait; one that sees none,
    /// as a text with no caret shows none, or whose read failed, looks again
    /// until the last, which ends at the bound or fails; a subject gone ends
    /// it at once (`nvda/source/editableText.py` 121 to 152, whose wait
    /// reads the caret again until its timeout).
    #[test]
    fn a_look_ends_its_wait_at_an_effect_or_its_last_look() {
        let cases = [
            (Ok(true), false, "Ok(Some(Done(WaitForCaret(Effect))))"),
            (Ok(true), true, "Ok(Some(Done(WaitForCaret(Effect))))"),
            (Ok(false), false, "Ok(None)"),
            (Ok(false), true, "Ok(Some(Done(WaitForCaret(Bound))))"),
            (Err(Unanswered::Failed(FAILED)), false, "Ok(None)"),
            (
                Err(Unanswered::Failed(FAILED)),
                true,
                "Ok(Some(Failed(Call(TimedOut))))",
            ),
            (Err(Unanswered::Abandoned), true, "Err(Abandoned)"),
            (
                Err(Unanswered::NotThere(Missing::Object)),
                false,
                "Ok(Some(NotThere(Object)))",
            ),
        ];
        for (shown, last, ended) in cases {
            let case = format!("{shown:?} last {last}");
            let failed = matches!(shown, Err(Unanswered::Failed(_)));
            let (got, lines) = logged(|| looked(shown, last));
            assert_eq!(format!("{got:?}"), ended, "{case}");
            // Each failure is logged once, the last look's included.
            assert_eq!(lines.len(), usize::from(failed), "{case}");
        }
    }
}
