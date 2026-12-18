//! A caret key's wait for its effect, NVDA's `_hasCaretMoved`
//! (`editableText.py` 70 to 162), ported line by line as a loop of passes
//! in the caret job: each pass tests for a waiting command, drains the MSAA
//! events, tests for a waiting focus and the caret events, then asks the
//! outpost for one read of the caret, compared with the read before the
//! key (`books/dev/src/explanation/design/pump.md`, "The caret wait").

use std::time::Duration;

use verbatim_model::{Compared, TextDetails, TextUnit, had_effect};
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::batch::Order;
use verbatim_protocol::peer::batch::{EffectTest, Point, PointOf, SelectionEdge};
use verbatim_protocol::peer::step::{Caret, ComparePoints, ReadText};
use verbatim_protocol::peer::{Baseline, CoreRef, StepFailed, Subject, TextNodeRef, Unanswered};

use super::cx::Cx;
use super::drain::Drain;
use super::failure::{GaveUp, KeyEffect};
use super::focus::{FocusNode, FocusPlan};
use crate::core::Core;

/// NVDA's `caretMoveTimeoutMs`, whose default this is (`editableText.py`
/// 87, `config/configSpec.py` 364).
// TODO(port): the setting, once the settings file's format has it.
const CARET_MOVE_TIMEOUT: Duration = Duration::from_millis(100);

/// `retryInterval`, the sleep between later passes (`editableText.py` 70).
const RETRY_INTERVAL: Duration = Duration::from_millis(10);

/// `_useEvents_maxTimeoutSec`: how long after the key a caret event still
/// counts as its effect (`editableText.py` 56).
const USE_EVENTS_MAX: Duration = Duration::from_millis(60);

/// The events NVDA's `isPendingEvents("caret")` and `("textChange")` find
/// (`editableText.py` 104): a system caret's location change, a console's
/// caret and UI Automation's text selection change, which NVDA queues as
/// `caret`, and UI Automation's text change, which it queues as
/// `textChange`.
const CARET_EVENTS: [EventKind; 4] = [
    EventKind::SystemCaret,
    EventKind::ConsoleCaret,
    EventKind::UiaTextSelectionChanged,
    EventKind::UiaTextChanged,
];

/// What the read before the key found, which each pass compares with.
#[derive(Debug)]
pub struct CaretStart {
    /// The selection before the key, held in the outpost as NVDA holds the
    /// caret's bookmark.
    baseline: CoreRef<Baseline>,
    /// The caret's line then.
    line: String,
    /// The caret's byte offset in that line.
    offset: u32,
    /// What else counts as the key's effect besides the caret's move.
    effect: EffectTest,
}

impl CaretStart {
    /// The read before the key: the selection `baseline`, the caret's
    /// `line` and its byte `offset` in it, and the key's other `effect`.
    #[must_use]
    pub const fn new(
        baseline: CoreRef<Baseline>,
        line: String,
        offset: u32,
        effect: EffectTest,
    ) -> Self {
        Self {
            baseline,
            line,
            offset,
            effect,
        }
    }
}

/// Where a pass found the caret: its selection, held in the outpost, as
/// NVDA's `newInfo`.
#[derive(Debug)]
pub struct CaretAt(CoreRef<Baseline>);

impl CaretAt {
    /// The caret's point, the start of the selection.
    #[must_use]
    pub fn point(&self) -> Point {
        Point::Baseline {
            baseline: (&self.0).into(),
            end: SelectionEdge::Start,
        }
    }
}

/// How a caret key's wait ended, NVDA's `(caretMoved, newInfo)`: whether
/// the caret moved, and where the last read found it, if one did and the
/// wait was not ended by a focus.
#[derive(Debug)]
pub struct Waited {
    /// Whether the caret moved, or a focus or caret event ended the wait.
    moved: bool,
    /// The caret as last read.
    at: Option<CaretAt>,
}

impl Waited {
    /// Whether the caret moved, or a focus or caret event ended the wait.
    #[must_use]
    pub const fn moved(&self) -> bool {
        self.moved
    }

    /// The caret as last read.
    #[must_use]
    pub fn at(self) -> Option<CaretAt> {
        self.at
    }
}

/// Why a caret key's wait ended with nothing to say: a failure, logged as
/// the job's, or a desktop switch drained during it, which says nothing of
/// the key.
#[derive(Debug)]
pub enum Silent {
    /// A pass's ask ended so that no later pass can read: a command that
    /// joined, the application hung, its deadline passed, or its reader
    /// ended; or the job's clock went back.
    GaveUp(GaveUp),
    /// A desktop switch was drained in a pass.
    DesktopSwitch,
}

impl<T: Into<GaveUp>> From<T> for Silent {
    fn from(why: T) -> Self {
        Self::GaveUp(why.into())
    }
}

/// `_hasCaretMoved` (70 to 162) for the key the job sent, in the focus
/// `on`, against `start`; `multiplier` is the control's
/// `_caretMovementTimeoutMultiplier` (86 to 88), and `uses_events` its
/// `caretMovementDetectionUsesEvents` (104).
///
/// # Errors
///
/// [`Silent`] when the wait ends with nothing to say.
pub async fn has_caret_moved(
    cx: &mut Cx,
    on: &FocusNode,
    start: &CaretStart,
    (multiplier, uses_events): (u32, bool),
) -> Result<Waited, Silent> {
    let timeout = CARET_MOVE_TIMEOUT.saturating_mul(multiplier);
    let began = cx.now();
    let mut elapsed = Duration::ZERO;
    let mut retries = 0_u32;
    let at = loop {
        if cx.read(Core::command_waits) {
            return Ok(Waited {
                moved: false,
                at: None,
            });
        }
        cx.drain(Drain::Only).await;
        if cx.read(|core| core.queue.switch_waits()) {
            return Err(Silent::DesktopSwitch);
        }
        if cx.read(Core::focus_waits) {
            return Ok(Waited {
                moved: true,
                at: None,
            });
        }
        let events = || cx.read(|core| core.queue.events_waiting(&CARET_EVENTS));
        if elapsed <= USE_EVENTS_MAX && uses_events && events() {
            // The caret is read after the events' test, so that an event
            // queued as it is read is not missed (108 to 111).
            let at = read_caret(cx, on).await?;
            return Ok(Waited { moved: true, at });
        }
        let pass = pass(cx, on, start).await?;
        if pass.moved {
            return Ok(Waited {
                moved: true,
                at: pass.at,
            });
        }
        let now = cx.now();
        elapsed = Duration::from_micros(now.since(began)?);
        if elapsed >= timeout {
            break pass.at;
        }
        if retries > 2 {
            cx.sleep(RETRY_INTERVAL).await;
        }
        retries = retries.saturating_add(1);
    };
    Ok(Waited { moved: false, at })
}

/// One pass's read: the caret, and whether it shows the key's effect.
struct Pass {
    at: Option<CaretAt>,
    moved: bool,
}

/// Reads the caret of `on` and compares it with `start`: the caret's move,
/// NVDA's bookmark compare (127 to 137), and Verbatim's further evidence,
/// the selection's far end and the characters beside the caret (`docs/parity/text.md`). A read that finds no caret finds
/// nothing, and the loop goes on (121 to 126).
///
/// # Errors
///
/// The ask's failure that ends the wait.
async fn pass(cx: &mut Cx, on: &FocusNode, start: &CaretStart) -> Result<Pass, GaveUp> {
    let mut plan = on.plan();
    // A focus with no text a step reads has no caret to find, as the
    // reader's refusal of the read finds none.
    let Ok(caret) = plan.about_text(caret_of) else {
        return Ok(Pass {
            at: None,
            moved: false,
        });
    };
    let compare = |plan: &mut FocusPlan, of, end| -> Result<_, GaveUp> {
        let point = plan.point(&caret, of)?;
        let than = Point::Baseline {
            baseline: (&start.baseline).into(),
            end,
        };
        Ok(plan.about_text(|subject| ComparePoints {
            subject,
            point,
            than,
        })?)
    };
    let first = compare(&mut plan, PointOf::SelectionStart, SelectionEdge::Start)?;
    let last = compare(&mut plan, PointOf::SelectionEnd, SelectionEdge::End)?;
    let line_at = plan.point(&caret, PointOf::Caret)?;
    let line = plan.about_text(|subject| read(subject, line_at, TextUnit::Line))?;
    let mut got = match cx.caret_pass(plan).await {
        Ok(got) => got,
        // The pass found nothing: the element is gone or the user left it;
        // the next pass's tests see what came instead.
        Err(KeyEffect::Unanswered(Unanswered::NotThere | Unanswered::Left)) => {
            return Ok(Pass {
                at: None,
                moved: false,
            });
        }
        Err(
            why @ (KeyEffect::Unanswered(
                Unanswered::NotResponding | Unanswered::ReaderEnded | Unanswered::Malformed,
            )
            | KeyEffect::KeySent
            | KeyEffect::NeverSent
            | KeyEffect::Withdrawn),
        ) => return Err(why.into()),
    };
    let Ok(now) = got.get(caret) else {
        return Ok(Pass {
            at: None,
            moved: false,
        });
    };
    // A bookmark that differs is a move (127 to 137): a comparison the
    // provider refused is of two texts, so the bookmarks differ; one that
    // could not be read, gone or failed, is NVDA's bookmark that raised, no
    // move.
    let moved = |order: Result<Order, StepFailed>| match order {
        Ok(Order::Before | Order::After) | Err(StepFailed::Refused(_)) => true,
        Ok(Order::Same) | Err(StepFailed::NotThere | StepFailed::Failed(_)) => false,
    };
    let caret_moved = moved(got.get(first));
    let selection_moved = caret_moved || moved(got.get(last));
    let compared = match got.get(line) {
        Ok(lines) => {
            let line = lines.chunks.into_last();
            Compared {
                caret_moved,
                selection_moved,
                beside_changed: verbatim_text::beside(&line.text, line.offset)
                    != verbatim_text::beside(&start.line, start.offset),
                unit_changed: false,
                line_changed: line.text != start.line,
            }
        }
        // A line that cannot be read shows no change of its own.
        Err(StepFailed::NotThere | StepFailed::Failed(_) | StepFailed::Refused(_)) => Compared {
            caret_moved,
            selection_moved,
            beside_changed: false,
            unit_changed: false,
            line_changed: false,
        },
    };
    Ok(Pass {
        at: Some(CaretAt(now.held)),
        moved: had_effect(compared, start.effect),
    })
}

/// Reads where the caret of `on` is, NVDA's `makeTextInfo(POSITION_CARET)`:
/// none when it cannot be read.
///
/// # Errors
///
/// The ask's failure that ends the wait.
pub async fn read_caret(cx: &mut Cx, on: &FocusNode) -> Result<Option<CaretAt>, KeyEffect> {
    let mut plan = on.plan();
    // A focus with no text a step reads has no caret, as the reader's
    // refusal of the read finds none.
    let Ok(caret) = plan.about_text(caret_of) else {
        return Ok(None);
    };
    match cx.caret_pass(plan).await {
        Ok(mut got) => Ok(got.get(caret).ok().map(|now| CaretAt(now.held))),
        Err(KeyEffect::Unanswered(Unanswered::NotThere | Unanswered::Left)) => Ok(None),
        Err(
            why @ (KeyEffect::Unanswered(
                Unanswered::NotResponding | Unanswered::ReaderEnded | Unanswered::Malformed,
            )
            | KeyEffect::KeySent
            | KeyEffect::NeverSent
            | KeyEffect::Withdrawn),
        ) => Err(why),
    }
}

/// The caret of `subject`.
const fn caret_of(subject: Subject<TextNodeRef>) -> Caret {
    Caret {
        subject,
        char_offset: false,
    }
}

/// One `unit` of `subject`'s text from `at`.
const fn read(subject: Subject<TextNodeRef>, at: Point, unit: TextUnit) -> ReadText {
    ReadText {
        subject,
        at,
        unit,
        movement: None,
        count: 1,
        details: TextDetails::NONE,
        whole: false,
        trim: false,
        char_offset: false,
    }
}
