//! The executor's steps over a text.

use std::cmp::Ordering;

use verbatim_model::peer::batch::{
    CaretAt, Chunk, Chunks, Done, HeldSelection, Moved, Op, Order, Point, PointOf, RangeText,
    StepRefusal, Through, VisibleText,
};
use verbatim_model::peer::{Anchor, IdKind, IdRef};
use verbatim_model::{TerminalText, TextUnit};

use super::{Answered, Segment, UNSUPPORTED, Unanswered};
use crate::arena::{Held, Key, Made, Node};
use crate::platform::{End, Platform};
use crate::run::Found;
use crate::text::{Text, Unit};
use crate::values::Object;

/// The subject has no text interface.
#[derive(Clone, Copy, Debug)]
pub(crate) struct NoText;

impl From<NoText> for Unanswered {
    fn from(NoText: NoText) -> Self {
        Self::Refused(StepRefusal::NoText)
    }
}

/// A node's text.
pub(crate) fn text_of<'a, P: Platform>(
    platform: &'a mut P,
    node: &'a Node<P>,
) -> Result<Text<'a, P>, NoText> {
    match &node.object {
        Object::Uia(element) => Ok(Text { platform, element }),
        // TODO(port): an edit control's text (the product phase).
        Object::Msaa(_) => Err(NoText),
    }
}

/// A byte count as a message carries it. Each is bounded far below the
/// type's end.
fn small(number: usize) -> u32 {
    u32::try_from(number).unwrap_or(u32::MAX)
}

/// A place in a text, the start of no chunk.
const fn place<P: Platform>(at: P::Range) -> Held<P> {
    Held::Point {
        at,
        text: String::new(),
    }
}

impl<P: Platform> Segment<'_, P> {
    #[expect(clippy::too_many_lines, reason = "an arm for each step")]
    pub(super) fn text_step(
        &mut self,
        platform: &mut P,
        op: &Op,
        found: &mut Found,
    ) -> Answered<Done> {
        Ok(match op {
            Op::Caret(step) => {
                let mut node = self.one(platform, &step.subject)?;
                if let Some(adopt) = &step.adopt
                    && let Ok(text) = text_of(platform, &node)
                    && text.platform.document(text.element).is_err()
                {
                    node = self.by_id(platform, adopt)?.swap_remove(0);
                }
                Done::Caret(self.caret(platform, &node, step.char_offset, found)?)
            }
            Op::ReadText(step) => {
                let node = self.one(platform, &step.subject)?;
                let mut at = self.point(platform, &node, step.at)?;
                let mut text = text_of(platform, &node)?;
                let mut moved = 0;
                if let Some(movement) = step.movement {
                    (at, moved) = text.moved(&at, movement)?;
                }
                let mut units = if step.whole {
                    vec![text.span(&at, step.unit, step.count)?]
                } else {
                    text.units(&at, step.unit, step.count)?
                };
                let first = units.first().ok_or(Unanswered::Failed)?;
                let start = first.start.clone();
                let end = text.at(&first.range, End::Finish)?;
                let char_offset = step.char_offset.then(|| text.char_offset(&start));
                let char_offset = char_offset.transpose()?;
                let padded = step.trim.then(|| units.iter_mut().flat_map(trim).collect());
                for (of, at) in [(PointOf::ChunkStart, start), (PointOf::ChunkEnd, end)] {
                    let key = self.arena.keep(place(at));
                    self.run.spare.push(key);
                    found.points.push((of, key));
                }
                let chunks = units.into_iter();
                let chunks = chunks.map(|unit| self.chunk(&node, step.unit, unit));
                Done::ReadText(Chunks {
                    moved,
                    chunks: chunks.collect::<Answered<_>>()?,
                    padded,
                    char_offset,
                })
            }
            Op::ReadRange(step) => {
                let node = self.one(platform, &step.subject)?;
                let ends = (step.start, step.end, step.through.as_ref());
                let range = self.range(platform, &node, ends)?;
                let (text, truncated) = text_of(platform, &node)?.range(&range)?;
                Done::ReadRange(if step.trim {
                    let trimmed = TerminalText::unpadded(&text);
                    RangeText {
                        text: trimmed.text,
                        truncated,
                        padded: Some(trimmed.lengths),
                    }
                } else {
                    RangeText {
                        text,
                        truncated,
                        padded: None,
                    }
                })
            }
            Op::Select(step) => {
                let node = self.one(platform, &step.subject)?;
                let ends = (step.start, step.end, step.through.as_ref());
                let range = self.range(platform, &node, ends)?;
                let began = platform.now();
                platform.select(&range)?;
                Done::Select(began)
            }
            Op::Visible(step) => {
                let node = self.one(platform, &step.subject)?;
                Done::Visible(self.visible(platform, &node, found)?)
            }
            Op::Move(step) => {
                let node = self.one(platform, &step.subject)?;
                let from = self.point(platform, &node, step.at)?;
                let mut text = text_of(platform, &node)?;
                let (to, moved) = text.moved(&from, step.movement)?;
                let char_offset = step.char_offset.then(|| text.char_offset(&to));
                let char_offset = char_offset.transpose()?;
                let (_, from) = self.anchor(&node, place(from))?;
                let (key, to) = self.anchor(&node, place(to))?;
                found.points.push((PointOf::Moved, key));
                found.holds = moved != 0;
                Done::Move(Moved {
                    moved,
                    from,
                    to,
                    char_offset,
                })
            }
            Op::ComparePoints(step) => {
                let node = self.one(platform, &step.subject)?;
                let points = (step.point, step.than);
                Done::ComparePoints(self.order(platform, &node, points)?)
            }
            // TODO(port): the steps of the selection, sentence, search,
            // location and terminal colour features (the product phase), and
            // the default action (the commands phase).
            _ => return Err(UNSUPPORTED),
        })
    }

    fn caret(
        &mut self,
        platform: &mut P,
        node: &Node<P>,
        char_offset: bool,
        found: &mut Found,
    ) -> Answered<CaretAt> {
        let mut text = text_of(platform, node)?;
        let selected = text.selected()?;
        let char_offset = char_offset.then(|| text.char_offset(&selected.caret));
        let char_offset = char_offset.transpose()?;
        let mut ends = None;
        if !selected.empty {
            let top = text.edge(End::Start)?;
            let at_text_start = text.order(&selected.caret, &top)?.is_eq();
            ends = Some((text.at(&selected.range, End::Finish)?, at_text_start));
        }
        let (caret, caret_id) = self.anchor(node, place(selected.caret.clone()))?;
        let mut keys = (caret, caret);
        let mut selection = None;
        if let Some((end, at_text_start)) = ends {
            let (start_key, start) = self.anchor(node, place(selected.caret))?;
            let (end_key, end) = self.anchor(node, place(end))?;
            keys = (start_key, end_key);
            selection = Some(HeldSelection {
                start,
                end,
                at_text_start,
            });
        }
        found.holds = selection.is_some();
        found.points = vec![
            (PointOf::Caret, caret),
            (PointOf::SelectionStart, keys.0),
            (PointOf::SelectionEnd, keys.1),
        ];
        let (_, held) = self.anchor(node, Held::Selection(selected.range))?;
        Ok(CaretAt {
            caret: caret_id,
            selection,
            held,
            // UI Automation's text does not count by offsets.
            offsets: None,
            reported: selected.reported,
            char_offset,
        })
    }

    fn visible(
        &mut self,
        platform: &mut P,
        node: &Node<P>,
        found: &mut Found,
    ) -> Answered<VisibleText> {
        let mut text = text_of(platform, node)?;
        let shown = text.platform.visible(text.element)?;
        let range = match (shown.first(), shown.last()) {
            (Some(first), Some(last)) => {
                text.platform
                    .set_end(first, End::Finish, last, End::Finish)?
            }
            _ => text.platform.document(text.element)?,
        };
        let top = text.edge(End::Start)?;
        let (start, end) = (text.at(&range, End::Start)?, text.at(&range, End::Finish)?);
        let at_text_start = text.order(&start, &top)?.is_eq();
        let read = TerminalText::unpadded(&text.range(&range)?.0);
        let (start_key, start) = self.anchor(node, place(start))?;
        let (end_key, end) = self.anchor(node, place(end))?;
        found.points = vec![
            (PointOf::VisibleStart, start_key),
            (PointOf::VisibleEnd, end_key),
        ];
        Ok(VisibleText {
            start,
            end,
            at_text_start,
            text: read.text,
            padded: read.lengths,
        })
    }

    fn chunk(&mut self, node: &Node<P>, unit: TextUnit, read: Unit<P::Range>) -> Answered<Chunk> {
        let start = Held::Point {
            at: read.start,
            text: read.text.clone(),
        };
        Ok(Chunk {
            unit,
            text: read.text,
            start: self.anchor(node, start)?.1,
            offset: read.offset,
            languages: read.languages,
            formats: Vec::new(),
            first: false,
            last: read.last,
            truncated: read.truncated,
        })
    }

    /// Keeps a place in a node's text for the answer.
    fn anchor(&mut self, node: &Node<P>, held: Held<P>) -> Answered<(Key, IdRef<Anchor>)> {
        let key = self.arena.keep(held);
        let made = Made {
            key,
            kind: IdKind::Anchor,
            window: Some(node.window),
            identity: None,
        };
        Ok((key, self.run.bring(made).ok_or(Unanswered::Failed)?))
    }

    fn point(&mut self, platform: &mut P, node: &Node<P>, point: Point) -> Answered<P::Range> {
        let (held, offset) = match point {
            Point::Start => return Ok(text_of(platform, node)?.edge(End::Start)?),
            Point::End => return Ok(text_of(platform, node)?.edge(End::Finish)?),
            Point::Held { anchor, offset } => (self.named(&anchor)?, offset as usize),
            Point::Of(step, of) => {
                let mut points = self.earlier(step)?.points.iter();
                let key = points.find_map(|(point, key)| (*point == of).then_some(*key));
                let held = key.and_then(|key| self.arena.get(key));
                (held.cloned().ok_or(Unanswered::Failed)?, 0)
            }
        };
        let mut text = text_of(platform, node)?;
        match held {
            Held::Point {
                at,
                text: following,
            } => {
                let outside = Unanswered::Refused(StepRefusal::OutsideText);
                let passed = following.get(..offset).ok_or(outside)?;
                Ok(text.past(&at, passed)?)
            }
            Held::Selection(range) if offset == 0 => Ok(text.at(&range, End::Start)?),
            Held::Selection(_) | Held::Node(_) => Err(Unanswered::Failed),
        }
    }

    /// The range between two points, through the character at its later end
    /// when `through` gives the points past the characters.
    fn range(
        &mut self,
        platform: &mut P,
        node: &Node<P>,
        (start, end, through): (Point, Point, Option<&Through>),
    ) -> Answered<P::Range> {
        let mut from = self.point(platform, node, start)?;
        let mut to = self.point(platform, node, end)?;
        if let Some(through) = through {
            let past = if text_of(platform, node)?.order(&from, &to)?.is_gt() {
                from = to;
                through.start
            } else {
                through.end
            };
            to = self.point(platform, node, past)?;
        }
        Ok(text_of(platform, node)?.between(&from, &to)?)
    }

    pub(super) fn order(
        &mut self,
        platform: &mut P,
        node: &Node<P>,
        (point, than): (Point, Point),
    ) -> Answered<Order> {
        let point = self.point(platform, node, point)?;
        let than = self.point(platform, node, than)?;
        // The provider will not compare points of two texts.
        let refused = |_| Unanswered::Refused(StepRefusal::OutsideText);
        let order = text_of(platform, node)?.order(&point, &than);
        Ok(match order.map_err(refused)? {
            Ordering::Less => Order::Before,
            Ordering::Equal => Order::Same,
            Ordering::Greater => Order::After,
        })
    }
}

/// Takes the spaces from the ends of a unit's lines, and gives the lengths
/// its lines had.
fn trim<R>(unit: &mut Unit<R>) -> Vec<(u32, u32)> {
    let trimmed = TerminalText::unpadded(&unit.text);
    unit.text = trimmed.text;
    let end = small(unit.text.len());
    unit.offset = unit.offset.min(end);
    for run in &mut unit.languages {
        run.end = run.end.min(end);
    }
    trimmed.lengths
}
