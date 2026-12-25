//! The read of a text's controls and formatting by a remote program: what a
//! program is asked, and the join of its runs into the list the calls make
//! (`docs/design/rewrite/text-with-formatting.md`, "The remote program"). A
//! run that stops short is gone on from the last place it could be left at; a
//! unit whose run fails, or leaves no such place, is read by calls from its
//! start.

use verbatim_log::{self as log, Category};
use verbatim_model::Format;
use verbatim_protocol::peer::batch::{
    EndEdge, Inner, ReadTextWithFormatting, ReaderFormattedChunks, StartEdge,
};
use verbatim_protocol::peer::{AppFailure, Failure, Time};
use verbatim_windows_calls::api::Unmade;
use verbatim_windows_calls::api::program::{
    FieldPiece, Fields, FieldsAnswer, ProgramAnswer, ProgramFailure, Shape, Shapes, Spot, StepRead,
};
use verbatim_windows_calls::raw::Raw;

use super::Read;
use super::attributes::{self, Attributes};
use super::list::{Full, List};
use super::walk::{Stop, Walk};
use crate::answers;
use crate::arena::Node;
use crate::execute::text::text_of;
use crate::execute::{Answered, FormattedRead, Segment, Unanswered};
use crate::platform::{Apis, CallError, Platform};
use crate::programs::{Unread, table};
use crate::run::Found;
use crate::text::Unit;
use crate::values::{ControlReads, alone};

/// What a program that reads `range` with its controls and formatting is asked
/// for `step`, lent nothing yet.
pub(crate) fn fields(step: &ReadTextWithFormatting, range: Spot) -> Fields {
    Fields {
        range,
        properties: ControlReads::new(&step.controls).cache,
        attributes: attributes::ids(step.formats),
        lent: 0,
    }
}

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
    /// Answers `step` from what a program read of its units and of the first
    /// one's controls, running others for what it left.
    pub(in crate::execute) fn formatted_by_program(
        &mut self,
        platform: &mut Platform<P>,
        node: &Node<P>,
        step: &ReadTextWithFormatting,
        read: FormattedRead<P::Range, P::Element>,
        found: &mut Found,
    ) -> Answered<ReaderFormattedChunks> {
        let FormattedRead {
            text,
            fields,
            began: Time(began),
        } = read;
        let half = |Time(due): Time| Time(began.midpoint(due.max(began)));
        let half = self.run.deadline.map(half);
        let element = &text_of(platform, node)?.element.clone();
        let mut walk = self.walk_of(platform, node, element, half, step)?;
        let mut units = text.units.into_iter();
        let first = units.next().ok_or(Unanswered::Failed(Failure::NoUnit))?;
        let bytes = first.text.len();
        let first = walk.by_program(first, Some(fields))?;
        let units = walk.units_after(first, bytes, step.count, |walk, _| {
            let Some(next) = units.next() else {
                return Ok(None);
            };
            let bytes = next.text.len();
            Ok(Some((walk.by_program(next, None)?, bytes)))
        })?;
        self.formatted_answer(node, step.unit, units, (text.end, text.char_offset), found)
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
            None => self.run_on(unit)?,
        };
        while let Some(rest) = self.join(part)? {
            part = self.run_on(&rest)?;
        }
        Ok(())
    }

    /// Runs a program on `range` alone.
    fn run_on(
        &mut self,
        range: &P::Range,
    ) -> Result<FieldsAnswer<P::Range, P::Element>, Unfinished> {
        let mut shapes = Shapes::new();
        let shape = Shape::Fields(Fields {
            range: Spot::Imported(0),
            properties: self.controls.cache.clone(),
            attributes: self.attributes.clone(),
            lent: table::LIMIT.saturating_sub(table::ALONE),
        });
        if shapes.push(shape).is_err() {
            return Err(Unread::NoList.into());
        }
        let element = self.root.element.clone();
        let ranges = vec![range.clone()];
        let answer = match self.on()?.api().run(&element, &ranges, &shapes) {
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

    /// Joins to the list what a run read, up to where another can go on from:
    /// the range it left, none when it read all.
    fn join(
        &mut self,
        part: FieldsAnswer<P::Range, P::Element>,
    ) -> Result<Option<P::Range>, Unfinished> {
        let (whole, mut pieces) = (part.whole?, part.pieces?);
        if !whole {
            let clean = usize::try_from(part.clean?).unwrap_or(usize::MAX);
            if clean == 0 {
                return Err(Unread::NoProgress.into());
            }
            pieces.truncate(clean);
        }
        let mut elements = part.elements?.into_iter().peekable();
        let mut runs = part.texts?.into_iter().zip(part.formats?);
        // A fresh read gives the controls open at its start first, outermost
        // first: those the list has open already go on.
        let mut going_on = Some(0);
        for piece in pieces {
            if let Some(depth) = going_on {
                if self.goes_on(piece, elements.peek(), depth)? {
                    elements.next();
                    going_on = Some(depth.saturating_add(1));
                    continue;
                }
                // One not met again ends where the last run stopped.
                while self.open.len() > depth {
                    self.end(EndEdge::Later);
                }
                going_on = None;
            }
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
                } => {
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
                    if let Some(element) = elements.next().ok_or(Unread::NoList)? {
                        let control = self.known(element)?;
                        self.start(&control, edge, inner, empty)?;
                    } else {
                        // It has gone. What is in it is read, and the text's
                        // own element, which is never a control, holds its
                        // place among those open.
                        self.list.start(None)?;
                        let around = self.open.last().map_or(&self.window, |(_, window)| window);
                        self.open.push((self.root.clone(), around.clone()));
                    }
                }
                FieldPiece::End { later } => {
                    if self.open.is_empty() {
                        return Err(Unread::NoList.into());
                    }
                    self.end(if later { EndEdge::Later } else { EndEdge::Here });
                }
            }
        }
        if !whole {
            self.list.note_clean();
            return Ok(Some(part.rest?.ok_or(Unread::NullRange)?));
        }
        if self.open.is_empty() {
            Ok(None)
        } else {
            Err(Unread::NoList.into())
        }
    }

    /// Whether `piece` starts, as one that had started before, the control open
    /// at `depth`; `element` is its element.
    fn goes_on(
        &mut self,
        piece: FieldPiece,
        element: Option<&Option<P::Element>>,
        depth: usize,
    ) -> Result<bool, Stop> {
        let (FieldPiece::Start { earlier: true, .. }, Some(Some(element)), Some((open, _))) =
            (piece, element, self.open.get(depth).cloned())
        else {
            return Ok(false);
        };
        let element = self.known(element.clone())?;
        self.is(&element, &open)
    }

    /// The formatting a program read, or why its read failed.
    fn format_of(
        &mut self,
        values: Result<Vec<Raw>, i32>,
    ) -> Result<Result<Format, AppFailure>, Unfinished> {
        let values = match values {
            Ok(values) => values,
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
        let attributes = Attributes {
            asked: self.asked,
            ids: &ids,
            values: &values,
        };
        Ok(Ok(self.said_by(&attributes)?))
    }
}
