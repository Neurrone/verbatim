//! NVDA's drain of the MSAA events, `IAccessibleHandler.pumpAll`
//! (`IAccessibleHandler/__init__.py` 1019 to 1103), as a wait of the running
//! job, and the pump job whose body it is.
//!
//! The queue holds the events no pump has sorted yet. Two files of NVDA's
//! `IAccessibleHandler/` are modules here: its limiter of win events, and the
//! deferral its win event callback sets. The readers hold the rest of that
//! package, but for its desktop switch, which is `focus::desktop`.
//! `UIAHandler`'s window cache is `processes::verdicts`.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;

use verbatim_model::objects::{CHILDID_SELF, MsaaIds, objid};
use verbatim_model::{Backend, HANDLING_DEADLINE, TraceId, WindowHandle};
use verbatim_protocol::cause::Cause;
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::batch::Redirect;
use verbatim_protocol::peer::plan::of_msaa_event;
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{NotRead, Program, Time, Unanswered, WinEvent};

use self::internal_win_event_handler::{Deferral, InFront};
use self::ordered_win_event_limiter::Heard;
use self::queued::{MsaaCaret, MsaaEvent, Seen};
use self::sorted::{Candidacy, Other, Sorted};
use super::acceptance::Background;
use super::event::{Event, ServedWindow, SourceEvent};
use super::event_judging::{self, CameToFront, HookWindow, RuleEvent};
use super::events as lists;
use super::job_kinds::{Kind, Teller};
use super::pump::Unsorted;
use crate::core::Core;
use crate::features::{self, FocusSlot};
use crate::machinery::cx::Cx;
use crate::machinery::focus::desktop;
use crate::machinery::focus::last_queued_focus::MenuStart;
use crate::machinery::focus::last_queued_focus::{CaretEvents, CaretTarget};
use crate::machinery::focus::{self, Candidate, Tests, WhichFocus};
use crate::machinery::jobs::failure::{GaveUp, WorkFailed, WorkLeft};
use crate::machinery::jobs::queue::{Arrival, Awaiting, Entry, Running};
use crate::machinery::jobs::tickets::after;
use crate::machinery::jobs::work::{self, ForegroundWindow, WindowRead};
use crate::machinery::processes::question_subject::Thing;
use crate::machinery::reducer::started::About;
use crate::machinery::reducer::{Decision, Defect, Dropped, NotKept, Refusal, Shared};
use crate::machinery::settings_apps_and_rules::settings::ReportBackgroundProgressBars;
use verbatim_jobs::Urgency;

pub(crate) mod internal_win_event_handler;
pub(crate) mod ordered_win_event_limiter;
pub(in crate::machinery) mod queued;
mod sorted;

/// How long after a menu or switch end with no valid focus the object with
/// the focus is read, NVDA's `callLater(50, _fakeFocus, ..)`.
const FAKE_FOCUS_DELAY: std::time::Duration = std::time::Duration::from_millis(50);

/// What a drain does: NVDA's `processPendingEvents(False)` and `(True)`.
#[derive(Clone, Copy, Debug)]
pub enum Drain<'a> {
    /// Only the drain of the MSAA events.
    Only,
    /// The drain, then what waits in the queue: a job that shows it may.
    Flush(&'a MayFlush),
}

/// That a job may run what waits in the queue: made only for a command's
/// job, from its press, so the focus job and the pump job cannot.
#[derive(Debug)]
pub struct MayFlush(());

impl MayFlush {
    /// One, for the machinery's command jobs.
    pub(in crate::machinery) const fn new() -> Self {
        Self(())
    }
}

/// What a drain chose but a focus. An event comes with its kind, since a job
/// does not know its kind (ADR 0007, "The rewrite"), and a desktop switch gets
/// its own as it joins. A focus joins by [`Shared::join_focus`].
#[derive(Debug)]
pub(in crate::machinery) enum Drained {
    /// A desktop switch's job, joined at the front.
    DesktopSwitch { job: features::Job, cause: Cause },
    /// Another event, with no merge key, as NVDA replaces nothing queued.
    Event(Arrival),
}

impl Shared {
    /// Joins what a drain chose.
    pub(in crate::machinery) fn drained(&mut self, drained: Drained) {
        match drained {
            Drained::DesktopSwitch { job, cause } => self.arrive_front(job, cause),
            Drained::Event(arrival) => self.arrive(arrival),
        }
    }

    /// Logs `decision` on the trace of `cause`.
    fn fate(&mut self, cause: Cause, decision: Decision) {
        self.log_of(cause.trace(), decision);
    }
}

/// The pump job, NVDA's `IAccessibleHandler.pumpAll` at a pump, which the
/// reducer alone starts.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Job(());

impl Job {
    /// The pump job.
    pub(in crate::machinery) const fn pump() -> Self {
        Self(())
    }
}

impl From<Job> for features::Job {
    fn from(job: Job) -> Self {
        Self::Pump(job)
    }
}

impl Entry for Job {
    fn name(&self) -> &'static str {
        "pump"
    }

    fn about(&self) -> About {
        About::NOTHING
    }

    fn run(self, mut cx: Cx) -> Running {
        Box::pin(async move {
            drain_unsorted(&mut cx).await;
            Ok::<(), GaveUp>(())
        })
    }
}

/// Whether background progress bars are reported.
fn background(core: &Core) -> Background {
    if core.setting::<ReportBackgroundProgressBars>() {
        Background::Reported
    } else {
        Background::NotReported
    }
}

/// The run of focus and foreground events a drain gathers, and what became
/// of the runs tried so far.
#[derive(Debug, Default)]
struct Runs {
    run: Vec<(Candidacy, Rc<Heard>, Window)>,
    /// Whether a run gave a valid focus.
    valid: bool,
    /// Whether the drain's due has passed.
    due: bool,
    /// The hung windows reported in this drain, each once.
    hung: BTreeSet<WindowHandle>,
}

/// NVDA's `pumpAll`, in its order.
pub(in crate::machinery) async fn drain_unsorted(cx: &mut Cx) {
    let start = cx.now();
    if let Deferral::Read(_) = cx.with(false, |shared| shared.core.queue.deferral()) {
        let front = cx.blocking(ForegroundWindow).await;
        cx.chain_from(start);
        let front = match front {
            Ok(Ok(front)) => InFront::Read(front),
            Ok(Err(WorkFailed::Failed | WorkFailed::Malformed)) => {
                cx.note(Decision::Defect(Defect::ForegroundFailed));
                InFront::Unread
            }
            Err(WorkLeft) => InFront::Unread,
        };
        let judged = cx.with(false, |shared| shared.core.queue.judge_defer(front));
        if let Deferral::Read(_) = judged {
            cx.with(false, |shared| shared.ask_pump(Urgency::Delayed));
            return;
        }
    }
    let taken = cx.with(false, |shared| shared.core.queue.order.take_unsorted());
    let Some((of, limiter)) = taken.map(Unsorted::into_parts) else {
        return;
    };
    // The pump runs on one trace, and the events it takes began others.
    let own = cx.cause().trace();
    let causes = limiter.causes().into_iter();
    let others: Vec<TraceId> = causes
        .map(|cause| cause.trace())
        .filter(|trace| *trace != own)
        .collect();
    if !others.is_empty() {
        cx.note(Decision::Joined(others));
    }
    let teller = Teller::Listener(of);
    let always = cx.with(false, |shared| {
        shared.core.queue.last_focus.always_allowed()
    });
    let (events, capped, lost) = limiter.flush(always).into_parts();
    if lost {
        cx.note(Decision::Defect(Defect::LimiterLost));
    }
    cx.with(false, |shared| {
        for cause in capped {
            shared.fate(cause, Decision::Capped);
        }
    });
    let mut events: VecDeque<Rc<Heard>> = events.into();
    let Some(mut reads) = read_windows(cx, &events, start).await else {
        return;
    };
    let mut runs = Runs::default();
    let mut fake: Option<Fake> = None;
    while let Some(heard) = events.pop_front() {
        let closing = match accepted(cx, &heard, &reads) {
            None => continue,
            Some(Accepted::Candidate(candidacy, window)) => {
                runs.run.push((candidacy, heard, window));
                continue;
            }
            Some(Accepted::Closes(closing)) => closing,
        };
        let tried = !runs.run.is_empty();
        try_run(cx, (&mut runs, teller), start).await;
        other(cx, (heard, closing, teller), (&mut fake, &mut runs.hung)).await;
        if tried {
            // The events after a run are judged by facts read after its calls.
            let Some(again) = read_windows(cx, &events, start).await else {
                // The menu or switch event held for the end goes with them.
                if let Some(fake) = fake {
                    cx.with(false, |shared| {
                        refused(shared, &fake.heard, Decision::Dropped(Dropped::Unread));
                    });
                }
                return;
            };
            reads = again;
        }
    }
    try_run(cx, (&mut runs, teller), start).await;
    let Some(Fake { heard, end }) = fake else {
        return;
    };
    match end {
        End::Start(start, window) => {
            let started = (start, &*heard, &window);
            menu_start(cx, started, runs.valid, (teller, &mut runs.hung)).await;
        }
        End::Over if runs.valid => {
            cx.with(false, |shared| {
                shared.fate(heard.cause(), Decision::Skipped);
            });
        }
        End::Over => fake_focus(cx, &heard),
    }
}

/// NVDA's `processFakeFocusWinEvent` (`IAccessibleHandler/__init__.py`
/// 976 to 988): a menu or switch end with no valid focus may mean a focus
/// that moved with no event, so the object with the focus is read 50 ms
/// later, unless a focus is committed first, judged by the commit held now.
/// Only before the first commit, or while the focus
/// is detached, does nothing compare, and none is read.
fn fake_focus(cx: &mut Cx, heard: &Heard) {
    cx.with(false, |shared| shared.fate(heard.cause(), Decision::Faked));
    let Some(focus) = cx.with(false, |shared| shared.core.focus().live_commit()) else {
        cx.note(Decision::NotFocused(NotKept::Late(FocusSlot::FakeFocus)));
        return;
    };
    cx.queue_after_focus(FAKE_FOCUS_DELAY, focus, focus::Job::fake)
        .keep_for(FocusSlot::FakeFocus);
}

/// A menu or switch event held for the drain's end.
struct Fake {
    heard: Rc<Heard>,
    end: End,
}

/// What that event is.
#[derive(Debug)]
enum End {
    /// A menu opened, in this window.
    Start(MenuStart, Window),
    /// A menu or the task switcher ended, whose window may be gone.
    Over,
}

/// What the drain does with an event that the gate let in, with its window as the gate
/// judged it, which a later read may not name.
#[derive(Debug)]
enum Accepted {
    /// It joins the run of focuses and foregrounds.
    Candidate(Candidacy, Window),
    /// It closes the run.
    Closes(Closing),
}

/// An accepted event that closes the run before it.
#[derive(Debug)]
enum Closing {
    /// The input desktop changed.
    DesktopSwitch {
        /// Whether the hook could open it.
        input_desktop_open: bool,
    },
    /// It is held for the drain's end.
    ForTheEnd(End),
    /// The system caret moved or was shown.
    Caret(Window),
    /// Any other.
    Other(Other, Window),
    /// Any but an end and a switch whose window is gone, of which nothing is made: a
    /// caret's show or hide, which is let in unjudged.
    Gone,
}

impl Accepted {
    /// The event sorted as `sorted`, in `window`, `None` for one that is gone.
    fn of(sorted: Sorted, window: Option<Window>) -> Self {
        Self::Closes(match (sorted, window) {
            (Sorted::Candidate(candidacy), Some(window)) => {
                return Self::Candidate(candidacy, window);
            }
            (Sorted::DesktopSwitch { input_desktop_open }, _) => {
                Closing::DesktopSwitch { input_desktop_open }
            }
            (Sorted::Start(start), Some(window)) => Closing::ForTheEnd(End::Start(start, window)),
            (Sorted::Over, _) => Closing::ForTheEnd(End::Over),
            (Sorted::Caret, Some(window)) => Closing::Caret(window),
            (Sorted::Other(event), Some(window)) => Closing::Other(event, window),
            (Sorted::Candidate(_) | Sorted::Start(_) | Sorted::Caret | Sorted::Other(_), None) => {
                Closing::Gone
            }
        })
    }
}

/// A window of an accepted event that is there.
#[derive(Clone, Debug)]
enum Window {
    /// It answers.
    Answers(Seen),
    /// It is hung, so its object is not made.
    Hung(ServedWindow),
}

impl Window {
    /// It as the drain read it, `None` for one with no program that is there.
    fn of(read: &WindowRead) -> Option<Self> {
        let served = |facts: &WindowFacts, program: &Program| ServedWindow {
            facts: Box::new(facts.clone()),
            serving: program.key,
        };
        match read {
            WindowRead::Found {
                facts,
                program,
                owner,
            } => Some(Self::Answers(Seen {
                window: served(facts, program),
                owner: owner.clone(),
            })),
            WindowRead::Hung { facts, program } => Some(Self::Hung(served(facts, program))),
            WindowRead::Ignored | WindowRead::Unserved | WindowRead::Gone => None,
        }
    }
}

/// What the focus `to`, judged so far as `target`, does with an MSAA caret
/// event. NVDA's focus object is an `IAccessible2` object or none; an element
/// may be one too, as a browser's is, so its window's own object is asked, once
/// for each focus and not before such an event comes.
async fn caret_events(
    cx: &mut Cx,
    target: CaretTarget,
    to: &WhichFocus,
) -> Result<CaretEvents, NotRead> {
    let window = match target {
        CaretTarget::Judged(does) => return Ok(does),
        CaretTarget::Unasked(window) => window,
    };
    let own = MsaaIds {
        window: window.handle,
        object: objid::CLIENT,
        child: CHILDID_SELF,
    };
    let asked = of_msaa_event::<()>(own, Redirect::No);
    let object = cx.ask_prepared(Thing::from(&*window), asked).await?;
    let does = CaretEvents::of_object(&object.node.into());
    cx.with(false, |shared| {
        shared.core.queue.last_focus.caret_judged(to, does);
    });
    Ok(does)
}

/// Reads the acceptance facts of the windows of `events` by one shell
/// work, its chain set back to the drain's `start` after; `None`, with
/// every event dropped and logged, when the work had none.
async fn read_windows(
    cx: &mut Cx,
    events: &VecDeque<Rc<Heard>>,
    start: Time,
) -> Option<BTreeMap<WindowHandle, WindowRead>> {
    let mut windows: Vec<WindowHandle> =
        events.iter().map(|heard| heard.tell().ids.window).collect();
    windows.sort_unstable();
    windows.dedup();
    if windows.is_empty() {
        return Some(BTreeMap::new());
    }
    let read = cx.blocking(work::Acceptance(windows)).await;
    cx.chain_from(start);
    let failed = match read {
        Ok(Ok(read)) => {
            // Each program a window names is recorded as the listener's
            // `Process` is.
            let recorded = |Program { key, name }| Program {
                key: cx.with(true, |shared| shared.program_read(key)),
                name,
            };
            let named = |read| match read {
                WindowRead::Found {
                    facts,
                    program,
                    owner,
                } => WindowRead::Found {
                    facts,
                    program: recorded(program),
                    owner,
                },
                WindowRead::Hung { facts, program } => WindowRead::Hung {
                    facts,
                    program: recorded(program),
                },
                read @ (WindowRead::Ignored | WindowRead::Unserved | WindowRead::Gone) => read,
            };
            let read = read.into_iter().map(|(window, read)| (window, named(read)));
            return Some(read.collect());
        }
        Err(WorkLeft) => Decision::Dropped(Dropped::Unread),
        Ok(Err(WorkFailed::Failed | WorkFailed::Malformed)) => {
            cx.note(Decision::Defect(Defect::AcceptanceFailed));
            Decision::Dropped(Dropped::Unread)
        }
    };
    cx.with(false, |shared| {
        for heard in events {
            refused(shared, heard, failed.clone());
        }
    });
    None
}

/// `heard` joins nothing, for `why`, which is logged on it; the last queued
/// focus is told, when `heard` is an event the drain tries as a focus.
fn refused(shared: &mut Shared, heard: &Heard, why: Decision) {
    match Sorted::of(heard.tell()) {
        Sorted::Candidate(_) | Sorted::Start(_) => {
            shared.core.queue.last_focus.not_joined(&why);
        }
        Sorted::Over | Sorted::DesktopSwitch { .. } | Sorted::Caret | Sorted::Other(_) => {}
    }
    shared.fate(heard.cause(), why);
}

/// What becomes of `heard` where it passes the gate by what `reads` has of its window, its
/// refusal logged otherwise (`IAccessibleHandler/__init__.py` 1036 to 1057).
/// Between the rules on it and acceptance, a foreground that no rule refused is
/// told to the last queued focus: one of an ignored process's window, or of one
/// that no program Core can name serves, says too that the user was elsewhere.
fn accepted(
    cx: &Cx,
    heard: &Heard,
    reads: &BTreeMap<WindowHandle, WindowRead>,
) -> Option<Accepted> {
    let ids = heard.tell().ids;
    let kind = heard.tell().event.kind();
    let fate = |decision| {
        cx.with(false, |shared| refused(shared, heard, decision));
        None
    };
    let in_front = |front: Option<CameToFront>| {
        if let Some(front) = front {
            cx.with(false, |shared| {
                shared.core.queue.last_focus.window_in_front(front);
            });
        }
    };
    let read = reads.get(&ids.window);
    let window = match HookWindow::read(heard.tell(), read) {
        Ok(window) => window,
        Err(unread) => {
            in_front(unread.in_front());
            return fate(unread.refusal());
        }
    };
    let by = heard.rules();
    let event = RuleEvent::msaa(heard.tell().event, ids, window, &by);
    let mut did = Vec::new();
    let log = |did| {
        cx.with(false, |shared| {
            for did in did {
                shared.log_of(heard.cause().trace(), did);
            }
        });
    };
    let passed = match event_judging::rules(event, &mut did) {
        Ok(passed) => passed,
        Err(why) => {
            log(did);
            return fate(why);
        }
    };
    in_front(passed.in_front());
    let accepted = || {
        let window = read.and_then(Window::of);
        Some(Accepted::of(Sorted::of(heard.tell()), window))
    };
    // #7332: a caret's show or hide is judged by the last queued focus,
    // whose `shouldAcceptShowHideCaretEvent` is true by default.
    // TODO(port): the classes that answer false (`NVDAObjects/IAccessible/
    // __init__.py`'s overrides).
    let caret = ids.object == objid::CARET && matches!(kind, EventKind::Show | EventKind::Hide);
    if caret && cx.with(false, |shared| shared.core.queue.last_focus.is_set()) {
        log(did);
        return accepted();
    }
    let background = cx.with(false, |shared| background(&shared.core));
    let judged = passed.accept_heard(heard.tell().event, window, background, &mut did);
    log(did);
    match judged {
        Ok(()) => accepted(),
        Err(why) => fate(why),
    }
}

/// NVDA's drop of an event whose window is hung as it makes its object
/// (`winEventToNVDAEvent`, `IAccessibleHandler/__init__.py` 545 to 575):
/// the event is refused, and the window's hang reported once a drain, as a
/// reader reports one it meets, for Core's stall judgement.
fn hung(
    cx: &mut Cx,
    heard: &Heard,
    window: &ServedWindow,
    (teller, reported): (Teller, &mut BTreeSet<WindowHandle>),
) {
    cx.with(false, |shared| {
        refused(shared, heard, Decision::Refused(Refusal::Hung));
    });
    if !reported.insert(window.facts.window.handle) {
        return;
    }
    let event = Event::new(SourceEvent::Hung(window.clone()), heard.rules());
    cx.queued_event(Drained::Event(Arrival {
        kind: Kind::Event(teller, EventKind::HungWindow, None),
        job: lists::Job::new(event).into(),
        awaits: Awaiting::Nothing,
        cause: heard.cause(),
    }));
}

/// Tries the gathered run newest first, the first valid one taken and the
/// older ones skipped (`IAccessibleHandler/__init__.py` 1061 to 1092).
async fn try_run(cx: &mut Cx, (runs, teller): (&mut Runs, Teller), start: Time) {
    let mut run = std::mem::take(&mut runs.run);
    while let Some((candidacy, heard, window)) = run.pop() {
        if runs.due {
            cx.with(false, |shared| {
                refused(shared, &heard, Decision::Refused(Refusal::Due));
            });
            continue;
        }
        let seen = match window {
            Window::Answers(seen) => seen,
            Window::Hung(window) => {
                hung(cx, &heard, &window, (teller, &mut runs.hung));
                continue;
            }
        };
        let tried = match candidacy {
            Candidacy::Foreground => foreground(cx, &heard, &seen).await,
            Candidacy::Focus => focus_event(cx, &heard, &seen).await,
        };
        let valid = match tried {
            Candidate::Valid(drawn) => {
                let joining = drawn.joining();
                cx.with(true, |shared| shared.join_focus(joining, heard.cause()))
            }
            Candidate::Repeat => {
                cx.with(false, |shared| shared.fate(heard.cause(), Decision::Repeat));
                Ok(())
            }
            Candidate::Refused(why) => Err(Decision::Refused(why)),
            Candidate::RefusedByRule(by) => Err(Decision::by_object(by)),
        };
        if let Err(why) = valid {
            let past = cx.now() >= after(start, HANDLING_DEADLINE);
            let unread = Refusal::Unread(NotRead::Unanswered(Unanswered::NotResponding));
            if past && matches!(why, Decision::Refused(why) if why == unread) {
                runs.due = true;
            }
            cx.with(false, |shared| refused(shared, &heard, why));
            continue;
        }
        runs.valid = true;
        cx.with(false, |shared| {
            for (_, older, _) in run.drain(..) {
                shared.fate(older.cause(), Decision::Skipped);
            }
        });
    }
}

/// NVDA's `processFocusWinEvent` (`IAccessibleHandler/__init__.py` 692 to
/// 760): the candidate's calls, the SDM rule being a module's, which the gate
/// judged.
// TODO(port): the Java rule (720 to 734), with the Java access bridge.
async fn focus_event(cx: &mut Cx, heard: &Heard, seen: &Seen) -> Candidate {
    candidate(cx, heard, seen, Tests::Focus).await
}

/// Reads and tests the object of `heard`, for that event: the pump runs for many.
async fn candidate(cx: &mut Cx, heard: &Heard, seen: &Seen, tests: Tests) -> Candidate {
    let told = (heard.tell().ids, &*seen.window.facts, seen.thing());
    let rules = heard.rules();
    let read = async |cx: &mut Cx| focus::candidate(cx, told, &rules, tests).await;
    cx.read_told(heard, read).await
}

/// NVDA's `processForegroundWinEvent` (`IAccessibleHandler/__init__.py`
/// 816 to 895): the window in front, the last queued focus's rules, then
/// the object read with no tests. The rules are asked here only to save that
/// read: they decide as the foreground joins
/// ([`Joining::Foreground`](crate::machinery::focus::last_queued_focus::Joining::Foreground)).
// TODO(port): the Java rule (867 to 878), with the Java access bridge.
async fn foreground(cx: &mut Cx, heard: &Heard, seen: &Seen) -> Candidate {
    let ids = heard.tell().ids;
    let front = seen
        .window
        .facts
        .foreground
        .as_ref()
        .map(|front| front.window);
    if front != Some(ids.window) {
        return Candidate::Refused(Refusal::NotInFront);
    }
    let dropped = cx.with(false, |shared| {
        shared.core.queue.last_focus.drops_foreground(ids)
    });
    if let Some(why) = dropped {
        return Candidate::Refused(why);
    }
    candidate(cx, heard, seen, Tests::Forced).await
}

/// NVDA's handling of an accepted event that closes a run
/// (`IAccessibleHandler/__init__.py` 1077 to 1087): a desktop switch in
/// its place, a show, a menu event kept for the end, or a generic event.
async fn other(
    cx: &mut Cx,
    (heard, closing, teller): (Rc<Heard>, Closing, Teller),
    (fake, reported): (&mut Option<Fake>, &mut BTreeSet<WindowHandle>),
) {
    let made = match closing {
        // `processDesktopSwitchWinEvent` (786 to 806), with the input desktop
        // the hook read.
        Closing::DesktopSwitch { input_desktop_open } => {
            let job = desktop::Job::switched(input_desktop_open).into();
            cx.queued_event(Drained::DesktopSwitch {
                job,
                cause: heard.cause(),
            });
            return;
        }
        Closing::ForTheEnd(end) => {
            if let Some(older) = fake.replace(Fake { heard, end }) {
                cx.with(false, |shared| {
                    shared.fate(older.heard.cause(), Decision::Skipped);
                });
            }
            return;
        }
        Closing::Gone => {
            cx.with(false, |shared| {
                shared.fate(heard.cause(), Decision::Dropped(Dropped::WindowGone));
            });
            return;
        }
        Closing::Caret(Window::Answers(Seen { window, .. }) | Window::Hung(window)) => {
            caret(cx, window).await.map(SourceEvent::MsaaCaret)
        }
        Closing::Other(event, window) => {
            // `processShowWinEvent` (897 to 907): a client's or a custom object's
            // show only.
            let object = heard.tell().ids.object;
            let shows = event.event() == WinEvent::Show;
            if shows && object != objid::CLIENT && object <= 0 {
                Err(Refusal::ShowObject)
            } else {
                match window {
                    Window::Hung(window) => return hung(cx, &heard, &window, (teller, reported)),
                    Window::Answers(seen) => {
                        let made = generic(cx, (&heard, event), seen).await;
                        made.map(SourceEvent::Msaa)
                    }
                }
            }
        }
    };
    let source = match made {
        Ok(source) => source,
        Err(why) => {
            cx.with(false, |shared| {
                shared.fate(heard.cause(), Decision::Refused(why));
            });
            return;
        }
    };
    let event = Event::new(source, heard.rules());
    cx.queued_event(Drained::Event(Arrival {
        kind: Kind::Event(teller, event.kind(), None),
        job: lists::Job::new(event).into(),
        awaits: Awaiting::Nothing,
        cause: heard.cause(),
    }));
}

/// The caret event of an MSAA caret's move or show in `window`
/// (`processGenericWinEvent`, 634 to 667), which goes to the last queued focus, unless that
/// ignores it, whatever its window. NVDA's pending test for a caret event counts a show too.
async fn caret(cx: &mut Cx, window: ServedWindow) -> Result<MsaaCaret, Refusal> {
    let target = cx.with(false, |shared| shared.core.queue.last_focus.caret_target());
    let (target, to) = target.ok_or(Refusal::NoQueuedFocus)?;
    let does = caret_events(cx, target, &to).await;
    match does.map_err(Refusal::Unread)?.refusal() {
        Some(why) => Err(why),
        None => Ok(MsaaCaret::drained(to, window)),
    }
}

/// The event `heard`, sorted as `event`, in the window `seen`: a cursor's name change is
/// none (673), and `winEventToNVDAEvent` makes no object in a UI Automation window (576 to
/// 582), judged as the focus's candidate judges it.
async fn generic(
    cx: &mut Cx,
    (heard, event): (&Heard, Other),
    seen: Seen,
) -> Result<MsaaEvent, Refusal> {
    if event.event() == WinEvent::NameChange && heard.tell().ids.object == objid::CURSOR {
        return Err(Refusal::Cursor);
    }
    let api = focus::window_api(cx, &seen.thing(), &seen.window.facts, &heard.rules()).await;
    match api.map_err(Refusal::Unread)? {
        Backend::Msaa => Ok(MsaaEvent::drained(heard, event, seen)),
        Backend::Uia => Err(Refusal::UiaWindow),
    }
}

/// NVDA's `processMenuStartWinEvent` (`IAccessibleHandler/__init__.py` 940
/// to 974): needless after a valid focus on a menu or menu item; otherwise
/// a focus on the menu that started, queued with no tests.
// TODO(port): `shouldAllowIAccessibleMenuStartEvent`'s overrides, true by
// default.
async fn menu_start(
    cx: &mut Cx,
    (start, fake, window): (MenuStart, &Heard, &Window),
    valid: bool,
    (teller, reported): (Teller, &mut BTreeSet<WindowHandle>),
) {
    if valid && cx.with(false, |shared| shared.core.queue.last_focus.is_menu()) {
        cx.with(false, |shared| shared.fate(fake.cause(), Decision::Skipped));
        return;
    }
    let seen = match window {
        Window::Answers(seen) => seen,
        Window::Hung(window) => return hung(cx, fake, window, (teller, reported)),
    };
    let ended = match candidate(cx, fake, seen, Tests::MenuStart(start)).await {
        Candidate::Valid(drawn) => {
            let joining = drawn.joining();
            let joined = cx.with(true, |shared| shared.join_focus(joining, fake.cause()));
            joined.err()
        }
        Candidate::Repeat => Some(Decision::Repeat),
        Candidate::Refused(why) => Some(Decision::Refused(why)),
        Candidate::RefusedByRule(by) => Some(Decision::by_object(by)),
    };
    if let Some(ended) = ended {
        cx.with(false, |shared| refused(shared, fake, ended));
    }
}
