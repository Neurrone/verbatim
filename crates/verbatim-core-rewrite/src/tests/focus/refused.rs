//! A focus whose read or walk fails, or that is not accepted.

use verbatim_model::Role;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::batch::{Done, StepOutcome};
use verbatim_protocol::peer::tell::PropertyChange;
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{
    AppFailure, Cached, ListenerTell, Outcome, PropertyRead, ReaderChecked, UiaProperty, fixtures,
};

use super::{gained, held, stops_at};
use crate::Peer;
use crate::machinery::reducer::CHECK;
use crate::tests::APP;
use crate::tests::inputs::{
    TIMED_OUT, answered, control, control_of, finds, first, focus_tell, focuses, has, hears,
    identified, ids, reacted, walk,
};
use crate::tests::rig::{Did, Rig};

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
            "left 13",
            "gave up focus after waiting: GaveUp(Unanswered(Left))"
        ]
    );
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
    let role = UiaProperty::of(PropertyId::Role).expect("UI Automation reads it");
    let failed = PropertyChange::new(role, Err(AppFailure::TimedOut)).expect("no value");
    tell.cached = tell.cached.with(&failed);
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
