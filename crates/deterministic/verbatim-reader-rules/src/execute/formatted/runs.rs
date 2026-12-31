//! The read of a text's controls and formatting by a remote program: what a
//! program is asked, and the join of its runs into the list the calls make
//! (`books/dev/src/explanation/design/text-with-formatting.md`, "The remote program"). A
//! run that stops short answers where it was, which the next one takes up; a unit
//! whose run fails, or reads nothing, is read by calls from its start.

use verbatim_log::{self as log, Category};
use verbatim_model::Format;
use verbatim_protocol::peer::batch::{EndEdge, Inner, StartEdge};
use verbatim_protocol::peer::{AppFailure, Failure, Time};
use verbatim_windows_calls::api::Unmade;
use verbatim_windows_calls::api::program::{
    FieldPiece, Fields, FieldsAnswer, FieldsEnd, FieldsFrame, FieldsFrom, FieldsPlace,
    ProgramAnswer, ProgramFailure, Shape, Shapes, Spot, StepRead,
};
use verbatim_windows_calls::raw::Raw;

use super::attributes::{self, Attributes};
use super::list::{Full, List};
use super::walk::{Known, Limit, Stop, Walk};
use super::{Asked, Read, Units, calls_until};
use crate::answers::{self, Attribute};
use crate::arena::Node;
use crate::execute::text::text_of;
use crate::execute::{Answered, FormattedRead, Segment, Unanswered};
use crate::platform::{Apis, CallError, Platform};
use crate::programs::Unread;
use crate::programs::table::{self, Reached, TextThenFields};
use crate::text::Unit;
use crate::values::{Told, alone, cache_for};

/// What a program that reads `range` with its controls and formatting is asked
/// for, lent nothing yet.
pub(crate) fn fields(asked: Asked<'_>, range: Spot) -> Fields {
    Fields {
        from: FieldsFrom::Start(range),
        properties: cache_for(&asked.controls.of_uia()),
        attributes: attributes::ids(asked.formats),
        lent: 0,
    }
}

/// What an instruction fails with that is answered with something a program cannot
/// hold (`winerror.h`): a list with a null child, or a number of 64 bits or of
/// single precision, seen on Windows 11 build 26300.
const E_UNEXPECTED: i32 = 0x8000_FFFF_u32.cast_signed();

/// Why a unit's runs ended before all of it was read.
enum Unfinished {
    /// As a walk ends.
    Stop(Stop),
    /// A program failed, or its answer is no read: the calls read the unit.
    Unread(Unread),
}

impl From<Stop> for Unfinished {
    fn from(stop: Stop) -> Self {
        Self::Stop(stop)
    }
}

impl From<Full> for Unfinished {
    fn from(full: Full) -> Self {
        Self::Stop(full.into())
    }
}

impl From<CallError> for Unfinished {
    fn from(error: CallError) -> Self {
        Self::Stop(Stop::Step(error))
    }
}

impl From<Unread> for Unfinished {
    fn from(why: Unread) -> Self {
        Self::Unread(why)
    }
}

impl From<ProgramFailure> for Unfinished {
    fn from(why: ProgramFailure) -> Self {
        Self::Unread(why.into())
    }
}

impl<P: Apis> Segment<'_, P> {
    /// At most `count` units, their controls and formatting as `asked`, from what a
    /// program read of them and of the first one's, running others for what it left.
    pub(super) fn units_by_program(
        &self,
        platform: &mut Platform<P>,
        node: &Node<P>,
        (asked, count): (Asked<'_>, u16),
        read: FormattedRead<P::Range, P::Element>,
    ) -> Answered<Units<P>> {
        let FormattedRead {
            text,
            fields,
            began: Time(began),
        } = read;
        let limit = self.run.deadline.map_or(Limit::Unlimited, |due| {
            let half = Time(began.midpoint(due.0.max(began)));
            Limit::Programs { half, due }
        });
        let element = &text_of(platform, node)?.element.clone();
        let mut walk = Self::walk_of(platform, node, element, limit, asked)?;
        let mut units = text.units.into_iter();
        let first = units.next().ok_or(Unanswered::Failed(Failure::NoUnit))?;
        let bytes = first.text.len();
        let first = walk.by_program(first, Some(fields))?;
        let read = walk.units_after(first, bytes, count, |walk, _| {
            let Some(next) = units.next() else {
                return Ok(None);
            };
            let bytes = next.text.len();
            Ok(Some((walk.by_program(next, None)?, bytes)))
        })?;
        Ok(Units {
            read,
            end: text.end,
            char_offset: text.char_offset,
        })
    }
}

impl<P: Apis> Walk<'_, P> {
    /// Reads `unit` by programs, `first` what one read of it already, or by
    /// calls when one of them fails.
    fn by_program(
        &mut self,
        unit: Unit<P::Range>,
        first: Option<FieldsAnswer<P::Range, P::Element>>,
    ) -> Answered<Read<P>> {
        self.list = List::new();
        self.open.clear();
        let walked = match self.runs(&unit.range, first) {
            Ok(()) => Ok(()),
            Err(Unfinished::Stop(stop)) => Err(stop),
            Err(Unfinished::Unread(unread)) => {
                log::uia_classic_fallback!(
                    window = self.window.handle.get(),
                    error = %unread,
                    "a program did not read a text's controls; its unit is read by calls"
                );
                if let Limit::Programs { due, .. } = self.limit {
                    self.limit = calls_until(self.platform, due)?;
                }
                return self.read(unit);
            }
        };
        self.finished(unit, &walked)
    }

    fn runs(
        &mut self,
        unit: &P::Range,
        first: Option<FieldsAnswer<P::Range, P::Element>>,
    ) -> Result<(), Unfinished> {
        let mut part = match first {
            Some(first) => first,
            None => self.run_from(FieldsFrom::Start(Spot::Imported(0)), &vec![unit.clone()])?,
        };
        // How each control open ends, outermost first.
        let mut ends = Vec::new();
        loop {
            match self.join(part, &mut ends)? {
                Reached::Whole => return Ok(()),
                Reached::GoesOn((from, ranges)) => part = self.run_from(from, &ranges)?,
            }
        }
    }

    /// Runs a program that reads `from` alone, `ranges` those it is given.
    fn run_from(
        &mut self,
        from: FieldsFrom,
        ranges: &Vec<P::Range>,
    ) -> Result<FieldsAnswer<P::Range, P::Element>, Unfinished> {
        let mut shapes = Shapes::new();
        let shape = Shape::Fields(Fields {
            from,
            properties: self.controls.cache.clone(),
            attributes: self.attributes.clone(),
            lent: self
                .platform
                .lent(table::LIMIT.saturating_sub(table::ALONE)),
        });
        if shapes.push(shape).is_err() {
            return Err(Unread::NoList.into());
        }
        let element = self.root.element.clone();
        let answer = match self.on()?.api().run(&element, ranges, &shapes) {
            Ok(answer) => answer?,
            Err(Unmade::Refused) => return Err(CallError::Refused.into()),
            Err(Unmade::Missed(miss)) => return Err(CallError::Missed(miss.into()).into()),
        };
        let ProgramAnswer { text, steps } = answer;
        text?;
        match steps.into_iter().next().map(|step| step.read) {
            Some(StepRead::Fields(fields)) => Ok(fields),
            _ => Err(Unread::NoList.into()),
        }
    }

    /// Joins to the list what a run read, `ends` how each control open will end.
    fn join(
        &mut self,
        part: FieldsAnswer<P::Range, P::Element>,
        ends: &mut Vec<EndEdge>,
    ) -> Result<Reached<TextThenFields, P::Range>, Unfinished> {
        let (ended, pieces) = (part.ended?, part.pieces?);
        match ended {
            FieldsEnd::NoRoom if pieces.is_empty() => return Err(Unread::NoProgress.into()),
            FieldsEnd::Whole | FieldsEnd::NoRoom => {}
            FieldsEnd::NoRuntimeId => return Err(Unread::NoRuntimeId.into()),
            FieldsEnd::TooDeep => return Err(Unread::TooDeep.into()),
        }
        let (elements, read_only) = (part.elements?, part.read_only?);
        let mut selected = part.selected?;
        // Empty where nothing was asked of any.
        if selected.is_empty() {
            selected.resize_with(elements.len(), || None);
        }
        if elements.len() != read_only.len() || elements.len() != selected.len() {
            return Err(Unread::NoList.into());
        }
        let cells = elements.iter().flatten();
        (self.controls).read_headers(self.platform, self.window.handle, cells)?;
        let told = read_only.into_iter().zip(selected);
        let mut elements = elements.into_iter().zip(told);
        let mut runs = part.texts?.into_iter().zip(part.formats?);
        for piece in pieces {
            match piece {
                FieldPiece::Run => {
                    let (text, format) = runs.next().ok_or(Unread::NoList)?;
                    let format = self.format_of(format)?;
                    let units = text.as_ref().map_or(&[][..], |text| text.units());
                    self.list.note_clean();
                    self.list.text(units, format)?;
                }
                FieldPiece::Start {
                    earlier,
                    leaf,
                    empty,
                    later,
                } => {
                    ends.push(if later { EndEdge::Later } else { EndEdge::Here });
                    let edge = if earlier {
                        StartEdge::Earlier
                    } else {
                        StartEdge::Here
                    };
                    let inner = if leaf {
                        Inner::LeafText
                    } else {
                        Inner::Contents
                    };
                    if !empty {
                        self.list.note_clean();
                    }
                    let (element, (read_only, selected)) = elements.next().ok_or(Unread::NoList)?;
                    if let Some(element) = element {
                        let control = self.known(element)?;
                        let told = Told {
                            read_only,
                            selected,
                        };
                        self.start(&control, edge, inner, (empty, told))?;
                    } else {
                        // It has gone. What is in it is read, and it holds its
                        // place among those open with no key.
                        self.list.start(None)?;
                        let around = self.open.last().map_or(&self.window, |(_, window)| window);
                        let gone = Known {
                            element: self.root.element.clone(),
                            key: None,
                        };
                        self.open.push((gone, around.clone()));
                    }
                }
                FieldPiece::End => self.end(ends.pop().ok_or(Unread::NoList)?),
            }
        }
        if ended == FieldsEnd::Whole {
            // Those around the unit.
            while let Some(edge) = ends.pop() {
                self.end(edge);
            }
            return Ok(Reached::Whole);
        }
        let mut ranges = vec![part.reached?.ok_or(Unread::NullRange)?];
        let frame = |frame: FieldsFrame<P::Range>| {
            let range = Spot::Imported(ranges.len());
            ranges.push(frame.range);
            FieldsFrame {
                range,
                next: frame.next,
                size: frame.size,
            }
        };
        let frames: Vec<_> = part.frames?.into_iter().map(frame).collect();
        if frames.is_empty() || frames.len() > self.open.len().saturating_add(1) {
            return Err(Unread::NoList.into());
        }
        let id = |(control, _): &(Known<P::Element>, _)| {
            let key = control.key.as_ref();
            key.map_or_else(Vec::new, |key| key.runtime_id().0.clone())
        };
        let from = FieldsFrom::Stopped(FieldsPlace {
            reached: Spot::Imported(0),
            open: self.open.iter().map(id).collect(),
            frames,
        });
        Ok(Reached::GoesOn((from, ranges)))
    }

    /// The formatting a program read, or why its read failed.
    fn format_of(
        &mut self,
        values: Result<Vec<Raw>, i32>,
    ) -> Result<Result<Format, AppFailure>, Unfinished> {
        let values = match values {
            Ok(values) => values,
            Err(E_UNEXPECTED) => return Err(Unread::Uncarried.into()),
            Err(code) => {
                return match alone(Err::<Format, _>(Platform::<P>::failed(code))) {
                    Err(CallError::Failed(why)) => {
                        log::handled!(Category::Uia, ?why, "a text is read with no formatting");
                        Ok(Err(why))
                    }
                    Err(error) => Err(error.into()),
                    Ok(format) => Ok(Ok(format)),
                };
            }
        };
        let ids = self.attributes.clone();
        if values.len() != ids.len() {
            return Err(Unread::NoList.into());
        }
        let values: Vec<_> = values.iter().map(answers::attribute).collect();
        if values.contains(&Attribute::Unreadable) {
            return Err(Unread::Uncarried.into());
        }
        let attributes = Attributes {
            asked: self.asked,
            ids: &ids,
            values: &values,
        };
        Ok(Ok(self.said_by(&attributes)?))
    }
}
