//! `ReadTextWithFormatting`: units of a UI Automation text with the
//! controls they are in and their formatting (NVDA's `getTextWithFields`). Each
//! unit's text is first read plain, as `ReadText` reads it; then its controls
//! are walked ([`walk`]) and their text split where its formatting changes
//! ([`stretch`]), into one list ([`list`]). A remote program reads the
//! same in few runs, whose pieces make the same list ([`runs`]). A failure, or half the request's
//! time gone, leaves the rest of the unit as the plain text already read
//! (`books/dev/src/explanation/design/text-with-formatting.md`).

mod attributes;
mod list;
mod runs;
mod stretch;
#[cfg(test)]
mod tests;
mod walk;

use verbatim_log::{self as log, Category};
use verbatim_model::{FormatSet, TextUnit};
use verbatim_protocol::peer::batch::{
    FormattedText, ListedText, MAX_CONTROLS, MAX_RUNS, PlainText, PointOf, ReadTextWithFormatting,
    ReaderChunk, ReaderFields, ReaderFormattedChunks,
};
use verbatim_protocol::peer::walk_answers::ReaderNodeAnswer;
use verbatim_protocol::peer::{
    AppFailure, Failure, FormattedTextNodeRef, NodeWindow, NonEmpty, ReadSet,
    ReaderFormattedTextNodeRef, ReaderRef, Time,
};
use verbatim_windows_calls::api::uia::Endpoint;

use self::list::{Ended, List};
pub(crate) use self::runs::fields;
use self::walk::{Control, Known, Stop, Walk};
use super::text::text_of;
use super::{Answered, FormattedRead, Segment, Unanswered};
use crate::arena::{Held, HeldObject, Node};
use crate::platform::{Apis, Call, CallError, CallErrorExt as _, Platform};
use crate::run::Found;
use crate::text::{Text, Unit, reads_ahead};
use crate::values::{ControlReads, alone};

/// What is read of a text's controls and formatting.
#[derive(Clone, Copy)]
pub(crate) struct Asked<'a> {
    /// The formatting, beside the language.
    pub formats: FormatSet,
    /// What is read of each control.
    pub controls: &'a ReadSet<FormattedTextNodeRef>,
}

impl<'a> From<&'a ReadTextWithFormatting> for Asked<'a> {
    fn from(step: &'a ReadTextWithFormatting) -> Self {
        Self {
            formats: step.formats,
            controls: &step.controls,
        }
    }
}

/// A unit read, before its places and its controls are kept.
struct Read<P: Apis> {
    unit: Unit<P::Range>,
    text: FormattedText<Control<P>>,
}

/// Units read, before they are kept.
struct Units<P: Apis> {
    read: Vec<Read<P>>,
    /// Where the first ends.
    end: P::Range,
    /// How many characters lie before the first, when asked.
    char_offset: Option<u32>,
}

/// When half of what is left from now until `due` is gone.
fn half_left<P: Apis>(platform: &mut Platform<P>, Time(due): Time) -> Call<Time> {
    let Time(now) = platform.now().map_err(Into::into)?;
    Ok(Time(now.midpoint(due.max(now))))
}

impl<P: Apis> Segment<'_, P> {
    /// Reads `step`'s units of the text of `node`.
    pub(super) fn read_formatted(
        &mut self,
        platform: &mut Platform<P>,
        node: &Node<P>,
        step: &ReadTextWithFormatting,
        found: &mut Found,
    ) -> Answered<ReaderFormattedChunks> {
        let half = self.half_time(platform)?;
        let at = self.point(platform, node, &step.at)?;
        let mut text = text_of(platform, node)?;
        let first = text.unit_at(&at, step.unit)?;
        let end = text.at(&first.range, Endpoint::End)?;
        let char_offset = step.char_offset.then(|| text.char_offset(&first.start));
        let char_offset = char_offset.transpose()?;
        let element = &text.element.clone();
        let mut walk = Self::walk_of(platform, node, element, half, step.into())?;
        let read = walk.units(element, first, (step.unit, step.count))?;
        let units = Units {
            read,
            end,
            char_offset,
        };
        self.formatted_answer(node, step.unit, units, found)
    }

    /// Answers `step` from what a program read of its units and of the first
    /// one's controls, running others for what it left.
    pub(super) fn formatted_by_program(
        &mut self,
        platform: &mut Platform<P>,
        node: &Node<P>,
        step: &ReadTextWithFormatting,
        read: FormattedRead<P::Range, P::Element>,
        found: &mut Found,
    ) -> Answered<ReaderFormattedChunks> {
        let units = self.units_by_program(platform, node, (step.into(), step.count), read)?;
        self.formatted_answer(node, step.unit, units, found)
    }

    /// The answer of units read.
    fn formatted_answer(
        &mut self,
        node: &Node<P>,
        unit: TextUnit,
        Units {
            read,
            end,
            char_offset,
        }: Units<P>,
        found: &mut Found,
    ) -> Answered<ReaderFormattedChunks> {
        let units = NonEmpty::new(read).ok_or(Unanswered::Failed(Failure::NoUnit))?;

        let start = Held::Point {
            at: units.first().unit.start.clone(),
            text: String::new(),
        };
        let end = Held::Point {
            at: end,
            text: String::new(),
        };
        for (of, at) in [(PointOf::ChunkStart, start), (PointOf::ChunkEnd, end)] {
            let id = self.keep(at);
            found.points.push((of, id));
        }
        let chunks = units.map(|read| self.formatted_chunk(&node.window, unit, read));
        Ok(ReaderFormattedChunks {
            chunks,
            char_offset,
        })
    }

    /// When half of what is left of the request's time is gone, none without
    /// a due.
    fn half_time(&self, platform: &mut Platform<P>) -> Answered<Option<Time>> {
        let Some(due) = self.run.deadline else {
            return Ok(None);
        };
        Ok(Some(half_left(platform, due)?))
    }

    /// The walk of the text of `node`, whose element is `element`.
    fn walk_of<'w>(
        platform: &'w mut Platform<P>,
        node: &Node<P>,
        element: &P::Element,
        half: Option<Time>,
        asked: Asked<'_>,
    ) -> Answered<Walk<'w, P>> {
        let key = match alone(platform.runtime_id(element)) {
            Ok(key) => Some(key),
            Err(error @ CallError::Failed(_)) => {
                error.log_taken("elements are compared by a call");
                None
            }
            Err(error) => return Err(error.into()),
        };
        Ok(Walk {
            platform,
            root: Known {
                element: element.clone(),
                key,
            },
            pattern: None,
            window: node.window.clone(),
            half,
            due: None,
            controls: ControlReads::new(asked.controls),
            asked: asked.formats,
            attributes: attributes::ids(asked.formats),
            language: None,
            list: List::new(),
            open: Vec::new(),
        })
    }

    /// Keeps a unit read for the answer.
    fn formatted_chunk(
        &mut self,
        window: &NodeWindow,
        unit: TextUnit,
        Read { unit: place, text }: Read<P>,
    ) -> ReaderChunk<ReaderFields> {
        let start = Held::Point {
            at: place.start,
            text: text.text().to_owned(),
        };
        let start = self.anchor(window.clone(), start).1;
        let text = text.map(|control| self.control(control));
        ReaderChunk::with_controls(unit, text, start, place.last)
    }

    /// Keeps a control for the answer.
    fn control(&mut self, control: Control<P>) -> ReaderNodeAnswer<FormattedTextNodeRef> {
        let Control { node, values } = control;
        let window = node.window.clone();
        let id = self.keep(Held::Object(HeldObject::Node(node)));
        ReaderNodeAnswer {
            node: ReaderFormattedTextNodeRef::Uia(ReaderRef::sent(id, Some(window))),
            values,
        }
    }
}

/// `listed`, or `unit`'s text plain when no answer holds that list, which is a
/// defect.
fn formatted<C, R>(listed: ListedText<C>, unit: &Unit<R>) -> FormattedText<C> {
    let plain = PlainText {
        text: &unit.text,
        offset: unit.offset,
        truncated: unit.truncated,
    };
    let (text, broken) = FormattedText::of(listed, plain);
    if let Some(broken) = broken {
        log::defect!(
            Category::Uia,
            broken,
            "a unit's controls make no list an answer holds; its text is read plain"
        );
    }
    text
}

impl<P: Apis> Walk<'_, P> {
    /// `count` units from `first`, fewer at the text's end, once enough is
    /// read, or once half the time is gone.
    fn units(
        &mut self,
        element: &P::Element,
        first: Unit<P::Range>,
        (unit, count): (TextUnit, u16),
    ) -> Answered<Vec<Read<P>>> {
        let bytes = first.text.len();
        let first = self.read(first)?;
        self.units_after(first, bytes, count, |walk, last| {
            let mut text = Text {
                platform: walk.platform,
                element,
            };
            let Some(next) = text.unit_after(&last.unit.start, unit)? else {
                last.unit.last = true;
                return Ok(None);
            };
            let bytes = next.text.len();
            Ok(Some((walk.read(next)?, bytes)))
        })
    }

    /// At most `count` units, `first` and each that `next` reads after the
    /// last with the length of its text: fewer once there is none, enough is
    /// read, or half the time is gone.
    fn units_after(
        &mut self,
        first: Read<P>,
        mut bytes: usize,
        count: u16,
        mut next: impl FnMut(&mut Self, &mut Read<P>) -> Answered<Option<(Read<P>, usize)>>,
    ) -> Answered<Vec<Read<P>>> {
        let (mut controls, mut runs) = (0_usize, 0_usize);
        let mut units = vec![first];
        for _ in 1..count {
            let Some(last) = units.last_mut() else {
                break;
            };
            let (more_controls, more_runs) = list::counts(last.text.pieces());
            controls = more_controls.saturating_add(controls);
            runs = more_runs.saturating_add(runs);
            let full = controls >= MAX_CONTROLS || runs >= MAX_RUNS;
            if full || !reads_ahead(bytes) || self.out_of_time()? {
                break;
            }
            let Some((read, more)) = next(self, last)? else {
                break;
            };
            bytes = bytes.saturating_add(more);
            units.push(read);
        }
        Ok(units)
    }

    /// Reads the controls and the formatting of `unit`, whose text is read.
    fn read(&mut self, unit: Unit<P::Range>) -> Answered<Read<P>> {
        self.list = List::new();
        self.open.clear();
        let plain: Vec<u16> = unit.text.encode_utf16().collect();
        let walked = self.unit(&unit.range, &plain);
        self.finished(unit, &walked)
    }

    /// The unit whose read into the list ended as `walked` says.
    fn finished(&mut self, unit: Unit<P::Range>, walked: &Result<(), Stop>) -> Answered<Read<P>> {
        let ended = match walked {
            Ok(()) => Ended::Whole,
            Err(Stop::Full) => {
                log::handled!(
                    Category::Uia,
                    "a unit has more than an answer holds; it is cut"
                );
                Ended::Full
            }
            Err(Stop::Short) => {
                log::handled!(
                    Category::Uia,
                    "half the time to read a text is gone; the rest is read plain"
                );
                Ended::Plain(AppFailure::TimedOut)
            }
            Err(Stop::Failed(why)) => {
                log::handled!(
                    Category::Uia,
                    ?why,
                    "a text's formatting stopped reading; the rest is read plain"
                );
                Ended::Plain(*why)
            }
            Err(Stop::Step(error)) => return Err((*error).into()),
        };
        let list = std::mem::replace(&mut self.list, List::new());
        let listed = list.joined(ended, &unit.text);
        if listed.outer_missing {
            log::handled!(
                Category::Uia,
                "a text is in more controls than an answer opens; the outermost are left out"
            );
        }
        let text = formatted(listed, &unit);
        Ok(Read { unit, text })
    }
}
