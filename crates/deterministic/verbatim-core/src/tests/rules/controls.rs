//! The rules on controls: what is said of a control they correct, what stays raw, and
//! what they ask.

use super::super::inputs::{self, answers};
use super::turn::of_app;
use super::*;
use crate::features::{NameRead, ParentRead};
use verbatim_protocol::peer::walk_answers::ReaderPathAnswer;
use verbatim_protocol::peer::{AppFailure, Failure, ReaderOutpostTell, RequestNumber};

/// What the two requests of an ordinary focus of an element end in, but for its speech.
const COMMITTED: [&str; 3] = [
    "ask 40 Follow",
    "work FocusWindow(Foreground)",
    "stop all speech",
];

/// The element `number` of the program, in a window of its own, of this class.
fn of_class(number: u64, class: &str) -> NodeRead {
    let class = PropertyValue::Text(class.to_owned());
    of_app(telling(
        inputs::control(number, number),
        PropertyId::ClassName,
        class,
    ))
}

/// A module of rules on the program's elements, each its match and its action.
fn module(rules: &[(&str, &str)]) -> Result<Module, String> {
    let rules = rules.iter().enumerate().map(|(at, (matched, does))| {
        format!(
            "[[control-rules]]\nid = \"rule-{at}\"\nbackend = \"uia\"\n\
             [control-rules.match]\n{matched}\n[control-rules.action]\n{does}\n"
        )
    });
    let text = format!("applications = [\"app40\"]\n{}", rules.collect::<String>());
    let loaded = verbatim_extension_rules::load(&text, Origin::BuiltIn, &crate::Core::supported());
    loaded
        .map(|rules| rules.held().0)
        .map_err(|why| format!("{why:?}"))
}

fn begins(rig: &mut Rig, rules: &[(&str, &str)]) {
    begin_module(rig, module(rules).expect("rules that load"));
}

/// The element 1, of the class "Key", is told as the focus and read below `above`, and
/// found: what Core does then.
fn focused(rig: &mut Rig, above: Vec<NodeRead>) -> Vec<String> {
    inputs::focuses(rig, 1, 1).all();
    let focus = inputs::committed_read(of_class(1, "Key"));
    let steps = [focus, inputs::walk(above, ReaderCrossingWalkEnd::Exhausted)];
    let heard = inputs::answered(steps.map(StepOutcome::Done));
    assert_eq!(rig.answer(Peer::Listener, heard).all(), ["ask 40 Read"]);
    inputs::finds(rig, 1, 1).all()
}

/// What such a focus by itself does with `rules` in force.
fn focused_by(rules: &[(&str, &str)]) -> (Rig, Vec<String>) {
    let mut rig = Rig::listening_with(&[APP]);
    begins(&mut rig, rules);
    let did = focused(&mut rig, Vec::new());
    (rig, did)
}

/// What is said among `did`.
fn said(did: &[String]) -> Vec<&str> {
    did.iter()
        .filter_map(|line| line.strip_prefix("say "))
        .collect()
}

/// The same, one that UI Automation has among its content, as what is announced must be.
fn content(number: u64, class: &str) -> NodeRead {
    telling(of_class(number, class), PropertyId::IsContent, Flag(true))
}

/// The controls 2 to 7, each of the class "Row" and a list.
fn rows() -> Vec<NodeRead> {
    let list = |read| telling(read, PropertyId::Role, PropertyValue::Role(Role::List));
    (2..8).map(|number| list(content(number, "Row"))).collect()
}

/// The program's outpost answers its last request with these steps.
fn answers_with(rig: &mut Rig, steps: Vec<StepOutcome>) -> Vec<String> {
    rig.answer(APP, inputs::answered(steps)).all()
}

/// A walk that finds the controls `numbers` as the program's outpost keeps them.
fn found_above(numbers: std::ops::Range<u64>) -> StepOutcome {
    let found = numbers.map(|number| {
        of_app(inputs::identified(
            number,
            number,
            answers::<ParentRead>([]),
        ))
    });
    StepOutcome::Done(inputs::walk(
        found.collect(),
        ReaderCrossingWalkEnd::Exhausted,
    ))
}

/// The control at a path, by the name `name` where the rule asks for that.
fn there(name: Option<&str>) -> StepOutcome {
    let name = name.map(|name| inputs::has(PropertyId::Name, PropertyValue::Text(name.to_owned())));
    let read = PropertyReads(name.into_iter().collect());
    StepOutcome::Done(Done::PathFrom(ReaderPathAnswer::Node(inputs::identified(
        9, 9, read,
    ))))
}

fn renamed_by(rig: &mut Rig, watch: RequestNumber, name: &str) -> Vec<String> {
    tells_name(rig, watch);
    assert_eq!(rig.pass(PUMP_MAX_DELAY), ["ask 40 Read"]);
    reads_name(rig, name)
}

fn tells_name(rig: &mut Rig, watch: RequestNumber) {
    let tell = ReaderOutpostTell::Uia(fixtures::uia(fixtures::changed(PropertyId::Name), 7));
    rig.followed(APP, watch, tell).nothing();
}

fn reads_name(rig: &mut Rig, name: &str) -> Vec<String> {
    let name = PropertyValue::Text(name.to_owned());
    let read = answers::<NameRead>([inputs::has(PropertyId::Name, name)]);
    let read = Done::Read(inputs::identified(1, 1, read));
    answers_with(rig, vec![StepOutcome::Done(read)])
}

/// What a rule changes is said as it says, in the rules' order: of one property the last
/// has its way, and a text is changed as the one before left it.
#[test]
fn a_control_is_said_as_the_rules_correct_it() {
    let on = "uia-class-name = \"Key\"";
    for (rules, is) in [
        (&[(on, "set.name = \"Mine\"")][..], "Mine"),
        (&[(on, "clear = \"name\"\nset.role = \"button\"")], "Button"),
        (
            &[(on, "set.value = \"5\"\nset.description = \"more\"")],
            "c1 5 more",
        ),
        (
            &[(on, "add-states = \"checked\"\nset.level = 3")],
            "c1 Checked Level(3)",
        ),
        (
            &[(on, "set.name = \"One\""), (on, "set.name = \"Two\"")],
            "Two",
        ),
        (
            &[
                (on, "set.name = \"&One\""),
                (on, "transform.name = \"strip-ampersand\""),
            ],
            "One",
        ),
        // A rule is judged by what the application said, whatever another makes of it.
        (
            &[
                (on, "set.name = \"One\""),
                ("name = \"One\"", "set.name = \"Two\""),
            ],
            "One",
        ),
        (
            &[("uia-class-name = \"Other\"", "set.name = \"Mine\"")],
            "c1",
        ),
    ] {
        let (_, did) = focused_by(rules);
        assert_eq!(
            did.split_last().map(|(_, rest)| rest),
            Some(&COMMITTED.map(str::to_owned)[..]),
            "{rules:?}"
        );
        assert_eq!(said(&did), [is], "{rules:?}");
    }
}

/// What the focus enters is said as corrected too, and whether it is said at all is a
/// rule's to say. The rules ask nothing that the reads told.
#[test]
fn what_the_focus_enters_is_corrected_with_no_request() {
    let on = "uia-class-name = \"Row\"";
    let said_by = |does: &str| {
        let mut rig = Rig::listening_with(&[APP]);
        begins(&mut rig, &[(on, does)]);
        let did = focused(&mut rig, vec![content(2, "Row")]);
        assert_eq!(did.get(..3), Some(&COMMITTED.map(str::to_owned)[..]));
        said(&did).join("; ")
    };
    // A pane is not announced, and one with a name that is a group is.
    assert_eq!(said_by("set.role = \"pane\"\nclear = \"name\""), "c1");
    assert_eq!(said_by("set.role = \"group\""), "c2 Group; c1");
    assert_eq!(
        said_by("set.role = \"group\"\nset.announced-as-container = false"),
        "c1"
    );
    assert_eq!(
        said_by("set.role = \"group\"\nset.presentation = \"layout\""),
        "c1"
    );
}

/// The rules on six controls above the focus that must ask cost one walk that finds what
/// the listener read and one request for them all; a rule that cannot match costs none.
#[test]
fn the_rules_on_all_that_is_entered_ask_together() {
    let does = "set.name = \"Ruled\"";
    let mut rig = Rig::listening_with(&[APP]);
    begins(
        &mut rig,
        &[("uia-class-name = \"Other\"\nparent.role = \"list\"", does)],
    );
    assert_eq!(
        focused(&mut rig, rows()).get(..3),
        Some(&COMMITTED.map(str::to_owned)[..])
    );

    let mut rig = Rig::listening_with(&[APP]);
    let asks = "uia-class-name = \"Row\"\nparent.automation-id = \"list\"";
    begins(&mut rig, &[(asks, does)]);
    assert_eq!(focused(&mut rig, rows()), ["ask 40 Ancestors"]);
    let did = answers_with(&mut rig, vec![found_above(2..8)]);
    assert_eq!(did, [format!("ask 40 {}", ["PathFrom"; 6].join(" "))]);
    let parent = |id: &str| {
        let id = inputs::has(PropertyId::AutomationId, PropertyValue::Text(id.to_owned()));
        let read = inputs::identified(9, 9, PropertyReads(vec![id]));
        StepOutcome::Done(Done::PathFrom(ReaderPathAnswer::Node(read)))
    };
    let steps = ["", "list", "", "", "", "list"].map(parent);
    let did = answers_with(&mut rig, steps.into());
    let named = [
        "Ruled List",
        "c6 List",
        "c5 List",
        "c4 List",
        "Ruled List",
        "c2 List",
        "c1",
    ];
    assert_eq!(said(&did), named);
}

/// A control that the walk does not find, and one whose walk or question has no answer,
/// is said as the application gave it, and nothing more is asked.
#[test]
fn a_control_that_cannot_be_asked_is_said_as_it_is() {
    let rules = [(
        "uia-class-name = \"Row\"\nparent.missing = false",
        "set.name = \"Ruled\"",
    )];
    let failed = || StepOutcome::Failed(Failure::Call(AppFailure::TimedOut));
    for (walked, asks) in [
        (found_above(5..8), false),
        (failed(), false),
        (found_above(2..3), true),
    ] {
        let mut rig = Rig::listening_with(&[APP]);
        begins(&mut rig, &rules);
        assert_eq!(
            focused(&mut rig, vec![content(2, "Row")]),
            ["ask 40 Ancestors"]
        );
        let mut did = answers_with(&mut rig, vec![walked]);
        if asks {
            assert_eq!(did, ["ask 40 PathFrom"]);
            did = answers_with(&mut rig, vec![failed()]);
        }
        assert_eq!(did.get(..3), Some(&COMMITTED.map(str::to_owned)[..]));
        assert!(!did.iter().any(|line| line.contains("Ruled")), "{did:?}");
    }
}

/// A name copied from the control beside it is that one's own. Where that one is gone the
/// rule changes nothing at all, and one that reads no name leaves none.
#[test]
fn a_text_is_copied_from_a_relative() {
    let rule = (
        "uia-class-name = \"Key\"",
        "set.name = { from = \"previous.name\" }\nset.role = \"button\"",
    );
    let missed = StepOutcome::Done(Done::PathFrom(ReaderPathAnswer::Missed { at: 0 }));
    let failed = StepOutcome::Failed(Failure::Call(AppFailure::TimedOut));
    for (beside, is) in [
        (there(Some("Label")), "Label Button"),
        (there(Some("")), "Button"),
        (missed, "c1"),
        (failed, "c1"),
    ] {
        let (mut rig, did) = focused_by(&[rule]);
        assert_eq!(did, ["ask 40 PathFrom"]);
        let of = format!("{beside:?}");
        let did = answers_with(&mut rig, vec![beside]);
        assert_eq!(said(&did), [is], "{of}");
    }
}

/// A changed name is judged again by the rules, and said where what they make of it is
/// not what was said. The rules are told what the application said.
#[test]
fn a_change_is_said_as_the_rules_correct_it() {
    let (mut rig, did) = focused_by(&[
        (
            "uia-class-name = \"Key\"\nname.prefix = \"c\"",
            "set.name = \"Mine\"",
        ),
        ("name = \"Mine\"", "set.name = \"Twice\""),
    ]);
    assert_eq!(said(&did), ["Mine"]);
    let watch = rig.last(APP);
    assert_eq!(said(&renamed_by(&mut rig, watch, "c2")), [""; 0]);
    assert_eq!(said(&renamed_by(&mut rig, watch, "other")), ["other"]);
    assert_eq!(said(&renamed_by(&mut rig, watch, "c3")), ["Mine"]);
}

/// Rules loaded again are asked of a control as it is next read; until then, and for a
/// container that the next focus shares, what the old ones made stands.
#[test]
fn rules_loaded_again_are_asked_of_the_next_read() {
    let on = "uia-class-name = \"Key\"";
    let (mut rig, did) = focused_by(&[(on, "set.name = \"Old\"")]);
    assert_eq!(said(&did), ["Old"]);
    let watch = rig.last(APP);
    begins(&mut rig, &[(on, "set.name = \"New\"")]);
    let held = |rig: &mut Rig| {
        rig.read(|core| {
            let focus = core.focus.focus_handle().expect("a focus");
            let presented = crate::machinery::object::presented_at(core, &focus.at());
            let presented = presented.expect("it is held");
            presented
                .name()
                .and_then(|name| name.text())
                .map(str::to_owned)
        })
    };
    assert_eq!(held(&mut rig).as_deref(), Some("Old"));
    assert_eq!(said(&renamed_by(&mut rig, watch, "c1")), ["New"]);
    assert_eq!(held(&mut rig).as_deref(), Some("New"));
}

/// A change told while the rules on the one before ask waits for it, and is then read and
/// judged by itself, so what is held and said last is of the last read.
#[test]
fn a_change_told_while_the_rules_ask_waits_its_turn() {
    let (mut rig, did) = focused_by(&[(
        "name.prefix = \"n\"\nprevious.name = \"Label\"",
        "set.name = { from = \"previous.name\" }",
    )]);
    assert_eq!(said(&did), ["c1"]);
    let watch = rig.last(APP);
    assert_eq!(renamed_by(&mut rig, watch, "new"), ["ask 40 PathFrom"]);
    tells_name(&mut rig, watch);
    let did = answers_with(&mut rig, vec![there(Some("Label"))]);
    assert_eq!(said(&did), ["Label"]);
    let did = if did.iter().any(|line| line == "ask 40 Read") {
        did
    } else {
        rig.pass(PUMP_MAX_DELAY).all()
    };
    assert!(did.iter().any(|line| line == "ask 40 Read"), "{did:?}");
    assert_eq!(said(&reads_name(&mut rig, "last")), ["last"]);
}

/// A role or a state that Verbatim cannot say yet is refused as the file loads, by name.
#[test]
fn a_state_that_cannot_be_said_is_refused_by_name() {
    let why = module(&[("name = \"a\"", "add-states = \"clickable\"")]).expect_err("refused");
    assert!(
        why.contains("clickable") && why.contains("not supported"),
        "{why}"
    );
}
