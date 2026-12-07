//! The remote-program contract suite (`docs/design/rewrite/design.md`,
//! "Remote operations in the replay"): for each kind of program the
//! outposts' emitter table allows
//! (`crates/verbatim-reader-windows/src/programs/table.rs`), a case that
//! runs its steps as a program against the real UI Automation core and
//! mockapp's provider, and reads each step again by calls at once, and
//! fails unless the two reads are the same, the program ran without
//! falling back, and it executed no more instructions than the table
//! declares. `cargo xtask ci` fails for a kind of the table with no case
//! here.

mod step_caret;
mod step_compare_points;
mod step_move;
mod step_read_range;
mod step_read_text;
mod step_select;
mod step_visible;

use std::sync::{Arc, Mutex, PoisonError};

use windows::Win32::UI::Accessibility::IUIAutomationTextRange;

use verbatim_model::WindowHandle;
use verbatim_model::peer::Bound;
use verbatim_model::peer::batch::{Done, Op, OpKind, StepOutcome, Subject};
use verbatim_model::peer::fixtures::request;
use verbatim_model::peer::ids::NamesIds;
use verbatim_reader_rules_rewrite::arena::Names;
use verbatim_reader_rules_rewrite::crew::WorkerId;
use verbatim_reader_rules_rewrite::execute::{Raw, Segment, Unit};
use verbatim_reader_rules_rewrite::run::Run;
use verbatim_reader_rules_rewrite::worker::{Job, Outcome, Worker};
use verbatim_reader_windows::events::Hearing;
use verbatim_reader_windows::platform::{Programs, WinPlatform};
use verbatim_reader_windows::programs::{self, Next, Ran, RemoteCache};
use verbatim_uia::Mta;
use verbatim_uia::text::{Endpoint, TextRangeExt};
use verbatim_uia_rops::counting;

use crate::common::{Child, MockApp, batch, reach};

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
#[derive(Debug)]
struct Contract(Arc<Mutex<Seen>>);

impl Programs for Contract {
    type Cache = RemoteCache;

    fn run_segment(platform: &mut WinPlatform<Self>, mut segment: Segment<'_, WinPlatform<Self>>) {
        let seen = Arc::clone(&platform.programs().0);
        let mut seen = seen.lock().unwrap_or_else(PoisonError::into_inner);
        while let Some(next) = programs::next(platform, &mut segment) {
            match next {
                Next::Calls(place) => segment.run_calls(platform, place),
                Next::Program(ran) => compare(platform, &mut segment, ran, &mut seen),
            }
        }
    }

    fn connects(_: WindowHandle) {}
}

fn compare(
    platform: &mut WinPlatform<Contract>,
    segment: &mut Segment<'_, WinPlatform<Contract>>,
    ran: Ran<Contract>,
    seen: &mut Seen,
) {
    let Ran {
        of,
        first,
        last,
        worst,
        reads,
        stopped,
    } = ran;
    let batch = segment.batch();
    let kind = |place: usize| batch.steps()[place].op.kind();
    let kinds = (first..=last).map(kind).collect();
    seen.programs.push((
        kinds,
        worst,
        stopped.as_ref().map(|stopped| format!("{stopped:?}")),
    ));
    for (place, program) in (first..).zip(reads) {
        match segment.read_by_calls(platform) {
            Ok(calls) => {
                seen.compared.push((kind(place), same(&program, &calls)));
                let taken =
                    segment.take_program_reads(platform, &of, (place, place), vec![calls], false);
                assert_eq!(taken, Ok(()), "the calls' read answers its step");
            }
            Err(unfound) => {
                let outcome = StepOutcome::from(unfound);
                seen.compared.push((
                    kind(place),
                    Err(format!("the calls found nothing: {outcome:?}")),
                ));
                segment.run_calls(platform, place);
            }
        }
    }
    segment.run_calls(platform, last);
}

/// Whether two ranges span the same text.
fn same_range(one: &IUIAutomationTextRange, other: &IUIAutomationTextRange) -> bool {
    [Endpoint::Start, Endpoint::End].into_iter().all(|end| {
        one.compare_endpoints(end, other, end)
            .is_ok_and(|past| past == 0)
    })
}

fn same_ranges(
    what: &str,
    one: &IUIAutomationTextRange,
    other: &IUIAutomationTextRange,
) -> Result<(), String> {
    if same_range(one, other) {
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
    one: &[Unit<IUIAutomationTextRange>],
    other: &[Unit<IUIAutomationTextRange>],
) -> Result<(), String> {
    same_values("units", &one.len(), &other.len())?;
    for (one, other) in one.iter().zip(other) {
        same_ranges("a unit's start", &one.start, &other.start)?;
        same_ranges("a unit", &one.range, &other.range)?;
        same_values("a unit's text", &one.text, &other.text)?;
        same_values("a unit's offset", &one.offset, &other.offset)?;
        same_values("a unit's languages", &one.languages, &other.languages)?;
        same_values("whether a unit is the last", &one.last, &other.last)?;
        same_values("whether a unit was cut", &one.truncated, &other.truncated)?;
    }
    Ok(())
}

/// Whether a program's read is the calls' read of the same step. Each
/// `Select` made the selection, and when is not a read.
fn same(
    program: &Raw<IUIAutomationTextRange>,
    calls: &Raw<IUIAutomationTextRange>,
) -> Result<(), String> {
    match (program, calls) {
        (Raw::Caret(None), Raw::Caret(None)) | (Raw::Select(_), Raw::Select(_)) => Ok(()),
        (Raw::Caret(Some(one)), Raw::Caret(Some(other))) => {
            same_ranges("the selection", &one.range, &other.range)?;
            same_ranges("the caret", &one.caret, &other.caret)?;
            same_values(
                "the characters before the caret",
                &one.char_offset,
                &other.char_offset,
            )?;
            match (&one.ends, &other.ends) {
                (None, None) => Ok(()),
                (Some((one, one_top)), Some((other, other_top))) => {
                    same_ranges("the selection's end", one, other)?;
                    same_values("whether the caret is at the start", one_top, other_top)
                }
                (one, other) => Err(format!(
                    "the selection's ends: the program read {}, the calls {}",
                    one.is_some(),
                    other.is_some()
                )),
            }
        }
        (Raw::ReadText(one), Raw::ReadText(other)) => {
            same_units(&one.units, &other.units)?;
            same_ranges("the first unit's end", &one.end, &other.end)?;
            same_values("the movement", &one.moved, &other.moved)?;
            same_values(
                "the characters before",
                &one.char_offset,
                &other.char_offset,
            )
        }
        (
            Raw::ReadRange { text, truncated },
            Raw::ReadRange {
                text: other_text,
                truncated: other_truncated,
            },
        ) => {
            same_values("the range's text", text, other_text)?;
            same_values("whether it was cut", truncated, other_truncated)
        }
        (Raw::Visible(one), Raw::Visible(other)) => {
            same_ranges("the shown start", &one.start, &other.start)?;
            same_ranges("the shown end", &one.end, &other.end)?;
            same_values(
                "whether it is at the start",
                &one.at_text_start,
                &other.at_text_start,
            )?;
            same_values("the shown text", &one.text, &other.text)
        }
        (Raw::Move(one), Raw::Move(other)) => {
            same_ranges("where it moved from", &one.from, &other.from)?;
            same_ranges("where it moved to", &one.to, &other.to)?;
            same_values("how far it moved", &one.moved, &other.moved)?;
            same_values(
                "the characters before",
                &one.char_offset,
                &other.char_offset,
            )
        }
        (Raw::ComparePoints(one), Raw::ComparePoints(other)) => {
            same_values("the order", one, other)
        }
        (one, other) => Err(format!("the program read {one:?}, the calls {other:?}")),
    }
}

/// A worker on the test's thread that runs programs as [`Contract`].
struct Reader {
    worker: Option<Worker<WinPlatform<Contract>>>,
    seen: Arc<Mutex<Seen>>,
}

impl Reader {
    fn new() -> Self {
        let mta = Mta::join().expect("the thread joins the apartment");
        let hearing = Hearing::new(&mta, Arc::new(|_| {})).expect("a shared client");
        let seen = Arc::new(Mutex::new(Seen::default()));
        let programs = Contract(Arc::clone(&seen));
        let platform = WinPlatform::new(mta, programs, hearing).expect("a platform");
        Self {
            worker: Some(Worker::new(WorkerId(1), platform)),
            seen,
        }
    }

    fn worker(&mut self) -> &mut Worker<WinPlatform<Contract>> {
        self.worker.as_mut().expect("held until dropped")
    }

    fn keep(&mut self, steps: Vec<Op>) -> Vec<StepOutcome> {
        let job = Job::Steps(Run::new(request(1), Bound::Open, batch(steps)));
        match self.worker().run(job, Names::new()) {
            Outcome::Ran(run) => run.finish(),
            outcome => panic!("a batch's job gave {outcome:?}"),
        }
    }

    fn release(&mut self, sets: &mut [&mut Vec<StepOutcome>]) {
        let mut ids = Vec::new();
        for outcomes in sets.iter_mut() {
            outcomes.names_ids(&mut |named| ids.push(named.id()));
        }
        self.worker()
            .run(Job::Release(ids, Vec::new()), Names::new());
        assert_eq!(self.worker().kept(), 0, "the worker's arena after the test");
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            worker.end().end().leave();
        }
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
    steps: impl FnOnce(&dyn Fn() -> Subject) -> Vec<Op>,
) -> Vec<StepOutcome> {
    let mut reader = Reader::new();
    let (reach_steps, _) = reach(app, Child::Notes);
    let mut kept = reader.keep(reach_steps);
    let node = match kept.last() {
        Some(StepOutcome::Done(Done::Related(nodes))) => match nodes.as_slice() {
            [node] => node.node.clone(),
            nodes => panic!("the text field was reached as {nodes:?}"),
        },
        other => panic!("the text field was not reached: {other:?}"),
    };
    *reader.seen.lock().unwrap_or_else(PoisonError::into_inner) = Seen::default();
    let steps = steps(&|| Subject::Node(node.clone()));
    let count = steps.len();
    counting::start();
    let mut outcomes = reader.keep(steps);
    let executed = counting::stop();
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
    let read: usize = seen.programs.iter().map(|(kinds, _, _)| kinds.len()).sum();
    assert_eq!(
        seen.compared.len(),
        read,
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
    reader.release(&mut [&mut kept, &mut outcomes]);
    outcomes
}
