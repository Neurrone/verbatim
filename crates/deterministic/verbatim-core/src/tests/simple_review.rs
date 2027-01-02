//! Simple review: which controls a move passes over, in which order it asks for them, and
//! what ends it. Each line number is NVDA's, in `NVDAObjects/__init__.py` unless it names
//! another file.

use verbatim_model::objects::MsaaIds;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Role, State, StateSet};
use verbatim_protocol::peer::batch::{Done, StepOutcome};
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{EventKind, Outcome, PropertyReads, PropertySet, fixtures};
use verbatim_settings::Settings as SettingsFile;

use super::APP;
use super::drain::{accepts, reads, win};
use super::inputs::{
    NodeRead, TIMED_OUT, addressed, answered, answers as properties, committed_read, first, has,
    identified, walk,
};
use super::msaa::{WINDOW, answers, client, drawn, msaa_focus};
use super::rig::Rig;
use super::rules::around::path;
use super::rules::begin_module;
use super::rules::controls::module_with;
use super::rules::turn::of_app;
use super::synth_settings_ring::run_mapped;
use crate::features::CommandName;
use crate::features::review::navigator::Script::{
    self, FirstChild, Next, Parent, Previous, ToggleSimpleReviewMode,
};
use crate::features::{ControlRead, EnteredRead, FocusedRead, StatesRead};
use crate::machinery::commands_and_events::pump::PUMP_MAX_DELAY;
use crate::machinery::navigator::MOST;
use crate::machinery::settings_apps_and_rules::settings::Settings;

/// What a control of these tests is there for.
#[derive(Clone, Copy, Debug)]
enum Is {
    /// A button, which is there for its content.
    Content,
    /// A pane, which is there for layout.
    Layout,
    /// A button that cannot be seen.
    Unavailable,
}
use Is::{Content, Layout, Unavailable};

/// A control by its number, with those inside it.
struct Control(u64, Is, &'static [Self]);

/// A dialog's page, the number 1, in a pane of its own, with the button 15 in a window of
/// its own among its siblings, as in a dialog of classic Windows.
const DIALOG: Control = Control(
    3,
    Content,
    &[
        Control(
            2,
            Layout,
            &[Control(
                1,
                Content,
                &[
                    Control(10, Layout, &[Control(11, Content, &[])]),
                    Control(12, Layout, &[Control(13, Content, &[])]),
                    Control(14, Layout, &[Control(15, Content, &[])]),
                    Control(16, Layout, &[Control(22, Unavailable, &[])]),
                    Control(17, Unavailable, &[Control(18, Content, &[])]),
                    Control(
                        19,
                        Layout,
                        &[Control(20, Layout, &[Control(21, Content, &[])])],
                    ),
                ],
            )],
        ),
        Control(
            30,
            Content,
            &[
                Control(31, Layout, &[]),
                Control(32, Unavailable, &[Control(33, Content, &[])]),
            ],
        ),
    ],
);

/// The control that is `relation` of the control `of`, in the tree below `at`.
fn related(
    at: &'static Control,
    above: Option<&'static Control>,
    of: u64,
    relation: &str,
) -> Option<&'static Control> {
    let Control(number, _, inside) = at;
    if *number != of {
        let mut inside = inside.iter();
        return inside.find_map(|each| related(each, Some(at), of, relation));
    }
    let beside = above.map_or(&[][..], |above| above.2);
    let place = beside.iter().position(|each| each.0 == of);
    match relation {
        "Parent" => above,
        "FirstChild" => inside.first(),
        "LastChild" => inside.last(),
        "Next" => beside.get(place? + 1),
        "Previous" => beside.get(place?.checked_sub(1)?),
        _ => panic!("the relation {relation}"),
    }
}

/// The MSAA object `number` of `role` and `states`, as a request for `S` reads it.
fn read<S: PropertySet>(number: u64, role: Role, states: &[State]) -> NodeRead {
    let states: StateSet = states.iter().copied().collect();
    let mut read = vec![
        has(PropertyId::Name, PropertyValue::Text(number.to_string())),
        has(PropertyId::Role, PropertyValue::Role(role)),
        has(PropertyId::States, PropertyValue::States(states)),
    ];
    read.retain(|each| S::PROPERTIES.contains(&each.id));
    let read = fixtures::node_read(number, WINDOW, properties::<S>(read));
    of_app(addressed(read, ids(number)))
}

fn ids(number: u64) -> MsaaIds {
    client(i32::try_from(number).expect("a small number"))
}

/// The control `number`, which is what `is` says.
fn control<S: PropertySet>(number: u64, is: Is) -> NodeRead {
    match is {
        Content => read::<S>(number, Role::Button, &[]),
        Layout => read::<S>(number, Role::Pane, &[]),
        Unavailable => read::<S>(number, Role::Button, &[State::Invisible]),
    }
}

/// `rig` with simple review on.
fn simple(mut rig: Rig) -> Rig {
    let mut file = SettingsFile::default();
    file.per_profile.reader.simple_review_mode = true;
    rig.change(move |core| core.settings = Settings::new(file))
        .nothing();
    rig
}

/// Core with simple review on and the focus on the control `number`, below `above`.
#[track_caller]
fn focused(number: u64, above: Vec<NodeRead>) -> Rig {
    let mut rig = simple(Rig::listening_with(&[APP]));
    assert_eq!(msaa_focus(&mut rig, ids(number), "Edit"), ["ask 40 Read"]);
    drawn(&mut rig, number, ids(number));
    let focus = committed_read(control::<FocusedRead>(number, Content));
    let above = walk(above, ReaderCrossingWalkEnd::Exhausted);
    answers(&mut rig, vec![focus, above]).said();
    rig
}

/// Whether a walk asked for its next control, whatever it lets go of those before.
fn asks(did: &[String]) -> bool {
    did.first().map(String::as_str) == Some("ask 40 PathFrom")
}

/// The question that Core asked last: of which control, and for which relation to it. Of an
/// element, its parent is asked for in a second step.
#[track_caller]
fn question(rig: &Rig) -> (u64, String) {
    let [asked, ..] = &rig.steps_asked[..] else {
        panic!("{:?}", rig.steps_asked);
    };
    let after = |mark: &str| {
        let (_, after) = asked.split_once(mark).expect("its mark");
        let end = after.find(|it: char| !it.is_alphanumeric());
        after[..end.expect("an end")].to_owned()
    };
    let of = after("number: ").parse().expect("a number");
    (of, after("Move("))
}

/// The command of `script` runs, each question answered from `tree`: the questions, and
/// what Core did then.
#[track_caller]
fn walks(rig: &mut Rig, script: Script, tree: &'static Control) -> (Vec<String>, Vec<String>) {
    let mut did = run_mapped(rig, CommandName::Navigator(script)).all();
    let mut asked = Vec::new();
    while asks(&did) {
        let (of, relation) = question(rig);
        let there = related(tree, None, of, &relation);
        asked.push(format!("{of} {relation}"));
        let there = there.map(|Control(number, is, _)| control::<ControlRead>(*number, *is));
        did = rig.answer(APP, answered([path(there)])).all();
    }
    (asked, did)
}

/// The moves of the simple tree, each with the questions it asks: `simpleParent` (982 to
/// 986), `_findSimpleNext` (988 to 1018) and `simpleFirstChild` (1026 to 1034).
#[test]
fn a_move_goes_to_the_next_control_that_is_there_for_its_content() {
    let mut rig = focused(15, Vec::new());
    for (script, questions, said) in [
        // An unseen control is passed over with all in it (1006 to 1014), and so is a pane
        // with nothing to be seen in it. A pane in a pane is gone into (1004 to 1005).
        (
            Next,
            &[
                "15 Next",
                "15 Parent",
                "14 Next",
                "16 FirstChild",
                "22 Next",
                "16 Next",
                "17 Next",
                "19 FirstChild",
                "20 FirstChild",
            ][..],
            "say 21 Button",
        ),
        // A parent that is there for its content ends the climb (1016).
        (
            Next,
            &[
                "21 Next",
                "21 Parent",
                "20 Next",
                "20 Parent",
                "19 Next",
                "19 Parent",
            ],
            "say NoNextObject",
        ),
        (
            Parent,
            &["21 Parent", "20 Parent", "19 Parent"],
            "say 1 Button",
        ),
        (
            FirstChild,
            &["1 FirstChild", "10 FirstChild"],
            "say 11 Button",
        ),
        (
            Previous,
            &["11 Previous", "11 Parent", "10 Previous", "10 Parent"],
            "say NoPreviousObject",
        ),
        (
            Next,
            &["11 Next", "11 Parent", "10 Next", "12 FirstChild"],
            "say 13 Button",
        ),
        (
            Next,
            &["13 Next", "13 Parent", "12 Next", "14 FirstChild"],
            "say 15 Button",
        ),
        // Backwards, each is gone into from its end (989 to 990).
        (
            Previous,
            &["15 Previous", "15 Parent", "14 Previous", "12 LastChild"],
            "say 13 Button",
        ),
        (Parent, &["13 Parent", "12 Parent"], "say 1 Button"),
        (Next, &["1 Next", "1 Parent", "2 Next"], "say 30 Button"),
        // Nothing inside is not what is after it (`useParent=False`, 1033).
        (
            FirstChild,
            &["30 FirstChild", "31 FirstChild", "31 Next", "32 Next"],
            "say NoObjectsInside",
        ),
        (Previous, &["30 Previous", "2 LastChild"], "say 1 Button"),
        (Parent, &["1 Parent", "2 Parent"], "say 3 Button"),
        (Parent, &["3 Parent"], "say NoContainingObject"),
        (
            FirstChild,
            &["3 FirstChild", "2 FirstChild"],
            "say 1 Button",
        ),
    ] {
        let (asked, did) = walks(&mut rig, script, &DIALOG);
        assert_eq!(asked, questions, "{script:?}");
        assert_eq!(did, [said], "{questions:?}");
    }
}

/// A control is judged as the rules correct it: a pane that one makes content is gone to,
/// and a button that one makes layout is passed over.
#[test]
fn a_control_is_judged_after_the_rules() {
    let mut rig = focused(15, Vec::new());
    let rules = [
        ("name = \"16\"", "set.presentation = \"content\""),
        ("name = \"12\"", "set.role = \"button\""),
        ("name = \"13\"", "set.presentation = \"layout\""),
    ];
    let module = module_with("msaa", &rules, "").expect("rules that load");
    begin_module(&mut rig, module);
    let (asked, did) = walks(&mut rig, Next, &DIALOG);
    assert_eq!(asked, ["15 Next", "15 Parent", "14 Next"]);
    assert_eq!(did, ["say 16"]);
    let (asked, did) = walks(&mut rig, Previous, &DIALOG);
    assert_eq!(asked, ["16 Previous", "14 LastChild"]);
    assert_eq!(did, ["say 15 Button"]);
    let (_, did) = walks(&mut rig, Previous, &DIALOG);
    assert_eq!(did, ["say 12 Button"]);
    let (asked, did) = walks(&mut rig, FirstChild, &DIALOG);
    assert_eq!(asked, ["12 FirstChild", "13 FirstChild", "13 Next"]);
    assert_eq!(did, ["say NoObjectsInside"]);
}

/// A program that answers with a loop has the walk end, with nothing said and the navigator
/// where it was, as NVDA's ends with Python's error, which it logs.
#[test]
fn a_walk_in_a_loop_ends_and_says_nothing() {
    // Beside one another, up through one another, and down through one another.
    for (script, never) in [(Next, "FirstChild"), (Parent, ""), (FirstChild, "")] {
        let mut rig = focused(15, Vec::new());
        let mut did = run_mapped(&mut rig, CommandName::Navigator(script)).all();
        let mut passed = 0;
        while asks(&did) {
            let (of, relation) = question(&rig);
            let there = (relation != never).then(|| {
                passed += 1;
                let other = if of == 40 { 41 } else { 40 };
                control::<ControlRead>(other, Layout)
            });
            did = rig.answer(APP, answered([path(there)])).all();
        }
        assert_eq!(did, [""; 0], "{script:?}");
        assert_eq!(passed, MOST + 1, "{script:?}");
        let decided = rig.decided();
        assert!(
            decided.iter().any(|line| line.contains("TooFar")),
            "{decided:?}"
        );
        let (asked, _) = walks(&mut rig, Parent, &DIALOG);
        assert_eq!(asked[0], "15 Parent", "{script:?}");
    }
}

/// A step that failed has found nothing, as NVDA's getters take it, and the walk goes on
/// from there. A program that does not answer is asked nothing more, since each question
/// would wait for it again; the move then indicates it, as the plain one does, and the
/// navigator stays. One whose reader ended is asked nothing more either, and the move says
/// what an edge says.
#[test]
fn a_program_that_does_not_answer_ends_the_walk() {
    let failed = verbatim_protocol::peer::Failure::NoUnit;
    let not_responding = Some("play AppNotResponding");
    for (answer, ends) in [
        (answered([StepOutcome::Failed(failed)]), None),
        (answered([StepOutcome::Failed(TIMED_OUT)]), not_responding),
        (Outcome::NotResponding, not_responding),
        (Outcome::NotThere, Some("say NoNextObject")),
        (Outcome::Ended, Some("say NoNextObject")),
    ] {
        let mut rig = focused(15, Vec::new());
        assert!(asks(
            &run_mapped(&mut rig, CommandName::Navigator(Next)).all()
        ));
        let did = rig.answer(APP, answer).all();
        if let Some(ends) = ends {
            assert_eq!(did, [ends]);
            assert!(rig.reducer.core().navigator_is_focus());
        } else {
            assert!(asks(&did), "{did:?}");
            assert_eq!(question(&rig), (15, "Parent".to_owned()));
            rig.answer(APP, answered([path(None)])).said();
        }
    }
}

/// The focus is an element, and the command goes to the next, element 5 as `read` makes it:
/// a button named "B" that is content by UI Automation or not. Its parent is answered so.
#[track_caller]
fn next_element(
    read: fn(u64, u64, PropertyReads) -> NodeRead,
    content: bool,
    parent: StepOutcome,
) -> (Rig, Vec<String>) {
    let mut rig = simple(Rig::listening_with(&[APP]));
    first(&mut rig);
    run_mapped(&mut rig, CommandName::Navigator(Next)).all();
    let button = properties::<ControlRead>([
        has(PropertyId::Name, PropertyValue::Text("B".to_owned())),
        has(PropertyId::Role, PropertyValue::Role(Role::Button)),
        has(PropertyId::IsContent, PropertyValue::Flag(content)),
    ]);
    let button = path(Some(read(5, 1, button)));
    let did = rig.answer(APP, answered([button, parent])).all();
    (rig, did)
}

/// UI Automation's flag judges every element (`NVDAObjects/UIA/__init__.py` 2121 to 2128),
/// one with no runtime id too.
#[test]
fn an_element_with_no_runtime_id_is_passed_over_where_it_is_no_content() {
    let (_, did) = next_element(fixtures::node_read, true, path(None));
    assert_eq!(did, ["say B Button"]);
    let (rig, did) = next_element(fixtures::node_read, false, path(None));
    assert!(!did.iter().any(|did| did.starts_with("say")), "{did:?}");
    assert_eq!(question(&rig), (5, "FirstChild".to_owned()));
}

/// A program that gave the element, but not its parent in time, is asked nothing more: the
/// element is said where the move ends at it, and else the program is indicated as not
/// responding.
#[test]
fn a_program_that_does_not_answer_for_the_parent_ends_the_walk() {
    for (content, said) in [(true, "say B Button"), (false, "play AppNotResponding")] {
        let (_, did) = next_element(identified, content, StepOutcome::Failed(TIMED_OUT));
        assert_eq!(did, [said]);
    }
}

/// The ancestor that a move comes to past others is the very one the focus's own walk read,
/// so a change of it is told against what the move said of it, as in the full tree.
#[test]
fn a_parent_past_others_is_the_ancestor_itself() {
    let group = |states: &[State]| read::<EnteredRead>(41, Role::Group, states);
    let above = vec![
        control::<EnteredRead>(40, Layout),
        group(&[State::Expanded]),
    ];
    let mut rig = focused(15, above);
    assert!(asks(
        &run_mapped(&mut rig, CommandName::Navigator(Parent)).all()
    ));
    let pane = control::<ControlRead>(40, Layout);
    assert!(asks(&rig.answer(APP, answered([path(Some(pane))])).all()));
    let met = read::<ControlRead>(41, Role::Group, &[State::Expanded]);
    let did = rig.answer(APP, answered([path(Some(met))]));
    assert_eq!(did, ["say 41 Group Expanded"]);
    rig.heard(win(EventKind::StateChange, ids(41))).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), [reads(&[WINDOW])]);
    accepts(&mut rig, &[WINDOW]).all();
    let now = read::<StatesRead>(41, Role::Group, &[State::Expanded, State::Checked]);
    assert_eq!(answers(&mut rig, vec![Done::Read(now)]), ["say Checked"]);
}

/// `script_toggleSimpleReviewMode` (`globalCommands.py` 1488 to 1502).
#[test]
fn the_command_turns_simple_review_on_and_off_and_saves() {
    let mut rig = Rig::listening_with(&[APP]);
    for (on, says) in [
        (true, "say SimpleReviewModeOn"),
        (false, "say SimpleReviewModeOff"),
    ] {
        let command = CommandName::Navigator(ToggleSimpleReviewMode);
        assert_eq!(run_mapped(&mut rig, command), ["save", says]);
        let saved = rig.saved.last().expect("a save");
        assert_eq!(saved.per_profile.reader.simple_review_mode, on);
    }
}
