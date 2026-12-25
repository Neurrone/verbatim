//! Remote programs: which of a segment's steps an outpost's worker runs as
//! one program, and how their answer answers them.
//! Each run of fusable text steps on one UI Automation text is one program,
//! and every other step runs by calls, in order. The program is one typed
//! call, [`UiaApi::run`](verbatim_windows_calls::api::UiaApi::run), carrying the
//! steps' shapes; the live API builds and runs it and reads its registers,
//! deciding nothing, and the choice here is made alike live and in the
//! replay. A step's program fills what the step reads ([`Raw`]) as its
//! calls do, and one assembly answers it ([`Segment::take_program_reads`]);
//! the contract suite proves the two reads alike against the real UI
//! Automation core (`crates/verbatim-api-matrix`, `contract`).
//!
//! A program ends after `Select`, and before a step whose worst case beside
//! the earlier ones' would take it past [`table::LIMIT`] instructions. Its first
//! step always fits: each kind that joins a program declares that it does, or
//! that its run can go on ([`table`], which also says which kinds do not). A
//! `ReadTextWithFormatting` is two shapes, its text and then its first unit's
//! controls, which are lent what the other steps leave of that limit and go on
//! in runs of their own (`execute/formatted/runs.rs`). A step
//! whose point a program cannot find before it runs, or whose subject is
//! not the program's, starts another. A program that fails is run again
//! by calls, its steps that answered kept, each rerun logged by
//! [`verbatim_log::uia_classic_fallback!`] so that a scenario meeting one
//! fails; a window whose provider runs no program (an import refused,
//! an instruction unsupported, or no remote operations at all) is read by
//! calls from then on, until the worker ends.

mod read;
pub mod table;

use verbatim_log::{self as log, Category};
use verbatim_model::WindowHandle;
use verbatim_protocol::peer::Named;
use verbatim_protocol::peer::batch::{self, Before, Op, Point, PointOf, StepPlace, When};
use verbatim_windows_calls::api::program::{
    Ends, Movement, Of, ProgramAnswer, ProgramFailure, Reading, Shape, Shapes, Spot, StepRead,
};
use verbatim_windows_calls::api::uia::TextUnit;
use verbatim_windows_calls::api::{Missed, Unmade};

use crate::execute::{self, Imported, Raw, Segment, text_range_unit};
use crate::platform::{Abandoned, Apis, Classic, Platform};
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
    pub reads: Vec<Raw<A::Range, A::Element>>,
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
    /// source listed, which fails the replay: the steps run by calls.
    Missed(Missed),
    /// The gate refused the program, since its worker was abandoned: the
    /// steps' calls are refused too, and the run stops.
    Refused,
}

/// What `segment` does next: `None` once it is answered.
pub fn next<A: Apis>(platform: &mut Platform<A>, segment: &mut Segment<'_, A>) -> Option<Next<A>> {
    let first = segment.place();
    let count = segment.steps().count();
    let batch = segment.batch();
    let steps = batch.steps().get(first..first.checked_add(count)?)?;
    let (step, _) = steps.split_first()?;
    let Some(subject) = fusable(step).map(|fused| fused.subject()) else {
        return Some(Next::Calls(first));
    };
    let Ok(of) = segment.import(platform, subject.clone()) else {
        return Some(Next::Calls(first));
    };
    let Object::Uia(element) = of.object() else {
        return Some(Next::Calls(first));
    };
    let element = element.clone();
    let classic = match platform.classic(of.window().handle) {
        // A replay's miss is listed by its source, which fails the replay:
        // the steps run by calls, as for a program's miss.
        Ok(Some(Classic::Every)) | Err(Missed { .. }) => return Some(Next::Calls(first)),
        Ok(classic) => classic,
    };
    let mut plan = Plan::new(first);
    // The place of the last step the program takes.
    let mut last = None;
    for (place, step) in (first..).zip(steps) {
        let Some(fused) = fusable(step) else {
            break;
        };
        if !(plan.shapes.is_empty() || same(&subject, &fused.subject())) {
            break;
        }
        if classic == Some(Classic::Formatted) && matches!(fused, Fused::Formatted { .. }) {
            break;
        }
        if !plan.takes(platform, segment, &of, &fused) {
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
    if matches!(step, Op::Select(_)) && !matches!(segment.may_act(platform), Ok(true)) {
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
    let taken = segment.take_program_reads(platform, &of, (first, last), reads, stopped.is_some());
    if let Err(misread) = taken {
        log::defect!(
            Category::Uia,
            ?misread,
            "a program's reads are not of its steps; its steps run by calls"
        );
    }
    match stopped {
        Some(Stopped::Failed(unread)) => fell_back(of.window().handle, unread),
        // No step runs after a refusal.
        Some(Stopped::Refused) => return Err(Abandoned),
        Some(Stopped::NotFound | Stopped::Missed(_)) | None => {}
    }
    // A `Select` the failed program ran is made again, accepted as rare
    // (Claude, 2026-12-07).
    segment.run_calls(platform, last)
}

/// Logs that a program failed and its steps run by calls.
fn fell_back(window: WindowHandle, unread: Unread) {
    log::uia_classic_fallback!(
        window = window.get(),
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
    CompareSelection(&'a batch::CompareSelection),
    Formatted {
        read: &'a batch::ReadTextWithFormatting,
        unit: TextUnit,
    },
}

impl<'a> Fused<'a> {
    /// The text the step is of.
    fn subject(&self) -> Named<'a> {
        match self {
            Self::Caret(caret) => caret.subject.named(),
            Self::ReadText { read, .. } => read.subject.named(),
            Self::ReadRange(read) => read.subject.named(),
            Self::Select(select) => select.subject.named(),
            Self::Visible(visible) => visible.subject.named(),
            Self::Move { moved, .. } => moved.subject.named(),
            Self::ComparePoints(compare) => compare.subject.named(),
            Self::CompareSelection(compare) => compare.subject.named(),
            Self::Formatted { read, .. } => read.subject.named(),
        }
    }

    /// Its kind's row of the table.
    fn row(&self) -> table::Row {
        const fn of<S: table::Joins>(_: &S) -> table::Row {
            table::row::<S>()
        }
        match *self {
            Self::Caret(step) => of(step),
            Self::ReadText { read, .. } => of(read),
            Self::ReadRange(step) => of(step),
            Self::Select(step) => of(step),
            Self::Visible(step) => of(step),
            Self::Move { moved, .. } => of(moved),
            Self::ComparePoints(step) => of(step),
            Self::CompareSelection(step) => of(step),
            Self::Formatted { read, .. } => of(read),
        }
    }
}

/// The step a program may run, if `step` is one.
pub(crate) fn fusable(step: &Op) -> Option<Fused<'_>> {
    if !matches!(step.when(), When::Always) {
        return None;
    }
    Some(match step {
        Op::Caret(caret) => Fused::Caret(caret),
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
                Reading::Units(text_range_unit(read.unit)?)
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
        Op::CompareSelection(compare) => Fused::CompareSelection(compare),
        Op::ReadTextWithFormatting(read) => Fused::Formatted {
            read,
            unit: text_range_unit(read.unit)?,
        },
        Op::Read(_)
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
        | Op::ReadColours(_) => return None,
    })
}

/// The unit a program moves by for `unit`, if it can: one UI Automation
/// has, or the document.
pub(crate) fn movable(unit: verbatim_model::TextUnit) -> Option<TextUnit> {
    if unit == verbatim_model::TextUnit::Document {
        Some(TextUnit::Document)
    } else {
        text_range_unit(unit)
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
pub(crate) fn same(one: &Named<'_>, other: &Named<'_>) -> bool {
    match (one, other) {
        (Named::Node(one), Named::Node(other)) => one.id() == other.id(),
        (Named::Token(one), Named::Token(other)) => one.id() == other.id(),
        (
            Named::Earlier { place, item },
            Named::Earlier {
                place: other_place,
                item: other_item,
            },
        ) => place == other_place && item == other_item,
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
    /// Where each step's first shape is among them.
    places: Vec<usize>,
    ranges: Vec<A::Range>,
    /// The most the steps execute, but for each read of a text's controls and
    /// formatting, of which there are `fields`.
    cost: u32,
    fields: u32,
}

impl<A: Apis> Plan<A> {
    const fn new(first: usize) -> Self {
        Self {
            first,
            shapes: Shapes::new(),
            places: Vec::new(),
            ranges: Vec::new(),
            cost: 0,
            fields: 0,
        }
    }

    /// Takes `step`, one of the program's text's, into the program, if its
    /// points are found and, after the first, it keeps the program within the
    /// limit.
    fn takes(
        &mut self,
        platform: &mut Platform<A>,
        segment: &mut Segment<'_, A>,
        of: &Imported<A>,
        fused: &Fused<'_>,
    ) -> bool {
        let ranges = self.ranges.len();
        let taken = self.take(platform, segment, of, fused);
        if taken.is_none() {
            self.ranges.truncate(ranges);
        }
        taken.is_some()
    }

    fn take(
        &mut self,
        platform: &mut Platform<A>,
        segment: &mut Segment<'_, A>,
        of: &Imported<A>,
        fused: &Fused<'_>,
    ) -> Option<()> {
        let row = fused.row();
        let shape = self.shape(platform, segment, of, fused)?;
        let place = self.shapes.len();
        let fields = match fused {
            Fused::Formatted { read, .. } => {
                Some(execute::fields(read, Spot::Step(place, Of::Chunk)))
            }
            Fused::Caret(_)
            | Fused::ReadText { .. }
            | Fused::ReadRange(_)
            | Fused::Select(_)
            | Fused::Visible(_)
            | Fused::Move { .. }
            | Fused::ComparePoints(_)
            | Fused::CompareSelection(_) => None,
        };
        let cost = self.cost.saturating_add(row.worst(shape.units()));
        let reads = self.fields.saturating_add(u32::from(row.goes_on()));
        let worst = cost.saturating_add(table::FIELDS.saturating_mul(reads));
        // The first fits by its kind's bound, so no step is left to the calls
        // for its size.
        if !self.places.is_empty() && worst > table::LIMIT {
            return None;
        }
        self.shapes.push(shape).ok()?;
        if let Some(fields) = fields {
            // Of the text just before it, so it is taken.
            self.shapes.push(Shape::Fields(fields)).ok()?;
        }
        self.places.push(place);
        self.cost = cost;
        self.fields = reads;
        Some(())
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
            Fused::CompareSelection(compare) => Shape::CompareSelection {
                before: match &compare.before {
                    Before::Baseline(_) => {
                        self.imported(segment.import_before(&compare.before).ok()?)
                    }
                    Before::SelectionOf(place) => self.selection(segment, *place)?,
                },
                after: self.selection(segment, compare.after)?,
                whole: compare.whole,
            },
            Fused::Formatted { read, unit } => Shape::ReadText {
                at: spot(self, &read.at)?,
                movement: None,
                reading: Reading::Units(unit),
                count: read.count,
                char_offset: read.char_offset,
            },
        })
    }

    /// The range of the selection the caret read at `place` found: one of
    /// the program's own steps, or one it imports.
    fn selection(&mut self, segment: &Segment<'_, A>, place: StepPlace) -> Option<Spot> {
        Some(match usize::from(place.0).checked_sub(self.first) {
            // A step may have two shapes ([`Self::places`]).
            Some(step) => Spot::Step(*self.places.get(step)?, Of::Selection),
            None => self.imported(segment.import_after(place).ok()?),
        })
    }

    /// Takes `range` among those the program imports.
    fn imported(&mut self, range: A::Range) -> Spot {
        let index = self.ranges.len();
        self.ranges.push(range);
        Spot::Imported(index)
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
                    let shape = self.places.get(index)?;
                    return Some(Spot::Step(*shape, of(*point_of)));
                }
            }
            Point::Held { .. } | Point::Baseline { .. } => {}
        }
        let range = segment.import_point(platform, imported, point).ok()?;
        Some(self.imported(range))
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
            mut shapes,
            places: _,
            ranges,
            mut cost,
            fields,
        } = self;
        if let Some(lent) = table::LIMIT.saturating_sub(cost).checked_div(fields) {
            let lent = platform.lent(lent);
            shapes.lend(lent);
            cost = cost.saturating_add(lent.saturating_mul(fields));
        }
        let mut ran = Ran {
            of,
            first,
            last,
            worst: cost,
            reads: Vec::new(),
            stopped: None,
        };
        let began = match platform.now() {
            Ok(began) => began,
            Err(miss) => {
                ran.stopped = Some(Stopped::Missed(miss.into()));
                return ran;
            }
        };
        let answer = match platform.api().run(element, &ranges, &shapes) {
            Ok(Ok(answer)) => answer,
            Ok(Err(failure)) => {
                let classic = match failure {
                    ProgramFailure::Unsupported(_) if fields > 0 => Some(Classic::Formatted),
                    ProgramFailure::Import(_)
                    | ProgramFailure::Unsupported(_)
                    | ProgramFailure::Unavailable(_) => Some(Classic::Every),
                    ProgramFailure::Execute(_)
                    | ProgramFailure::Uia(_)
                    | ProgramFailure::ResultType { .. }
                    | ProgramFailure::MissingResult(_)
                    | ProgramFailure::Failed { .. } => None,
                };
                if let Some(classic) = classic
                    && let Err(miss) = platform.keep_classic(ran.of.window().handle, classic)
                {
                    ran.stopped = Some(Stopped::Missed(miss));
                    return ran;
                }
                ran.stopped = Some(Stopped::Failed(Unread::Failed(failure)));
                return ran;
            }
            Err(Unmade::Refused) => {
                ran.stopped = Some(Stopped::Refused);
                return ran;
            }
            Err(Unmade::Missed(miss)) => {
                ran.stopped = Some(Stopped::Missed(miss.into()));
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
                Ok(true) => {
                    if let StepRead::Fields(fields) = step.read {
                        read::with_fields(ran.reads.pop(), fields, began)
                    } else {
                        read::raw::<A>(step.read, began)
                    }
                }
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
