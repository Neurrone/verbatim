//! NVDA's pump as Core's: when a pump runs, and the drain of the MSAA
//! events it sorts (`docs/design/jobs-and-pump.md`, "Tests", and
//! `docs/design/live-focus.md`, section 6.8). Each test asserts the commits
//! and each event's fate as logged on its own trace, never speech.

use std::time::Duration;

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{Done, StepOutcome, WalkEnd};
use verbatim_model::peer::window::WindowFacts;
use verbatim_model::peer::{Payload, Tell, Told, fixtures};
use verbatim_model::request::MsaaIds;
use verbatim_model::tell::Relation;
use verbatim_model::{Role, WindowHandle};

use super::msaa::{COMMITTED, answers, client, object};
use super::{APP, Did, Rig, activated, ask, says};
use crate::commands::Pressed;
use crate::features::{CaretRead, CaretReadFields};
use crate::machinery::pump::PUMP_MAX_DELAY;
use crate::machinery::queue::last_focus::{CaretTarget, QueuedFocus, RootWindow};
use crate::probe::Job;
use crate::{Cx, Defect, Drain, Input};

/// The top-level window the tests' windows are in.
const TOP: u64 = 8;

/// The facts of window `handle`, of the MSAA class `Edit`, under the
/// top-level window [`TOP`], which is in front and active.
pub(super) fn under_top(handle: u64) -> Box<WindowFacts> {
    window(handle, TOP, TOP)
}

/// The facts of window `handle`, of the MSAA class `Edit`, under the
/// top-level window `root`, with the top-level window `front` in front and
/// active.
fn window(handle: u64, root: u64, front: u64) -> Box<WindowFacts> {
    let mut facts = fixtures::window_of_class(handle, "Edit");
    let top = fixtures::window_of_class(root, "Edit");
    facts.root = top.window.clone();
    facts.root_owner = top.window;
    let relation = if handle == front {
        Relation::Equal
    } else if root == front {
        Relation::Under
    } else {
        Relation::Outside
    };
    if let Some(in_front) = facts.foreground.as_mut() {
        in_front.window = WindowHandle(front);
        in_front.window_is = relation;
        in_front.root_owner_is = if root == front {
            Relation::Equal
        } else {
            Relation::Outside
        };
        in_front.same_root_owner = root == front;
    }
    if let Some(active) = facts.active.as_mut() {
        active.window = WindowHandle(front);
        active.window_is = relation;
    }
    facts
}

/// The ids of window `window`'s object `object`, child `child`.
pub(super) const fn ids(window: u64, object: i32, child: i32) -> MsaaIds {
    MsaaIds {
        window: WindowHandle(window),
        object,
        child,
    }
}

/// The top-level window's own object, as a foreground names it.
const FRONT: MsaaIds = ids(TOP, 0, 0);

/// The listener tells an MSAA event of `kind` on `ids`, in its window under
/// [`TOP`]: what Core did.
#[track_caller]
fn told(rig: &mut Rig, kind: EventKind, ids: MsaaIds) -> Did {
    let tell = Tell {
        object: Told::Msaa(ids),
        window: Ok(Some(under_top(ids.window.0))),
        ..fixtures::tell(kind, 1)
    };
    rig.heard(tell)
}

/// The acceptance work asked for the windows `windows`.
pub(super) fn reads(windows: &[u64]) -> String {
    let windows: Vec<WindowHandle> = windows.iter().copied().map(WindowHandle).collect();
    format!("work Acceptance({windows:?})")
}

/// The shell answers the acceptance work of `windows`, each under [`TOP`]:
/// what Core did.
#[track_caller]
pub(super) fn accepts(rig: &mut Rig, windows: &[u64]) -> Did {
    rig.accepts(windows.iter().map(|window| under_top(*window)))
}

/// The application answers the read of the object of `ids`, which is what
/// was asked, focused, read as node `number`, with no ancestors walked:
/// what Core did.
#[track_caller]
fn reads_object(rig: &mut Rig, number: u64, ids: MsaaIds) -> Did {
    let asked = rig.read.take().expect("a read was asked");
    assert!(asked.contains(&format!("{ids:?}")), "{asked}");
    answers_object(rig, number, ids)
}

/// The application answers the read of node `number`, which is what was
/// asked, the object of `ids`, focused, with no ancestors walked: what Core
/// did.
#[track_caller]
fn reads_node(rig: &mut Rig, number: u64, ids: MsaaIds) -> Did {
    let asked = rig.read.take().expect("a read was asked");
    assert!(asked.contains(&format!("number: {number} }}")), "{asked}");
    answers_object(rig, number, ids)
}

/// The application answers a read with the object of `ids`, focused, as
/// node `number`, with no ancestors walked: what Core did.
#[track_caller]
pub(super) fn answers_object(rig: &mut Rig, number: u64, ids: MsaaIds) -> Did {
    let read = vec![
        Done::Read(object(number, ids, true)),
        super::walk(Vec::new(), WalkEnd::Top),
    ];
    answers(rig, read)
}

/// The listener's tell of a switch to the input desktop.
pub(super) fn switch() -> Tell {
    Tell {
        object: Told::Msaa(ids(9, 0, 0)),
        window: Ok(Some(under_top(9))),
        payload: Payload::DesktopSwitch {
            input_desktop_open: false,
        },
        ..fixtures::tell(EventKind::DesktopSwitch, 2)
    }
}

/// What the switch's job does: the switch away from the user's desktop
/// cuts speech and says so.
pub(super) const SWITCHED: [&str; 2] = ["stop all speech", "say SecureDesktop"];

/// A job that holds the front until the application answers it.
fn holding() -> Job {
    Job::new("holding", |cx| ask(cx, APP, 1))
}

/// The read of an object's line, asked of the application.
const READ: &str = "ask 40 Read Ancestors";

#[test]
fn an_msaa_focus_asks_for_a_pump_at_once() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(
        told(&mut rig, EventKind::MsaaFocus, client(0)),
        [reads(&[9])]
    );
}

/// Any other MSAA event asks for one within the pump's delay, timed from
/// the request while nothing runs (`core.py` 1180 to 1199, 1011 to 1012).
#[test]
fn another_msaa_event_waits_the_pumps_delay_while_nothing_runs() {
    let mut rig = Rig::listening_with(&[APP]);
    told(&mut rig, EventKind::NameChange, client(0)).nothing();
    rig.pass(PUMP_MAX_DELAY.saturating_sub(Duration::from_millis(1)))
        .nothing();
    assert_eq!(rig.pass(Duration::from_millis(1)), [reads(&[9])]);
}

/// The shell answers the read of the window in front: `window`.
#[track_caller]
fn front_is(rig: &mut Rig, window: u64) -> Did {
    let work = rig.work.expect("a work was begun");
    let done = crate::WorkDone::Foreground(Some(WindowHandle(window)));
    rig.step(Input::Worked(work, Some(done)))
}

/// The last queued focus, as a test shows it.
fn last_focus(rig: &Rig) -> String {
    rig.reducer.core().queue.last_focus().shown()
}

/// The worked example "The delayed request timed from the round's end": a
/// job runs to 50 ms, a foreground arrives at 10 ms and a focus at 55 ms;
/// the foreground's request is timed from the round's end (`core.py` 1006,
/// 1047 to 1048), so the focus's pump takes both in one batch, tried newest
/// first.
#[test]
fn a_delayed_request_while_a_job_runs_is_timed_from_the_rounds_end() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    rig.pass(Duration::from_millis(10)).nothing();
    told(&mut rig, EventKind::Foreground, FRONT).nothing();
    rig.pass(Duration::from_millis(40)).nothing();
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)"]);
    rig.pass(Duration::from_millis(5)).nothing();
    // The foreground's window is read first (#3831), and is in front.
    assert_eq!(
        told(&mut rig, EventKind::MsaaFocus, client(0)),
        ["work ForegroundWindow"]
    );
    assert_eq!(front_is(&mut rig, TOP), [reads(&[TOP, 9])]);
    assert_eq!(accepts(&mut rig, &[TOP, 9]), [READ]);
    assert_eq!(reads_object(&mut rig, 20, client(0)), COMMITTED);
    // The foreground's two copies are skipped, on its own trace.
    assert_eq!(rig.decided(), ["skipped", "skipped"]);
    rig.pass(PUMP_MAX_DELAY).nothing();
}

/// The worked example "Alt+Tab to Notepad": the foreground asks for a
/// delayed pump and its window's focus, 2 ms later, for an immediate one,
/// which takes both; the focus is valid, so the foreground is skipped
/// (`IAccessibleHandler/__init__.py` 1061 to 1092).
#[test]
fn a_foreground_and_its_windows_focus_are_one_batch_and_the_focus_is_taken() {
    let mut rig = Rig::listening_with(&[APP]);
    told(&mut rig, EventKind::Foreground, FRONT).nothing();
    rig.pass(Duration::from_millis(2)).nothing();
    assert_eq!(
        told(&mut rig, EventKind::MsaaFocus, client(0)),
        ["work ForegroundWindow"]
    );
    assert_eq!(front_is(&mut rig, TOP), [reads(&[TOP, 9])]);
    assert_eq!(accepts(&mut rig, &[TOP, 9]), [READ]);
    assert_eq!(reads_object(&mut rig, 20, client(0)), COMMITTED);
    assert_eq!(rig.decided(), ["skipped", "skipped"]);
    rig.pass(PUMP_MAX_DELAY).nothing();
}

/// The worked example "A list's focus, then its item's": one batch, the
/// item taken and the list skipped, never asked about.
#[test]
fn a_lists_focus_then_its_items_take_the_item_alone() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    told(&mut rig, EventKind::MsaaFocus, client(0)).nothing();
    rig.pass(Duration::from_millis(1)).nothing();
    told(&mut rig, EventKind::MsaaFocus, client(3)).nothing();
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)", &reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), [READ]);
    assert_eq!(reads_object(&mut rig, 20, client(3)), COMMITTED);
    assert_eq!(rig.decided(), ["skipped"]);
    let item = "object Some(Identity(Object { ids: MsaaIds { window: WindowHandle(9), object: -4, child: 3 }, held_child: Some(3) }))";
    assert_eq!(last_focus(&rig), item);
}

/// The sequence "Core busy, then MSAA focus F, then UI Automation focus U":
/// U is queued as it arrives and F waits for the pump, whose drain runs
/// before the queue (`core.py` 1025 to 1027), so F joins after U: U, then
/// F.
#[test]
fn an_msaa_focus_waiting_for_the_pump_joins_after_a_ui_automation_focus_told_later() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    told(&mut rig, EventKind::MsaaFocus, client(0)).nothing();
    let rail = Ok(Some(fixtures::window_of_class(9, "RAIL_WINDOW")));
    super::msaa::uia_tell(&mut rig, 7, rail, None).nothing();
    // The drain reads F's window before U's job asks its read.
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)", &reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), [READ]);
    assert_eq!(
        reads_object(&mut rig, 20, client(0)),
        ["ask Listener Read Ancestors"]
    );
    // F joined last, so it is the last queued focus.
    assert!(last_focus(&rig).starts_with("object "));
    assert_eq!(
        super::hears(&mut rig, 7, 9, &[], WalkEnd::Top),
        ["ask 40 Read"]
    );
    // U is committed; then F's job, its line read before that commit,
    // reads it again.
    let then = [COMMITTED.as_slice(), &[READ]].concat();
    assert_eq!(super::finds(&mut rig, 7, 9), then);
    let again = [COMMITTED.as_slice(), &["cancel 40 Withdrawn"]].concat();
    assert_eq!(reads_node(&mut rig, 20, client(0)), again);
    assert_eq!(rig.decided(), ["not focused Walk"]);
}

/// The worked example "The whole pump delayed": a UI Automation event's
/// job waits for the pump as an MSAA event does, so the pump runs the
/// first, then the second it drained, then the focus that asked at once.
#[test]
fn the_whole_pump_is_delayed_not_only_the_drain() {
    let mut rig = Rig::listening_with(&[APP]);
    let told_of = |rig: &Rig| rig.reducer.core().features.probe.told().len();
    rig.tell(EventKind::NameChange, 1).nothing();
    rig.pass(Duration::from_millis(5)).nothing();
    told(&mut rig, EventKind::NameChange, client(0)).nothing();
    rig.pass(Duration::from_millis(4)).nothing();
    // Nothing has run before the pump's delay.
    assert_eq!(told_of(&rig), 0);
    assert_eq!(rig.pass(Duration::from_millis(1)), [reads(&[9])]);
    accepts(&mut rig, &[9]).nothing();
    let kinds: Vec<String> = rig.read(|core| {
        let told = core.features.probe.told().iter();
        told.map(|happened| format!("{happened:?}")).collect()
    });
    let element = format!(
        "Happened {{ kind: NameChange, to: Some(\"Id {{ keeper: Root, number: 1 }} of {:?}\") }}",
        rig.generation(crate::Peer::Listener)
    );
    assert_eq!(
        kinds,
        [
            element,
            "Happened { kind: NameChange, to: None }".to_owned()
        ]
    );
    rig.pass(Duration::from_millis(2)).nothing();
    let rail = Ok(Some(fixtures::window_of_class(9, "RAIL_WINDOW")));
    assert_eq!(
        super::msaa::uia_tell(&mut rig, 7, rail, None),
        ["ask Listener Read Ancestors"]
    );
}

/// The worked example "A deferral counted in a nested drain": a foreground
/// whose window is not yet in front holds the drain back, and each drain
/// counts against one count, a job's as the pump's
/// (`internalWinEventHandler.py` 233 to 263; `IAccessibleHandler/__init__.py`
/// 1020 to 1021): the job's drain counts one, the next pump the second, and
/// the third drains.
#[test]
fn a_deferral_is_counted_alike_by_a_jobs_drain_and_the_pumps() {
    let mut rig = Rig::listening_with(&[APP]);
    let drains = Job::new("drains", |mut cx: Cx| async move {
        drop(cx.ask(&super::at(APP, 1), super::plan().0).await);
        cx.drain(Drain::Only).await;
        cx.say("drained");
        Ok(())
    });
    assert_eq!(rig.step(Input::Probe(drains)), ["ask 40 Activate"]);
    told(&mut rig, EventKind::Foreground, FRONT).nothing();
    assert_eq!(rig.answer(APP, activated()), ["work ForegroundWindow"]);
    assert_eq!(front_is(&mut rig, 5), ["say drained"]);
    assert_eq!(rig.pass(PUMP_MAX_DELAY), ["work ForegroundWindow"]);
    front_is(&mut rig, 5).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), ["work ForegroundWindow"]);
    assert_eq!(front_is(&mut rig, 5), [reads(&[TOP])]);
    assert_eq!(accepts(&mut rig, &[TOP]), [READ]);
    assert_eq!(reads_object(&mut rig, 30, FRONT), COMMITTED);
    // Its generic copy, older than its focus copy, is skipped.
    assert_eq!(rig.decided(), ["skipped"]);
}

/// Section 6.8: an MSAA focus, then another top-level window's foreground,
/// in one batch: the foreground is tried first and taken, and the focus,
/// now in a window behind, is skipped.
#[test]
fn a_focus_then_another_windows_foreground_takes_only_the_window() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    told(&mut rig, EventKind::MsaaFocus, client(0)).nothing();
    let other = ids(12, 0, 0);
    let tell = Tell {
        object: Told::Msaa(other),
        window: Ok(Some(window(12, 12, 12))),
        ..fixtures::tell(EventKind::Foreground, 2)
    };
    rig.heard(tell).nothing();
    let did = rig.answer(APP, activated());
    assert_eq!(did, ["say Ok(None)", "work ForegroundWindow"]);
    assert_eq!(front_is(&mut rig, 12), [reads(&[9, 12])]);
    let facts = vec![window(9, TOP, 12), window(12, 12, 12)];
    assert_eq!(rig.accepts(facts), [READ]);
    assert_eq!(reads_object(&mut rig, 30, other), COMMITTED);
    // The focus, now in a window behind, is refused by acceptance, and the
    // foreground's older copy skipped.
    let refused = "refused Acceptance(Unrelated)";
    assert_eq!(rig.decided(), [refused, "skipped"]);
}

/// Section 6.8: two MSAA focuses, the newer a repeat of the last queued
/// focus: the run ends at the repeat with nothing queued, and the older is
/// skipped.
#[test]
fn a_repeat_of_the_last_queued_focus_ends_its_run_with_nothing_queued() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(
        told(&mut rig, EventKind::MsaaFocus, client(0)),
        [reads(&[9])]
    );
    assert_eq!(accepts(&mut rig, &[9]), [READ]);
    assert_eq!(reads_object(&mut rig, 20, client(0)), COMMITTED);
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    told(&mut rig, EventKind::MsaaFocus, client(1)).nothing();
    told(&mut rig, EventKind::MsaaFocus, client(0)).nothing();
    let did = rig.answer(APP, activated());
    assert_eq!(did, ["say Ok(None)", &reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), [READ]);
    reads_object(&mut rig, 21, client(0)).nothing();
    assert_eq!(rig.decided(), ["repeat", "skipped"]);
}

/// Section 6.8: a newer foreground of a window not in front, though
/// accepted as one under the window in front, is refused, and the older
/// focus taken, after the foreground's two deferrals
/// (`processForegroundWinEvent`, `IAccessibleHandler/__init__.py` 832 to
/// 840).
#[test]
fn a_foreground_not_in_front_is_refused_and_the_older_focus_taken() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    told(&mut rig, EventKind::MsaaFocus, client(0)).nothing();
    told(&mut rig, EventKind::Foreground, ids(9, 0, 0)).nothing();
    let did = rig.answer(APP, activated());
    assert_eq!(did, ["say Ok(None)", "work ForegroundWindow"]);
    front_is(&mut rig, TOP).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), ["work ForegroundWindow"]);
    front_is(&mut rig, TOP).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), ["work ForegroundWindow"]);
    assert_eq!(front_is(&mut rig, TOP), [reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), [READ]);
    assert_eq!(reads_object(&mut rig, 20, client(0)), COMMITTED);
    let refused = "refused NotInFront";
    assert_eq!(rig.decided(), [refused, refused]);
}

/// Section 6.8 and D1's change (Dickson, 2026-12-09): the newer focus,
/// refused at its object's read, leaves the older to be tried, and taken.
#[test]
fn a_newer_focus_refused_at_its_read_leaves_the_older_taken() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    told(&mut rig, EventKind::MsaaFocus, client(0)).nothing();
    told(&mut rig, EventKind::MsaaFocus, client(3)).nothing();
    let did = rig.answer(APP, activated());
    assert_eq!(did, ["say Ok(None)", &reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), [READ]);
    let unfocused = vec![
        Done::Read(object(21, client(3), false)),
        super::walk(Vec::new(), WalkEnd::Top),
    ];
    assert_eq!(answers(&mut rig, unfocused), [READ]);
    assert_eq!(reads_object(&mut rig, 20, client(0)), COMMITTED);
    assert_eq!(rig.decided(), ["refused NotFocused"]);
}

/// Section 6.8: a UI Automation focus is queued as it arrives, never among
/// the unsorted events, so no drain reads its window.
#[test]
fn a_ui_automation_focus_is_never_among_the_unsorted_events() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    let rail = Ok(Some(fixtures::window_of_class(9, "RAIL_WINDOW")));
    super::msaa::uia_tell(&mut rig, 7, rail, None).nothing();
    let did = rig.answer(APP, activated());
    assert_eq!(did, ["say Ok(None)", "ask Listener Read Ancestors"]);
}

/// Section 6.8: a desktop switch between two MSAA focuses closes the run of
/// the first, which is tried; the switch joins at the front; and the second
/// is judged by facts read after the first's calls.
#[test]
fn a_desktop_switch_between_two_focuses_leaves_all_three_handled() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    told(&mut rig, EventKind::MsaaFocus, client(0)).nothing();
    rig.heard(switch()).nothing();
    told(&mut rig, EventKind::MsaaFocus, client(3)).nothing();
    let did = rig.answer(APP, activated());
    assert_eq!(did, ["say Ok(None)", &reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), [READ]);
    assert_eq!(reads_object(&mut rig, 20, client(0)), [reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), [READ]);
    // The switch ran at the front, then F's job commits, and F2's job,
    // its line read before that commit, reads it again.
    let then = [SWITCHED.as_slice(), &COMMITTED, &[READ]].concat();
    assert_eq!(reads_object(&mut rig, 21, client(3)), then);
    let again = [COMMITTED.as_slice(), &["cancel 40 Withdrawn"]].concat();
    assert_eq!(reads_node(&mut rig, 21, client(3)), again);
    assert_eq!(rig.decided(), ["not focused Walk"]);
}

/// A failed read of the window in front, which `GetForegroundWindow`
/// never gives, is a defect, and ends the deferral: the drain takes its
/// events at once.
#[test]
fn a_failed_read_of_the_window_in_front_is_a_defect_and_ends_the_deferral() {
    let mut rig = Rig::listening_with(&[APP]);
    told(&mut rig, EventKind::Foreground, FRONT).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), ["work ForegroundWindow"]);
    let work = rig.work.expect("a work was begun");
    rig.defects.push(Defect::ForegroundFailed);
    let did = rig.step(Input::Worked(work, Some(crate::WorkDone::Failed)));
    assert_eq!(did, [reads(&[TOP])]);
    assert_eq!(accepts(&mut rig, &[TOP]), [READ]);
    assert_eq!(reads_object(&mut rig, 30, FRONT), COMMITTED);
    assert_eq!(rig.decided(), ["skipped"]);
}

/// The drain's failures, each a fate logged on the event's trace
/// (`docs/design/jobs-and-pump.md`, "The drain's failures"): a window gone
/// by its read drops its event.
#[test]
fn an_event_whose_window_is_gone_is_dropped() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(
        told(&mut rig, EventKind::MsaaFocus, client(0)),
        [reads(&[9])]
    );
    let work = rig.work.expect("a work was begun");
    let gone = crate::WorkDone::Acceptance(vec![(WindowHandle(9), crate::WindowRead::Gone)]);
    rig.step(Input::Worked(work, Some(gone))).nothing();
    assert_eq!(rig.decided(), ["dropped WindowGone"]);
}

/// Work the shell did not start by its time drops every event it was to
/// read for, each logged.
#[test]
fn window_facts_never_read_drop_every_event_of_the_drain() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    told(&mut rig, EventKind::NameChange, client(1)).nothing();
    told(&mut rig, EventKind::MsaaFocus, client(0)).nothing();
    let did = rig.answer(APP, activated());
    assert_eq!(did, ["say Ok(None)", &reads(&[9])]);
    let work = rig.work.expect("a work was begun");
    rig.step(Input::Worked(work, None)).nothing();
    assert_eq!(rig.decided(), ["dropped Unread", "dropped Unread"]);
}

/// A menu end held for the drain's end is dropped and logged with the
/// events after a run when their windows' second read fails.
#[test]
fn a_held_menu_end_is_logged_when_the_read_after_a_run_fails() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    told(&mut rig, EventKind::MenuEnd, client(1)).nothing();
    told(&mut rig, EventKind::MsaaFocus, client(0)).nothing();
    told(&mut rig, EventKind::NameChange, client(2)).nothing();
    told(&mut rig, EventKind::ValueChange, client(3)).nothing();
    let did = rig.answer(APP, activated());
    assert_eq!(did, ["say Ok(None)", &reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), [READ]);
    // The focus's run is tried, then the name change queued, and the
    // value change's window is read again.
    assert_eq!(reads_object(&mut rig, 20, client(0)), [reads(&[9])]);
    let work = rig.work.expect("a work was begun");
    assert_eq!(rig.step(Input::Worked(work, None)), COMMITTED);
    // The value change and the menu end held for the end.
    assert_eq!(rig.decided(), ["dropped Unread", "dropped Unread"]);
}

/// The drain judges a window's API by its own read of the window, not by
/// the facts the listener delivered with the tell: a tell whose facts
/// name a UI Automation class, in a window the drain reads as an edit, is
/// read through MSAA.
#[test]
fn the_drain_judges_a_window_by_its_own_read_not_the_tells() {
    let mut rig = Rig::listening_with(&[APP]);
    let mut facts = under_top(9);
    facts.window.class = verbatim_model::peer::window::Class::of("RAIL_WINDOW");
    let tell = Tell {
        object: Told::Msaa(client(0)),
        window: Ok(Some(facts)),
        ..fixtures::tell(EventKind::MsaaFocus, 1)
    };
    assert_eq!(rig.heard(tell), [reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), [READ]);
    assert_eq!(reads_object(&mut rig, 20, client(0)), COMMITTED);
}

/// A candidate whose ask fails is that candidate's false, and the older is
/// tried.
#[test]
fn a_candidate_whose_ask_fails_leaves_the_older_tried() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    told(&mut rig, EventKind::MsaaFocus, client(0)).nothing();
    told(&mut rig, EventKind::MsaaFocus, client(3)).nothing();
    let did = rig.answer(APP, activated());
    assert_eq!(did, ["say Ok(None)", &reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), [READ]);
    rig.read = None;
    let failed = verbatim_model::peer::Outcome::NotThere;
    assert_eq!(rig.answer(APP, failed), [READ]);
    assert_eq!(reads_object(&mut rig, 20, client(0)), COMMITTED);
    assert_eq!(rig.decided(), ["refused Unread(Unanswered(NotThere))"]);
}

/// A candidate's ask that the application did not answer by the drain's
/// due leaves the older ones refused unasked.
#[test]
fn a_candidate_unanswered_past_the_due_leaves_the_older_refused() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    told(&mut rig, EventKind::MsaaFocus, client(0)).nothing();
    told(&mut rig, EventKind::MsaaFocus, client(3)).nothing();
    let did = rig.answer(APP, activated());
    assert_eq!(did, ["say Ok(None)", &reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), [READ]);
    // Core withdraws the ask at its deadline, which is the drain's due.
    let passed = rig.pass(verbatim_model::HANDLING_DEADLINE);
    assert_eq!(passed, ["cancel 40 Withdrawn"]);
    let decided = ["refused Unread(Unanswered(NotResponding))", "refused Due"];
    assert_eq!(rig.decided(), decided);
}

/// D2 (Dickson, 2026-12-09): a foreground of an unrelated window empties
/// the last queued focus as it arrives, so the focus that returns to the
/// same object within one batch, as an Alt+Tab away and back, is no repeat
/// and is taken.
#[test]
fn an_unrelated_foreground_lets_a_return_to_the_last_focus_be_taken() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(
        told(&mut rig, EventKind::MsaaFocus, client(0)),
        [reads(&[9])]
    );
    assert_eq!(accepts(&mut rig, &[9]), [READ]);
    assert_eq!(reads_object(&mut rig, 20, client(0)), COMMITTED);
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    let away = Tell {
        object: Told::Msaa(ids(12, 0, 0)),
        window: Ok(Some(window(12, 12, TOP))),
        ..fixtures::tell(EventKind::Foreground, 2)
    };
    rig.heard(away).nothing();
    told(&mut rig, EventKind::MsaaFocus, client(0)).nothing();
    let did = rig.answer(APP, activated());
    assert_eq!(did, ["say Ok(None)", "work ForegroundWindow"]);
    front_is(&mut rig, TOP).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), ["work ForegroundWindow"]);
    front_is(&mut rig, TOP).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), ["work ForegroundWindow"]);
    assert_eq!(front_is(&mut rig, TOP), [reads(&[9, 12])]);
    let facts = vec![under_top(9), window(12, 12, TOP)];
    assert_eq!(rig.accepts(facts), [READ]);
    let again = ["ask 40 Follow", "stop all speech", "cancel 40 Withdrawn"];
    assert_eq!(reads_object(&mut rig, 21, client(0)), again);
    // The foreground's two copies were refused: its window was not the one
    // in front.
    let refused = "refused Acceptance(Unrelated)";
    assert_eq!(rig.decided(), [refused, refused]);
}

/// D2's other side: a foreground of the last queued focus's own top-level
/// window keeps it, so the same focus after it is a repeat.
#[test]
fn a_foreground_of_the_focuss_own_window_keeps_it_a_repeat() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(
        told(&mut rig, EventKind::MsaaFocus, client(0)),
        [reads(&[9])]
    );
    assert_eq!(accepts(&mut rig, &[9]), [READ]);
    assert_eq!(reads_object(&mut rig, 20, client(0)), COMMITTED);
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    let tell = Tell {
        window: Ok(Some(window(TOP, TOP, TOP))),
        ..fixtures::tell(EventKind::Foreground, 2)
    };
    rig.heard(Tell {
        object: Told::Msaa(FRONT),
        ..tell
    })
    .nothing();
    told(&mut rig, EventKind::MsaaFocus, client(0)).nothing();
    let did = rig.answer(APP, activated());
    assert_eq!(did, ["say Ok(None)", "work ForegroundWindow"]);
    assert_eq!(front_is(&mut rig, TOP), [reads(&[TOP, 9])]);
    let facts = vec![under_top(9), window(TOP, TOP, TOP)];
    assert_eq!(rig.accepts(facts), [READ]);
    reads_object(&mut rig, 21, client(0)).nothing();
    assert_eq!(rig.decided(), ["repeat", "skipped", "skipped"]);
}

/// A drained MSAA focus whose walk read no line commits it with no
/// ancestors (`docs/design/live-focus.md`, section 6.4, step 1).
#[test]
fn a_drained_focus_whose_walk_read_no_line_commits_it_alone() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(
        told(&mut rig, EventKind::MsaaFocus, client(0)),
        [reads(&[9])]
    );
    assert_eq!(accepts(&mut rig, &[9]), [READ]);
    let missing = verbatim_model::peer::batch::Missing::Object;
    let steps = vec![
        StepOutcome::Done(Done::Read(object(20, client(0), true))),
        StepOutcome::NotThere(missing),
    ];
    assert_eq!(rig.answer(APP, super::answered(steps)), COMMITTED);
    assert_eq!(super::focus::held(&mut rig).line.len(), 1);
}

/// A desktop switch drained in a job's flush joins at the front and runs
/// first in that flush, ahead of the entries that waited for it, as NVDA
/// handles it inside the drain, before the queue (`docs/design/jobs-and-pump.md`,
/// "The desktop switch").
#[test]
fn a_switch_drained_in_a_flush_runs_ahead_of_what_waited() {
    let mut rig = Rig::listening_with(&[APP]);
    let command = Job::new("command", |mut cx: Cx| async move {
        drop(cx.ask(&super::at(APP, 1), super::plan().0).await);
        cx.drain(Drain::Flush(Pressed::fixture().may_flush())).await;
        cx.say("command");
        Ok(())
    });
    assert_eq!(super::unheld(&mut rig, command), ["ask 40 Activate"]);
    super::unheld(&mut rig, says("later")).nothing();
    rig.heard(switch()).nothing();
    assert_eq!(rig.answer(APP, activated()), [reads(&[9])]);
    let then = [SWITCHED.as_slice(), &["say later", "say command"]].concat();
    assert_eq!(accepts(&mut rig, &[9]), then);
}

/// A desktop switch drained by a job's nested drain joins at the front and
/// runs next, as the job ends, inside its round, where an event that joined
/// at the back after the round began waits for the next pump
/// (`docs/design/jobs-and-pump.md`, "The desktop switch").
#[test]
fn a_switch_drained_in_a_nested_drain_runs_next_and_begins_no_round() {
    let mut rig = Rig::listening_with(&[APP]);
    let drains = Job::new("drains", |mut cx: Cx| async move {
        drop(cx.ask(&super::at(APP, 1), super::plan().0).await);
        cx.drain(Drain::Only).await;
        cx.say("drained");
        Ok(())
    });
    assert_eq!(rig.step(Input::Probe(drains)), ["ask 40 Activate"]);
    rig.tell(EventKind::Show, 3).nothing();
    rig.heard(switch()).nothing();
    assert_eq!(rig.answer(APP, activated()), [reads(&[9])]);
    let then = [["say drained"].as_slice(), &SWITCHED].concat();
    assert_eq!(accepts(&mut rig, &[9]), then);
    let told = |rig: &Rig| rig.reducer.core().features.probe.told().len();
    assert_eq!(told(&rig), 0);
    rig.pass(PUMP_MAX_DELAY).nothing();
    assert_eq!(told(&rig), 1);
}

/// A drain with nothing unsorted and no deferral makes no work: a job's
/// flush asks nothing, queues nothing and logs nothing that the same job
/// without it would not (`docs/design/live-focus.md`, step 3's tests).
#[test]
fn an_idle_drain_makes_no_work() {
    let run = |drains: bool| {
        let mut rig = Rig::listening_with(&[APP]);
        let command = Job::new("command", move |mut cx: Cx| async move {
            drop(cx.ask(&super::at(APP, 1), super::plan().0).await);
            if drains {
                cx.drain(Drain::Flush(Pressed::fixture().may_flush())).await;
            }
            cx.say("command");
            Ok(())
        });
        assert_eq!(rig.step(Input::Probe(command)), ["ask 40 Activate"]);
        assert_eq!(rig.answer(APP, activated()), ["say command"]);
        let due = rig.reducer.next_due();
        (format!("{due:?}"), rig.decided(), rig.idle())
    };
    assert_eq!(run(true), run(false));
}

/// D2 with the drain's ask out: a foreground of an unrelated window that
/// arrives while the newer candidate is read empties the last queued focus,
/// and the older candidate, the same object as the last focus, is judged
/// against the record as it stands then, so it is no repeat and is taken.
#[test]
fn a_candidate_is_judged_against_the_last_focus_as_it_stands_at_its_turn() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(
        told(&mut rig, EventKind::MsaaFocus, client(0)),
        [reads(&[9])]
    );
    assert_eq!(accepts(&mut rig, &[9]), [READ]);
    assert_eq!(reads_object(&mut rig, 20, client(0)), COMMITTED);
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    told(&mut rig, EventKind::MsaaFocus, client(0)).nothing();
    told(&mut rig, EventKind::MsaaFocus, client(3)).nothing();
    let did = rig.answer(APP, activated());
    assert_eq!(did, ["say Ok(None)", &reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), [READ]);
    let away = Tell {
        object: Told::Msaa(ids(12, 0, 0)),
        window: Ok(Some(window(12, 12, TOP))),
        ..fixtures::tell(EventKind::Foreground, 2)
    };
    rig.heard(away).nothing();
    let unfocused = vec![
        Done::Read(object(21, client(3), false)),
        super::walk(Vec::new(), WalkEnd::Top),
    ];
    assert_eq!(answers(&mut rig, unfocused), [READ]);
    // The commit, and the foreground's own drain, which reads the window in
    // front first.
    let again = [
        "ask 40 Follow",
        "stop all speech",
        "work ForegroundWindow",
        "cancel 40 Withdrawn",
    ];
    assert_eq!(reads_object(&mut rig, 20, client(0)), again);
    assert_eq!(rig.decided(), ["refused NotFocused"]);
}

/// With no window in front, a foreground's window is not in front, so the
/// drain defers it, as NVDA defers while `getForegroundWindow` gives 0
/// (`internalWinEventHandler.py` 234 to 240); the listener's hold tested
/// this case before Core's deferral replaced it.
#[test]
fn a_foreground_is_deferred_while_no_window_is_in_front() {
    let mut rig = Rig::listening_with(&[APP]);
    let nothing = |rig: &mut Rig| {
        let work = rig.work.expect("a work was begun");
        let done = crate::WorkDone::Foreground(None);
        rig.step(Input::Worked(work, Some(done)))
    };
    told(&mut rig, EventKind::Foreground, FRONT).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), ["work ForegroundWindow"]);
    nothing(&mut rig).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), ["work ForegroundWindow"]);
    nothing(&mut rig).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), ["work ForegroundWindow"]);
    assert_eq!(nothing(&mut rig), [reads(&[TOP])]);
    assert_eq!(accepts(&mut rig, &[TOP]), [READ]);
    assert_eq!(reads_object(&mut rig, 30, FRONT), COMMITTED);
    assert_eq!(rig.decided(), ["skipped"]);
}

/// `OBJID_CARET`.
const CARET: i32 = -8;

/// The focus committed from the application's client object, by an MSAA
/// focus drained.
fn msaa_focus_committed(rig: &mut Rig) {
    assert_eq!(told(rig, EventKind::MsaaFocus, client(0)), [reads(&[9])]);
    assert_eq!(accepts(rig, &[9]), [READ]);
    assert_eq!(reads_object(rig, 20, client(0)), COMMITTED);
}

/// The MSAA caret's location change, drained: what Core did at the drain.
fn caret_drained(rig: &mut Rig) -> Did {
    told(rig, EventKind::SystemCaret, ids(9, CARET, 0)).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), [reads(&[9])]);
    accepts(rig, &[9])
}

/// An MSAA caret's location change goes to the last queued focus, as
/// NVDA's `processGenericWinEvent` queues `caret` on it: it runs on the
/// focus committed at its turn.
#[test]
fn an_msaa_caret_event_goes_to_the_focus() {
    let mut rig = Rig::listening_with(&[APP]);
    msaa_focus_committed(&mut rig);
    caret_drained(&mut rig).nothing();
    assert_eq!(super::pump::watched(&mut rig), [EventKind::SystemCaret]);
}

/// With no last queued focus, an MSAA caret event has nowhere to go.
#[test]
fn an_msaa_caret_event_with_no_queued_focus_is_refused() {
    let mut rig = Rig::listening_with(&[APP]);
    caret_drained(&mut rig).nothing();
    assert_eq!(rig.decided(), ["refused NoQueuedFocus"]);
}

/// A UI Automation Word document, queued as the focus, ignores MSAA caret
/// events, as NVDA's #12855 does for an input method's.
#[test]
fn a_word_document_focus_ignores_msaa_caret_events() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.change(|core| {
        let word = CaretTarget::of_element(&caret_read(
            true,
            Some(Role::Document),
            [Some("_WwG"), None, None],
        ));
        let after = core.focus.this_commit();
        core.queue.last_focus_mut().queue(
            QueuedFocus::Object {
                identity: None,
                root: RootWindow::Unknown,
                role: Some(Role::Document),
                caret: word,
            },
            after,
        );
    })
    .nothing();
    caret_drained(&mut rig).nothing();
    assert_eq!(rig.decided(), ["refused WordDocument"]);
}

/// NVDA's choice of a Word document: the text pattern, the document role,
/// and Word's class on the element or its window or Word's automation id.
#[test]
fn a_word_document_is_chosen_as_nvda_chooses_it() {
    let doc = Some(Role::Document);
    let ignores = CaretTarget::IgnoresWordDocument;
    let word = Some("_WwG");
    let content = Some("UIA_AutomationId_Word_Content_1");
    let of = |text, role, names| CaretTarget::of_element(&caret_read(text, role, names));
    assert_eq!(of(true, doc, [word, None, None]), ignores);
    assert_eq!(of(true, doc, [None, word, None]), ignores);
    assert_eq!(of(true, doc, [None, None, content]), ignores);
    for (text, role, names) in [
        (false, doc, [word, None, None]),
        (true, Some(Role::EditableText), [word, None, None]),
        (true, doc, [Some("Edit"), Some("Edit"), Some("Word")]),
    ] {
        assert_eq!(of(text, role, names), CaretTarget::Takes);
    }
}

/// What a caret target is judged from: the text pattern, the role, and the
/// class name, the window's class and the automation id.
fn caret_read(text: bool, role: Option<Role>, names: [Option<&str>; 3]) -> CaretRead {
    let [class_name, window_class, automation_id] = names.map(|name| Ok(name.map(str::to_owned)));
    CaretRead::new(CaretReadFields {
        role: Ok(role),
        class_name,
        automation_id,
        text_pattern: Ok(Some(text)),
        window_class,
    })
}

/// A generic MSAA event in a window neither its class nor a verdict
/// standing decides has the window's provider probed, as the focus's
/// candidate does.
#[test]
fn a_generic_event_in_an_undecided_window_probes_it() {
    let mut rig = Rig::listening_with(&[APP]);
    let tell = Tell {
        object: Told::Msaa(client(0)),
        window: Ok(Some(under_top(9))),
        ..fixtures::tell(EventKind::NameChange, 1)
    };
    rig.heard(tell).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), [reads(&[9])]);
    let mut unknown = under_top(9);
    unknown.window.class = verbatim_model::peer::window::Class::of("Unknown");
    unknown.root.class = verbatim_model::peer::window::Class::of("Unknown");
    assert_eq!(rig.accepts([unknown]), ["ask 40 Read"]);
}

/// A caret's show goes to the focus as a caret event, as NVDA queues it as
/// `caret`, so the caret wait's pending test counts it as one.
#[test]
fn an_msaa_caret_show_goes_to_the_focus_as_a_caret_event() {
    let mut rig = Rig::listening_with(&[APP]);
    msaa_focus_committed(&mut rig);
    told(&mut rig, EventKind::Show, ids(9, CARET, 0)).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), [reads(&[9])]);
    accepts(&mut rig, &[9]).nothing();
    assert_eq!(super::pump::watched(&mut rig), [EventKind::SystemCaret]);
}
