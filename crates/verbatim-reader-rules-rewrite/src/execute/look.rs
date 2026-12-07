//! Looking for a caret key's effect (`editableText.py` 121 to 152).

use verbatim_model::peer::batch::{CaretWait, Done, Op, StepOutcome, Waited};
use verbatim_model::{Compared, TextUnit, had_effect};

use super::text::text_of;
use super::{Answered, GONE, Segment, Unanswered};
use crate::arena::Held;
use crate::platform::{End, Platform};
use crate::text::{Miss, Selected, Text};
use crate::worker::Look;

/// How often a look reads again when the caret moved as it read.
const TORN_READS: usize = 3;

impl<P: Platform> Segment<'_, P> {
    /// How the wait that is the next step ended, if it did. A read that
    /// fails shows nothing.
    pub(crate) fn look(mut self, platform: &mut P, look: Look) -> Option<StepOutcome> {
        let batch = std::sync::Arc::clone(&self.run.batch);
        let next = batch.steps().get(self.run.place());
        let Some(Op::WaitForCaret(step)) = next.map(|step| &step.op) else {
            return Some(StepOutcome::Failed);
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
        Some(match shown {
            Ok(true) => StepOutcome::Done(Done::WaitForCaret(Waited::Effect)),
            Ok(false) if look.last => StepOutcome::Done(Done::WaitForCaret(Waited::Bound)),
            Err(Unanswered::Failed) if look.last => StepOutcome::Failed,
            Ok(false) | Err(Unanswered::Failed) => return None,
            Err(unanswered) => unanswered.into(),
        })
    }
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
