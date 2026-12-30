//! A focus whose read or walk fails, or that is not accepted.

use std::time::Duration;

use verbatim_model::Role;
use verbatim_model::objects::{CHILDID_SELF, MsaaIds, objid};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::batch::{Done, StepOutcome};
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{
    AppFailure, Cached, EventKind, ListenerTell, Outcome, PropertyRead, ReaderChecked, fixtures,
};

use super::{gained, held, stops_at};
use crate::Input;
use crate::Peer;
use crate::machinery::pump::PUMP_MAX_DELAY;
use crate::machinery::reducer::CHECK;
use crate::tests::APP;
use crate::tests::drain::{front_is, holding, reads, win};
use crate::tests::inputs::{
    TIMED_OUT, activated, answered, ask, control, control_of, finds, first, focus_of, focus_tell,
    focuses, has, hears, identified, ids, reacted, walk,
};
use crate::tests::msaa::candidate;
use crate::tests::rig::{Did, Rig};
use crate::tests::rules::begin_module;
use crate::tests::rules::controls::{content, module_with, of_class};

/// The request unanswered, the element's read failed, or the read of whether its
/// text can be selected failed, for which NVDA makes no object
/// (`UIAHandler/__init__.py` 931 to 945). The last focus accepted is unchanged too, so the same
/// element is read again, and the listener keeps nothing the job read.
#[test]
fn a_focus_whose_read_fails_leaves_the_record_as_it_was() {
    // What each pass logs, in order.
    let mut each_logged = [
        &["gave up focus after waiting: GaveUp(Unanswered(NotThere))"] as &[&str],
        &["gave up focus after waiting: GaveUp(Step(Failed(Call(TimedOut))))"] as &[&str],
        &["gave up focus after waiting: GaveUp(Step(Failed(Call(TimedOut))))"] as &[&str],
    ]
    .into_iter();
    // A walk that failed after its element's read is the walk that read no
    // ancestry, which commits
    // (`a_walk_that_read_no_ancestry_commits_by_its_failure`).
    let failures: [fn(&mut Rig) -> Did; 3] = [
        |rig| rig.answer(Peer::Listener, Outcome::NotThere),
        |rig| {
            let steps = vec![
                StepOutcome::Failed(TIMED_OUT),
                StepOutcome::Failed(TIMED_OUT),
            ];
            rig.answer(Peer::Listener, crate::tests::inputs::answered(steps))
        },
        |rig| {
            let failed = PropertyRead {
                id: PropertyId::TextCanBeSelected,
                value: Err(AppFailure::TimedOut),
            };
            let read = identified(4, 1, control_of(4, [failed]));
            let walked = walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted);
            let steps = [Done::Read(read), walked].map(StepOutcome::Done);
            rig.answer(Peer::Listener, crate::tests::inputs::answered(steps))
        },
    ];
    for fails in failures {
        let mut rig = Rig::listening_with(&[APP]);
        first(&mut rig);
        let mut before = held(&mut rig);
        assert_eq!(focuses(&mut rig, 4, 1), ["ask Listener Read Ancestors"]);
        fails(&mut rig).nothing();
        // It is still the last queued focus, but as one that gave up, which
        // holds no element: told again it is no repeat.
        before.queued = None;
        assert_eq!(held(&mut rig), before);
        assert_eq!(reacted(&mut rig), []);
        // The ping that `kept` sends to learn what the listener keeps.
        assert_eq!(rig.kept(Peer::Listener), ids(&[]));
        assert_eq!(focuses(&mut rig, 4, 1), ["ask Listener Read Ancestors"]);
        assert_eq!(rig.until, Some(stops_at(&[1, 2, 3])));
        assert_eq!(rig.decided(), each_logged.next().expect("a pass"));
    }
}

#[test]
fn a_focus_left_while_its_program_hangs_leaves_the_record_as_it_was() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    let mut before = held(&mut rig);
    assert_eq!(focuses(&mut rig, 4, 1), ["ask Listener Read Ancestors"]);
    assert_eq!(
        hears(&mut rig, 4, 1, &[], ReaderCrossingWalkEnd::Before(1)),
        ["ask 40 Read"]
    );
    rig.goes_to(&[3]);
    assert_eq!(rig.pass(CHECK), ["cancel 40 Withdrawn"]);
    before.queued = None;
    assert_eq!(held(&mut rig), before);
    assert_eq!(reacted(&mut rig), []);
    assert_eq!(
        rig.decided(),
        [
            "left request 3 of 40.1",
            "gave up focus after waiting: GaveUp(Unanswered(Left))"
        ]
    );
}

/// A focus told in window 2, whose program does not answer, with control 1 of
/// window 1 committed and window 1 in front, once a pump may run again.
fn slow_elsewhere() -> Rig {
    let mut rig = in_window_1();
    assert_eq!(rig.heard(told_in(4, 2)), ["ask Listener Read Ancestors"]);
    rig.pass(PUMP_MAX_DELAY).nothing();
    rig
}

/// Control 1 of window 1 committed, and window 1 in front.
fn in_window_1() -> Rig {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    rig.goes_to(&[1]);
    rig
}

/// The same with `told` told one after another while a job ran, whose one pump then
/// asked for the windows `windows`.
#[track_caller]
fn told_together(told: impl IntoIterator<Item = ListenerTell>, windows: &[u64]) -> Rig {
    let mut rig = in_window_1();
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    for tell in told {
        rig.pass(Duration::from_millis(1)).nothing();
        rig.heard(tell).nothing();
    }
    let did = rig.answer(APP, activated()).and(rig.pass(PUMP_MAX_DELAY));
    assert_eq!(did, ["say Ok(None)", reads(windows).as_str()]);
    rig
}

/// The first check of a read begun now: what Core did. One planned for an earlier
/// request of [`told_together`]'s may come first, before the read has lasted.
#[track_caller]
fn checked(rig: &mut Rig) -> Did {
    rig.pass(CHECK).and(rig.pass(CHECK))
}

/// The shell answers the facts of `windows`, each with its class: what Core did.
#[track_caller]
fn accepts(rig: &mut Rig, windows: &[(u64, &str)]) -> Did {
    let windows = windows.iter().copied();
    rig.accepts(windows.map(|(window, class)| fixtures::window_of_class(window, class)))
}

/// The application answers the read of the object of window `window`'s client, which
/// is focused: what Core did.
#[track_caller]
fn reads_client(rig: &mut Rig, window: u64) -> Did {
    let object = Done::Read(candidate(20, client(window), true));
    rig.answer(APP, answered([StepOutcome::Done(object)]))
}

/// A focus on control `number`, which its event says is in window `window`.
fn told_in(number: u64, window: u64) -> ListenerTell {
    let mut tell = focus_of(number, window, None);
    tell.window = fixtures::window_of_class(window, "RAIL_WINDOW");
    ListenerTell::UiaFocus(tell)
}

/// An MSAA event of `kind` on the client of window `window`.
fn msaa(kind: EventKind, window: u64) -> ListenerTell {
    win(kind, client(window))
}

/// The client of window `window`.
fn client(window: u64) -> MsaaIds {
    MsaaIds {
        window: fixtures::window(window).handle,
        object: objid::CLIENT,
        child: CHILDID_SELF,
    }
}

/// The user went to a window whose program is slow and came back at once: the
/// focus told there gives way to the one told since, and the control that the
/// user is in is said again, as NVDA says every focus it executes
/// (`eventHandler.py` 312 to 359).
#[test]
fn a_slow_focus_gives_way_to_a_newer_one_of_the_window_in_use() {
    let mut rig = slow_elsewhere();
    rig.heard(told_in(1, 1)).nothing();
    let gives_way = ["ask Listener Read Ancestors", "cancel Listener Withdrawn"];
    assert_eq!(rig.pass(CHECK), gives_way);
    assert_eq!(
        rig.decided(),
        [
            "left request 2 of Listener.1",
            "gave up focus after waiting: GaveUp(Unanswered(Left))"
        ]
    );
    let mut did = hears(&mut rig, 1, 1, &[], ReaderCrossingWalkEnd::Before(1));
    did.push(finds(&mut rig, 1, 1));
    let said = [
        "ask 40 Read",
        "ask 40 Follow",
        "say c1",
        "cancel 40 Withdrawn",
    ];
    assert_eq!(did, said);
    assert_eq!(reacted(&mut rig).len(), 1);
}

/// So does it to one that no pump has sorted yet, a focus or a foreground.
#[test]
fn a_slow_focus_gives_way_to_a_newer_one_not_sorted_yet() {
    let accepting = reads(&[1]);
    let left = "cancel Listener Withdrawn";
    let pumps = [
        (EventKind::MsaaFocus, [accepting.as_str(), left]),
        (EventKind::Foreground, [left, "work ForegroundWindow"]),
    ];
    for (kind, did) in pumps {
        let mut rig = slow_elsewhere();
        rig.heard(msaa(kind, 1)).nothing();
        assert_eq!(rig.pass(CHECK), did, "{kind:?}");
        rig.decided();
    }
}

/// With nothing newer of a window in use, the focus waits for its program:
/// its own window may not have come to the front yet, and what another
/// program tells in the background, or a change, says nothing of the user.
#[test]
fn a_slow_focus_with_no_newer_one_in_use_is_waited_for() {
    let others = [
        None,
        Some(told_in(5, 3)),
        Some(msaa(EventKind::Foreground, 3)),
        Some(msaa(EventKind::MsaaFocus, 3)),
        Some(msaa(EventKind::NameChange, 1)),
    ];
    for other in others {
        let told = format!("{other:?}");
        let mut rig = slow_elsewhere();
        if let Some(other) = other {
            rig.heard(other).nothing();
        }
        assert_eq!(rig.pass(CHECK), [""; 0], "{told}");
        assert_eq!(rig.pass(CHECK), [""; 0], "{told}");
    }
}

/// A focus of the window in use that was told before the slow one is not
/// newer: it waits unsorted while its foreground is deferred.
#[test]
fn a_slow_focus_does_not_give_way_to_an_older_one() {
    let mut rig = in_window_1();
    let did = rig.heard(msaa(EventKind::Foreground, 1));
    did.nothing();
    rig.pass(Duration::from_millis(1)).nothing();
    // The pump that the focus asks for finds the older window not in front yet.
    assert_eq!(rig.heard(told_in(4, 2)), ["work ForegroundWindow"]);
    assert_eq!(front_is(&mut rig, 2), ["ask Listener Read Ancestors"]);
    assert_eq!(rig.pass(CHECK), [""; 0]);
}

/// Nor is one whose own pump queued it, for all that it joined after that pump:
/// it and the slow one were taken together, and it is the older.
#[test]
fn a_slow_msaa_focus_does_not_give_way_to_an_older_one_queued_by_its_pump() {
    let told = [
        // Its pump is this event's, older than both.
        msaa(EventKind::ValueChange, 1),
        msaa(EventKind::MsaaFocus, 1),
        // It ends the run of focuses, so the first is tried on its own.
        msaa(EventKind::NameChange, 1),
        msaa(EventKind::MsaaFocus, 2),
    ];
    let mut rig = told_together(told, &[1, 2]);
    let edits = [(1, "Edit"), (2, "Edit")];
    assert_eq!(accepts(&mut rig, &edits), ["ask 40 Read"]);
    assert_eq!(reads_client(&mut rig, 1), [reads(&[2])]);
    assert_eq!(accepts(&mut rig, &edits[1..]), ["ask 40 Read"]);
    assert_eq!(checked(&mut rig), [""; 0]);
}

/// It does to one told before its pump began, whose place in the queue is ahead of
/// that pump's.
#[test]
fn a_slow_msaa_focus_gives_way_to_a_newer_one_told_before_its_pump() {
    let told = [msaa(EventKind::MsaaFocus, 2), told_in(1, 1)];
    let mut rig = told_together(told, &[2]);
    assert_eq!(accepts(&mut rig, &[(2, "Edit")]), ["ask 40 Read"]);
    let gives_way = ["ask Listener Read Ancestors", "cancel 40 Withdrawn"];
    assert_eq!(checked(&mut rig), gives_way);
    rig.decided();
}

/// What a pump reads for a change does not give way, before a focus or after one.
#[test]
fn a_pumps_slow_read_for_a_change_does_not_give_way() {
    let change = || msaa(EventKind::NameChange, 3);
    // Whether it has a provider is asked, as its class does not say.
    let undecided = (3, "Undecided");

    let mut alone = told_together([change()], &[3]);
    assert_eq!(accepts(&mut alone, &[undecided]), ["ask 40 Read"]);

    let focus = msaa(EventKind::MsaaFocus, 2);
    let mut after = told_together([focus, change()], &[2, 3]);
    let did = accepts(&mut after, &[(2, "Edit"), undecided]);
    assert_eq!(did, ["ask 40 Read"], "the focus's object");
    assert_eq!(reads_client(&mut after, 2), ["ask 40 Read"]);

    for mut rig in [alone, after] {
        rig.pass(Duration::from_millis(1)).nothing();
        rig.heard(told_in(1, 1)).nothing();
        assert_eq!(checked(&mut rig), [""; 0]);
    }
}

/// Only a focus's own read gives way, not that of another job.
#[test]
fn a_slow_read_of_another_job_does_not_give_way_to_a_newer_focus() {
    let mut rig = in_window_1();
    assert_eq!(rig.probe(|cx| ask(cx, APP, 2)), ["ask 40 Activate"]);
    rig.heard(told_in(1, 1)).nothing();
    assert_eq!(rig.pass(CHECK), [""; 0]);
}

/// The object of an MSAA focus is the focus's read too, before it is queued.
#[test]
fn a_slow_msaa_focus_gives_way_as_its_object_is_read() {
    let mut rig = in_window_1();
    let did = rig.heard(msaa(EventKind::MsaaFocus, 2));
    assert_eq!(did, [reads(&[2])]);
    let did = rig.accepts([fixtures::window_of_class(2, "Edit")]);
    assert_eq!(did, ["ask 40 Read"]);
    rig.pass(PUMP_MAX_DELAY).nothing();
    rig.heard(told_in(1, 1)).nothing();
    let gives_way = ["ask Listener Read Ancestors", "cancel 40 Withdrawn"];
    assert_eq!(rig.pass(CHECK), gives_way);
    rig.decided();
}

/// So does it while the rules ask of it, or of what is above it, just before its commit.
#[test]
fn a_focus_whose_rules_are_slow_gives_way_to_a_newer_one() {
    let corrects = "set.name = \"Ruled\"";
    let silent = "[[event-rules]]\nid = \"silent\"\nbackend = \"uia\"\n\
                  [event-rules.match]\nkind = \"focus\"\nuia-class-name = \"Key\"\n\
                  previous.missing = false\n[event-rules.action]\nevent = \"silent\"\n";
    let on = |class| format!("uia-class-name = \"{class}\"\nprevious.missing = false");
    let (focus, above) = (on("Key"), on("Row"));
    let modules = [
        (
            module_with("uia", &[(&focus, corrects)], ""),
            "ask 40 PathFrom",
        ),
        (
            module_with("uia", &[(&above, corrects)], ""),
            "ask 40 Ancestors",
        ),
        (module_with("uia", &[], silent), "ask 40 PathFrom"),
    ];
    for (module, asks) in modules {
        let mut rig = in_window_1();
        begin_module(&mut rig, module.expect("rules that load"));
        let told = rig.heard(told_in(4, 4));
        assert_eq!(told, ["ask Listener Read Ancestors"]);
        let read = Done::Read(of_class(4, "Key"));
        let above = walk(vec![content(5, "Row")], ReaderCrossingWalkEnd::Exhausted);
        let heard = answered([read, above].map(StepOutcome::Done));
        assert_eq!(rig.answer(Peer::Listener, heard), ["ask 40 Read"]);
        assert_eq!(finds(&mut rig, 4, 4), [asks]);
        rig.decided();
        rig.pass(PUMP_MAX_DELAY).nothing();
        rig.heard(told_in(1, 1)).nothing();
        let gives_way = ["ask Listener Read Ancestors", "cancel 40 Withdrawn"];
        assert_eq!(rig.pass(CHECK), gives_way, "{asks}");
        let logged = rig.decided();
        assert_eq!(
            logged.last().map(String::as_str),
            Some("gave up focus after waiting: GaveUp(Unanswered(Left))"),
            "{logged:?}"
        );
    }
}

/// A focus whose keyboard focus read had no answer is not known to lack
/// the focus: it is read as any other, whatever why.
#[test]
fn a_focus_whose_keyboard_focus_read_failed_is_read() {
    use verbatim_protocol::peer::{AppFailure, NoAnswer};
    let whys = [
        NoAnswer::Gone,
        NoAnswer::Failed(AppFailure::Unreadable),
        NoAnswer::Defect,
    ];
    for why in whys {
        let mut rig = Rig::listening_with(&[APP]);
        first(&mut rig);
        let checked = ReaderChecked {
            worked: fixtures::worked(0, 0, 0),
            probe: None,
            keyboard_focus: Some(Err(why)),
            kept: std::iter::empty().collect(),
        };
        let tell = focus_tell(4, 1, Some(checked));
        assert_eq!(rig.heard(tell), ["ask Listener Read Ancestors"], "{why:?}");
    }
}

/// A focus whose name read failed is said as one with no name: Core
/// empties the failure, which the reader logged as it took it.
#[test]
fn a_focus_whose_name_read_failed_is_said_unnamed() {
    use verbatim_protocol::peer::AppFailure;
    let mut reported = Vec::new();
    for name in [Ok(None), Err(AppFailure::TimedOut)] {
        let mut rig = Rig::listening_with(&[APP]);
        let mut read = crate::tests::inputs::control(1, 1);
        for answer in &mut read.values.0 {
            if answer.id == PropertyId::Name {
                answer.value = name.clone();
            }
        }
        let ancestry = crate::tests::inputs::walk(
            vec![crate::tests::inputs::control(2, 1)],
            ReaderCrossingWalkEnd::Exhausted,
        );
        let steps = vec![
            StepOutcome::Done(Done::Read(read)),
            StepOutcome::Done(ancestry),
        ];
        let mut did = crate::tests::inputs::focuses(&mut rig, 1, 1);
        did.push(rig.answer(Peer::Listener, crate::tests::inputs::answered(steps)));
        did.push(crate::tests::inputs::finds(&mut rig, 1, 1));
        // With no name and no role, the focus says nothing.
        assert_eq!(did, crate::tests::inputs::FOUND[..5], "{name:?}");
        let held = held(&mut rig);
        reported.push(held.ancestry[0].reported.clone());
    }
    let unnamed = "Reported { name: Was(None), value: Was(None), states: Was(StateSet(0)), description: Was(None) }";
    assert_eq!(reported, [unnamed; 2]);
}

/// It never has its focus, or is a repeat of the last queued focus: each
/// refusal is logged on the tell's own trace.
#[test]
fn a_focus_that_is_not_accepted_is_dropped_unread() {
    let unfocused = ReaderChecked {
        worked: fixtures::worked(0, 0, 0),
        probe: None,
        keyboard_focus: Some(Ok(false)),
        kept: std::iter::empty().collect(),
    };
    let repeated = ReaderChecked {
        worked: fixtures::worked(0, 0, 0),
        probe: None,
        keyboard_focus: None,
        kept: [(fixtures::sent(1, 1), Ok(true))].into_iter().collect(),
    };
    let refused = [
        (4, unfocused, "refused NoKeyboardFocus"),
        (1, repeated, "refused Repeat"),
    ];
    for (number, checked, logged) in refused {
        let mut rig = Rig::listening_with(&[APP]);
        first(&mut rig);
        let before = held(&mut rig);
        let tell = focus_tell(number, 1, Some(checked));
        assert_eq!(rig.heard(tell), [""; 0], "{number}");
        assert_eq!(held(&mut rig), before);
        assert_eq!(reacted(&mut rig), []);
        assert_eq!(rig.decided(), [logged]);
    }
}

/// Each focus told again on one control leaves an element that the listener asks
/// for its keyboard focus at the next, until it is told that Core let go of it.
/// It is told once it asked more than the one Core can hold: Alt in Notepad
/// raises about 30 on "File", the last of which asked 29.
#[test]
fn a_focus_that_asked_elements_core_let_go_of_has_the_listener_told_what_is_held() {
    let kept = |numbers: &[u64]| ReaderChecked {
        kept: numbers
            .iter()
            .map(|number| (fixtures::sent(*number, 1), Ok(true)))
            .collect(),
        ..fixtures::checked()
    };
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    rig.heard(focus_tell(1, 1, Some(kept(&[1])))).nothing();
    let told = rig.heard(focus_tell(1, 1, Some(kept(&[1, 7]))));
    assert_eq!(told, ["held view Listener"]);
    assert!(!rig.keeps(Peer::Listener).contains(&ids(&[7])[0]));
    rig.heard(focus_tell(1, 1, Some(kept(&[1])))).nothing();
    assert_eq!(rig.decided(), ["refused Repeat"; 3]);
}

/// A focus whose type could not be read is dropped, as NVDA makes no object of
/// it (`UIAHandler/__init__.py` 931 to 945).
#[test]
fn a_focus_whose_type_could_not_be_read_is_dropped() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    let before = held(&mut rig);
    let mut tell = crate::tests::inputs::focus_of(4, 1, None);
    tell.cached = fixtures::recached(&tell.cached, PropertyId::Role, Err(AppFailure::TimedOut));
    assert_eq!(rig.heard(ListenerTell::UiaFocus(tell)), [""; 0]);
    assert_eq!(held(&mut rig), before);
    assert_eq!(rig.decided(), ["refused Unclassed"]);
}

/// A tell that lacks the values its kind caches broke the listener's rule:
/// the focus is dropped, a defect. One of the wrong kind never decodes.
#[test]
fn a_focus_whose_tell_caches_no_class_name_is_dropped() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    let before = held(&mut rig);
    let mut tell = crate::tests::inputs::focus_of(4, 1, None);
    tell.cached = Cached::default();
    rig.defects.push(crate::Defect::Uncached);
    assert_eq!(rig.heard(ListenerTell::UiaFocus(tell)), [""; 0]);
    assert_eq!(held(&mut rig), before);
    assert_eq!(rig.decided(), [""; 0]);
}

/// The listener reads the focus on control 4, and its ancestors step fails
/// with `failed`: the walk read no ancestry.
#[track_caller]
pub(in crate::tests) fn reads_no_ancestry(rig: &mut Rig, failed: StepOutcome) -> Did {
    let steps = vec![StepOutcome::Done(Done::Read(control(4, 1))), failed];
    rig.answer(Peer::Listener, crate::tests::inputs::answered(steps))
}

/// A walk that read no ancestry is resolved by its failure: the
/// parent read with nothing found commits the focus with no ancestors, as
/// NVDA's chain goes on to the desktop; a due passed ends the job with nothing
/// committed; a broken rule ends it logged.
#[test]
fn a_walk_that_read_no_ancestry_commits_by_its_failure() {
    use verbatim_protocol::peer::Failure;
    use verbatim_protocol::peer::batch::Missing;
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    assert_eq!(focuses(&mut rig, 4, 1), ["ask Listener Read Ancestors"]);
    let gone = StepOutcome::NotThere(Missing::Object);
    assert_eq!(reads_no_ancestry(&mut rig, gone), ["ask 40 Read"]);
    // Met nothing: the old focus's speech is dropped, the foreground steps
    // run while the old watch is withdrawn, and the ancestry is the focus
    // alone.
    let cut = [
        "ask 40 Follow",
        "drop stale 1",
        "work FocusWindow(Foreground)",
        "cancel 40 Withdrawn",
        "stop all speech",
        "say c4",
    ];
    assert_eq!(finds(&mut rig, 4, 1), cut);
    let ancestry = held(&mut rig).ancestry;
    assert_eq!(ancestry.len(), 1);
    assert_eq!(reacted(&mut rig), [gained(4, true)]);
    // The approved loss logs nothing; the broken rule is the job's failure.
    let gave_up: &[&str] = &["gave up focus after waiting: GaveUp(Step(Failed(Defect)))"];
    for (failure, logged) in [
        (Failure::PastDue, &[] as &[&str]),
        (Failure::Defect, gave_up),
    ] {
        let mut rig = Rig::listening_with(&[APP]);
        first(&mut rig);
        let before = held(&mut rig);
        assert_eq!(focuses(&mut rig, 4, 1), ["ask Listener Read Ancestors"]);
        reads_no_ancestry(&mut rig, StepOutcome::Failed(failure)).nothing();
        assert_eq!(reacted(&mut rig), []);
        assert_eq!(held(&mut rig).ancestry, before.ancestry);
        assert_eq!(rig.decided(), logged);
    }
}

/// A slider whose value is not a finite number, which its reader answers as
/// failed, is said without its value, where NVDA's `round` raises and NVDA
/// says nothing of it (`docs/parity/focus-announcement.md`, "A value that is not a finite number").
#[test]
fn a_focused_slider_whose_value_failed_is_said_without_it() {
    let mut rig = Rig::listening_with(&[APP]);
    let failed = PropertyRead {
        id: PropertyId::Value,
        value: Err(AppFailure::Unreadable),
    };
    let role = has(PropertyId::Role, PropertyValue::Role(Role::Slider));
    let read = identified(1, 1, control_of(1, [role, failed]));
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    let steps = vec![
        StepOutcome::Done(Done::Read(read)),
        StepOutcome::Done(walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted)),
    ];
    let answer = answered(steps);
    assert_eq!(rig.answer(Peer::Listener, answer), ["ask 40 Read"]);
    let did = finds(&mut rig, 1, 1);
    let expected = [
        "ask 40 Follow",
        "work FocusWindow(Foreground)",
        "stop all speech",
        "say c1 Slider",
    ];
    assert_eq!(did, expected);
    assert_eq!(rig.decided(), [""; 0]);
}
