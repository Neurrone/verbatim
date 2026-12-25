//! Reading a program's answer into what each step's call gatherer reads
//! ([`Raw`]), with the text adapter's own rules for the values: a null
//! string is empty, as a call's is, and a null range is no answer.

use std::fmt;

use verbatim_model::SelectionDifference;
use verbatim_protocol::peer::Time;
use verbatim_windows_calls::api::program::{
    CaretAnswer, FieldsAnswer, Got, MoveAnswer, ProgramFailure, RangeGot, SelectionAnswer,
    StepRead, Text, TextAnswer, UnitAnswer, VisibleAnswer,
};

use crate::execute::{CaretRead, FormattedRead, MoveRead, Raw, TextRead, VisibleRead};
use crate::platform::Apis;
use crate::selection::{Ends, Part, difference};
use crate::text::{RangeRead, Unit, char_count, range_text, reads_ahead};
use verbatim_windows_calls::api::Missed;

/// Why a step's registers are no read of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unread {
    /// A register gave no value.
    Failed(ProgramFailure),
    /// A range register held a null.
    NullRange,
    /// A unit after the first was not found, though the one before it had
    /// a next.
    UnitMissing,
    /// A text's controls and formatting are no list of its pieces.
    NoList,
    /// A run read no part of a text that another could go on from.
    NoProgress,
    /// A control of a text gives no runtime id, by which a program knows one.
    NoRuntimeId,
    /// A run had no room for the controls around a text.
    TooDeep,
    /// A read the replay's recording does not answer, a miss its source
    /// listed; never live.
    Missed(Missed),
}

impl fmt::Display for Unread {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Failed(failure) => failure.fmt(f),
            Self::NullRange => f.write_str("a range result is null"),
            Self::UnitMissing => f.write_str("a unit after one with a next was not found"),
            Self::NoList => f.write_str("the controls and the text are not those of the pieces"),
            Self::NoRuntimeId => f.write_str("a control gives no runtime id"),
            Self::TooDeep => f.write_str("a text is in more controls than a run has room for"),
            Self::NoProgress => f.write_str(
                "a run left nothing to go on from, or the page changed since the run before",
            ),
            Self::Missed(_) => f.write_str("the recording does not answer a read"),
        }
    }
}

impl From<ProgramFailure> for Unread {
    fn from(failure: ProgramFailure) -> Self {
        Self::Failed(failure)
    }
}

type Decoded<T> = Result<T, Unread>;

/// A range register's range.
fn range<R>(got: RangeGot<R>) -> Decoded<R> {
    got?.ok_or(Unread::NullRange)
}

/// A string register's text as the provider gave it; a null, which a
/// provider may give for an empty string, is empty, as a call's is.
fn utf16(got: Got<Text>) -> Decoded<Vec<u16>> {
    Ok(match got? {
        Some(text) => text.units().to_vec(),
        None => Vec::new(),
    })
}

/// The characters before a point, from the text before it.
fn counted(before: Option<Got<Text>>) -> Decoded<Option<u32>> {
    before
        .map(|before| utf16(before).map(|text| char_count(&text)))
        .transpose()
}

/// What a step read, `began` being when its program was sent.
///
/// # Errors
///
/// [`Unread`] when its registers are no read of it.
pub fn raw<A: Apis>(
    read: StepRead<A::Range, A::Element>,
    began: Time,
) -> Decoded<Raw<A::Range, A::Element>> {
    Ok(match read {
        StepRead::Caret(caret) => Raw::Caret(read_caret(caret)?),
        StepRead::ReadText(text) => Raw::ReadText(read_text::<A>(text)?),
        StepRead::ReadRange(text) => Raw::ReadRange(RangeRead::of(&utf16(text)?)),
        StepRead::Select => Raw::Select(began),
        StepRead::Visible(VisibleAnswer {
            start,
            end,
            from_top,
            text,
        }) => Raw::Visible(VisibleRead {
            start: range(start)?,
            end: range(end)?,
            at_text_start: from_top? == 0,
            text: range_text(&utf16(text)?).0,
        }),
        StepRead::Move(MoveAnswer {
            from,
            to,
            moved,
            before,
        }) => Raw::Move(MoveRead {
            from: range(from)?,
            to: range(to)?,
            moved: moved?,
            char_offset: counted(before)?,
        }),
        StepRead::ComparePoints(order) => Raw::ComparePoints(order?.cmp(&0)),
        StepRead::CompareSelection(compared) => Raw::CompareSelection(read_difference(compared)?),
        // The plan has it after its text, which takes it ([`with_fields`]).
        StepRead::Fields(_)
        // Of a program of their own, which answers no step.
        | StepRead::ReadOnly(_)
        | StepRead::Selected(_) => return Err(Unread::NoList),
    })
}

/// `text`, the last step read, with the controls and formatting of its first
/// unit.
pub(super) fn with_fields<R, E>(
    text: Option<Raw<R, E>>,
    fields: FieldsAnswer<R, E>,
    began: Time,
) -> Decoded<Raw<R, E>> {
    match text {
        Some(Raw::ReadText(text)) => Ok(Raw::Formatted(Box::new(FormattedRead {
            text,
            fields,
            began,
        }))),
        _ => Err(Unread::NoList),
    }
}

fn read_caret<R>(caret: CaretAnswer<R>) -> Decoded<Option<CaretRead<R>>> {
    let CaretAnswer {
        has,
        range: selection,
        caret,
        empty,
        end,
        from_top,
        before,
    } = caret;
    if !has? {
        return Ok(None);
    }
    let ends = if empty? {
        None
    } else {
        let at_start = from_top? == 0;
        Some((range(end)?, at_start))
    };
    Ok(Some(CaretRead {
        selection: range(selection)?,
        caret: range(caret)?,
        char_offset: counted(before)?,
        ends,
    }))
}

/// As `Text::difference` reads it by calls.
fn read_difference(compared: SelectionAnswer) -> Decoded<SelectionDifference> {
    let SelectionAnswer {
        start,
        end,
        new_length,
        old_length,
        start_to_end,
        end_to_start,
        new,
        old,
        start_part,
        end_part,
        whole,
    } = compared;
    let (start, end) = (start?.cmp(&0), end?.cmp(&0));
    if start.is_eq() && end.is_eq() {
        return Ok(SelectionDifference::Unchanged);
    }
    let ends = Ends {
        start,
        end,
        new_empty: new_length? == 0,
        old_empty: old_length? == 0,
        start_to_end: start_to_end?.cmp(&0),
        end_to_start: end_to_start?.cmp(&0),
    };
    difference(ends, whole, |part| {
        utf16(match part {
            Part::New => new.clone(),
            Part::Old => old.clone(),
            Part::StartOut | Part::StartIn => start_part.clone(),
            Part::EndOut | Part::EndIn => end_part.clone(),
        })
    })
}

fn read_text<A: Apis>(text: TextAnswer<A::Range>) -> Decoded<TextRead<A::Range>> {
    let TextAnswer {
        moved,
        first,
        rest,
        found,
        ended,
        span,
        end,
        before,
    } = text;
    let mut first = unit::<A>(first)?;
    if let Some((went, asked)) = span {
        // `Text::span`: the span is the text's last when its end could
        // not move as far as asked.
        first.last = went? < asked;
    }
    // As `Text::units` reads ahead: stop once enough is read, and mark the
    // last unit read when it has no next.
    let mut read = first.text.len();
    let mut units = vec![first];
    for ((registers, found), ended) in rest.into_iter().zip(found).zip(ended) {
        if !reads_ahead(read) {
            break;
        }
        if ended? {
            if let Some(last) = units.last_mut() {
                last.last = true;
            }
            break;
        }
        if !found? {
            return Err(Unread::UnitMissing);
        }
        let next = unit::<A>(registers)?;
        read = read.saturating_add(next.text.len());
        units.push(next);
    }
    Ok(TextRead {
        units,
        end: range(end)?,
        moved: moved?,
        char_offset: counted(before)?,
    })
}

/// One unit, as `Text::unit_of` and `Text::unit_at` make it.
fn unit<A: Apis>(registers: UnitAnswer<A::Range>) -> Decoded<Unit<A::Range>> {
    let UnitAnswer {
        start,
        range: whole,
        text,
        before,
    } = registers;
    let text = utf16(text)?;
    let found = Unit::read(range(start)?, range(whole)?, &text);
    Ok(match before {
        Some(before) => found.at_offset(&utf16(before)?),
        None => found,
    })
}

#[cfg(test)]
#[path = "read_tests.rs"]
mod tests;
