// A part of NonVisual Desktop Access (NVDA)
// Copyright (C) 2006-2026 NV Access Limited, Babbage B.V., Leonard de Ruijter, Wang Chong
// This file may be used under the terms of the GNU General Public License, version 2 or later, as modified by the NVDA license.
// For full terms and any additional permissions, see the NVDA license file: https://github.com/nvaccess/nvda/blob/master/copying.txt

//! The text steps over an edit control's text ([`crate::edit`]), as NVDA's
//! `OffsetsTextInfo` answers them (`textInfos/offsets.py` 622 to 760): its
//! points are UTF-16 offsets the reader holds, so comparing two is
//! arithmetic with no message. Its steps always run by calls, since window
//! messages are not UI Automation's to put in a remote program.

use std::cmp::Ordering;
use std::convert::Infallible;

use verbatim_model::{EditSelection, SelectionDifference, TextUnit};
use verbatim_protocol::peer::batch::{Before, Op, Point, SelectionEdge, StepRefusal, Through};
use verbatim_protocol::peer::{Failure, Id};

use super::text::{CaretRead, Places, Raw, TextRead};
use super::{Answered, Segment, UNSUPPORTED, Unanswered, missed};
use crate::arena::{Held, Node};
use crate::edit::EditText;
use crate::platform::{Apis, Platform};
use crate::selection::{Ends, Part, difference};
use crate::text::{RangeRead, Unit, small};
use crate::values::Object;

/// An edit control's places: UTF-16 offsets and `EM_GETSEL`'s pair.
pub(crate) enum EditPlaces {}

impl<P: Apis> Places<P> for EditPlaces {
    type Point = u32;
    /// Its offsets stay where they are, as NVDA's `EM_GETSEL` pair does.
    type Selection = ();

    fn point(at: u32, text: String) -> Held<P> {
        Held::EditPoint { at, text }
    }

    fn selection((): (), start: u32, end: u32) -> Held<P> {
        Held::EditSelection(EditSelection { start, end })
    }
}

/// A point past the end of the offsets a `u32` counts is outside the text.
const OUTSIDE: Unanswered = Unanswered::Refused(StepRefusal::OutsideText);

impl<P: Apis> Segment<'_, P> {
    /// Reads by window messages what a text step needs of an edit
    /// control's text.
    pub(super) fn gather_edit(
        &mut self,
        platform: &mut Platform<P>,
        node: &Node<P>,
        op: &Op,
    ) -> Answered<Raw<u32, Infallible, ()>> {
        let Object::Msaa(object) = node.object() else {
            return Err(Unanswered::Failed(Failure::Defect));
        };
        let mut text = EditText::after(platform, object, node.window.handle, self.edit.take());
        let raw = self.edit_raw(&mut text, op);
        self.edit = Some(text.into_read());
        raw
    }

    fn edit_raw(
        &mut self,
        text: &mut EditText<'_, P>,
        op: &Op,
    ) -> Answered<Raw<u32, Infallible, ()>> {
        Ok(match op {
            Op::Caret(step) => {
                // `POSITION_CARET` is the selection's start
                // (`NVDAObjects/window/edit.py` 463 to 464).
                let selection = text.selection()?;
                let caret = selection.start;
                let ends =
                    (selection.start != selection.end).then_some((selection.end, caret == 0));
                Raw::Caret(Some(CaretRead {
                    selection: (),
                    caret,
                    char_offset: step
                        .char_offset
                        .then(|| text.char_offset(caret))
                        .transpose()?,
                    ends,
                }))
            }
            Op::ReadText(step) => {
                // TODO(port): a move before the read, several units and a
                // span, which no job asks of an edit control yet (the review
                // commands' build).
                if step.movement.is_some() || step.whole || step.count > 1 {
                    return Err(UNSUPPORTED);
                }
                let at = self.edit_point(text, &step.at)?;
                let (start, end) = unit_offsets(text, step.unit, at)?;
                let units = text.range(start, end)?;
                let before = text.range(start, at)?;
                let unit = Unit::read(start, start, &units).at_offset(&before);
                Raw::ReadText(TextRead {
                    units: vec![unit],
                    end,
                    moved: 0,
                    char_offset: step
                        .char_offset
                        .then(|| text.char_offset(start))
                        .transpose()?,
                })
            }
            Op::ReadRange(step) => {
                let ends = (&step.start, &step.end, step.through.as_ref());
                let (from, to) = self.edit_range(text, ends)?;
                Raw::ReadRange(RangeRead::of(&text.range(from, to)?))
            }
            Op::ComparePoints(step) => {
                Raw::ComparePoints(self.edit_order(text, (&step.point, &step.than))?)
            }
            Op::CompareSelection(step) => {
                let held = |id: Id| self.arena.edit_selection(id).map_err(missed);
                let new = held(self.kept_selection(step.after)?)?;
                let old = held(match &step.before {
                    Before::Baseline(baseline) => baseline.id(),
                    Before::SelectionOf(place) => self.kept_selection(*place)?,
                })?;
                Raw::CompareSelection(edit_difference(text, new, old, step.whole)?)
            }
            // TODO(port): moving a point and selecting, the review commands'
            // build; sentences and formatting, the text phase; locations, the
            // review phase; search and colours, the terminals phase. The rest
            // are steps `text_node` refused.
            Op::Move(_)
            | Op::Select(_)
            | Op::Visible(_)
            | Op::Read(_)
            | Op::Test(_)
            | Op::PathFrom(_)
            | Op::UiaControllerFor(_)
            | Op::Ancestors(_)
            | Op::Subtree(_)
            | Op::Resume(_)
            | Op::IsOneOf(_)
            | Op::Activate(_)
            | Op::TakeFocus(_)
            | Op::Locate(_)
            | Op::MoveBySentence(_)
            | Op::FindText(_)
            | Op::ReadTextWithFormatting(_)
            | Op::ReadColours(_) => return Err(UNSUPPORTED),
        })
    }

    /// Where a point lies by another in an edit control's text, compared as
    /// offsets with no message (`textInfos/offsets.py` 727 to 742).
    pub(super) fn edit_compare(
        &mut self,
        platform: &mut Platform<P>,
        node: &Node<P>,
        points: (&Point, &Point),
    ) -> Answered<Ordering> {
        let Object::Msaa(object) = node.object() else {
            return Err(Unanswered::Failed(Failure::Defect));
        };
        let mut text = EditText::after(platform, object, node.window.handle, self.edit.take());
        let order = self.edit_order(&mut text, points);
        self.edit = Some(text.into_read());
        order
    }

    fn edit_order(
        &mut self,
        text: &mut EditText<'_, P>,
        (point, than): (&Point, &Point),
    ) -> Answered<Ordering> {
        let point = self.edit_point(text, point)?;
        let than = self.edit_point(text, than)?;
        Ok(point.cmp(&than))
    }

    /// The offsets between two points, through the character at the later
    /// end when `through` gives the points past the characters, as the UI
    /// Automation source's range is made.
    fn edit_range(
        &mut self,
        text: &mut EditText<'_, P>,
        (start, end, through): (&Point, &Point, Option<&Through>),
    ) -> Answered<(u32, u32)> {
        let mut from = self.edit_point(text, start)?;
        let mut to = self.edit_point(text, end)?;
        if let Some(through) = through {
            let past = if from > to {
                from = to;
                &through.start
            } else {
                &through.end
            };
            to = self.edit_point(text, past)?;
        }
        Ok((from, to))
    }

    /// A point's UTF-16 offset. The text's start is 0 with no message, as
    /// `POSITION_FIRST` is, and its end is the length; a held point is its
    /// chunk's start and the length of the chunk's text before the byte
    /// offset, which must be on a character's boundary; a baseline's end is
    /// the held selection's, compared with no message.
    fn edit_point(&mut self, text: &mut EditText<'_, P>, point: &Point) -> Answered<u32> {
        Ok(match point {
            Point::Start => 0,
            Point::End => text.length()?,
            Point::Held { anchor, offset } => {
                let (at, following) = self.arena.edit_point(anchor.id()).map_err(missed)?;
                let offset = usize::try_from(*offset).map_err(|_past| OUTSIDE)?;
                // An offset past the held text, or inside a character, is
                // refused, never rounded, as the UI Automation source's is.
                let passed = following.get(..offset).ok_or(OUTSIDE)?;
                let units = small(passed.encode_utf16().count());
                at.checked_add(units).ok_or(OUTSIDE)?
            }
            Point::Baseline { baseline, end } => {
                let selection = self.arena.edit_selection(baseline.id()).map_err(missed)?;
                match end {
                    SelectionEdge::Start => selection.start,
                    SelectionEdge::End => selection.end,
                }
            }
            Point::Of(step, of) => {
                let id = self.earlier_point(*step, *of)?;
                self.arena.edit_point(id).map_err(missed)?.0
            }
        })
    }
}

/// How an edit control's selection differs from the one held before, each
/// part's text what its offsets hold now, as NVDA's `EditTextInfo` answers
/// `speakSelectionChange`: the offsets are compared with no message, and
/// the text is read once, only for a part that changed.
fn edit_difference<P: Apis>(
    text: &mut EditText<'_, P>,
    new: EditSelection,
    old: EditSelection,
    whole: bool,
) -> Answered<SelectionDifference> {
    if new == old {
        return Ok(SelectionDifference::Unchanged);
    }
    let ends = Ends {
        start: new.start.cmp(&old.start),
        end: new.end.cmp(&old.end),
        new_empty: new.start == new.end,
        old_empty: old.start == old.end,
        start_to_end: new.start.cmp(&old.end),
        end_to_start: new.end.cmp(&old.start),
    };
    Ok(difference(ends, whole, |part| {
        let (start, end) = match part {
            Part::New => (new.start, new.end),
            Part::Old => (old.start, old.end),
            Part::StartOut => (new.start, old.start),
            Part::EndOut => (old.end, new.end),
            Part::StartIn => (old.start, new.start),
            Part::EndIn => (new.end, old.end),
        };
        text.range(start, end)
    })?)
}

/// The offsets of the unit at `offset`, `expand` (`textInfos/offsets.py`
/// 714 to 722) by `_getUnitOffsets` (665 to 694): a word at the text's end
/// stays empty, since an edit control flows to nothing.
fn unit_offsets<P: Apis>(
    text: &mut EditText<'_, P>,
    unit: TextUnit,
    offset: u32,
) -> Answered<(u32, u32)> {
    Ok(match unit {
        TextUnit::Character => text.character_offsets(offset)?,
        TextUnit::Word if offset == text.length()? => (offset, offset),
        TextUnit::Word => text.word_offsets(offset)?,
        // A paragraph is a line (`NVDAObjects/window/edit.py` 646 to 647).
        TextUnit::Line | TextUnit::Paragraph => text.line_offsets(offset)?,
        TextUnit::Document => (0, text.length()?),
        // TODO(port): NVDA's sentence over the paragraph
        // (`textInfos/offsets.py` 555 onward), the text phase's; its
        // offsets have no page unit.
        TextUnit::Sentence | TextUnit::Page => return Err(UNSUPPORTED),
    })
}
