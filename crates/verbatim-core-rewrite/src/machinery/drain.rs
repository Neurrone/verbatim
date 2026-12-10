//! NVDA's drain of the MSAA events, `IAccessibleHandler.pumpAll`
//! (`IAccessibleHandler/__init__.py` 1019 to 1103), as a wait of the running
//! job, and the pump job whose body it is (`docs/design/jobs-and-pump.md`,
//! "The design: the drain as a wait of the running job").

use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;

use verbatim_model::cause::Cause;
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::Redirect;
use verbatim_model::peer::window::WindowFacts;
use verbatim_model::peer::{NotRead, Payload, Time, Unanswered};
use verbatim_model::request::MsaaIds;
use verbatim_model::{Backend, HANDLING_DEADLINE, WindowHandle};

use super::acceptance::{Acceptance, Background, Named, Requested, WhyNot, accept_read};
use super::cx::Cx;
use super::desktop;
use super::event::{Event, EventObject};
use super::events as lists;
use super::failure::{GaveUp, WorkFailed};
use super::focus::{self, Candidate, Tests};
use super::kinds::{Kind, Teller};
use super::pump::{Deferral, Flushed, Heard, InFront, Unsorted, Urgency};
use super::queue::last_focus::{CaretTarget, Drops, QueuedFocus};
use super::queue::{Entry, Running};
use super::reducer::{Decision, Defect, Dropped, NotKept, Refusal, Shared};
use super::settings::ReportBackgroundProgressBars;
use super::thing::Thing;
use super::tickets::after;
use super::what::On;
use super::work::{Shell, WindowRead};
use crate::core::Core;
use crate::features::{self, FocusSlot};

/// `OBJID_CLIENT`.
const CLIENT: i32 = -4;

/// How long after a menu or switch end with no valid focus the object with
/// the focus is read, NVDA's `callLater(50, _fakeFocus, ..)`.
const FAKE_FOCUS_DELAY: std::time::Duration = std::time::Duration::from_millis(50);
/// `OBJID_CARET`.
const CARET: i32 = -8;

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
///
/// ```compile_fail,E0423
/// let may = verbatim_core_rewrite::MayFlush(());
/// ```
#[derive(Debug)]
pub struct MayFlush(());

impl MayFlush {
    /// One, for the machinery's command jobs.
    pub(in crate::machinery) const fn new() -> Self {
        Self(())
    }
}

/// What a drain chose, which the reducer joins with its kind: a job does
/// not know its kind (`docs/design/rewrite/design.md`, rule 7).
#[derive(Debug)]
pub(super) enum Drained {
    /// A focus, which becomes the last queued focus as it joins.
    Focus {
        job: focus::Job,
        queued: QueuedFocus,
        cause: Cause,
    },
    /// A desktop switch's job, joined at the front.
    DesktopSwitch { job: features::Job, cause: Cause },
    /// Another event, with no merge key, as NVDA replaces nothing queued.
    Event {
        job: features::Job,
        teller: Teller,
        kind: EventKind,
        cause: Cause,
    },
}

impl Shared {
    /// Joins what a drain chose.
    pub(in crate::machinery) fn drained(&mut self, drained: Drained) {
        match drained {
            Drained::Focus { job, queued, cause } => {
                let after = self.core.focus.this_commit();
                self.core.queue.last_focus.queue(queued, after);
                self.arrive(Kind::Focus, job.into(), (None, None), cause);
            }
            Drained::DesktopSwitch { job, cause } => self.arrive_front(job, cause),
            Drained::Event {
                job,
                teller,
                kind,
                cause,
            } => {
                self.arrive(Kind::Event(teller, kind, None), job, (None, None), cause);
            }
        }
    }

    /// Logs `decision` on the trace of `cause`.
    fn fate(&mut self, cause: Cause, decision: Decision) {
        self.log_of(cause.trace(), decision);
    }
}

/// The pump job, NVDA's `IAccessibleHandler.pumpAll` at a pump, which the
/// reducer alone starts.
#[derive(Debug)]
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
        let front = cx.blocking(Shell::foreground_window()).await;
        cx.chain_from(start);
        let front = match front {
            Ok(front) => InFront::Read(front),
            // Only a fault of the shell is a defect; the user leaving, or
            // the work not started in time, is a reason of its own.
            Err(why @ (WorkFailed::Failed | WorkFailed::NotBuilt | WorkFailed::Malformed)) => {
                cx.with(false, |shared| {
                    shared.log(Decision::Defect(Defect::ForegroundFailed));
                });
                InFront::Failed(why)
            }
            Err(why @ (WorkFailed::NotStarted | WorkFailed::Left)) => InFront::Failed(why),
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
    let teller = Teller::Listener(of);
    let always = cx.with(false, |shared| {
        shared.core.queue.last_focus.always_allowed()
    });
    let Flushed { events, capped } = limiter.flush(always);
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
        let kind = heard.tell.kind;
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
        try_run(cx, &mut runs, &reads, start).await;
        other(cx, heard, teller, &reads, &mut fake).await;
        if tried {
            // The events after a run are judged by facts read after its calls.
            let Some(again) = read_windows(cx, &events, start).await else {
                // The menu or switch event held for the end goes with them.
                if let Some(fake) = fake {
                    cx.with(false, |shared| {
                        shared.fate(fake.heard.cause, Decision::Dropped(Dropped::Unread));
                    });
                }
                return;
            };
            reads = again;
        }
    }
    try_run(cx, &mut runs, &reads, start).await;
    let Some(fake) = fake else {
        return;
    };
    if matches!(
        fake.heard.tell.kind,
        EventKind::MenuStart | EventKind::PopupStart
    ) {
        menu_start(cx, &fake, runs.valid).await;
    } else if runs.valid {
        cx.with(false, |shared| {
            shared.fate(fake.heard.cause, Decision::Skipped);
        });
    } else {
        fake_focus(cx, &fake.heard);
    }
}

/// NVDA's `processFakeFocusWinEvent` (`IAccessibleHandler/__init__.py`
/// 976 to 988): a menu or switch end with no valid focus may mean a focus
/// that moved with no event, so the object with the focus is read 50 ms
/// later, unless a focus is committed first, judged by the commit held now
/// (Dickson, 2026-12-10). Only before the first commit, or while the focus
/// is detached, does nothing compare, and none is read.
fn fake_focus(cx: &mut Cx, heard: &Heard) {
    cx.with(false, |shared| shared.fate(heard.cause, Decision::Faked));
    let Some(focus) = cx.with(false, |shared| shared.core.focus.live_commit()) else {
        cx.with(false, |shared| {
            shared.log(Decision::NotFocused(NotKept::Late(FocusSlot::FakeFocus)));
        });
        return;
    };
    cx.queue_after_focus(FAKE_FOCUS_DELAY, focus, focus::Job::fake)
        .keep_for(FocusSlot::FakeFocus);
}

/// A menu or switch event held for the drain's end, with its window's
/// facts as the drain read them when it was taken.
struct Fake {
    heard: Rc<Heard>,
    facts: Option<Box<WindowFacts>>,
}

/// Reads the acceptance facts of the windows of `events` by one shell
/// work, its chain set back to the drain's `start` after; `None`, with
/// every event dropped and logged, when the work had none.
async fn read_windows(
    cx: &mut Cx,
    events: &VecDeque<Rc<Heard>>,
    start: Time,
) -> Option<BTreeMap<WindowHandle, WindowRead>> {
    let mut windows: Vec<WindowHandle> = events.iter().map(|heard| heard.ids.window).collect();
    windows.sort_unstable();
    windows.dedup();
    if windows.is_empty() {
        return Some(BTreeMap::new());
    }
    let read = cx.blocking(Shell::acceptance(windows)).await;
    cx.chain_from(start);
    let failed = match read {
        Ok(read) => return Some(read.into_iter().collect()),
        Err(WorkFailed::NotStarted | WorkFailed::Left) => Decision::Dropped(Dropped::Unread),
        Err(WorkFailed::Failed | WorkFailed::NotBuilt | WorkFailed::Malformed) => {
            cx.with(false, |shared| {
                shared.log(Decision::Defect(Defect::AcceptanceFailed));
            });
            Decision::Dropped(Dropped::Unread)
        }
    };
    cx.with(false, |shared| {
        for heard in events {
            shared.fate(heard.cause, failed.clone());
        }
    });
    None
}

/// Whether `heard` is accepted by the facts `reads` of its window, its
/// refusal logged otherwise (`IAccessibleHandler/__init__.py` 1036 to 1057).
fn accepted(cx: &Cx, heard: &Heard, reads: &BTreeMap<WindowHandle, WindowRead>) -> bool {
    let ids = heard.ids;
    let kind = heard.tell.kind;
    // #7332: a caret's show or hide is judged by the last queued focus,
    // whose `shouldAcceptShowHideCaretEvent` is true by default.
    // TODO(port): the classes that answer false (`NVDAObjects/IAccessible/
    // __init__.py`'s overrides).
    let caret = ids.object == CARET && matches!(kind, EventKind::Show | EventKind::Hide);
    if caret && cx.with(false, |shared| shared.core.queue.last_focus.is_set()) {
        return true;
    }
    let Some(read) = reads.get(&ids.window) else {
        cx.with(false, |shared| {
            shared.fate(heard.cause, Decision::Defect(Defect::AcceptanceMissed));
        });
        return false;
    };
    let named = Named::of(kind, &heard.tell.payload);
    let background = cx.with(false, |shared| background(&shared.core));
    let decision = match accept_read(named, read, background, &Requested::default()) {
        Acceptance::Accepted(_) => return true,
        Acceptance::Refused(WhyNot::WindowGone) => Decision::Dropped(Dropped::WindowGone),
        Acceptance::Refused(why) => Decision::Refused(Refusal::Acceptance(why)),
    };
    cx.with(false, |shared| shared.fate(heard.cause, decision));
    false
}

/// Tries the gathered run newest first, the first valid one taken and the
/// older ones skipped (`IAccessibleHandler/__init__.py` 1061 to 1092).
async fn try_run(
    cx: &mut Cx,
    runs: &mut Runs,
    reads: &BTreeMap<WindowHandle, WindowRead>,
    start: Time,
) {
    let mut run = std::mem::take(&mut runs.run);
    while let Some((candidacy, heard)) = run.pop() {
        if runs.due {
            cx.with(false, |shared| {
                shared.fate(heard.cause, Decision::Refused(Refusal::Due));
            });
            continue;
        }
        let valid = match candidacy {
            Candidacy::Foreground => foreground(cx, &heard, reads).await,
            Candidacy::Focus => focus_event(cx, &heard, reads).await,
        };
        match valid {
            Candidate::Valid(drawn, queued) => {
                let cause = heard.cause;
                cx.queued_event(Drained::Focus {
                    job: focus::Job::drawn(*drawn),
                    queued,
                    cause,
                });
            }
            Candidate::Repeat => {
                cx.with(false, |shared| shared.fate(heard.cause, Decision::Repeat));
            }
            Candidate::Refused(why) => {
                let past = cx.now() >= after(start, HANDLING_DEADLINE);
                if past && why == Refusal::Unread(NotRead::Unanswered(Unanswered::NotResponding)) {
                    runs.due = true;
                }
                cx.with(false, |shared| {
                    shared.fate(heard.cause, Decision::Refused(why));
                });
                continue;
            }
        }
        runs.valid = true;
        cx.with(false, |shared| {
            for (_, older) in run.drain(..) {
                shared.fate(older.cause, Decision::Skipped);
            }
        });
    }
}

/// The window facts of `ids` as the drain read them.
fn facts_of(reads: &BTreeMap<WindowHandle, WindowRead>, ids: MsaaIds) -> Option<&WindowFacts> {
    match reads.get(&ids.window)? {
        WindowRead::Found(facts) => Some(facts),
        WindowRead::Gone => None,
    }
}

/// NVDA's `processFocusWinEvent` (`IAccessibleHandler/__init__.py` 692 to
/// 760): the SDM rule, then the candidate's calls.
// TODO(port): the Java rule (720 to 734), with the Java access bridge.
async fn focus_event(
    cx: &mut Cx,
    heard: &Heard,
    reads: &BTreeMap<WindowHandle, WindowRead>,
) -> Candidate {
    let ids = heard.ids;
    if let Some(facts) = facts_of(reads, ids) {
        let sdm = |class: Option<&verbatim_model::peer::window::Class>| {
            class
                .and_then(verbatim_model::peer::window::Class::name)
                .is_some_and(|name| name.starts_with("bosa_sdm"))
        };
        if ids.child == 0 && !sdm(Some(&facts.window.class)) && sdm(facts.parent_class.as_ref()) {
            return Candidate::Refused(Refusal::Sdm);
        }
    }
    let thing = Thing::told(&heard.tell);
    let told = (ids, facts_of(reads, ids), thing);
    focus::candidate(cx, told, Tests::Focus, Redirect::ListChild).await
}

/// NVDA's `processForegroundWinEvent` (`IAccessibleHandler/__init__.py`
/// 816 to 895): the window in front, the last queued focus's rules, then
/// the object read with no tests.
// TODO(port): the Java rule (867 to 878), with the Java access bridge.
async fn foreground(
    cx: &mut Cx,
    heard: &Heard,
    reads: &BTreeMap<WindowHandle, WindowRead>,
) -> Candidate {
    let ids = heard.ids;
    let front = facts_of(reads, ids).and_then(|facts| Some(facts.foreground.as_ref()?.window));
    if front != Some(ids.window) {
        return Candidate::Refused(Refusal::NotInFront);
    }
    let drops = cx.with(false, |shared| {
        shared
            .core
            .queue
            .last_focus
            .drops_foreground(ids.window, ids)
    });
    match drops {
        Some(Drops::Within) => return Candidate::Refused(Refusal::FocusWithin),
        Some(Drops::SameIds) => return Candidate::Refused(Refusal::SameIds),
        None => {}
    }
    let thing = Thing::told(&heard.tell);
    let told = (ids, facts_of(reads, ids), thing);
    focus::candidate(cx, told, Tests::Forced, Redirect::No).await
}

/// NVDA's handling of an accepted event that closes a run
/// (`IAccessibleHandler/__init__.py` 1077 to 1087): a desktop switch in
/// its place, a show, a menu event kept for the end, or a generic event.
async fn other(
    cx: &mut Cx,
    heard: Rc<Heard>,
    teller: Teller,
    reads: &BTreeMap<WindowHandle, WindowRead>,
    fake: &mut Option<Fake>,
) {
    // `processDesktopSwitchWinEvent` (786 to 806), with no read; the
    // arrival's check pairs the kind with its payload.
    if let Payload::DesktopSwitch { input_desktop_open } = heard.tell.payload {
        let job = desktop::Job::switched(input_desktop_open).into();
        cx.queued_event(Drained::DesktopSwitch {
            job,
            cause: heard.cause,
        });
        return;
    }
    let kind = heard.tell.kind;
    let ids = heard.ids;
    if matches!(
        kind,
        EventKind::MenuStart
            | EventKind::MenuEnd
            | EventKind::PopupStart
            | EventKind::PopupEnd
            | EventKind::SwitchEnd
    ) {
        // Its window's facts as read now, since a later read may not name it.
        let facts = facts_of(reads, heard.ids).cloned().map(Box::new);
        if let Some(older) = fake.replace(Fake { heard, facts }) {
            cx.with(false, |shared| {
                shared.fate(older.heard.cause, Decision::Skipped);
            });
        }
        return;
    }
    // `processShowWinEvent` (897 to 907): a client's or a custom object's
    // show only.
    if kind == EventKind::Show && ids.object != CARET && ids.object != CLIENT && ids.object <= 0 {
        cx.with(false, |shared| {
            shared.fate(heard.cause, Decision::Refused(Refusal::ShowObject));
        });
        return;
    }
    // `processGenericWinEvent` (634 to 667): an MSAA caret's location
    // change or show goes to the last queued focus, unless that ignores it.
    let caret = ids.object == CARET && matches!(kind, EventKind::SystemCaret | EventKind::Show);
    // `winEventToNVDAEvent` makes no other object in a UI Automation window
    // (576 to 582), judged as the focus's candidate judges it.
    let mut queued_after = None;
    let refused = if caret {
        match cx.with(false, |shared| shared.core.queue.last_focus.caret_target()) {
            Some((CaretTarget::Takes, after)) => {
                queued_after = Some(after);
                None
            }
            Some((CaretTarget::IgnoresWordDocument, _)) => Some(Refusal::WordDocument),
            None => Some(Refusal::NoQueuedFocus),
        }
    } else {
        let about = Thing::told(&heard.tell);
        match focus::window_api(cx, &about, (ids.window, facts_of(reads, ids))).await {
            Ok(Backend::Msaa) => None,
            Ok(Backend::Uia) => Some(Refusal::UiaWindow),
            Err(why) => Some(Refusal::Unread(why)),
        }
    };
    if let Some(why) = refused {
        cx.with(false, |shared| {
            shared.fate(heard.cause, Decision::Refused(why));
        });
        return;
    }
    let cause = heard.cause;
    let Ok(heard) = Rc::try_unwrap(heard) else {
        // Only a foreground is held twice, and it is never this one.
        cx.with(false, |shared| {
            shared.fate(cause, Decision::Defect(Defect::HeardTwice));
        });
        return;
    };
    let mut tell = heard.tell;
    let job = if let Some(after) = queued_after {
        // NVDA queues either as `caret` on the focus, which its pending
        // test for a caret event counts, a show included (634 to 664).
        tell.kind = EventKind::SystemCaret;
        lists::Job::on_focus(Event::about(*tell, ()), after).into()
    } else {
        let event = Event::about(*tell, EventObject::Msaa(ids));
        lists::Job::new(event.map(On::Element)).into()
    };
    let kind = if caret { EventKind::SystemCaret } else { kind };
    cx.queued_event(Drained::Event {
        job,
        teller,
        kind,
        cause,
    });
}

/// NVDA's `processMenuStartWinEvent` (`IAccessibleHandler/__init__.py` 940
/// to 974): needless after a valid focus on a menu or menu item; otherwise
/// a focus on the menu that started, queued with no tests.
// TODO(port): `shouldAllowIAccessibleMenuStartEvent`'s overrides, true by
// default.
async fn menu_start(cx: &mut Cx, Fake { heard: fake, facts }: &Fake, valid: bool) {
    if valid && cx.with(false, |shared| shared.core.queue.last_focus.is_menu()) {
        cx.with(false, |shared| shared.fate(fake.cause, Decision::Skipped));
        return;
    }
    let ids = fake.ids;
    let thing = Thing::told(&fake.tell);
    let told = (ids, facts.as_deref(), thing);
    match focus::candidate(cx, told, Tests::MenuStart, Redirect::No).await {
        Candidate::Valid(drawn, queued) => cx.queued_event(Drained::Focus {
            job: focus::Job::drawn(*drawn),
            queued,
            cause: fake.cause,
        }),
        Candidate::Repeat => {
            cx.with(false, |shared| shared.fate(fake.cause, Decision::Repeat));
        }
        Candidate::Refused(why) => {
            cx.with(false, |shared| {
                shared.fate(fake.cause, Decision::Refused(why));
            });
        }
    }
}
