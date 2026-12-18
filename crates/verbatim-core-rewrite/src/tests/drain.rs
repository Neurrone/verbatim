//! NVDA's pump as Core's: when a pump runs, and the drain of the MSAA
//! events it sorts (`docs/design/jobs-and-pump.md`, "Tests", and
//! `docs/design/live-focus.md`, section 6.8). Each test asserts the commits
//! and each event's fate as logged on its own trace, never speech, but in
//! `foregrounds`, whose rule is what is said.

mod carets;
mod foregrounds;
mod refusals;

use std::time::Duration;

use verbatim_model::WindowHandle;
use verbatim_model::objects::WindowRelation;
use verbatim_model::objects::{MsaaIds, objid};
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::batch::{Done, StepOutcome};
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{ListenerTell, WinEvent, fixtures};

use super::APP;
use super::inputs::{activated, ask, says};
use super::msaa::{
    answers, candidate, client, committed, object, object_committed, object_replacing,
};
use super::rig::{Did, Rig};
use crate::commands::Pressed;
use crate::machinery::pump::PUMP_MAX_DELAY;
use crate::probe::Job;
use crate::{Cx, Drain, Input};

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
        WindowRelation::Equal
    } else if root == front {
        WindowRelation::Under
    } else {
        WindowRelation::Outside
    };
    if let Some(in_front) = facts.foreground.as_mut() {
        in_front.window = WindowHandle::try_from(front).expect("a window");
        in_front.window_is = relation;
        in_front.root_owner_is = if root == front {
            WindowRelation::Equal
        } else {
            WindowRelation::Outside
        };
        in_front.same_root_owner = root == front;
    }
    if let Some(active) = facts.active.as_mut() {
        active.window = WindowHandle::try_from(front).expect("a window");
        active.window_is = relation;
    }
    facts
}

/// The ids of window `window`'s object `object`, child `child`.
pub(super) fn ids(window: u64, object: i32, child: i32) -> MsaaIds {
    MsaaIds {
        window: WindowHandle::try_from(window).expect("a window"),
        object,
        child,
    }
}

/// The top-level window's client object, as the hook tells its foreground.
const FRONT: MsaaIds = MsaaIds {
    window: WindowHandle::of::<TOP>(),
    object: objid::CLIENT,
    child: 0,
};

/// The listener's tell of the MSAA event of `kind` on `ids`.
pub(super) fn win(kind: EventKind, ids: MsaaIds) -> ListenerTell {
    let event = fixtures::win_event(kind).expect("a hook hears it");
    ListenerTell::WinEvent(fixtures::win(event, ids))
}

/// The focus committed from the application's client object, by an MSAA
/// focus drained.
pub(super) fn msaa_focus_committed(rig: &mut Rig) {
    assert_eq!(told(rig, EventKind::MsaaFocus, client(0)), [reads(&[9])]);
    assert_eq!(accepts(rig, &[9]), [CANDIDATE]);
    assert_eq!(reads_object(rig, 20, client(0)), object_committed("c20"));
}

/// The listener tells an MSAA event of `kind` on `ids`: what Core did.
#[track_caller]
fn told(rig: &mut Rig, kind: EventKind, ids: MsaaIds) -> Did {
    rig.heard(win(kind, ids))
}

/// The acceptance work asked for the windows `windows`.
pub(super) fn reads(windows: &[u64]) -> String {
    let windows: Vec<WindowHandle> = windows
        .iter()
        .copied()
        .map(|window| WindowHandle::try_from(window).expect("a window"))
        .collect();
    format!("work Acceptance({windows:?})")
}

/// The shell answers the acceptance work of `windows`, each under [`TOP`]:
/// what Core did.
#[track_caller]
pub(super) fn accepts(rig: &mut Rig, windows: &[u64]) -> Did {
    rig.accepts(windows.iter().map(|window| under_top(*window)))
}

/// The application answers the candidate's read of the object of `ids`,
/// which is what was asked, focused, as node `number`, with no walk: what
/// Core did.
#[track_caller]
fn candidate_of(rig: &mut Rig, number: u64, ids: MsaaIds) -> Did {
    let asked = rig.read.take().expect("a read was asked");
    assert!(asked.contains(&format!("{ids:?}")), "{asked}");
    assert!(!asked.contains("Ancestors"), "{asked}");
    answers(rig, vec![Done::Read(candidate(number, ids, true))])
}

/// The application answers the candidate's read of the object of `ids`,
/// focused, as node `number`, whose job then reads that node and its ancestry
/// at its turn, answered with no ancestors walked: what Core did then.
#[track_caller]
fn reads_object(rig: &mut Rig, number: u64, ids: MsaaIds) -> Did {
    assert_eq!(candidate_of(rig, number, ids), [READ]);
    reads_node(rig, number, ids)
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
        crate::tests::inputs::no_text_of(object(number, ids, true)),
        super::inputs::walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted),
    ];
    answers(rig, read)
}

/// The listener's tell of a switch to the input desktop.
pub(super) fn switch() -> ListenerTell {
    let away = WinEvent::DesktopSwitch {
        input_desktop_open: false,
    };
    ListenerTell::WinEvent(fixtures::win(away, ids(9, objid::CLIENT, 0)))
}

/// What the switch's job does: the switch away from the user's desktop
/// cuts speech and says so.
pub(super) const SWITCHED: [&str; 2] = ["stop all speech", "say SecureDesktop"];

/// A job that holds the front until the application answers it.
fn holding() -> Job {
    Job::new("holding", |cx| ask(cx, APP, 1))
}

/// The read of a drawn focus's node and its ancestry at its job's turn, asked
/// of the application.
const READ: &str = super::msaa::MSAA_READ;

/// A candidate's read of its object alone, with no walk, asked of the
/// application.
const CANDIDATE: &str = "ask 40 Read";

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
    let done = crate::WorkDone::Foreground(Some(WindowHandle::try_from(window).expect("a window")));
    rig.step(Input::worked(work, Some(done)))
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
    assert_eq!(accepts(&mut rig, &[TOP, 9]), [CANDIDATE]);
    assert_eq!(
        reads_object(&mut rig, 20, client(0)),
        object_committed("c20")
    );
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
    assert_eq!(accepts(&mut rig, &[TOP, 9]), [CANDIDATE]);
    assert_eq!(
        reads_object(&mut rig, 20, client(0)),
        object_committed("c20")
    );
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
    rig.starts();
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)", &reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), [CANDIDATE]);
    assert_eq!(
        reads_object(&mut rig, 20, client(3)),
        object_committed("c20")
    );
    assert_eq!(
        rig.starts(),
        ["pump, no event, nowhere", "focus, focus, window 9 of 40"]
    );
    assert_eq!(rig.decided(), ["skipped"]);
    let item = "object Some(Identity(Object { ids: EventIds { window: Some(WindowHandle(9)), object: -4, child: 3 }, held_child: Some(3) }))";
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
    let rail = fixtures::window_of_class(9, "RAIL_WINDOW");
    super::msaa::uia_tell(&mut rig, 7, rail, None).nothing();
    // The drain reads F's window before U's job asks its read.
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)", &reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), [CANDIDATE]);
    assert_eq!(
        candidate_of(&mut rig, 20, client(0)),
        ["ask Listener Read Ancestors"]
    );
    // F joined last, so it is the last queued focus.
    assert!(last_focus(&rig).starts_with("object "));
    assert_eq!(
        super::inputs::hears(&mut rig, 7, 9, &[], ReaderCrossingWalkEnd::Exhausted),
        ["ask 40 Read"]
    );
    // U is committed; then F's job reads its ancestry at its turn, after that
    // commit, so nothing it read is stale.
    let then = [&committed("c7")[..], &[READ.to_owned()]].concat();
    assert_eq!(super::inputs::finds(&mut rig, 7, 9), then);
    let again = object_replacing("c20");
    assert_eq!(reads_node(&mut rig, 20, client(0)), again);
    assert_eq!(rig.decided(), [""; 0]);
}

/// The worked example "The whole pump delayed": a UI Automation event's
/// job waits for the pump as an MSAA event does, so the pump runs the
/// first, then the second it drained, then the focus that asked at once.
#[test]
fn the_whole_pump_is_delayed_not_only_the_drain() {
    let mut rig = Rig::listening_with(&[APP]);
    let told_of = |rig: &Rig| rig.reducer.core().features.probe.told().len();
    rig.tell(EventKind::UiaElementSelected, 1).nothing();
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
        "Happened {{ kind: UiaElementSelected, to: Some(\"Id {{ keeper: Root, number: 1 }} of {:?}\") }}",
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
    let rail = fixtures::window_of_class(9, "RAIL_WINDOW");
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
        drop(
            cx.ask(&super::effects::at(APP, 1), super::effects::plan().0)
                .await,
        );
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
    assert_eq!(accepts(&mut rig, &[TOP]), [CANDIDATE]);
    assert_eq!(reads_object(&mut rig, 30, FRONT), object_committed("c30"));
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
    let other = ids(12, objid::CLIENT, 0);
    rig.heard(win(EventKind::Foreground, other)).nothing();
    rig.starts();
    let did = rig.answer(APP, activated());
    assert_eq!(did, ["say Ok(None)", "work ForegroundWindow"]);
    assert_eq!(front_is(&mut rig, 12), [reads(&[9, 12])]);
    let facts = vec![window(9, TOP, 12), window(12, 12, 12)];
    assert_eq!(rig.accepts(facts), [CANDIDATE]);
    assert_eq!(reads_object(&mut rig, 30, other), object_committed("c30"));
    assert_eq!(
        rig.starts(),
        [
            "pump, no event, nowhere",
            "focus, foreground, window 12 of 40"
        ]
    );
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
    assert_eq!(accepts(&mut rig, &[9]), [CANDIDATE]);
    assert_eq!(
        reads_object(&mut rig, 20, client(0)),
        object_committed("c20")
    );
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    told(&mut rig, EventKind::MsaaFocus, client(1)).nothing();
    told(&mut rig, EventKind::MsaaFocus, client(0)).nothing();
    let did = rig.answer(APP, activated());
    assert_eq!(did, ["say Ok(None)", &reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), [CANDIDATE]);
    candidate_of(&mut rig, 21, client(0)).nothing();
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
    told(&mut rig, EventKind::MsaaFocus, client(3)).nothing();
    told(&mut rig, EventKind::Foreground, ids(9, objid::CLIENT, 0)).nothing();
    let did = rig.answer(APP, activated());
    assert_eq!(did, ["say Ok(None)", "work ForegroundWindow"]);
    front_is(&mut rig, TOP).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), ["work ForegroundWindow"]);
    front_is(&mut rig, TOP).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), ["work ForegroundWindow"]);
    assert_eq!(front_is(&mut rig, TOP), [reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), [CANDIDATE]);
    assert_eq!(
        reads_object(&mut rig, 20, client(3)),
        object_committed("c20")
    );
    let refused = "refused NotInFront";
    assert_eq!(rig.decided(), [refused, refused]);
}

/// Section 6.8 and D1's change: the newer focus,
/// refused at its object's read, leaves the older to be tried, and taken.
#[test]
fn a_newer_focus_refused_at_its_read_leaves_the_older_taken() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    told(&mut rig, EventKind::MsaaFocus, client(0)).nothing();
    told(&mut rig, EventKind::MsaaFocus, client(3)).nothing();
    let did = rig.answer(APP, activated());
    assert_eq!(did, ["say Ok(None)", &reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), [CANDIDATE]);
    // Not focused itself, so its ancestors' states are read live, and
    // none is focused.
    let unfocused = vec![Done::Read(candidate(21, client(3), false))];
    assert_eq!(answers(&mut rig, unfocused), ["ask 40 Ancestors"]);
    let above = super::inputs::walk(
        vec![super::msaa::unread(5)],
        ReaderCrossingWalkEnd::Exhausted,
    );
    assert_eq!(answers(&mut rig, vec![above]), [CANDIDATE]);
    assert_eq!(
        reads_object(&mut rig, 20, client(0)),
        object_committed("c20")
    );
    assert_eq!(rig.decided(), ["refused NotFocused"]);
}

/// Section 6.8: a UI Automation focus is queued as it arrives, never among
/// the unsorted events, so no drain reads its window.
#[test]
fn a_ui_automation_focus_is_never_among_the_unsorted_events() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    let rail = fixtures::window_of_class(9, "RAIL_WINDOW");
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
    assert_eq!(accepts(&mut rig, &[9]), [CANDIDATE]);
    assert_eq!(candidate_of(&mut rig, 20, client(0)), [reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), [CANDIDATE]);
    // The switch runs at the front, then F's job reads its ancestry, commits,
    // and F2's job reads its own after that commit.
    let then = [SWITCHED.map(str::to_owned).as_slice(), &[READ.to_owned()]].concat();
    assert_eq!(candidate_of(&mut rig, 21, client(3)), then);
    let then = [&object_committed("c20")[..], &[READ.to_owned()]].concat();
    assert_eq!(reads_node(&mut rig, 20, client(0)), then);
    let again = object_committed("c21");
    assert_eq!(reads_node(&mut rig, 21, client(3)), again);
    assert_eq!(rig.decided(), [""; 0]);
}

/// Section 10 of `docs/design/typed-protocol.md`: focus A, a state change
/// and focus B in one pump. The state change, which the hook now tells,
/// ends A's run, so A is tried and committed before B, and both are said,
/// "A, B", as NVDA's pump says them (`IAccessibleHandler/__init__.py` 1061
/// to 1092).
#[test]
fn a_state_change_between_two_focuses_ends_the_first_run_and_both_are_said() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    told(&mut rig, EventKind::MsaaFocus, client(0)).nothing();
    told(&mut rig, EventKind::StateChange, client(5)).nothing();
    told(&mut rig, EventKind::MsaaFocus, client(3)).nothing();
    let did = rig.answer(APP, activated());
    assert_eq!(did, ["say Ok(None)", &reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), [CANDIDATE]);
    // A's run ends at the state change: A is tried, and the events after
    // it are judged by facts read after its calls.
    assert_eq!(candidate_of(&mut rig, 20, client(0)), [reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), [CANDIDATE]);
    assert_eq!(candidate_of(&mut rig, 21, client(3)), [READ]);
    // A's job commits and says A, then B's job reads its own ancestry after
    // that commit, and says B.
    let then = [&object_committed("c20")[..], &[READ.to_owned()]].concat();
    assert_eq!(reads_node(&mut rig, 20, client(0)), then);
    assert_eq!(reads_node(&mut rig, 21, client(3)), object_committed("c21"));
    assert_eq!(rig.decided(), [""; 0]);
}

/// A foreground of another window leaves the last queued focus as it was,
/// as NVDA's does, so the focus that returns to the same object within one
/// batch, as an Alt+Tab away and back, is a repeat and says nothing
///.
#[test]
fn a_return_to_the_last_focus_after_another_windows_foreground_is_a_repeat() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(
        told(&mut rig, EventKind::MsaaFocus, client(0)),
        [reads(&[9])]
    );
    assert_eq!(accepts(&mut rig, &[9]), [CANDIDATE]);
    assert_eq!(
        reads_object(&mut rig, 20, client(0)),
        object_committed("c20")
    );
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    rig.heard(win(EventKind::Foreground, ids(12, objid::CLIENT, 0)))
        .nothing();
    told(&mut rig, EventKind::MsaaFocus, client(0)).nothing();
    let did = rig.answer(APP, activated());
    assert_eq!(did, ["say Ok(None)", "work ForegroundWindow"]);
    front_is(&mut rig, TOP).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), ["work ForegroundWindow"]);
    front_is(&mut rig, TOP).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), ["work ForegroundWindow"]);
    assert_eq!(front_is(&mut rig, TOP), [reads(&[9, 12])]);
    let facts = vec![under_top(9), window(12, 12, TOP)];
    assert_eq!(rig.accepts(facts), [CANDIDATE]);
    candidate_of(&mut rig, 21, client(0)).nothing();
    // The foreground's two copies were refused: its window was not the one
    // in front.
    let refused = "refused Acceptance(Unrelated)";
    assert_eq!(rig.decided(), [refused, refused, "repeat"]);
}

/// A drained MSAA focus whose walk read no ancestry is committed with no
/// ancestors (`docs/design/live-focus.md`, section 6.4, step 1).
#[test]
fn a_drained_focus_whose_walk_read_no_ancestry_commits_it_alone() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(
        told(&mut rig, EventKind::MsaaFocus, client(0)),
        [reads(&[9])]
    );
    assert_eq!(accepts(&mut rig, &[9]), [CANDIDATE]);
    assert_eq!(candidate_of(&mut rig, 20, client(0)), [READ]);
    let missing = verbatim_protocol::peer::batch::Missing::Object;
    let steps = vec![
        StepOutcome::Done(Done::Read(object(20, client(0), true))),
        StepOutcome::Done(super::inputs::no_text_of(object(20, client(0), true))),
        StepOutcome::NotThere(missing),
    ];
    assert_eq!(
        rig.answer(APP, super::inputs::answered(steps)),
        object_committed("c20")
    );
    assert_eq!(super::focus::held(&mut rig).ancestry.len(), 1);
}

/// A desktop switch drained in a job's flush joins at the front and runs
/// first in that flush, ahead of the entries that waited for it, as NVDA
/// handles it inside the drain, before the queue (`docs/design/jobs-and-pump.md`,
/// "The desktop switch").
#[test]
fn a_switch_drained_in_a_flush_runs_ahead_of_what_waited() {
    let mut rig = Rig::listening_with(&[APP]);
    let command = Job::new("command", |mut cx: Cx| async move {
        drop(
            cx.ask(&super::effects::at(APP, 1), super::effects::plan().0)
                .await,
        );
        cx.drain(Drain::Flush(Pressed::fixture().may_flush())).await;
        cx.say("command");
        Ok(())
    });
    assert_eq!(
        super::inputs::unheld(&mut rig, command),
        ["ask 40 Activate"]
    );
    super::inputs::unheld(&mut rig, says("later")).nothing();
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
        drop(
            cx.ask(&super::effects::at(APP, 1), super::effects::plan().0)
                .await,
        );
        cx.drain(Drain::Only).await;
        cx.say("drained");
        Ok(())
    });
    assert_eq!(rig.step(Input::Probe(drains)), ["ask 40 Activate"]);
    rig.tell(EventKind::UiaWindowOpened, 3).nothing();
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
            drop(
                cx.ask(&super::effects::at(APP, 1), super::effects::plan().0)
                    .await,
            );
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
        rig.step(Input::worked(work, Some(done)))
    };
    told(&mut rig, EventKind::Foreground, FRONT).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), ["work ForegroundWindow"]);
    nothing(&mut rig).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), ["work ForegroundWindow"]);
    nothing(&mut rig).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), ["work ForegroundWindow"]);
    assert_eq!(nothing(&mut rig), [reads(&[TOP])]);
    assert_eq!(accepts(&mut rig, &[TOP]), [CANDIDATE]);
    assert_eq!(reads_object(&mut rig, 30, FRONT), object_committed("c30"));
    assert_eq!(rig.decided(), ["skipped"]);
}
