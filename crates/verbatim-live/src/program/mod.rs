//! A remote program's one call: the program
//! built from its steps' shapes by the emitters ([`emit`]), or the one built
//! for the same shapes before, bound to this run's imports; run; and each
//! of its registers read raw. It decides nothing: which steps run as a
//! program, and what the values mean, are the readers' logic's.

mod emit;
pub mod fields;

use windows::Win32::UI::Accessibility::{IUIAutomationElement, IUIAutomationTextRange};

use verbatim_recording::utf16::Utf16;
use verbatim_uia_rops::{Error, Import, Outcome, ProgramCache, Read, Reg, StrRead, kind};
use verbatim_windows_calls::api::program::{
    CaretAnswer, Got, MoveAnswer, ProgramAnswer, ProgramFailure, RangeGot, SelectionAnswer, Shapes,
    StepAnswer, StepRead, Text, TextAnswer, UnitAnswer, VisibleAnswer,
};

use self::emit::{
    CaretRegisters, Gathered, MoveRegisters, Registers, SelectionRegisters, TextRegisters,
    UnitRegisters, VisibleRegisters,
};

use crate::Range;

/// The programs a client's thread built, by their steps' shapes: a cache
/// of calls that judges nothing.
pub(crate) type Programs = ProgramCache<Shapes, Registers>;

/// Runs the program of `shapes` on `element`'s text with `ranges`
/// imported, and reads each of its registers.
pub(crate) fn run(
    programs: &Programs,
    element: &IUIAutomationElement,
    ranges: &[IUIAutomationTextRange],
    shapes: &Shapes,
) -> Result<ProgramAnswer<Range>, ProgramFailure> {
    let imports = || {
        let ranges = ranges.iter().map(|range| Import::TextRange(range.clone()));
        std::iter::once(Import::Element(element.clone()))
            .chain(ranges)
            .collect()
    };
    let build = |b: &mut verbatim_uia_rops::Builder| {
        let element = b.import_element(element);
        let ranges: Vec<_> = ranges
            .iter()
            .map(|range| b.import_text_range(range))
            .collect();
        emit::program(b, element, &ranges, shapes)
    };
    let (operation, registers) = programs.operation(shapes.clone(), imports, build);
    let outcome = operation.execute().map_err(failure)?;
    let Registers { text, steps } = registers;
    Ok(ProgramAnswer {
        text: got(&outcome, text),
        steps: steps
            .iter()
            .map(|step| StepAnswer {
                ran: step.ran.map(|ran| got(&outcome, ran)),
                read: read(&outcome, &step.read),
            })
            .collect(),
    })
}

/// A failure's kind, with its code.
fn failure(error: Error) -> ProgramFailure {
    match error {
        Error::Unavailable(error) => ProgramFailure::Unavailable(error.code().0),
        Error::Import(error) => ProgramFailure::Import(error.code().0),
        Error::Execute(error) => ProgramFailure::Execute(error.code().0),
        Error::Uia(error) => ProgramFailure::Uia(error.code().0),
        Error::ResultType { operand, error } => ProgramFailure::ResultType {
            operand: operand.0,
            code: error.code().0,
        },
        Error::Unsupported(opcode) => ProgramFailure::Unsupported(opcode.code()),
        Error::MissingResult(operand) => ProgramFailure::MissingResult(operand.0),
        Error::Failed(failure) => ProgramFailure::Failed {
            status: failure.status.value(),
            extended_error: failure.extended_error.0,
            instruction: failure
                .instruction
                .and_then(|index| u32::try_from(index).ok()),
            opcode: failure.opcode.map(verbatim_uia_rops::Opcode::code),
        },
    }
}

fn got<K: Read>(outcome: &Outcome, reg: Reg<K>) -> Got<K::Value> {
    outcome.get(reg).map_err(failure)
}

fn range(outcome: &Outcome, reg: Reg<kind::TextRange>) -> RangeGot<Range> {
    got(outcome, reg).map(|range| range.map(Range))
}

fn text(outcome: &Outcome, reg: Reg<kind::Str>) -> Got<Text> {
    let read = outcome.get_utf16(reg).map_err(failure)?;
    Ok(match read {
        StrRead::Null => None,
        StrRead::Text(units) => Some(Utf16::new(units)),
    })
}

fn texts(outcome: &Outcome, reg: Option<Reg<kind::Str>>) -> Option<Got<Text>> {
    reg.map(|reg| text(outcome, reg))
}

fn unit(outcome: &Outcome, registers: &UnitRegisters) -> UnitAnswer<Range> {
    UnitAnswer {
        start: range(outcome, registers.start),
        range: range(outcome, registers.range),
        text: text(outcome, registers.text),
        before: texts(outcome, registers.before),
    }
}

/// Each register of one step's program, read raw.
fn read(outcome: &Outcome, read: &Gathered) -> StepRead<Range> {
    match read {
        Gathered::Caret(CaretRegisters {
            has,
            range: selection,
            caret,
            empty,
            end,
            from_top,
            before,
            ..
        }) => StepRead::Caret(CaretAnswer {
            has: got(outcome, *has),
            range: range(outcome, *selection),
            caret: range(outcome, *caret),
            empty: got(outcome, *empty),
            end: range(outcome, *end),
            from_top: got(outcome, *from_top),
            before: texts(outcome, *before),
        }),
        Gathered::ReadText(TextRegisters {
            moved,
            first,
            rest,
            found,
            ended,
            span,
            end,
            before,
        }) => StepRead::ReadText(TextAnswer {
            moved: got(outcome, *moved),
            first: unit(outcome, first),
            rest: rest
                .iter()
                .map(|registers| unit(outcome, registers))
                .collect(),
            found: found.iter().map(|found| got(outcome, *found)).collect(),
            ended: ended.iter().map(|ended| got(outcome, *ended)).collect(),
            span: span.map(|(went, asked)| (got(outcome, went), asked)),
            end: range(outcome, *end),
            before: texts(outcome, *before),
        }),
        Gathered::ReadRange(read) => StepRead::ReadRange(text(outcome, *read)),
        Gathered::Select => StepRead::Select,
        Gathered::Visible(VisibleRegisters {
            start,
            end,
            from_top,
            text: shown,
        }) => StepRead::Visible(VisibleAnswer {
            start: range(outcome, *start),
            end: range(outcome, *end),
            from_top: got(outcome, *from_top),
            text: text(outcome, *shown),
        }),
        Gathered::Move(MoveRegisters {
            from,
            to,
            moved,
            before,
        }) => StepRead::Move(MoveAnswer {
            from: range(outcome, *from),
            to: range(outcome, *to),
            moved: got(outcome, *moved),
            before: texts(outcome, *before),
        }),
        Gathered::ComparePoints(order) => StepRead::ComparePoints(got(outcome, *order)),
        Gathered::CompareSelection(SelectionRegisters {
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
        }) => StepRead::CompareSelection(SelectionAnswer {
            start: got(outcome, *start),
            end: got(outcome, *end),
            new_length: got(outcome, *new_length),
            old_length: got(outcome, *old_length),
            start_to_end: got(outcome, *start_to_end),
            end_to_start: got(outcome, *end_to_start),
            new: text(outcome, *new),
            old: text(outcome, *old),
            start_part: text(outcome, *start_part),
            end_part: text(outcome, *end_part),
            whole: *whole,
        }),
    }
}

#[cfg(test)]
mod tests;
