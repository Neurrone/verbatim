//! NVDA's drain of the MSAA events, `IAccessibleHandler.pumpAll`
//! (`IAccessibleHandler/__init__.py` 1019 to 1103), as a wait of the running
//! job, and the pump job whose body it is.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;

use verbatim_model::objects::{CHILDID_SELF, MsaaIds, objid};
use verbatim_model::{Backend, HANDLING_DEADLINE, TraceId, WindowHandle};
use verbatim_protocol::cause::Cause;
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::batch::Redirect;
use verbatim_protocol::peer::plan::of_msaa_event;
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{
    NotRead, ProcessKey, Program, ProgramOf, Time, Unanswered, WinEvent,
};

use super::acceptance::Background;
use super::cx::Cx;
use super::desktop;
use super::event::{Event, EventMsaa, EventObject};
use super::events as lists;
use super::failure::{GaveUp, WorkFailed, WorkLeft};
use super::focus::{self, Candidate, Tests, WhichControl};
use super::gate::{self, Arrived, InWindow, Unread};
use super::kinds::{Kind, Teller};
use super::pump::{Unsorted, Urgency};
use super::queue::last_focus::{CaretEvents, CaretTarget, JoinRule, Joining};
use super::queue::{Arrival, Awaiting, Entry, Running};
use super::reducer::{Decision, Defect, Dropped, NotKept, Refusal, Shared};
use super::settings::ReportBackgroundProgressBars;
use super::started::About;
use super::thing::Thing;
use super::tickets::after;
use super::what::On;
use super::work::{self, ForegroundWindow, WindowRead};
use crate::core::Core;
use crate::features::{self, FocusSlot};
use crate::handlers::iaccessible_handler::internal_win_event_handler::{Deferral, InFront};
use crate::handlers::iaccessible_handler::ordered_win_event_limiter::Heard;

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
pub(super) enum Drained {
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
    run: Vec<(Candidacy, Rc<Heard>)>,
    /// Whether a run gave a valid focus.
    valid: bool,
    /// Whether the drain's due has passed.
    due: bool,
    /// The hung windows reported in this drain, each once.
    hung: BTreeSet<WindowHandle>,
}

/// What a candidate of a run is: the two kinds the drain gathers into runs
/// (`IAccessibleHandler/__init__.py` 1061 to 1092).
#[derive(Clone, Copy, Debug)]
enum Candidacy {
    /// An MSAA focus.
    Focus,
    /// A foreground.
    Foreground,
}

/// NVDA's `pumpAll`, in its order.
pub(super) async fn drain_unsorted(cx: &mut Cx) {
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
    let Unsorted::Heard { of, limiter, .. } =
        cx.with(false, |shared| shared.core.queue.take_unsorted())
    else {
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
        if !accepted(cx, &heard, &reads) {
            continue;
        }
        let kind = heard.tell().event.kind();
        let candidacy = if kind == EventKind::MsaaFocus {
            Some(Candidacy::Focus)
        } else if kind == EventKind::Foreground {
            Some(Candidacy::Foreground)
        } else {
            None
        };
        if let Some(candidacy) = candidacy {
            runs.run.push((candidacy, heard));
            continue;
        }
        let tried = !runs.run.is_empty();
        try_run(cx, (&mut runs, teller), &reads, start).await;
        other(cx, (heard, teller), &reads, (&mut fake, &mut runs.hung)).await;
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
    try_run(cx, (&mut runs, teller), &reads, start).await;
    let Some(fake) = fake else {
        return;
    };
    if matches!(
        fake.heard.tell().event,
        WinEvent::MenuStart | WinEvent::PopupStart
    ) {
        menu_start(cx, &fake, runs.valid, (teller, &mut runs.hung)).await;
    } else if runs.valid {
        cx.with(false, |shared| {
            shared.fate(fake.heard.cause(), Decision::Skipped);
        });
    } else {
        fake_focus(cx, &fake.heard);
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
    let Some(focus) = cx.with(false, |shared| shared.core.focus.live_commit()) else {
        cx.note(Decision::NotFocused(NotKept::Late(FocusSlot::FakeFocus)));
        return;
    };
    cx.queue_after_focus(FAKE_FOCUS_DELAY, focus, focus::Job::fake)
        .keep_for(FocusSlot::FakeFocus);
}

/// A menu or switch event held for the drain's end, with its window as the
/// drain read it when it was taken.
struct Fake {
    heard: Rc<Heard>,
    /// `None` for an end's window gone, which NVDA accepts.
    seen: Option<Seen>,
}

/// A window of an accepted event as the drain read it: its facts, the
/// program that serves it, as Core records it, and whether it is hung.
#[derive(Clone, Debug)]
struct Seen {
    facts: Box<WindowFacts>,
    program: ProcessKey,
    owner: ProgramOf,
    hung: bool,
}

impl Seen {
    /// What the drain read of the window of `ids`, `None` for one with no
    /// program that is there.
    fn of(reads: &BTreeMap<WindowHandle, WindowRead>, ids: MsaaIds) -> Option<Self> {
        let (facts, program, owner, hung) = match reads.get(&ids.window)? {
            WindowRead::Found {
                facts,
                program,
                owner,
            } => (facts, program, owner.clone(), false),
            // No rule judges it: its events are dropped.
            WindowRead::Hung { facts, program } => (facts, program, ProgramOf::NotRead, true),
            WindowRead::Ignored | WindowRead::Unserved | WindowRead::Gone => return None,
        };
        Some(Self {
            facts: facts.clone(),
            program: program.key,
            owner,
            hung,
        })
    }

    /// The program's object in this window, which no reader keeps.
    fn thing(&self) -> Thing {
        Thing::in_window(&self.facts, self.program, self.owner.clone())
    }
}

/// What the focus `to`, judged so far as `target`, does with an MSAA caret
/// event. NVDA's focus object is an `IAccessible2` object or none; an element
/// may be one too, as a browser's is, so its window's own object is asked, once
/// for each focus and not before such an event comes.
async fn caret_events(
    cx: &mut Cx,
    target: CaretTarget,
    to: &WhichControl,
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
    let does = CaretEvents::of_object(&object.node);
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
    if matches!(
        heard.tell().event,
        WinEvent::Focus | WinEvent::Foreground | WinEvent::MenuStart | WinEvent::PopupStart
    ) {
        shared.core.queue.last_focus.not_joined(&why);
    }
    shared.fate(heard.cause(), why);
}

/// Whether `heard` passes the gate by the facts `reads` of its window, its
/// refusal logged otherwise (`IAccessibleHandler/__init__.py` 1036 to 1057).
/// Between the rules on it and acceptance, a foreground that no rule refused is
/// told to the last queued focus: one of an ignored process's window, or of one
/// that no program Core can name serves, says too that the user was elsewhere.
fn accepted(cx: &Cx, heard: &Heard, reads: &BTreeMap<WindowHandle, WindowRead>) -> bool {
    let ids = heard.tell().ids;
    let kind = heard.tell().event.kind();
    let fate = |decision| {
        cx.with(false, |shared| refused(shared, heard, decision));
        false
    };
    let (window, program) = match reads.get(&ids.window) {
        None => return fate(Decision::Defect(Defect::AcceptanceMissed)),
        Some(WindowRead::Found { facts, owner, .. }) => (InWindow::Of(facts), owner.name()),
        // The read of a hung window does not say which program it is of.
        Some(WindowRead::Hung { facts, .. }) => (InWindow::Of(facts), None),
        // Judged by acceptance, which takes the ends of rule 7 from a
        // window gone.
        Some(WindowRead::Gone) => (InWindow::Gone, None),
        Some(WindowRead::Ignored) => (InWindow::NotRead(Unread::Ignored), None),
        Some(WindowRead::Unserved) => (InWindow::NotRead(Unread::Unserved), None),
    };
    let by = heard.rules();
    let passed = match gate::rules(Arrived::win_event(heard.tell(), window, program), &by) {
        Ok(passed) => passed,
        Err(stopped) => {
            let log = |by| cx.with(false, |shared| shared.fate(heard.cause(), by));
            return fate(stopped.why(log));
        }
    };
    if kind == EventKind::Foreground {
        cx.with(false, |shared| {
            shared.core.queue.last_focus.window_in_front(ids, &passed);
        });
    }
    // #7332: a caret's show or hide is judged by the last queued focus,
    // whose `shouldAcceptShowHideCaretEvent` is true by default, but for one in a
    // window left unread, whose every event is refused.
    // TODO(port): the classes that answer false (`NVDAObjects/IAccessible/
    // __init__.py`'s overrides).
    let caret = ids.object == objid::CARET && matches!(kind, EventKind::Show | EventKind::Hide);
    if caret && passed.was_read() && cx.with(false, |shared| shared.core.queue.last_focus.is_set())
    {
        return true;
    }
    let background = cx.with(false, |shared| background(&shared.core));
    match passed.accept(background) {
        Ok(()) => true,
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
    seen: &Seen,
    (teller, reported): (Teller, &mut BTreeSet<WindowHandle>),
) {
    cx.with(false, |shared| {
        refused(shared, heard, Decision::Refused(Refusal::Hung));
    });
    let window = seen.facts.window.handle;
    if !reported.insert(window) {
        return;
    }
    let event = Event::hung(seen.facts.clone(), seen.program, heard.rules());
    cx.queued_event(Drained::Event(Arrival {
        kind: Kind::Event(teller, EventKind::HungWindow, None),
        job: lists::Job::new(event.map(On::Element)).into(),
        awaits: Awaiting::Nothing,
        cause: heard.cause(),
    }));
}

/// Tries the gathered run newest first, the first valid one taken and the
/// older ones skipped (`IAccessibleHandler/__init__.py` 1061 to 1092).
async fn try_run(
    cx: &mut Cx,
    (runs, teller): (&mut Runs, Teller),
    reads: &BTreeMap<WindowHandle, WindowRead>,
    start: Time,
) {
    let mut run = std::mem::take(&mut runs.run);
    while let Some((candidacy, heard)) = run.pop() {
        if runs.due {
            cx.with(false, |shared| {
                refused(shared, &heard, Decision::Refused(Refusal::Due));
            });
            continue;
        }
        let Some(seen) = Seen::of(reads, heard.tell().ids) else {
            // Its window went between the drain's reads.
            cx.with(false, |shared| {
                refused(shared, &heard, Decision::Dropped(Dropped::WindowGone));
            });
            continue;
        };
        if seen.hung {
            hung(cx, &heard, &seen, (teller, &mut runs.hung));
            continue;
        }
        let tried = match candidacy {
            Candidacy::Foreground => foreground(cx, &heard, &seen).await,
            Candidacy::Focus => focus_event(cx, &heard, &seen).await,
        };
        let valid = match tried {
            Candidate::Valid(node, object) => {
                let rule = match candidacy {
                    Candidacy::Foreground => JoinRule::Foreground(heard.tell().ids),
                    Candidacy::Focus => JoinRule::MsaaFocus,
                };
                let joining = Joining::Drawn {
                    rule,
                    object,
                    node,
                    event: Some(heard.tell().event.kind()),
                };
                cx.with(true, |shared| shared.join_focus(joining, heard.cause()))
            }
            Candidate::Repeat => {
                cx.with(false, |shared| shared.fate(heard.cause(), Decision::Repeat));
                Ok(())
            }
            Candidate::Refused(why) => Err(Decision::Refused(why)),
            Candidate::RefusedBy(rule) => Err(by_rule(cx, &heard, *rule)),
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
            for (_, older) in run.drain(..) {
                shared.fate(older.cause(), Decision::Skipped);
            }
        });
    }
}

/// Why a candidate that `rule` refused by its object is not queued, once the line
/// that names the rule is on the event's own trace.
fn by_rule(cx: &Cx, heard: &Heard, rule: Decision) -> Decision {
    cx.with(false, |shared| shared.fate(heard.cause(), rule));
    Decision::Refused(Refusal::RuleByObject)
}

/// NVDA's `processFocusWinEvent` (`IAccessibleHandler/__init__.py` 692 to
/// 760): the candidate's calls, the SDM rule being a module's, which the gate
/// judged.
// TODO(port): the Java rule (720 to 734), with the Java access bridge.
async fn focus_event(cx: &mut Cx, heard: &Heard, seen: &Seen) -> Candidate {
    let ids = heard.tell().ids;
    let told = (ids, &*seen.facts, seen.thing());
    focus::candidate(cx, told, &heard.rules(), Tests::Focus, Redirect::ListChild).await
}

/// NVDA's `processForegroundWinEvent` (`IAccessibleHandler/__init__.py`
/// 816 to 895): the window in front, the last queued focus's rules, then
/// the object read with no tests. The rules are asked here only to save that
/// read: they decide as the foreground joins ([`JoinRule::Foreground`]).
// TODO(port): the Java rule (867 to 878), with the Java access bridge.
async fn foreground(cx: &mut Cx, heard: &Heard, seen: &Seen) -> Candidate {
    let ids = heard.tell().ids;
    let front = seen.facts.foreground.as_ref().map(|front| front.window);
    if front != Some(ids.window) {
        return Candidate::Refused(Refusal::NotInFront);
    }
    let dropped = cx.with(false, |shared| {
        shared.core.queue.last_focus.drops_foreground(ids)
    });
    if let Some(why) = dropped {
        return Candidate::Refused(why);
    }
    let told = (ids, &*seen.facts, seen.thing());
    focus::candidate(cx, told, &heard.rules(), Tests::Forced, Redirect::No).await
}

/// NVDA's handling of an accepted event that closes a run
/// (`IAccessibleHandler/__init__.py` 1077 to 1087): a desktop switch in
/// its place, a show, a menu event kept for the end, or a generic event.
async fn other(
    cx: &mut Cx,
    (heard, teller): (Rc<Heard>, Teller),
    reads: &BTreeMap<WindowHandle, WindowRead>,
    (fake, reported): (&mut Option<Fake>, &mut BTreeSet<WindowHandle>),
) {
    let ids = heard.tell().ids;
    let event = heard.tell().event;
    // `processDesktopSwitchWinEvent` (786 to 806), with the input desktop
    // the hook read.
    if let WinEvent::DesktopSwitch { input_desktop_open } = event {
        let job = desktop::Job::switched(input_desktop_open).into();
        cx.queued_event(Drained::DesktopSwitch {
            job,
            cause: heard.cause(),
        });
        return;
    }
    let seen = Seen::of(reads, ids);
    if matches!(
        event,
        WinEvent::MenuStart
            | WinEvent::MenuEnd
            | WinEvent::PopupStart
            | WinEvent::PopupEnd
            | WinEvent::SwitchEnd
    ) {
        // Its window as read now, since a later read may not name it.
        if let Some(older) = fake.replace(Fake { heard, seen }) {
            cx.with(false, |shared| {
                shared.fate(older.heard.cause(), Decision::Skipped);
            });
        }
        return;
    }
    let Some(seen) = seen else {
        // Its window went between the drain's reads.
        cx.with(false, |shared| {
            shared.fate(heard.cause(), Decision::Dropped(Dropped::WindowGone));
        });
        return;
    };
    // `processShowWinEvent` (897 to 907): a client's or a custom object's
    // show only.
    if event == WinEvent::Show
        && ids.object != objid::CARET
        && ids.object != objid::CLIENT
        && ids.object <= 0
    {
        cx.with(false, |shared| {
            shared.fate(heard.cause(), Decision::Refused(Refusal::ShowObject));
        });
        return;
    }
    // `processGenericWinEvent` (634 to 667): an MSAA caret's location
    // change or show goes to the last queued focus, unless that ignores it,
    // whatever its window; a cursor's name change is none (673).
    let caret =
        ids.object == objid::CARET && matches!(event, WinEvent::SystemCaret | WinEvent::Show);
    if !caret && seen.hung {
        return hung(cx, &heard, &seen, (teller, reported));
    }
    // `winEventToNVDAEvent` makes no other object in a UI Automation window
    // (576 to 582), judged as the focus's candidate judges it.
    let mut sent_to = None;
    let refused = if caret {
        match cx.with(false, |shared| shared.core.queue.last_focus.caret_target()) {
            Some((target, to)) => match caret_events(cx, target, &to).await {
                Ok(does) => {
                    sent_to = Some(to);
                    does.refusal()
                }
                Err(why) => Some(Refusal::Unread(why)),
            },
            None => Some(Refusal::NoQueuedFocus),
        }
    } else if event == WinEvent::NameChange && ids.object == objid::CURSOR {
        Some(Refusal::Cursor)
    } else {
        let about = seen.thing();
        match focus::window_api(cx, &about, &seen.facts, &heard.rules()).await {
            Ok(Backend::Msaa) => None,
            Ok(Backend::Uia) => Some(Refusal::UiaWindow),
            Err(why) => Some(Refusal::Unread(why)),
        }
    };
    if let Some(why) = refused {
        cx.with(false, |shared| {
            shared.fate(heard.cause(), Decision::Refused(why));
        });
        return;
    }
    let cause = heard.cause();
    let window = (seen.facts, seen.program);
    let (job, kind) = if let Some(to) = sent_to {
        // NVDA queues either as `caret` on the focus, which its pending
        // test for a caret event counts, a show included (634 to 664).
        let event = Event::of_win(WinEvent::SystemCaret, window, (), heard.rules());
        (
            lists::Job::on_focus(event, to).into(),
            EventKind::SystemCaret,
        )
    } else {
        let kind = event.kind();
        let object = EventMsaa::of(&window.0, window.1, ids.object, ids.child);
        let event = Event::of_win(event, window, EventObject::Msaa(object), heard.rules());
        (lists::Job::new(event.map(On::Element)).into(), kind)
    };
    cx.queued_event(Drained::Event(Arrival {
        kind: Kind::Event(teller, kind, None),
        job,
        awaits: Awaiting::Nothing,
        cause,
    }));
}

/// NVDA's `processMenuStartWinEvent` (`IAccessibleHandler/__init__.py` 940
/// to 974): needless after a valid focus on a menu or menu item; otherwise
/// a focus on the menu that started, queued with no tests.
// TODO(port): `shouldAllowIAccessibleMenuStartEvent`'s overrides, true by
// default.
async fn menu_start(
    cx: &mut Cx,
    Fake { heard: fake, seen }: &Fake,
    valid: bool,
    (teller, reported): (Teller, &mut BTreeSet<WindowHandle>),
) {
    if valid && cx.with(false, |shared| shared.core.queue.last_focus.is_menu()) {
        cx.with(false, |shared| shared.fate(fake.cause(), Decision::Skipped));
        return;
    }
    let Some(seen) = seen else {
        // A start's window is there at acceptance, but went between the
        // drain's reads.
        cx.with(false, |shared| {
            refused(shared, fake, Decision::Dropped(Dropped::WindowGone));
        });
        return;
    };
    if seen.hung {
        return hung(cx, fake, seen, (teller, reported));
    }
    let ids = fake.tell().ids;
    let told = (ids, &*seen.facts, seen.thing());
    let ended =
        match focus::candidate(cx, told, &fake.rules(), Tests::MenuStart, Redirect::No).await {
            Candidate::Valid(node, object) => {
                let rule = JoinRule::Unjudged;
                let joining = Joining::Drawn {
                    rule,
                    object,
                    node,
                    event: Some(fake.tell().event.kind()),
                };
                let joined = cx.with(true, |shared| shared.join_focus(joining, fake.cause()));
                joined.err()
            }
            Candidate::Repeat => Some(Decision::Repeat),
            Candidate::Refused(why) => Some(Decision::Refused(why)),
            Candidate::RefusedBy(rule) => Some(by_rule(cx, fake, *rule)),
        };
    if let Some(ended) = ended {
        cx.with(false, |shared| refused(shared, fake, ended));
    }
}
