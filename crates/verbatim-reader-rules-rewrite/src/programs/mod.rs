//! Remote programs: which of a segment's steps an outpost's worker runs as
//! one program, and how their answer answers them (`docs/design/recording.md`,
//! "The replay build's amendment", "A remote program's call is typed").
//! Each run of fusable text steps on one UI Automation text is one program,
//! and every other step runs by calls, in order. The program is one typed
//! call, [`UiaApi::run`](verbatim_protocol::api::UiaApi::run), carrying the
//! steps' shapes; the live API builds and runs it and reads its registers,
//! deciding nothing, and the choice here is made alike live and in the
//! replay. A step's program fills what the step reads ([`Raw`]) as its
//! calls do, and one assembly answers it ([`Segment::take_program_reads`]);
//! the contract suite proves the two reads alike against the real UI
//! Automation core (`crates/verbatim-api-matrix`, `contract`).
//!
//! A program ends after `Select`, and before a step whose worst case
//! would take it past [`table::LIMIT`] instructions ([`table`]). A step
//! whose point a program cannot find before it runs, or whose subject is
//! not the program's, starts another. A program that fails is run again
//! by calls, its steps that answered kept, each rerun logged to
//! [`verbatim_model::REMOTE_FALLBACK_TARGET`] so that a scenario meeting
//! one fails; a window whose provider runs no program (an import refused,
//! an instruction unsupported, or no remote operations at all) is read by
//! calls from then on, until the worker ends.

mod read;
pub mod table;

use std::fmt;

use verbatim_model::{DEFECT_TARGET, WindowHandle};
use verbatim_protocol::api::program::{
    Ends, Movement, Of, ProgramAnswer, ProgramFailure, Reading, Shape, Shapes, Spot,
};
use verbatim_protocol::api::uia::TextUnit;
use verbatim_protocol::api::{Missed, Unmade};
use verbatim_protocol::peer::batch::{self, Op, Point, PointOf, Subject, When};

use crate::execute::{Imported, Raw, Segment, text_range_unit};
use crate::platform::{Abandoned, Apis, Platform, RangeUnit};
use crate::values::Object;

pub use self::read::Unread;

/// Answers a segment's steps, each run of fusable text steps as one
/// program and every other step by calls.
///
/// # Errors
///
/// [`Abandoned`] when a call was refused: the run stops.
pub fn run_segment<A: Apis>(
    platform: &mut Platform<A>,
    mut segment: Segment<'_, A>,
) -> Result<(), Abandoned> {
    while let Some(next) = next(platform, &mut segment) {
        match next {
            Next::Calls(place) => segment.run_calls(platform, place)?,
            Next::Program(ran) => answer(platform, &mut segment, *ran)?,
        }
    }
    Ok(())
}

/// What a segment does next ([`next`]).
#[derive(Debug)]
pub enum Next<A: Apis> {
    /// Runs its steps by calls up to and through this place in its batch.
    Calls(usize),
    /// Takes what a program read.
    Program(Box<Ran<A>>),
}

/// What a program read of steps from `first` through `last`, places in the
/// batch: one read per step it answered, in order, and why it answered no
/// more, when it did not answer through `last`.
#[derive(Debug)]
pub struct Ran<A: Apis> {
    /// The text the program read.
    pub of: Imported<A>,
    /// The first step's place.
    pub first: usize,
    /// The last step's place.
    pub last: usize,
    /// The most instructions its steps declare they execute.
    pub worst: u32,
    /// The reads, from `first` on.
    pub reads: Vec<Raw<A::Range>>,
    /// Why the reads stop before `last`, if they do.
    pub stopped: Option<Stopped>,
}

/// Why a program's reads stop before its last step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stopped {
    /// The text has no text pattern, or a step's point was not found by
    /// an earlier step: the calls answer as they answer for that.
    NotFound,
    /// The program failed, or a step's registers are no read of it.
    Failed(Unread),
    /// The replay's recording does not answer the program, a miss its
    /// source listed: the steps run by calls.
    Missed,
    /// The gate refused the program, since its worker was abandoned: the
    /// steps' calls are refused too, and the run stops.
    Refused,
}

impl fmt::Display for Stopped {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => f.write_str("a text or a point was not found"),
            Self::Failed(unread) => unread.fmt(f),
            Self::Missed => f.write_str("the recording does not answer the program"),
            Self::Refused => f.write_str("the gate refused the program"),
        }
    }
}

/// What `segment` does next: `None` once it is answered.
pub fn next<A: Apis>(platform: &mut Platform<A>, segment: &mut Segment<'_, A>) -> Option<Next<A>> {
    let first = segment.place();
    let count = segment.steps().count();
    let batch = segment.batch();
    let steps = batch.steps().get(first..first.checked_add(count)?)?;
    let (step, _) = steps.split_first()?;
    let Some(subject) = fusable(step).map(|(fused, _)| fused.subject()) else {
        return Some(Next::Calls(first));
    };
    let Ok(of) = segment.import(platform, subject) else {
        return Some(Next::Calls(first));
    };
    let Object::Uia(element) = of.object() else {
        return Some(Next::Calls(first));
    };
    let element = element.clone();
    if platform.is_classic(of.window().handle) {
        return Some(Next::Calls(first));
    }
    let mut plan = Plan::new(first);
    // The place of the last step the program takes.
    let mut last = None;
    for (place, step) in (first..).zip(steps) {
        let Some((fused, row)) = fusable(step) else {
            break;
        };
        if !(plan.shapes.is_empty() || same(subject, fused.subject())) {
            break;
        }
        if !plan.takes(platform, segment, &of, row, &fused) {
            break;
        }
        last = Some(place);
        // A program ends after an act.
        if matches!(step, Op::Select(_)) {
            break;
        }
    }
    let Some(last) = last else {
        return Some(Next::Calls(first));
    };
    // As the calls do: an act once its request's due has passed fails it
    // and every step after it.
    if matches!(step, Op::Select(_)) && !segment.may_act(platform) {
        return Some(Next::Calls(first));
    }
    Some(Next::Program(Box::new(
        plan.run(platform, last, of, &element),
    )))
}

/// Answers the steps `ran` read, its reads parsed once against the
/// segment's steps, and runs the rest of its steps by calls, logging each
/// that a program failed to read. Reads that do not parse, a defect of the
/// program's plan, answer no step: the defect is logged and every step the
/// program took runs by calls.
///
/// # Errors
///
/// [`Abandoned`] when a call was refused, which stops the run.
pub fn answer<A: Apis>(
    platform: &mut Platform<A>,
    segment: &mut Segment<'_, A>,
    ran: Ran<A>,
) -> Result<(), Abandoned> {
    let Ran {
        of,
        first,
        last,
        reads,
        stopped,
        ..
    } = ran;
    let taken = segment.take_program_reads(&of, (first, last), reads, stopped.is_some());
    if let Err(misread) = taken {
        tracing::error!(target: DEFECT_TARGET, ?misread,
            "a program's reads are not of its steps; its steps run by calls");
    }
    match stopped {
        Some(Stopped::Failed(unread)) => fell_back(of.window().handle, unread),
        // No step runs after a refusal.
        Some(Stopped::Refused) => return Err(Abandoned),
        Some(Stopped::NotFound | Stopped::Missed) | None => {}
    }
    // A `Select` the failed program ran is made again, accepted as rare
    // (the crate guide's "Remote programs") (Claude, 2026-12-07).
    segment.run_calls(platform, last)
}

/// Logs that a program failed and its steps run by calls.
fn fell_back(window: WindowHandle, unread: Unread) {
    tracing::warn!(
        target: verbatim_model::REMOTE_FALLBACK_TARGET,
        window = window.0,
        error = %unread,
        "a remote program failed; its steps run by calls"
    );
}

/// A step a program may run, its units parsed once into those a program
/// reads and moves by.
pub(crate) enum Fused<'a> {
    Caret(&'a batch::Caret),
    ReadText {
        read: &'a batch::ReadText,
        movement: Option<Movement>,
        reading: Reading,
    },
    ReadRange(&'a batch::ReadRange),
    Select(&'a batch::Select),
    Visible(&'a batch::Visible),
    Move {
        moved: &'a batch::Move,
        movement: Movement,
    },
    ComparePoints(&'a batch::ComparePoints),
}

impl<'a> Fused<'a> {
    /// The text the step is of.
    const fn subject(&self) -> &'a Subject {
        match self {
            Self::Caret(caret) => &caret.subject,
            Self::ReadText { read, .. } => &read.subject,
            Self::ReadRange(read) => &read.subject,
            Self::Select(select) => &select.subject,
            Self::Visible(visible) => &visible.subject,
            Self::Move { moved, .. } => &moved.subject,
            Self::ComparePoints(compare) => &compare.subject,
        }
    }
}

/// The step a program may run, with its row of the table, if `step` is
/// one.
pub(crate) fn fusable(step: &Op) -> Option<(Fused<'_>, table::Row)> {
    if !matches!(step.when(), When::Always) {
        return None;
    }
    let row = table::row(step.kind())?;
    let fused = match step {
        // PERF(port): a caret read that adopts another element when its
        // own has no text runs by calls.
        Op::Caret(caret) => {
            if caret.adopt.is_some() {
                return None;
            }
            Fused::Caret(caret)
        }
        Op::ReadText(read) => Fused::ReadText {
            read,
            movement: match read.movement {
                Some(moved) => Some(movement(moved)?),
                None => None,
            },
            // A span's end moves by its unit, as a movement does; units are
            // read by UI Automation's.
            reading: if read.whole {
                Reading::Span(movable(read.unit)?)
            } else {
                Reading::Units(uia_unit(text_range_unit(read.unit)?))
            },
        },
        Op::ReadRange(read) => Fused::ReadRange(read),
        Op::Select(select) => Fused::Select(select),
        Op::Visible(visible) => Fused::Visible(visible),
        Op::Move(moved) => Fused::Move {
            moved,
            movement: movement(moved.movement)?,
        },
        Op::ComparePoints(compare) => Fused::ComparePoints(compare),
        Op::Read(_)
        | Op::Test(_)
        | Op::Related(_)
        | Op::Ancestors(_)
        | Op::Descendants(_)
        | Op::IsOneOf(_)
        | Op::Activate(_)
        | Op::TakeFocus(_)
        | Op::CompareSelection(_)
        | Op::Locate(_)
        | Op::MoveBySentence(_)
        | Op::FindText(_)
        | Op::ReadColours(_) => return None,
    };
    Some((fused, row))
}

/// UI Automation's unit for a range unit.
const fn uia_unit(unit: RangeUnit) -> TextUnit {
    match unit {
        RangeUnit::Character => TextUnit::Character,
        RangeUnit::Word => TextUnit::Word,
        RangeUnit::Line => TextUnit::Line,
        RangeUnit::Paragraph => TextUnit::Paragraph,
        RangeUnit::Page => TextUnit::Page,
        RangeUnit::Document => TextUnit::Document,
    }
}

/// The unit a program moves by for `unit`, if it can: one UI Automation
/// has, or the document.
pub(crate) fn movable(unit: verbatim_model::TextUnit) -> Option<TextUnit> {
    if unit == verbatim_model::TextUnit::Document {
        Some(TextUnit::Document)
    } else {
        text_range_unit(unit).map(uia_unit)
    }
}

pub(crate) fn movement(movement: verbatim_model::TextMovement) -> Option<Movement> {
    Some(Movement {
        unit: movable(movement.unit)?,
        count: movement.count,
    })
}

/// Whether two steps' subjects are surely the same text, which the
/// program then imports once.
pub(crate) fn same(one: &Subject, other: &Subject) -> bool {
    match (one, other) {
        (Subject::Node(one), Subject::Node(other)) => one.id() == other.id(),
        (Subject::Token(one, _), Subject::Token(other, _)) => one.id() == other.id(),
        (Subject::Result(one), Subject::Result(other)) => one == other,
        (
            Subject::Item { of, index },
            Subject::Item {
                of: other_of,
                index: other_index,
            },
        ) => of == other_of && index == other_index,
        // A focus or a window may be read anew by each step's calls.
        _ => false,
    }
}

/// Which point of an earlier step's read a point names.
const fn of(point: PointOf) -> Of {
    match point {
        PointOf::Caret => Of::Caret,
        PointOf::SelectionStart => Of::SelectionStart,
        PointOf::SelectionEnd => Of::SelectionEnd,
        PointOf::ChunkStart => Of::ChunkStart,
        PointOf::ChunkEnd => Of::ChunkEnd,
        PointOf::VisibleStart => Of::VisibleStart,
        PointOf::VisibleEnd => Of::VisibleEnd,
        PointOf::Moved => Of::Moved,
    }
}

/// The steps a program takes, as it is planned.
struct Plan<A: Apis> {
    first: usize,
    shapes: Shapes,
    ranges: Vec<A::Range>,
    cost: u32,
}

impl<A: Apis> Plan<A> {
    const fn new(first: usize) -> Self {
        Self {
            first,
            shapes: Shapes::new(),
            ranges: Vec::new(),
            cost: 0,
        }
    }

    /// Takes `step`, one of the program's text's, into the program, if its
    /// points are found and it keeps the program within the limit.
    fn takes(
        &mut self,
        platform: &mut Platform<A>,
        segment: &mut Segment<'_, A>,
        of: &Imported<A>,
        row: table::Row,
        fused: &Fused<'_>,
    ) -> bool {
        let ranges = self.ranges.len();
        let shape = self.shape(platform, segment, of, fused);
        let cost = shape.map(|shape| self.cost.saturating_add(row.worst(shape.units())));
        match (shape, cost) {
            (Some(shape), Some(cost))
                if cost <= table::LIMIT && self.shapes.push(shape).is_ok() =>
            {
                self.cost = cost;
                true
            }
            _ => {
                self.ranges.truncate(ranges);
                false
            }
        }
    }

    /// `fused`'s shape, its points found.
    fn shape(
        &mut self,
        platform: &mut Platform<A>,
        segment: &mut Segment<'_, A>,
        of: &Imported<A>,
        fused: &Fused<'_>,
    ) -> Option<Shape> {
        let mut spot = |plan: &mut Self, point: &Point| plan.spot(platform, segment, of, point);
        Some(match *fused {
            Fused::Caret(caret) => Shape::Caret {
                char_offset: caret.char_offset,
            },
            Fused::ReadText {
                read,
                movement,
                reading,
            } => Shape::ReadText {
                at: spot(self, &read.at)?,
                movement,
                reading,
                count: read.count,
                char_offset: read.char_offset,
            },
            Fused::ReadRange(read) => Shape::ReadRange(
                self.ends(&mut spot, (&read.start, &read.end, read.through.as_ref()))?,
            ),
            Fused::Select(select) => Shape::Select(self.ends(
                &mut spot,
                (&select.start, &select.end, select.through.as_ref()),
            )?),
            Fused::Visible(_) => Shape::Visible,
            Fused::Move { moved, movement } => Shape::Move {
                at: spot(self, &moved.at)?,
                movement,
                char_offset: moved.char_offset,
            },
            Fused::ComparePoints(compare) => Shape::ComparePoints {
                point: spot(self, &compare.point)?,
                than: spot(self, &compare.than)?,
            },
        })
    }

    fn ends(
        &mut self,
        spot: &mut impl FnMut(&mut Self, &Point) -> Option<Spot>,
        (start, end, through): (&Point, &Point, Option<&batch::Through>),
    ) -> Option<Ends> {
        let start = spot(self, start)?;
        let end = spot(self, end)?;
        let through = match through {
            Some(through) => Some((spot(self, &through.start)?, spot(self, &through.end)?)),
            None => None,
        };
        Some(Ends {
            start,
            end,
            through,
        })
    }

    /// Where `point` is for the program: the text's ends, a point an
    /// earlier step of the program reads, or else one found by calls and
    /// imported.
    fn spot(
        &mut self,
        platform: &mut Platform<A>,
        segment: &mut Segment<'_, A>,
        imported: &Imported<A>,
        point: &Point,
    ) -> Option<Spot> {
        match point {
            Point::Start => return Some(Spot::Start),
            Point::End => return Some(Spot::End),
            Point::Of(place, point_of) => {
                // A point of a step before the program's first is imported.
                if let Some(index) = usize::from(place.0).checked_sub(self.first) {
                    // `Shapes::push` takes it only of a step that reads it.
                    return Some(Spot::Step(index, of(*point_of)));
                }
            }
            Point::Held { .. } | Point::Baseline { .. } => {}
        }
        let range = segment.import_point(platform, imported, point).ok()?;
        let index = self.ranges.len();
        self.ranges.push(range);
        Some(Spot::Imported(index))
    }

    /// Runs the program on `element`'s text, `last` the place of the last
    /// step it took, and reads what each step read.
    fn run(
        self,
        platform: &mut Platform<A>,
        last: usize,
        of: Imported<A>,
        element: &A::Element,
    ) -> Ran<A> {
        let Self {
            first,
            shapes,
            ranges,
            cost,
        } = self;
        let began = platform.now();
        let mut ran = Ran {
            of,
            first,
            last,
            worst: cost,
            reads: Vec::new(),
            stopped: None,
        };
        let answer = match platform.api().run(element, &ranges, &shapes) {
            Ok(Ok(answer)) => answer,
            Ok(Err(failure)) => {
                if matches!(
                    failure,
                    ProgramFailure::Import(_)
                        | ProgramFailure::Unsupported(_)
                        | ProgramFailure::Unavailable(_)
                ) {
                    platform.keep_classic(ran.of.window().handle);
                }
                ran.stopped = Some(Stopped::Failed(Unread::Failed(failure)));
                return ran;
            }
            Err(Unmade::Refused) => {
                ran.stopped = Some(Stopped::Refused);
                return ran;
            }
            Err(Unmade::Missed(miss)) => {
                let Missed = miss.into();
                ran.stopped = Some(Stopped::Missed);
                return ran;
            }
        };
        let ProgramAnswer { text, steps } = answer;
        ran.stopped = match text {
            Ok(true) => None,
            Ok(false) => Some(Stopped::NotFound),
            Err(failure) => Some(Stopped::Failed(Unread::Failed(failure))),
        };
        if ran.stopped.is_some() {
            return ran;
        }
        for step in steps {
            // A step that always runs has no register that says it ran.
            let found = match step.ran {
                Some(found) => found,
                None => Ok(true),
            };
            let raw = match found {
                Ok(true) => read::raw(platform, step.read, began),
                Ok(false) => {
                    ran.stopped = Some(Stopped::NotFound);
                    break;
                }
                Err(failure) => Err(Unread::Failed(failure)),
            };
            match raw {
                Ok(raw) => ran.reads.push(raw),
                Err(unread) => {
                    ran.stopped = Some(Stopped::Failed(unread));
                    break;
                }
            }
        }
        ran
    }
}

#[cfg(test)]
mod fusing_tests;
