//! Remote programs: an outpost's worker runs each run of fusable text
//! steps on one UI Automation text as one program, and every other step by
//! calls, in order. A step's program fills what the
//! step reads ([`Raw`]) as its calls do, and one assembly answers it
//! ([`Segment::take_program_reads`]); the contract suite proves the two reads alike
//! against the real UI Automation core (`crates/verbatim-api-matrix`,
//! `contract`).
//!
//! A program ends after `Select`, and before a step whose worst case
//! would take it past [`table::LIMIT`] instructions ([`table`]). A step
//! whose point a program cannot find before it runs, or whose subject is
//! not the program's, starts another. A program that fails is run again
//! by calls, its steps that answered kept, each rerun logged to
//! [`verbatim_model::REMOTE_FALLBACK_TARGET`] so that a scenario meeting
//! one fails; a window whose provider runs no program (an import refused,
//! or an instruction unsupported) is read by calls from then on, until the
//! worker ends ([`RemoteCache`]).

mod emit;
mod read;
mod shape;
pub mod table;

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use windows::Win32::UI::Accessibility::IUIAutomationElement;

use verbatim_model::peer::ThreadId;
use verbatim_model::peer::batch::{self, Batch, Op, Point, Subject, When};
use verbatim_model::{DEFECT_TARGET, WindowHandle};
use verbatim_reader_rules_rewrite::execute::text_range_unit;
use verbatim_reader_rules_rewrite::execute::{Imported, Raw, Segment};
use verbatim_reader_rules_rewrite::platform::{Abandoned, Platform as _, RangeUnit};
use verbatim_reader_rules_rewrite::values::Object;
use verbatim_recording::raw::{Bytes, Raw as RecordedRaw};
use verbatim_uia_rops::{Error, Import, ProgramCache, Received};

use self::emit::Registers;
use self::shape::{Ends, Movement, Of, Reading, Shape, Shapes, Spot};
use crate::platform::{Programs, Range, Rid, WinPlatform};

/// An outpost's platform: runs of text steps as programs.
#[derive(Debug)]
pub struct Remote;

impl Programs for Remote {
    type Cache = RemoteCache;

    fn run_segment(
        platform: &mut WinPlatform<Self>,
        mut segment: Segment<'_, WinPlatform<Self>>,
    ) -> Result<(), Abandoned> {
        while let Some(next) = next(platform, &mut segment) {
            match next {
                Next::Calls(place) => segment.run_calls(platform, place)?,
                Next::Program(ran) => answer(platform, &mut segment, *ran)?,
            }
        }
        Ok(())
    }

    /// An outpost connects to its own application.
    fn connects(_: WindowHandle) {}
}

/// What a worker that runs programs keeps for its life: the programs it
/// built, by their shapes, a call cache that judges nothing; and the
/// windows whose providers run no program, by handle with their owning
/// thread, so that a reused handle costs calls at most.
#[derive(Default)]
pub struct RemoteCache {
    programs: ProgramCache<Shapes, Registers>,
    classic: HashMap<WindowHandle, ThreadId>,
}

impl std::fmt::Debug for RemoteCache {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RemoteCache")
            .field("classic", &self.classic)
            .finish_non_exhaustive()
    }
}

impl RemoteCache {
    fn is_classic(&self, window: WindowHandle) -> bool {
        owning_thread(window).is_some_and(|thread| self.classic.get(&window) == Some(&thread))
    }
}

/// The thread that owns `window`, `None` for a window that does not exist:
/// its raw read recorded, and composed by the shared rule
/// (`docs/design/recording.md`, section 3.1).
fn owning_thread(window: WindowHandle) -> Option<ThreadId> {
    verbatim_reader_rules_rewrite::answers::windows::window_thread(
        &mut verbatim_win32::system_windows::SystemRaw,
        window,
    )
}

/// What a segment does next ([`next`]).
#[derive(Debug)]
pub enum Next<M: Programs> {
    /// Runs its steps by calls up to and through this place in its batch.
    Calls(usize),
    /// Takes what a program read.
    Program(Box<Ran<M>>),
}

/// What a program read of steps from `first` through `last`, places in the
/// batch: one read per step it answered, in order, and why it answered no
/// more, when it did not answer through `last`.
#[derive(Debug)]
pub struct Ran<M: Programs> {
    /// The text the program read.
    pub of: Imported<WinPlatform<M>>,
    /// The first step's place.
    pub first: usize,
    /// The last step's place.
    pub last: usize,
    /// The most instructions its steps declare they execute.
    pub worst: u32,
    /// The reads, from `first` on.
    pub reads: Vec<Raw<Range>>,
    /// Why the reads stop before `last`, if they do.
    pub stopped: Option<Stopped>,
}

/// Why a program's reads stop before its last step.
#[derive(Debug)]
pub enum Stopped {
    /// The text has no text pattern, or a step's point was not found by
    /// an earlier step: the calls answer as they answer for that.
    NotFound,
    /// The program failed, or its answer could not be read.
    Failed(Error),
}

/// What `segment` does next: `None` once it is answered.
pub fn next<M: Programs<Cache = RemoteCache>>(
    platform: &mut WinPlatform<M>,
    segment: &mut Segment<'_, WinPlatform<M>>,
) -> Option<Next<M>> {
    let mut cache = std::mem::take(platform.cache());
    let next = plan_and_run(platform, &mut cache, segment);
    *platform.cache() = cache;
    next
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
pub fn answer<M: Programs>(
    platform: &mut WinPlatform<M>,
    segment: &mut Segment<'_, WinPlatform<M>>,
    ran: Ran<M>,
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
    if let Some(Stopped::Failed(error)) = &stopped {
        fell_back(of.window().handle, error);
    }
    // A `Select` the failed program ran is made again, accepted as rare
    // (the crate guide's "Remote programs") (Claude, 2026-12-07).
    segment.run_calls(platform, last)
}

/// Logs that a program failed and its steps run by calls, unless the call
/// gate stopped it, which stops the calls as well: the gate's `E_ABORT`
/// on a thread whose gate is dead, since an application may answer one
/// itself (`books/dev/src/reference/crates/verbatim-reader-windows.md`, "The Windows `Platform`").
fn fell_back(window: WindowHandle, error: &Error) {
    if let Error::Execute(error) = error
        && verbatim_win32::calls::is_abandoned(error)
        && verbatim_win32::calls::abandoned()
    {
        return;
    }
    tracing::warn!(
        target: verbatim_model::REMOTE_FALLBACK_TARGET,
        window = window.0,
        %error,
        "a remote program failed; its steps run by calls"
    );
}

fn plan_and_run<M: Programs>(
    platform: &mut WinPlatform<M>,
    cache: &mut RemoteCache,
    segment: &mut Segment<'_, WinPlatform<M>>,
) -> Option<Next<M>> {
    let first = segment.place();
    let count = segment.steps().count();
    let batch: Arc<Batch> = segment.batch();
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
    let element = (platform.uia_element(element).clone(), element.raw());
    let window = of.window().handle;
    if cache.is_classic(window) {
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
    Some(Next::Program(Box::new(plan.run(
        platform,
        cache,
        last,
        (of, &element),
    ))))
}

/// A step a program may run, its units parsed once into those a program
/// reads and moves by.
enum Fused<'a> {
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
fn fusable(step: &Op) -> Option<(Fused<'_>, table::Row)> {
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

/// The unit a program moves by for `unit`, if it can: one UI Automation
/// has, or the document.
fn movable(unit: verbatim_model::TextUnit) -> Option<RangeUnit> {
    if unit == verbatim_model::TextUnit::Document {
        Some(RangeUnit::Document)
    } else {
        text_range_unit(unit)
    }
}

/// Whether two steps' subjects are surely the same text, which the
/// program then imports once.
fn same(one: &Subject, other: &Subject) -> bool {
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

/// The steps a program takes, as it is planned.
struct Plan {
    first: usize,
    shapes: Shapes,
    ranges: Vec<Range>,
    cost: u32,
}

impl Plan {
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
    fn takes<M: Programs>(
        &mut self,
        platform: &mut WinPlatform<M>,
        segment: &mut Segment<'_, WinPlatform<M>>,
        of: &Imported<WinPlatform<M>>,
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
    fn shape<M: Programs>(
        &mut self,
        platform: &mut WinPlatform<M>,
        segment: &mut Segment<'_, WinPlatform<M>>,
        of: &Imported<WinPlatform<M>>,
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
        (start, end, through): (
            &Point,
            &Point,
            Option<&verbatim_model::peer::batch::Through>,
        ),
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
    fn spot<M: Programs>(
        &mut self,
        platform: &mut WinPlatform<M>,
        segment: &mut Segment<'_, WinPlatform<M>>,
        of: &Imported<WinPlatform<M>>,
        point: &Point,
    ) -> Option<Spot> {
        match point {
            Point::Start => return Some(Spot::Start),
            Point::End => return Some(Spot::End),
            Point::Of(place, point_of) => {
                // A point of a step before the program's first is imported.
                if let Some(index) = usize::from(place.0).checked_sub(self.first) {
                    // `Shapes::push` takes it only of a step that reads it.
                    return Some(Spot::Step(index, Of::from(*point_of)));
                }
            }
            Point::Held { .. } | Point::Baseline { .. } => {}
        }
        let range = segment.import_point(platform, of, point).ok()?;
        let index = self.ranges.len();
        self.ranges.push(range);
        Some(Spot::Imported(index))
    }

    /// Runs the program on `element`'s text, `last` the place of the last
    /// step it took, and reads what each step read.
    fn run<M: Programs>(
        self,
        platform: &mut WinPlatform<M>,
        cache: &mut RemoteCache,
        last: usize,
        (of, (element, element_raw)): (
            Imported<WinPlatform<M>>,
            &(IUIAutomationElement, RecordedRaw),
        ),
    ) -> Ran<M> {
        let Self {
            first,
            shapes,
            ranges,
            cost,
        } = self;
        let imports = || {
            let ranges = ranges
                .iter()
                .map(|range| Import::TextRange(range.com().clone()));
            std::iter::once(Import::Element(element.clone()))
                .chain(ranges)
                .collect()
        };
        let build = |b: &mut verbatim_uia_rops::Builder| {
            let element = b.import_element(element);
            let ranges: Vec<_> = ranges
                .iter()
                .map(|range| b.import_text_range(range.com()))
                .collect();
            emit::program(b, element, &ranges, &shapes)
        };
        let (operation, registers) = cache.programs.operation(shapes.clone(), imports, build);
        let began = platform.now();
        let mut ran = Ran {
            of,
            first,
            last,
            worst: cost,
            reads: Vec::new(),
            stopped: None,
        };
        let mut named = BTreeMap::new();
        let run = verbatim_recording::recorder::get().call(
            "uia remote program",
            || {
                let imports = std::iter::once(element_raw.clone())
                    .chain(ranges.iter().map(Range::raw))
                    .collect();
                vec![
                    RecordedRaw::Bytes(Bytes(operation.bytecode().to_vec())),
                    RecordedRaw::List(imports),
                ]
            },
            || operation.execute(),
            |run| {
                operation.raw_answer(run, &mut |operand, received| match received {
                    Received::TextRange(range) => {
                        let range = Range::new(range);
                        let raw = range.raw();
                        named.insert(operand, range);
                        raw
                    }
                    // Held only to be written: the reference and its id
                    // are released together.
                    Received::Element(element) => (element, Rid::mint()).1.raw(),
                })
            },
        );
        let outcome = match run {
            Ok(outcome) => outcome,
            Err(error) => {
                if matches!(
                    error,
                    Error::Import(_) | Error::Unsupported(_) | Error::Unavailable(_)
                ) {
                    let window = ran.of.window().handle;
                    // A window gone already is not kept: its handle names
                    // no thread to tell a reuse by.
                    if let Some(thread) = owning_thread(window) {
                        cache.classic.insert(window, thread);
                    }
                }
                ran.stopped = Some(Stopped::Failed(error));
                return ran;
            }
        };
        ran.stopped = match outcome.get(registers.text) {
            Ok(true) => None,
            Ok(false) => Some(Stopped::NotFound),
            Err(error) => Some(Stopped::Failed(error)),
        };
        if ran.stopped.is_some() {
            return ran;
        }
        for step in &registers.steps {
            let found = step.ran.map_or(Ok(true), |found| outcome.get(found));
            let raw = match found {
                Ok(true) => read::raw(
                    platform,
                    &read::Answer {
                        outcome: &outcome,
                        named: &named,
                    },
                    &step.read,
                    began,
                ),
                Ok(false) => {
                    ran.stopped = Some(Stopped::NotFound);
                    break;
                }
                Err(error) => Err(error),
            };
            match raw {
                Ok(raw) => ran.reads.push(raw),
                Err(error) => {
                    ran.stopped = Some(Stopped::Failed(error));
                    break;
                }
            }
        }
        ran
    }
}

fn movement(movement: verbatim_model::TextMovement) -> Option<Movement> {
    Some(Movement {
        unit: movable(movement.unit)?,
        count: movement.count,
    })
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod fusing_tests;
