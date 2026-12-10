//! Reading a program's answer into what each step's call gatherer reads
//! ([`Raw`]), with the text adapter's own rules for the values.

use std::collections::BTreeMap;

use verbatim_model::peer::Time;
use verbatim_reader_rules_rewrite::execute::{
    CaretRead, MoveRead, Raw, TextRead, Unit, VisibleRead, char_count, range_text, reads_ahead,
};
use verbatim_reader_rules_rewrite::platform::Platform as _;
use verbatim_uia_rops::{Error, OperandId, Outcome, Read, Reg, StrRead, Value, kind};

use super::emit::{Gathered, TextRegisters, UnitRegisters};
use crate::platform::{Programs, Range, WinPlatform};

/// A run's outcome, with the ranges its answer was written with, each
/// under the recording id its typed read takes too.
pub struct Answer<'a> {
    /// The outcome.
    pub outcome: &'a Outcome,
    /// The ranges the recorded answer named, by operand.
    pub named: &'a BTreeMap<OperandId, Range>,
}

impl Answer<'_> {
    fn get<K: Read>(&self, reg: Reg<K>) -> Result<K::Value, Error> {
        self.outcome.get(reg)
    }

    fn get_utf16(&self, reg: Reg<kind::Str>) -> Result<StrRead, Error> {
        self.outcome.get_utf16(reg)
    }
}

/// A range register's value, under the recording id its answer named it
/// by; one the answer did not name, as when the process does not record,
/// is a reference received now.
fn range(outcome: &Answer<'_>, reg: Reg<kind::TextRange>) -> Result<Range, Error> {
    let range = outcome.get(reg)?.ok_or(Error::MissingResult(reg.id()))?;
    Ok(match outcome.named.get(&reg.id()) {
        Some(named) => named.again(range),
        None => Range::new(range),
    })
}

/// A string register's value as the provider gave it; a null, which a
/// provider may give for an empty string, is empty, as a call's is.
fn utf16(outcome: &Answer<'_>, reg: Reg<kind::Str>) -> Result<Vec<u16>, Error> {
    Ok(match outcome.get_utf16(reg)? {
        StrRead::Null => Vec::new(),
        StrRead::Text(text) => text,
    })
}

/// The characters before a point, from the text before it.
fn counted(outcome: &Answer<'_>, before: Option<Reg<kind::Str>>) -> Result<Option<u32>, Error> {
    before
        .map(|before| utf16(outcome, before).map(|text| char_count(&text)))
        .transpose()
}

/// What step `read` read, `began` being when its program was sent.
pub fn raw<M: Programs>(
    platform: &mut WinPlatform<M>,
    outcome: &Answer<'_>,
    read: &Gathered,
    began: Time,
) -> Result<Raw<Range>, Error> {
    Ok(match read {
        Gathered::Caret(caret) => {
            if !outcome.get(caret.has)? {
                return Ok(Raw::Caret(None));
            }
            let ends = if outcome.get(caret.empty)? {
                None
            } else {
                let at_start = outcome.get(caret.from_top)? == 0;
                Some((range(outcome, caret.end)?, at_start))
            };
            Raw::Caret(Some(CaretRead {
                range: range(outcome, caret.range)?,
                caret: range(outcome, caret.caret)?,
                char_offset: counted(outcome, caret.before)?,
                ends,
            }))
        }
        Gathered::ReadText(text) => Raw::ReadText(read_text(platform, outcome, text)?),
        Gathered::ReadRange(text) => {
            let (text, truncated) = range_text(&utf16(outcome, *text)?);
            Raw::ReadRange { text, truncated }
        }
        Gathered::Select => Raw::Select(began),
        Gathered::Visible(visible) => Raw::Visible(VisibleRead {
            start: range(outcome, visible.start)?,
            end: range(outcome, visible.end)?,
            at_text_start: outcome.get(visible.from_top)? == 0,
            text: range_text(&utf16(outcome, visible.text)?).0,
        }),
        Gathered::Move(moved) => Raw::Move(MoveRead {
            from: range(outcome, moved.from)?,
            to: range(outcome, moved.to)?,
            moved: outcome.get(moved.moved)?,
            char_offset: counted(outcome, moved.before)?,
        }),
        Gathered::ComparePoints(order) => Raw::ComparePoints(outcome.get(*order)?.cmp(&0)),
    })
}

fn read_text<M: Programs>(
    platform: &mut WinPlatform<M>,
    outcome: &Answer<'_>,
    text: &TextRegisters,
) -> Result<TextRead<Range>, Error> {
    let mut first = unit(platform, outcome, &text.first)?;
    if let Some((went, asked)) = text.span {
        // `Text::span`: the span is the text's last when its end could
        // not move as far as asked.
        first.last = outcome.get(went)? < asked;
    }
    // As `Text::units` reads ahead: stop once enough is read, and mark the
    // last unit read when it has no next.
    let mut read = first.text.len();
    let mut units = vec![first];
    let rest = text.rest.iter().zip(&text.found).zip(&text.ended);
    for ((registers, found), ended) in rest {
        if !reads_ahead(read) {
            break;
        }
        if outcome.get(*ended)? {
            if let Some(last) = units.last_mut() {
                last.last = true;
            }
            break;
        }
        if !outcome.get(*found)? {
            return Err(Error::MissingResult(found.id()));
        }
        let next = unit(platform, outcome, registers)?;
        read = read.saturating_add(next.text.len());
        units.push(next);
    }
    Ok(TextRead {
        units,
        end: range(outcome, text.end)?,
        moved: outcome.get(text.moved)?,
        char_offset: counted(outcome, text.before)?,
    })
}

/// One unit, as `Text::unit_of` and `Text::unit_at` make it.
fn unit<M: Programs>(
    platform: &mut WinPlatform<M>,
    outcome: &Answer<'_>,
    registers: &UnitRegisters,
) -> Result<Unit<Range>, Error> {
    let language = match outcome.get(registers.culture)? {
        Value::Int(id) => platform.locale(id),
        Value::Null
        | Value::Bool(_)
        | Value::Uint(_)
        | Value::Int64(_)
        | Value::Double(_)
        | Value::Char(_)
        | Value::String(_)
        | Value::Point { .. }
        | Value::Rect { .. }
        | Value::IntArray(_)
        | Value::Element(_)
        | Value::TextRange(_)
        | Value::Array(_)
        | Value::Other(_) => None,
    };
    let text = utf16(outcome, registers.text)?;
    let found = Unit::read(
        range(outcome, registers.start)?,
        range(outcome, registers.range)?,
        &text,
        language,
    );
    Ok(match registers.before {
        Some(before) => found.at_offset(&utf16(outcome, before)?),
        None => found,
    })
}
