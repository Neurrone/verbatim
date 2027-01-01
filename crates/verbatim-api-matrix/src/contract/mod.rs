//! The remote-program contract suite (ADR 0007, "The rewrite"): for each kind of program the
//! outposts' emitter table allows
//! (`crates/deterministic/verbatim-reader-rules/src/execute/steps.rs`), a case that
//! runs its steps as a program against the real UI Automation core and
//! mockapp's provider, and reads each step again by calls at once, and
//! fails unless the two reads are the same, the program ran without
//! falling back, and it executed no more instructions than the table
//! declares. `cargo xtask ci` fails for a kind of the table with no case
//! here.

mod facts;
mod step_caret;
mod step_compare_points;
mod step_compare_selection;
mod step_move;
mod step_read_range;
mod step_read_text;
mod step_read_text_with_formatting;
mod step_select;
mod step_visible;

use std::sync::{Arc, Mutex, PoisonError};

use crate::common::{Driver, Job, OnWorker, Outcome};
use verbatim_protocol::peer::batch::{Op, OpKind, StepOutcome, Subject};
use verbatim_protocol::peer::ids::NamesIds;
use verbatim_protocol::peer::reference::{ReaderRef, TextNodeRef, UiaNode};
use verbatim_reader_rules::execute::{Raw, Segment, Unit};
use verbatim_reader_rules::platform::Abandoned;
use verbatim_reader_rules::programs::{self, Next, Ran};
use verbatim_windows_calls::api::uia::Endpoint;

use verbatim_reader_live::reader::platform::{Element, Range, WinApis, WinPlatform};
use verbatim_recording::recorder::{Recorder, unrecorded};

use crate::common::{Child, MockApp, baseline, batch, caret, caret_pass, element, reach, run_of};

/// What the suite saw of one batch.
#[derive(Debug, Default)]
pub struct Seen {
    /// Each program: the kinds of its steps, the instructions they
    /// declare at most, and why it answered fewer of them than it held, if
    /// it did.
    pub programs: Vec<(Vec<OpKind>, u32, Option<String>)>,
    /// Each step a program read: its kind, and how its read differs from
    /// the calls', if it does.
    pub compared: Vec<(OpKind, Result<(), String>)>,
}

/// Programs as an outpost's worker runs them, each step's read compared
/// with the calls' read of it before it is answered from the calls'.
fn contract(seen: Arc<Mutex<Seen>>) -> Driver {
    Box::new(move |platform, mut segment| {
        let mut seen = seen.lock().unwrap_or_else(PoisonError::into_inner);
        while let Some(next) = programs::next(platform, &mut segment) {
            match next {
                Next::Calls(place) => segment.run_calls(platform, place)?,
                Next::Program(ran) => compare(platform, &mut segment, *ran, &mut seen)?,
            }
        }
        Ok(())
    })
}

fn compare(
    platform: &mut WinPlatform,
    segment: &mut Segment<'_, WinApis>,
    ran: Ran<WinApis>,
    seen: &mut Seen,
) -> Result<(), Abandoned> {
    let Ran {
        of,
        first,
        last,
        worst,
        reads,
        stopped,
    } = ran;
    let batch = segment.batch();
    let kind = |place: usize| batch.steps()[place].kind();
    let kinds = (first..=last).map(kind).collect();
    seen.programs.push((
        kinds,
        worst,
        stopped.as_ref().map(|stopped| format!("{stopped:?}")),
    ));
    for (place, program) in (first..).zip(reads) {
        // The calls would make the selection themselves, so that a program that
        // makes none would pass.
        if let Raw::Select(_) = program {
            seen.compared.push((kind(place), Ok(())));
            let taken =
                segment.take_program_reads(platform, &of, (place, place), vec![program], false);
            assert_eq!(taken, Ok(()), "the program's selection answers its step");
            continue;
        }
        match segment.read_by_calls(platform) {
            Ok(calls) => {
                seen.compared
                    .push((kind(place), same(platform, &program, &calls)));
                let taken =
                    segment.take_program_reads(platform, &of, (place, place), vec![calls], false);
                assert_eq!(taken, Ok(()), "the calls' read answers its step");
            }
            Err(unfound) => {
                let why = unfound.why();
                seen.compared.push((
                    kind(place),
                    Err(format!("the calls found nothing: {why:?}")),
                ));
                segment.run_calls(platform, place)?;
            }
        }
    }
    segment.run_calls(platform, last)
}

/// Whether a string a program answered is `text`.
fn is(units: &[u16], text: &str) -> bool {
    units.iter().copied().eq(text.encode_utf16())
}

/// Whether two ranges span the same text.
fn same_range(platform: &mut WinPlatform, one: &Range, other: &Range) -> bool {
    [Endpoint::Start, Endpoint::End].into_iter().all(|end| {
        platform
            .compare(one, end, other, end)
            .is_ok_and(|past| past == 0)
    })
}

fn same_ranges(
    platform: &mut WinPlatform,
    what: &str,
    one: &Range,
    other: &Range,
) -> Result<(), String> {
    if same_range(platform, one, other) {
        Ok(())
    } else {
        Err(format!("{what}: the program's range is not the calls'"))
    }
}

fn same_values<T: PartialEq + std::fmt::Debug>(
    what: &str,
    one: &T,
    other: &T,
) -> Result<(), String> {
    if one == other {
        Ok(())
    } else {
        Err(format!(
            "{what}: the program read {one:?}, the calls {other:?}"
        ))
    }
}

fn same_units(
    platform: &mut WinPlatform,
    one: &[Unit<Range>],
    other: &[Unit<Range>],
) -> Result<(), String> {
    same_values("units", &one.len(), &other.len())?;
    for (one, other) in one.iter().zip(other) {
        same_ranges(platform, "a unit's start", &one.start, &other.start)?;
        same_ranges(platform, "a unit", &one.range, &other.range)?;
        same_values("a unit's text", &one.text, &other.text)?;
        same_values("a unit's offset", &one.offset, &other.offset)?;
        same_values("whether a unit is the last", &one.last, &other.last)?;
        same_values("whether a unit was cut", &one.truncated, &other.truncated)?;
    }
    Ok(())
}

/// Whether a program's read is the calls' read of the same step.
fn same(
    platform: &mut WinPlatform,
    program: &Raw<Range, Element>,
    calls: &Raw<Range, Element>,
) -> Result<(), String> {
    let differ = || Err(format!("the program read {program:?}, the calls {calls:?}"));
    match program {
        Raw::Caret(None) => {
            let Raw::Caret(None) = calls else {
                return differ();
            };
            Ok(())
        }
        Raw::Caret(Some(one)) => {
            let Raw::Caret(Some(other)) = calls else {
                return differ();
            };
            same_ranges(platform, "the caret", &one.caret, &other.caret)?;
            same_ranges(platform, "the selection", &one.selection, &other.selection)?;
            same_values(
                "the characters before the caret",
                &one.char_offset,
                &other.char_offset,
            )?;
            match (&one.ends, &other.ends) {
                (None, None) => Ok(()),
                (Some((one, one_top)), Some((other, other_top))) => {
                    same_ranges(platform, "the selection's end", one, other)?;
                    same_values("whether the caret is at the start", one_top, other_top)
                }
                (one, other) => Err(format!(
                    "the selection's ends: the program read {}, the calls {}",
                    one.is_some(),
                    other.is_some()
                )),
            }
        }
        Raw::ReadText(one) => {
            let Raw::ReadText(other) = calls else {
                return differ();
            };
            same_units(platform, &one.units, &other.units)?;
            same_ranges(platform, "the first unit's end", &one.end, &other.end)?;
            same_values("the movement", &one.moved, &other.moved)?;
            same_values(
                "the characters before",
                &one.char_offset,
                &other.char_offset,
            )
        }
        Raw::ReadRange(one) => {
            let Raw::ReadRange(other) = calls else {
                return differ();
            };
            same_values("the range's text", &one.text, &other.text)?;
            same_values("whether it was cut", &one.truncated, &other.truncated)?;
            same_values("its characters", &one.characters, &other.characters)
        }
        Raw::Visible(one) => {
            let Raw::Visible(other) = calls else {
                return differ();
            };
            same_ranges(platform, "the shown start", &one.start, &other.start)?;
            same_ranges(platform, "the shown end", &one.end, &other.end)?;
            same_values(
                "whether it is at the start",
                &one.at_text_start,
                &other.at_text_start,
            )?;
            same_values("the shown text", &one.text, &other.text)
        }
        Raw::Move(one) => {
            let Raw::Move(other) = calls else {
                return differ();
            };
            same_ranges(platform, "where it moved from", &one.from, &other.from)?;
            same_ranges(platform, "where it moved to", &one.to, &other.to)?;
            same_values("how far it moved", &one.moved, &other.moved)?;
            same_values(
                "the characters before",
                &one.char_offset,
                &other.char_offset,
            )
        }
        Raw::ComparePoints(one) => {
            let Raw::ComparePoints(other) = calls else {
                return differ();
            };
            same_values("the order", one, other)
        }
        Raw::CompareSelection(one) => {
            let Raw::CompareSelection(other) = calls else {
                return differ();
            };
            same_values("the difference", one, other)
        }
        Raw::OutsideText => {
            let Raw::OutsideText = calls else {
                return differ();
            };
            Ok(())
        }
        // The calls answer the first by themselves
        // ([`step_read_text_with_formatting`]), and are not asked the second.
        Raw::Formatted(_) | Raw::Select(_) => differ(),
    }
}

/// A worker on a thread of its own whose batches run as [`contract`]
/// drives them.
struct Reader {
    worker: OnWorker,
    seen: Arc<Mutex<Seen>>,
}

impl Reader {
    fn new(recorder: &'static Recorder) -> Self {
        Self {
            worker: OnWorker::start(recorder),
            seen: Arc::new(Mutex::new(Seen::default())),
        }
    }

    fn keep(&mut self, steps: Vec<Op>) -> Vec<StepOutcome> {
        let job = Job::Steps(run_of(1, batch(steps)));
        match self.worker.run(job).0 {
            Outcome::Ran(run) => run.finish(),
            outcome @ (Outcome::Own(_) | Outcome::Done | Outcome::Abandoned(_)) => {
                panic!("a batch's job gave {outcome:?}")
            }
        }
    }

    /// Runs `steps` as one batch as [`Self::keep`] does, with the worker's
    /// thread counting each program's instructions: the outcomes, and the
    /// counts in the order the programs ran.
    fn keep_counted(&mut self, steps: Vec<Op>) -> (Vec<StepOutcome>, Vec<Option<u32>>) {
        let run = run_of(1, batch(steps));
        match self
            .worker
            .run_driven(run, contract(Arc::clone(&self.seen)))
        {
            (Outcome::Ran(run), executed) => (run.finish(), executed),
            (outcome @ (Outcome::Own(_) | Outcome::Done | Outcome::Abandoned(_)), _) => {
                panic!("a batch's job gave {outcome:?}")
            }
        }
    }

    fn release(&mut self, sets: &mut [&mut Vec<StepOutcome>]) {
        let mut ids = Vec::new();
        for outcomes in sets.iter_mut() {
            outcomes.names_ids(&mut |named| ids.push(named.id()));
        }
        let (_, kept) = self.worker.run(Job::Release(ids, Vec::new()));
        assert_eq!(kept, 0, "the worker's arena after the test");
    }
}

/// What a batch of `steps` on mockapp's text field answered, each step
/// run as a program checked against its calls: the outcomes of `steps`.
///
/// # Panics
///
/// When a program fell back, a read differs from the calls', or a program
/// executed more instructions than its steps declare.
pub fn check(
    app: &MockApp,
    steps: impl FnOnce(&dyn Fn() -> Subject<TextNodeRef>) -> Vec<Op>,
) -> Vec<StepOutcome> {
    check_recorded(app, unrecorded(), steps)
}

/// As [`check`], the worker's calls written to `recorder`, for a case that
/// reads the program's recorded call.
///
/// # Panics
///
/// As [`check`].
pub fn check_recorded(
    app: &MockApp,
    recorder: &'static Recorder,
    steps: impl FnOnce(&dyn Fn() -> Subject<TextNodeRef>) -> Vec<Op>,
) -> Vec<StepOutcome> {
    let (reached, _) = reach(app, Child::Notes);
    let then = |node: &_, _: &_| steps(&|| Subject::from(node));
    checked(reached, recorder, |_| Vec::new(), then).0
}

/// As [`check`], of one pass of a caret key's wait after a caret read that held
/// the selection before the key, and that the pass was one program.
///
/// # Panics
///
/// As [`check`], and when the pass took more programs, or a call.
pub fn check_pass(app: &MockApp) -> Vec<StepOutcome> {
    let (reached, _) = reach(app, Child::Notes);
    let first = |node: &_| vec![caret(Subject::<TextNodeRef>::from(node))];
    let then = |node: &_, before: &[_]| caret_pass(node, &baseline(&before[0]));
    let (outcomes, programs) = checked(reached, unrecorded(), first, then);
    assert_eq!(programs, [outcomes.len()], "the steps of each program");
    outcomes
}

/// As [`check`], the steps of `then` given what an earlier batch, `first`, run by
/// calls and kept until the end, answered, mockapp told `changes` between them.
///
/// # Panics
///
/// As [`check`].
pub fn check_changed(
    app: &mut MockApp,
    first: impl FnOnce(&dyn Fn() -> Subject<TextNodeRef>) -> Vec<Op>,
    changes: &[String],
    then: impl FnOnce(&dyn Fn() -> Subject<TextNodeRef>, &[StepOutcome]) -> Vec<Op>,
) -> Vec<StepOutcome> {
    let (reached, _) = reach(app, Child::Notes);
    let first = |node: &_| first(&|| Subject::from(node));
    let then = |node: &_, before: &[_]| {
        for change in changes {
            app.apply(change);
        }
        then(&|| Subject::from(node), before)
    };
    checked(reached, unrecorded(), first, then).0
}

/// What the steps of `then` answered, given what those of `first` did, each
/// about the text field that `reached` reaches, the worker's calls written to
/// `recorder`; and how many steps each program held.
fn checked(
    reached: Vec<Op>,
    recorder: &'static Recorder,
    first: impl FnOnce(&ReaderRef<UiaNode>) -> Vec<Op>,
    then: impl FnOnce(&ReaderRef<UiaNode>, &[StepOutcome]) -> Vec<Op>,
) -> (Vec<StepOutcome>, Vec<usize>) {
    let mut reader = Reader::new(recorder);
    let mut kept = reader.keep(reached);
    let node = element(kept.last().expect("the text field's step"));
    let first = first(&node);
    let mut before = if first.is_empty() {
        Vec::new()
    } else {
        reader.keep(first)
    };
    *reader.seen.lock().unwrap_or_else(PoisonError::into_inner) = Seen::default();
    let steps = then(&node, &before);
    let count = steps.len();
    let (mut outcomes, executed) = reader.keep_counted(steps);
    let seen = std::mem::take(&mut *reader.seen.lock().unwrap_or_else(PoisonError::into_inner));
    assert!(
        !seen.programs.is_empty(),
        "no step ran as a program: {outcomes:?}"
    );
    assert_eq!(
        executed.len(),
        seen.programs.len(),
        "a count for each program run"
    );
    for ((kinds, declared, stopped), executed) in seen.programs.iter().zip(&executed) {
        assert_eq!(
            stopped, &None,
            "the program of {kinds:?} answered each of its steps"
        );
        let declared = *declared;
        let executed = executed.unwrap_or_else(|| panic!("the program of {kinds:?} was counted"));
        assert!(
            executed <= declared,
            "the program of {kinds:?} executed {executed} instructions, past the {declared} its steps declare"
        );
        eprintln!(
            "the program of {kinds:?} executed {executed} of the {declared} instructions its steps declare"
        );
    }
    let programs: Vec<_> = seen
        .programs
        .iter()
        .map(|(kinds, _, _)| kinds.len())
        .collect();
    assert_eq!(
        seen.compared.len(),
        programs.iter().sum::<usize>(),
        "each step a program held was compared"
    );
    for (kind, compared) in &seen.compared {
        assert_eq!(
            compared,
            &Ok(()),
            "the {kind:?} step's program read as its calls"
        );
    }
    assert_eq!(outcomes.len(), count, "an outcome per step");
    reader.release(&mut [&mut kept, &mut before, &mut outcomes]);
    (outcomes, programs)
}
