//! A remote program's one call: the program
//! built from its steps' shapes by the emitters ([`emit`]), or the one built
//! for the same shapes before, bound to this run's imports; run; and each
//! of its registers read raw. It decides nothing: which steps run as a
//! program, and what the values mean, are the readers' logic's.

mod cost;
pub mod elements;
mod emit;
pub mod fields;
mod pieces;
mod steps;

use windows::Win32::Foundation::E_NOINTERFACE;
use windows::Win32::System::Variant::{
    VARENUM, VT_ARRAY, VT_BOOL, VT_BSTR, VT_I4, VT_I8, VT_R8, VT_UI2, VT_UI4, VT_UNKNOWN,
    VT_VARIANT,
};
use windows::Win32::UI::Accessibility::{IUIAutomationElement, IUIAutomationTextRange};

use verbatim_recording::raw::{F64Bits, Raw, RawAnswer};
use verbatim_recording::utf16::Utf16;
use verbatim_uia_rops::{Error, Import, Outcome, ProgramCache, Read, Reg, StrRead, Value, kind};
use verbatim_windows_calls::api::program::{
    FieldsAnswer, FieldsFrame, Got, Header, ProgramAnswer, ProgramFailure, RangeGot, ReadOnly,
    Shape, Shapes, StepAnswer, Text, UnitAnswer,
};
use verbatim_windows_calls::api::uia::UiaPropertyId;

use self::emit::Registers;
use self::steps::{UnitRegisters, read};
use crate::{Element, Range};
use verbatim_uia::ById;

/// The programs a client's thread built, by their steps' shapes: a cache
/// of calls that judges nothing.
pub(crate) type Programs = ProgramCache<Shapes, Registers>;

/// The programs that read headers, by how many and what is cached of each.
pub(crate) type HeaderPrograms = ProgramCache<(usize, Vec<UiaPropertyId>), Reg<kind::Array>>;

/// Runs the program of `shapes` on `element`'s text with `ranges`
/// imported, and reads each of its registers.
pub(crate) fn run(
    programs: &Programs,
    element: &IUIAutomationElement,
    ranges: &[IUIAutomationTextRange],
    shapes: &Shapes,
    held: &dyn Fn(ById) -> Element,
) -> Result<ProgramAnswer<Range, Element>, ProgramFailure> {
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
    let (operation, registers) = if shapes.recur() {
        programs.operation(shapes.clone(), imports, build)
    } else {
        let mut b = verbatim_uia_rops::Builder::new();
        let registers = build(&mut b);
        (b.finish(), registers)
    };
    let outcome = operation.execute().map_err(failure)?;
    let Registers { text, steps } = registers;
    Ok(ProgramAnswer {
        text: got(&outcome, text),
        steps: steps
            .iter()
            .zip(shapes)
            .map(|(step, shape)| StepAnswer {
                ran: step.ran.map(|ran| got(&outcome, ran)),
                read: {
                    // What the program put in an element's cache.
                    let properties: &[_] = if let Shape::Fields(asked) = shape {
                        &asked.properties
                    } else {
                        &[]
                    };
                    let held = Held {
                        properties,
                        by: held,
                    };
                    read(&outcome, &step.read, &held)
                },
            })
            .collect(),
    })
}

/// Runs the program that reads `headers`, each with `properties` cached and its
/// text: none for one that it could not read.
pub(crate) fn headers(
    programs: &HeaderPrograms,
    headers: &[IUIAutomationElement],
    properties: &[UiaPropertyId],
    held: &dyn Fn(ById) -> Element,
) -> Result<Vec<Header<Element>>, ProgramFailure> {
    let key = (headers.len(), properties.to_vec());
    let imports = || headers.iter().cloned().map(Import::Element).collect();
    let (operation, told) = programs.operation(key, imports, |b| {
        let headers: Vec<_> = headers
            .iter()
            .map(|header| b.import_element(header))
            .collect();
        elements::headers(b, &headers, properties)
    });
    let outcome = operation.execute().map_err(failure)?;
    list(&outcome, told, |told| {
        elements::header(told, properties, held)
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

/// The properties asked of a step's elements, and how one is held.
struct Held<'a> {
    properties: &'a [UiaPropertyId],
    by: &'a dyn Fn(ById) -> Element,
}

/// The registers of a range's controls and formatting.
fn fields_of(
    outcome: &Outcome,
    registers: &fields::Registers,
    held: &Held<'_>,
) -> FieldsAnswer<Range, Element> {
    FieldsAnswer {
        ended: got(outcome, registers.ended).and_then(|code| {
            fields::end(code).ok_or(ProgramFailure::ResultType {
                operand: registers.ended.id().0,
                code: E_NOINTERFACE.0,
            })
        }),
        pieces: list(outcome, registers.pieces, |value| {
            int(&value).and_then(fields::piece)
        }),
        elements: got(outcome, registers.elements).and_then(|elements| {
            let lacks = got(outcome, registers.lacks)?;
            let all = elements::answered(elements, &lacks, held.properties);
            let all = all.ok_or(ProgramFailure::ResultType {
                operand: registers.elements.id().0,
                code: E_NOINTERFACE.0,
            })?;
            let held = |element: Option<ById>| element.map(held.by);
            Ok(all.into_iter().map(held).collect())
        }),
        read_only: list(outcome, registers.read_only, |value| read_only(&value)),
        selected: list(outcome, registers.selected, |value| {
            Some((!matches!(value, Value::Null)).then(|| attribute(value)))
        }),
        texts: list(outcome, registers.texts, |value| {
            if let Value::String(units) = value {
                return Some(Some(Utf16::new(units)));
            }
            matches!(value, Value::Null).then_some(None)
        }),
        formats: list(outcome, registers.formats, |value| {
            if let Value::Array(values) = value {
                return Some(Ok(values.into_iter().map(attribute).collect()));
            }
            int(&value).map(Err)
        }),
        reached: range(outcome, registers.reached),
        frames: list(outcome, registers.frames, frame),
    }
}

/// Whether a document is read-only, as [`elements::document`] tells it.
fn read_only(told: &Value) -> Option<ReadOnly> {
    if let Value::Bool(read_only) = told {
        return Some(Some(Ok(*read_only)));
    }
    if matches!(told, Value::Null) {
        return Some(None);
    }
    int(told).map(|code| Some(Err(code)))
}

/// One value of any type, as `read` has it; one it does not know is of another type
/// than its register's.
fn one<T>(outcome: &Outcome, reg: Reg<kind::Any>, read: impl FnOnce(Value) -> Option<T>) -> Got<T> {
    read(got(outcome, reg)?).ok_or(ProgramFailure::ResultType {
        operand: reg.id().0,
        code: E_NOINTERFACE.0,
    })
}

/// A range that was being read, as the program keeps it.
fn frame(value: Value) -> Option<FieldsFrame<Range>> {
    let Value::Array(values) = value else {
        return None;
    };
    // Its range is taken, not copied, so the list is read in order.
    let mut values = values.into_iter();
    match (values.next(), values.next(), values.next(), values.next()) {
        (Some(Value::TextRange(range)), Some(Value::Uint(next)), Some(Value::Uint(size)), None) => {
            Some(FieldsFrame {
                range: Range(range),
                next,
                size,
            })
        }
        _ => None,
    }
}

const fn int(value: &Value) -> Option<i32> {
    if let Value::Int(value) = value {
        Some(*value)
    } else {
        None
    }
}

/// A list register, each item as `item` has it; one it does not know makes the
/// list another type than its register's.
fn list<T>(
    outcome: &Outcome,
    reg: Reg<kind::Array>,
    item: impl Fn(Value) -> Option<T>,
) -> Got<Vec<T>> {
    let items = got(outcome, reg)?;
    let items: Option<Vec<T>> = items.into_iter().map(item).collect();
    items.ok_or(ProgramFailure::ResultType {
        operand: reg.id().0,
        code: E_NOINTERFACE.0,
    })
}

/// An attribute's value as the call that reads it gives it
/// ([`verbatim_uia::raw_variant`]). The program answers null for one not
/// supported, and for one still mixed where nothing is split.
fn attribute(value: Value) -> Raw {
    let (vt, v) = typed(value);
    Raw::Variant(Box::new(RawAnswer { vt: vt.0, v }))
}

/// The type and the content that [`attribute`] tells: no content of a type that the
/// readers do not read.
fn typed(value: Value) -> (VARENUM, Raw) {
    let float = |value| Value::Double(f64::from(value));
    match value {
        Value::Null => (VT_UNKNOWN, Raw::NotSupported),
        Value::Bool(value) => (VT_BOOL, Raw::Bool(value)),
        Value::Int(value) => (VT_I4, Raw::Int(i64::from(value))),
        Value::Double(value) => (VT_R8, Raw::Float(F64Bits::of(value))),
        Value::String(units) => (VT_BSTR, Raw::Str(Utf16::new(units))),
        Value::IntArray(values) => list_of(values.into_iter().map(Value::Int).collect()),
        Value::Array(values) => list_of(values),
        // An object, such as the range a link leads to.
        Value::Element(_) | Value::TextRange(_) | Value::Other(_) => {
            (VT_UNKNOWN, Raw::Unrecognized)
        }
        Value::Uint(_) => (VT_UI4, Raw::Null),
        Value::Int64(_) => (VT_I8, Raw::Null),
        Value::Char(_) => (VT_UI2, Raw::Null),
        // A call has either as a list of its numbers.
        Value::Point { x, y } => list_of([x, y].map(float).into()),
        Value::Rect {
            x,
            y,
            width,
            height,
        } => list_of([x, y, width, height].map(float).into()),
    }
}

/// The type and the content of a list: of its items' own type, or of `VT_VARIANT` where
/// they are of several. An empty one tells no type, and is read as one of integers.
fn list_of(values: Vec<Value>) -> (VARENUM, Raw) {
    let items: Vec<_> = values.into_iter().map(typed).collect();
    let item = items.first().map_or(VT_I4, |(first, _)| *first);
    let item = if items.iter().all(|(vt, _)| *vt == item) {
        item
    } else {
        VT_VARIANT
    };
    let read = item == VT_I4 || item == VT_R8;
    let content = || Raw::List(items.into_iter().map(|(_, value)| value).collect());
    let content = if read { content() } else { Raw::Null };
    (VARENUM(VT_ARRAY.0 | item.0), content)
}

#[cfg(test)]
mod tests;
