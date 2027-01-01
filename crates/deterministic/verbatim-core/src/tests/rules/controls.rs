//! The rules on controls: what is said of a control they correct, what stays raw, and
//! what they ask.

use super::super::inputs::{self, answers};
use super::super::msaa;
use super::turn::of_app;
use super::*;
use crate::control_behaviours::behaviours::Is;
use crate::features::{NameRead, ParentRead, ValueRead};
use crate::machinery::commands_and_events::commands::AncestryNode;
use crate::machinery::focus::rule_rounds::RuledControl;
use crate::machinery::reducer::CHECK;
use verbatim_control_protocol::{PropertyChange, TextMade};
use verbatim_model::class::NonEmptyString;
use verbatim_model::property::{Attribute, Attributes};
use verbatim_protocol::peer::walk_answers::ReaderPathAnswer;
use verbatim_protocol::peer::{AppFailure, Failure, ReaderOutpostTell, RequestNumber};
use verbatim_rule_types::{Behaviour, Change};

/// What the two requests of an ordinary focus of an element end in, but for its speech.
const COMMITTED: [&str; 3] = [
    "ask 40 Follow",
    "work FocusWindow(Foreground)",
    "stop all speech",
];

/// The element `number` of the program, in a window of its own, of this class.
pub(in crate::tests) fn of_class(number: u64, class: &str) -> NodeRead {
    let class = PropertyValue::Text(class.to_owned());
    of_app(telling(
        inputs::control(number, number),
        PropertyId::ClassName,
        class,
    ))
}

/// A module of rules on the program's elements, each its match and its action.
fn module(rules: &[(&str, &str)]) -> Result<Module, String> {
    module_with("uia", rules, "")
}

/// The same of rules on what is read through `backend`, with the text `more` after them.
pub(in crate::tests) fn module_with(
    backend: &str,
    rules: &[(&str, &str)],
    more: &str,
) -> Result<Module, String> {
    let rules = rules.iter().enumerate().map(|(at, (matched, does))| {
        format!(
            "[[control-rules]]\nid = \"rule-{at}\"\nbackend = \"{backend}\"\n\
             [control-rules.match]\n{matched}\n[control-rules.action]\n{does}\n"
        )
    });
    let text = format!(
        "applications = [\"app40\"]\n{}{more}",
        rules.collect::<String>()
    );
    let loaded = verbatim_extension_rules::load(&text, Origin::BuiltIn, &crate::Core::supported());
    loaded
        .map(|rules| rules.held().0)
        .map_err(|why| format!("{why:?}"))
}

pub(in crate::tests) fn begins(rig: &mut Rig, rules: &[(&str, &str)]) {
    begin_module(rig, module(rules).expect("rules that load"));
}

/// The element 1, of the class "Key", is told as the focus and read below `above`, and
/// found: what Core does then.
pub(in crate::tests) fn focused(rig: &mut Rig, above: Vec<NodeRead>) -> Vec<String> {
    focused_on(rig, 1, above, ReaderCrossingWalkEnd::Exhausted)
}

/// The same of the element `number`, whose walk ended with `end`.
fn focused_on(
    rig: &mut Rig,
    number: u64,
    above: Vec<NodeRead>,
    end: ReaderCrossingWalkEnd,
) -> Vec<String> {
    focused_as(rig, number, of_class(number, "Key"), above, end)
}

/// The same of the element `number` as `read`.
pub(in crate::tests) fn focused_as(
    rig: &mut Rig,
    number: u64,
    read: NodeRead,
    above: Vec<NodeRead>,
    end: ReaderCrossingWalkEnd,
) -> Vec<String> {
    inputs::focuses(rig, number, 1).all();
    let focus = inputs::committed_read(read);
    let steps = [focus, inputs::walk(above, end)];
    let heard = inputs::answered(steps.map(StepOutcome::Done));
    assert_eq!(rig.answer(Peer::Listener, heard).all(), ["ask 40 Read"]);
    inputs::finds(rig, number, 1).all()
}

/// What such a focus by itself does with `rules` in force.
fn focused_by(rules: &[(&str, &str)]) -> (Rig, Vec<String>) {
    let mut rig = Rig::listening_with(&[APP]);
    begins(&mut rig, rules);
    let did = focused(&mut rig, Vec::new());
    (rig, did)
}

/// What is said among `did`.
pub(in crate::tests) fn said(did: &[String]) -> Vec<&str> {
    did.iter()
        .filter_map(|line| line.strip_prefix("say "))
        .collect()
}

/// The element `number` of this class, one that UI Automation has among its content, as
/// what is announced must be.
pub(in crate::tests) fn content(number: u64, class: &str) -> NodeRead {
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
        (
            &[
                (on, "add-states = [\"checked\", \"selected\"]"),
                (on, "remove-states = \"checked\""),
            ],
            "c1 Selected",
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

/// A rule has its way over what a control's behaviour makes of it, as a dialog is said
/// with no value of its own.
#[test]
fn a_rule_corrects_what_a_behaviour_overrides() {
    let nine = PropertyValue::Text("9".to_owned());
    for (rules, value) in [
        (&[][..], None),
        (
            &[("uia-class-name = \"Key\"", "set.value = \"5\"")],
            Some("5"),
        ),
    ] {
        let mut rig = Rig::listening_with(&[APP]);
        begins(&mut rig, rules);
        let dialog = PropertyValue::Role(Role::Dialog);
        let read = telling(of_class(1, "Key"), PropertyId::Role, dialog);
        let read = telling(read, PropertyId::Value, nine.clone());
        let did = focused_as(
            &mut rig,
            1,
            read,
            Vec::new(),
            ReaderCrossingWalkEnd::Exhausted,
        );
        assert_eq!(did.last().map(String::as_str), Some("ask 40 Subtree"));
        let _ = rig.answer(APP, Outcome::NotThere).all();
        let _ = rig.decided();
        let presented = rig.read(|core| {
            let focus = core.focus().focus_handle().expect("a focus");
            let presented = crate::machinery::object::presented_at(core, &focus.at());
            presented.and_then(|it| it.value().map(str::to_owned))
        });
        assert_eq!(presented.as_deref(), value);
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
    let above: Vec<_> = rows().into_iter().chain([content(8, "Other")]).collect();
    assert_eq!(focused(&mut rig, above), ["ask 40 Ancestors"]);
    let walk = rig.steps_asked.concat();
    assert!(walk.contains("most: Some(Steps(6))"), "{walk}");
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

/// An ancestor that the next focus shares is neither asked nor said again, and keeps what
/// the rules made of it.
#[test]
fn an_ancestor_that_the_next_focus_shares_stays_corrected() {
    let mut rig = Rig::listening_with(&[APP]);
    let rule = (
        "uia-class-name = \"Row\"\nprevious.name = \"Label\"",
        "set.name = \"Ruled\"",
    );
    begins(&mut rig, &[rule]);
    let row = rows().remove(0);
    assert_eq!(focused(&mut rig, vec![row]), ["ask 40 Ancestors"]);
    let did = answers_with(&mut rig, vec![found_above(2..3)]);
    assert_eq!(did, ["ask 40 PathFrom"]);
    let did = answers_with(&mut rig, vec![there(Some("Label"))]);
    assert_eq!(said(&did), ["Ruled List", "c1"]);
    let did = focused_on(&mut rig, 3, Vec::new(), ReaderCrossingWalkEnd::Before(1));
    let asked = did.iter().filter(|line| line.starts_with("ask 40 "));
    assert_eq!(asked.collect::<Vec<_>>(), ["ask 40 Follow"], "{did:?}");
    assert_eq!(said(&did), ["c3"]);
    assert_eq!(held_name(&mut rig, 1).as_deref(), Some("Ruled"));
}

/// Of two modules that change one property, the one of the higher layer has its way; of a
/// text, it changes what the lower one left. One for the program is above one for every
/// program, whatever their names, and of one layer they go by name.
#[test]
fn the_module_of_the_higher_layer_has_its_way() {
    let (named, tidied) = (
        "set.name = \"&One\"",
        "transform.name = \"strip-ampersand\"",
    );
    let of = |name: &str, applications: &str, does: &str| {
        let text = format!(
            "applications = {applications}\n[[control-rules]]\nid = \"rule\"\n\
             backend = \"uia\"\n[control-rules.match]\nuia-class-name = \"Key\"\n\
             [control-rules.action]\n{does}\n"
        );
        let supported = crate::Core::supported();
        let loaded = verbatim_extension_rules::load(&text, Origin::BuiltIn, &supported);
        let module = loaded.expect("it loads").held().0;
        let name = ModuleName::new(name).expect("a module's name");
        (name, std::sync::Arc::new(module))
    };
    let app = "[\"app40\"]";
    for (lower, higher, is) in [
        ("set.role = \"button\"", "set.role = \"list\"", "c1 List"),
        ("set.role = \"list\"", "set.role = \"button\"", "c1 Button"),
        (named, tidied, "One"),
        (tidied, named, "&One"),
    ] {
        for (named, programs) in [(["lower", "upper"], app), (["b", "a"], "\"any\"")] {
            let [first, second] = named;
            let modules = [of(first, programs, lower), of(second, app, higher)];
            let mut rig = Rig::listening_with(&[APP]);
            rig.read(|core| {
                let begun = core.rules.begin(BTreeMap::from(modules));
                begun.expect("a generation");
            });
            assert_eq!(
                said(&focused(&mut rig, Vec::new())),
                [is],
                "{named:?} {lower}"
            );
        }
    }
}

/// An MSAA object that gets the focus and one above it are corrected by what their reads
/// told, with no request, each judged by its own ids.
#[test]
fn an_msaa_focus_and_what_it_enters_are_corrected() {
    let (focus, above) = (msaa::client(3), msaa::client(0));
    let rules = [
        (
            "window-class = \"Edit\"\nrole = \"list-item\"\nvalue.missing = true",
            "set.role = \"icon\"",
        ),
        ("is-window-content = true", "set.name = \"Content\""),
        (
            "role = \"list-item\"\nattributes.kind = \"note\"",
            "set.name = \"Noted\"",
        ),
    ];
    let mut rig = Rig::listening_with(&[APP]);
    let module = module_with("msaa", &rules, "").expect("rules that load");
    begin_module(&mut rig, with_rigs_windows(module));
    assert_eq!(msaa::msaa_focus(&mut rig, focus, "Edit"), ["ask 40 Read"]);
    msaa::drawn(&mut rig, 21, focus);
    let of_role = |read, role| {
        let window = PropertyValue::RawWindow(fixtures::raw_window("Edit"));
        let read = telling(of_app(read), PropertyId::RawWindow, window);
        telling(read, PropertyId::Role, PropertyValue::Role(role))
    };
    let above = of_role(msaa::object(30, above, false), Role::Group);
    let above = inputs::walk(vec![above], ReaderCrossingWalkEnd::Exhausted);
    let read = of_role(msaa::object(21, focus, true), Role::ListItem);
    let kind = Attributes([("kind".to_owned(), Attribute::Text("note".to_owned()))].into());
    let kind = PropertyValue::Attributes(kind);
    let mut read = telling(read, PropertyId::Ia2Attributes, kind);
    let address = PropertyId::MsaaAddress;
    read.values.0.retain(|each| each.id != address);
    let read = msaa::ia2(read, Some(focus), 7);
    let did = msaa::answers(&mut rig, vec![inputs::committed_read(read), above]).all();
    assert_eq!(said(&did), ["Content Group", "Noted Icon"], "{did:?}");
    assert!(!did.iter().any(|line| line.starts_with("ask ")), "{did:?}");
}

/// `read`, whose call for `id` failed.
fn failing(mut read: NodeRead, id: PropertyId) -> NodeRead {
    read.values.0.retain(|each| each.id != id);
    let value = Err(AppFailure::Unreadable);
    read.values.0.push(PropertyRead { id, value });
    read
}

/// What a read that failed says to a rule is the same whether Core had read it with the
/// control or a rule asked for it of another ("Missing, empty and unreadable" in
/// `docs/design/extension-rules.md`).
#[test]
fn a_read_that_failed_says_the_same_to_a_rule_however_it_was_made() {
    let asked = |mut rig: Rig, read: NodeRead| {
        let node = ReaderPathAnswer::Node(read);
        let did = answers_with(&mut rig, vec![StepOutcome::Done(Done::PathFrom(node))]);
        said(&did).concat()
    };
    for (id, test) in [
        (PropertyId::Role, "role = \"unknown\""),
        (PropertyId::Name, "name = \"\""),
        (PropertyId::ClassName, "uia-class-name = \"\""),
        (PropertyId::NativeWindow, "is-window-content = false"),
    ] {
        let ruled = |on: &str, read| {
            let mut rig = Rig::listening_with(&[APP]);
            begins(&mut rig, &[(on, "set.name = \"Ruled\"")]);
            let did = focused_as(
                &mut rig,
                1,
                read,
                Vec::new(),
                ReaderCrossingWalkEnd::Exhausted,
            );
            (rig, did)
        };
        let (_, did) = ruled(test, failing(of_class(1, "Key"), id));
        assert!(said(&did).concat().starts_with("Ruled"), "{test}: {did:?}");
        let (rig, did) = ruled(
            &format!("uia-class-name = \"Key\"\nparent.{test}"),
            of_class(1, "Key"),
        );
        assert_eq!(did, ["ask 40 PathFrom"], "{test}");
        let parent = inputs::identified(9, 9, PropertyReads(Vec::new()));
        let said = asked(rig, failing(parent, id));
        assert!(said.starts_with("Ruled"), "parent.{test}: {said}");
    }
    for (id, test) in [
        (PropertyId::Role, "role = \"unknown\""),
        (PropertyId::Name, "name.missing = true"),
        (PropertyId::Ia2Attributes, "attributes.kind.missing = true"),
    ] {
        let ids = msaa::client(3);
        let ruled = |on: &str, failed: Option<PropertyId>| {
            let mut rig = Rig::listening_with(&[APP]);
            let module = module_with("msaa", &[(on, "set.name = \"Ruled\"")], "");
            begin_module(
                &mut rig,
                with_rigs_windows(module.expect("rules that load")),
            );
            assert_eq!(msaa::msaa_focus(&mut rig, ids, "Edit"), ["ask 40 Read"]);
            msaa::drawn(&mut rig, 21, ids);
            let mut read = of_app(msaa::object(21, ids, true));
            read = failed.into_iter().fold(read, failing);
            read.values
                .0
                .retain(|each| each.id != PropertyId::MsaaAddress);
            let read = inputs::committed_read(msaa::ia2(read, Some(ids), 7));
            let above = inputs::walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted);
            let did = msaa::answers(&mut rig, vec![read, above]).all();
            (rig, did)
        };
        let (_, did) = ruled(test, Some(id));
        assert!(said(&did).concat().starts_with("Ruled"), "{test}: {did:?}");
        let (rig, did) = ruled(&format!("states = \"focused\"\nparent.{test}"), None);
        assert_eq!(did, ["ask 40 PathFrom"], "{test}");
        let parent = fixtures::node_read(30, 9, PropertyReads(Vec::new()));
        let parent = msaa::ia2(failing(parent, id), Some(msaa::client(0)), 8);
        let said = asked(rig, parent);
        assert!(said.starts_with("Ruled"), "parent.{test}: {said}");
    }
}

/// Where a request of the rules has no answer at all, the controls are said once, as they
/// were read, and nothing more is asked, of the focus or above it.
#[test]
fn a_request_with_no_answer_leaves_the_controls_as_they_were_read() {
    let of = |class: &str| format!("uia-class-name = \"{class}\"\nprevious.missing = false");
    let (key, row) = (of("Key"), of("Row"));
    let does = "set.name = \"Ruled\"";
    let ends: [fn(&mut Rig) -> Vec<String>; 3] = [
        |rig| rig.answer(APP, Outcome::NotThere).all(),
        |rig| rig.pass(verbatim_model::HANDLING_DEADLINE).all(),
        |rig| rig.step(Input::PipeEnded(rig.generation(APP))).all(),
    ];
    for (rules, asks) in [
        (vec![(&*key, does)], "ask 40 PathFrom"),
        (vec![(&*row, does)], "ask 40 Ancestors"),
        (vec![(&*key, does), (&*row, does)], "ask 40 Ancestors"),
    ] {
        for (at, end) in ends.iter().enumerate() {
            let mut rig = Rig::listening_with(&[APP]);
            begins(&mut rig, &rules);
            assert_eq!(focused(&mut rig, vec![rows().remove(0)]), [asks]);
            let did = end(&mut rig);
            assert_eq!(said(&did), ["c2 List", "c1"], "{asks} {at}: {did:?}");
            let more = ["Read", "Ancestors", "PathFrom"];
            let asked = |line: &String| {
                line.starts_with("ask 40") && more.iter().any(|it| line.contains(it))
            };
            assert!(!did.iter().any(asked), "{asks} {at}: {did:?}");
            let logged = rig.decided();
            let unjudged = logged
                .iter()
                .filter(|line| line.starts_with("rules unjudged"));
            assert_eq!(unjudged.count(), 1, "{asks} {at}: {logged:?}");
            let _ = rig.ended();
        }
    }
}

/// A rule that silences the focus and one that corrects it ask together, in one request.
#[test]
fn a_silence_and_a_correction_ask_together() {
    let silent = "[[event-rules]]\nid = \"silent\"\nbackend = \"uia\"\n\
                  [event-rules.match]\nkind = \"focus\"\nparent.automation-id = \"list\"\n\
                  [event-rules.action]\nevent = \"silent\"\n";
    let rule = (
        "uia-class-name = \"Key\"\nprevious.missing = false",
        "set.name = \"Ruled\"",
    );
    for (id, says) in [("list", None), ("other", Some("Ruled"))] {
        let mut rig = Rig::listening_with(&[APP]);
        let module = module_with("uia", &[rule], silent).expect("rules that load");
        begin_module(&mut rig, module);
        assert_eq!(focused(&mut rig, Vec::new()), ["ask 40 PathFrom PathFrom"]);
        let asked = rig.steps_asked.concat();
        let parent = asked.find("AutomationId").expect("it is asked");
        let previous = asked.find("Previous").expect("it is asked");
        let id = PropertyValue::Text(id.to_owned());
        let read = PropertyReads(vec![inputs::has(PropertyId::AutomationId, id)]);
        let list = Done::PathFrom(ReaderPathAnswer::Node(inputs::identified(9, 9, read)));
        let mut steps = vec![there(None), StepOutcome::Done(list)];
        if parent < previous {
            steps.reverse();
        }
        let did = answers_with(&mut rig, steps);
        assert_eq!(said(&did), says.as_slice(), "{did:?}");
        let silenced = says
            .is_none()
            .then_some("by test silent: left out of announcement");
        assert_eq!(rig.decided(), silenced.as_slice());
        assert_eq!(did.first().map(String::as_str), Some("ask 40 Follow"));
    }
}

/// If the user leaves the program while the rules ask, of the focus, of what is above it
/// or of a change, nothing of it is said.
#[test]
fn a_control_left_while_its_rules_ask_is_not_said() {
    let does = "set.name = \"Ruled\"";
    let leaves = |rig: &mut Rig, asks: &str| {
        rig.decided();
        rig.goes_to(&[3]);
        let did = rig.pass(CHECK * 2).all();
        assert_eq!(said(&did), [""; 0], "{asks}: {did:?}");
        let logged = rig.decided().concat();
        assert!(logged.contains("rules unjudged Left"), "{asks}: {logged}");
    };
    for (class, asks) in [("Key", "ask 40 PathFrom"), ("Row", "ask 40 Ancestors")] {
        let mut rig = Rig::listening_with(&[APP]);
        let on = format!("uia-class-name = \"{class}\"\nprevious.missing = false");
        begins(&mut rig, &[(&*on, does)]);
        assert_eq!(focused(&mut rig, vec![rows().remove(0)]), [asks]);
        leaves(&mut rig, asks);
    }
    let (mut rig, did) = focused_by(&[("name.prefix = \"n\"\nprevious.missing = false", does)]);
    assert_eq!(said(&did), ["c1"]);
    let watch = rig.last(APP);
    assert_eq!(renamed_by(&mut rig, watch, "new"), ["ask 40 PathFrom"]);
    leaves(&mut rig, "a change");
}

/// A control that the walk does not find, or whose walk or question has no answer, is said
/// as the application gave it by a rule that needs the answer, and nothing more is asked.
#[test]
fn a_control_that_cannot_be_asked_is_said_as_it_is() {
    let failed = || StepOutcome::Failed(Failure::Call(AppFailure::TimedOut));
    for (walked, test, asks) in [
        (found_above(5..8), "parent.missing = false", false),
        (failed(), "parent.missing = false", false),
        (found_above(2..3), "parent.missing = true", true),
    ] {
        let case = format!("{walked:?}");
        let mut rig = Rig::listening_with(&[APP]);
        let on = format!("uia-class-name = \"Row\"\n{test}");
        begins(&mut rig, &[(&on, "set.name = \"Ruled\"")]);
        let above = vec![rows().remove(0)];
        assert_eq!(focused(&mut rig, above), ["ask 40 Ancestors"]);
        let mut did = answers_with(&mut rig, vec![walked]);
        assert_eq!(did == ["ask 40 PathFrom"], asks, "{case}: {did:?}");
        if asks {
            did = answers_with(&mut rig, vec![failed()]);
        }
        assert_eq!(did.get(..3), Some(&COMMITTED.map(str::to_owned)[..]));
        assert_eq!(said(&did), ["c2 List", "c1"], "{case}");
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

/// A level copied from the control's own value is said where that is a number, and
/// any other text gives none.
#[test]
fn a_level_is_copied_from_a_text_that_is_a_number() {
    for (value, is) in [(" 5 ", "c1  5  Level(5)"), ("five", "c1 five")] {
        let mut rig = Rig::listening_with(&[APP]);
        let rule = (
            "uia-class-name = \"Key\"",
            "set.level = { from = \"value\" }",
        );
        begins(&mut rig, &[rule]);
        let value = PropertyValue::Text(value.to_owned());
        let read = telling(of_class(1, "Key"), PropertyId::Value, value);
        let whole = ReaderCrossingWalkEnd::Exhausted;
        let did = focused_as(&mut rig, 1, read, Vec::new(), whole);
        assert_eq!(said(&did), [is]);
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

/// A changed value that a rule clears is not said, though the change is read.
#[test]
fn a_changed_value_that_a_rule_clears_is_not_said() {
    for (does, expected) in [
        ("set.name = \"Mine\"", &["5"][..]),
        ("clear = \"value\"", &[]),
    ] {
        let (mut rig, _) = focused_by(&[("uia-class-name = \"Key\"", does)]);
        let watch = rig.last(APP);
        let tell = ReaderOutpostTell::Uia(fixtures::uia(fixtures::changed(PropertyId::Value), 7));
        rig.followed(APP, watch, tell).nothing();
        assert_eq!(rig.pass(PUMP_MAX_DELAY), ["ask 40 Read"]);
        let value = PropertyValue::Text("5".to_owned());
        let read = answers::<ValueRead>([inputs::has(PropertyId::Value, value)]);
        let read = Done::Read(inputs::identified(1, 1, read));
        let did = answers_with(&mut rig, vec![StepOutcome::Done(read)]);
        assert_eq!(said(&did), expected, "{does}");
    }
}

/// Rules loaded again are asked of the focus as it is next read; until then what the old
/// ones made of it stands.
#[test]
fn rules_loaded_again_are_asked_of_the_next_read() {
    let on = "uia-class-name = \"Key\"";
    let (mut rig, did) = focused_by(&[(on, "set.name = \"Old\"")]);
    assert_eq!(said(&did), ["Old"]);
    let watch = rig.last(APP);
    begins(&mut rig, &[(on, "set.name = \"New\"")]);
    assert_eq!(held_name(&mut rig, 0).as_deref(), Some("Old"));
    assert_eq!(said(&renamed_by(&mut rig, watch, "c1")), ["New"]);
    assert_eq!(held_name(&mut rig, 0).as_deref(), Some("New"));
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
    assert_eq!(did, ["say Label"]);
    // The pump that it asked for has its time from the end of the job before.
    assert_eq!(rig.pass(PUMP_MAX_DELAY), ["ask 40 Read"]);
    assert_eq!(said(&reads_name(&mut rig, "last")), ["last"]);
}

/// The name that the control `above` steps above the focus is held with, itself at none.
fn held_name(rig: &mut Rig, above: usize) -> Option<String> {
    rig.read(move |core| {
        let (at, _) = core.focus().ancestry_behaviours().swap_remove(above);
        let at = match at {
            AncestryNode::Focus(focus) => focus.at(),
            AncestryNode::Ancestor(at) => at,
        };
        let held = crate::machinery::object::presented_at(core, &at).expect("it is held");
        held.name().and_then(|name| name.text()).map(str::to_owned)
    })
}

/// The behaviours of the control `above` steps above the focus, itself at none.
fn behaviours(rig: &mut Rig, above: usize) -> Vec<Is> {
    rig.read(move |core| {
        let held = core.focus().ancestry_behaviours();
        let (_, composed) = held.get(above).expect("it is held");
        composed.behaviours().iter().collect()
    })
}

/// A control that a rule makes a dialog has its text read just when one that says it is a
/// dialog has, and one that a rule takes that from has none read.
#[test]
fn a_dialog_by_a_rule_is_read_as_any_dialog_is() {
    let did = |role, does: Option<&str>| {
        let mut rig = Rig::listening_with(&[APP]);
        if let Some(does) = does {
            begins(&mut rig, &[("uia-class-name = \"Row\"", does)]);
        }
        let row = content(2, "Row");
        let row = telling(row, PropertyId::Role, PropertyValue::Role(role));
        focused(&mut rig, vec![row])
    };
    let dialog = did(Role::Dialog, None);
    assert_eq!(
        dialog.last().map(String::as_str),
        Some("ask 40 Read Subtree")
    );
    let made = "set.role = \"dialog\"\nadd-behaviours = \"dialog\"";
    assert_eq!(did(Role::Pane, Some(made)), dialog);
    // The role alone brings no text.
    let none = did(Role::Pane, Some("set.role = \"dialog\""));
    assert_eq!(said(&none), ["c2 Dialog", "c1"]);
    let taken = did(Role::Dialog, Some("remove-behaviours = \"dialog\""));
    assert_eq!(taken, none);
}

/// The behaviours that a rule gives the focus stand while a change makes the rule match no
/// more, or match only then, and for those alone no rule is asked again.
#[test]
fn a_control_keeps_the_behaviours_it_was_read_with() {
    let named = |name: &str| format!("uia-class-name = \"Key\"\nname = \"{name}\"");
    let (first, second) = (named("c1"), named("c2"));
    let beside = format!("{second}\nprevious.role = \"button\"");
    let (mut rig, did) = focused_by(&[
        (&first, "add-behaviours = \"tree-view-item\""),
        (
            &second,
            "add-behaviours = \"dialog\"\nset.description = \"d\"",
        ),
        (&beside, "add-behaviours = \"progress-bar\""),
    ]);
    assert_eq!(said(&did), ["c1"]);
    assert_eq!(behaviours(&mut rig, 0), [Is::TreeViewItem]);
    let watch = rig.last(APP);
    assert_eq!(said(&renamed_by(&mut rig, watch, "c2")), ["c2"]);
    assert_eq!(behaviours(&mut rig, 0), [Is::TreeViewItem]);
    let told = rig.read(|core| {
        let focus = core.focus().focused().map(RuledControl::changed_by);
        focus
            .expect("a focus")
            .into_iter()
            .map(|by| by.change)
            .collect::<Vec<_>>()
    });
    let described = NonEmptyString::new("d".to_owned()).expect("a text");
    assert_eq!(
        told,
        [
            PropertyChange::Behaviour(Behaviour::TreeViewItem, Change::Add),
            PropertyChange::Description(TextMade::Is(described)),
        ]
    );
}

/// One rule can put one kind of editable text in place of the other, whichever it adds.
#[test]
fn a_rule_puts_one_kind_of_editable_text_in_place_of_the_other() {
    let (with, without) = ("editable-text", "editable-text-without-selection-events");
    for (adds, removes, has) in [
        (
            with,
            without,
            &[Is::EditableText, Is::SelectionDetected][..],
        ),
        (without, with, &[Is::EditableText]),
    ] {
        let does = format!("add-behaviours = \"{adds}\"\nremove-behaviours = \"{removes}\"");
        let mut rig = Rig::listening_with(&[APP]);
        begins(&mut rig, &[("uia-class-name = \"Row\"", &does)]);
        focused(&mut rig, vec![content(2, "Row")]);
        assert_eq!(behaviours(&mut rig, 1), has, "{adds}");
    }
}

/// The version `text` as a reader's answer carries it, which its message refuses for a
/// text that is none.
pub(super) fn version(text: &str) -> Result<PropertyValue, serde_json::Error> {
    serde_json::from_value(serde_json::json!({ "Version": text }))
}

/// The version of a program is asked of a window of it, once for all that a focus enters,
/// and kept. A read that failed is neither a version nor its absence, and the next focus
/// asks again.
#[test]
fn the_version_of_a_program_is_asked_once_and_kept() {
    assert!(version("not one").is_err());
    let rules = [
        (
            "uia-class-name = [\"Key\", \"Row\"]\napplication-version.at-least = \"16\"",
            "set.name = \"New\"",
        ),
        (
            "uia-class-name = \"Key\"\napplication-version.missing = true",
            "set.name = \"None\"",
        ),
    ];
    let told = |value| {
        let id = PropertyId::ApplicationVersion;
        let read = fixtures::msaa_read(50, 1, PropertyReads(vec![PropertyRead { id, value }]));
        vec![StepOutcome::Done(Done::Read(read))]
    };
    let version = |text| Ok(Some(version(text).unwrap()));
    let text = PropertyValue::Text("16.2".to_owned());
    for (value, first, next, logged) in [
        (version("16.2"), ["New List", "New"], Some("New"), &[][..]),
        (version("15.9"), ["c2 List", "c1"], Some("c3"), &[]),
        (Ok(None), ["c2 List", "None"], Some("None"), &[]),
        (Err(AppFailure::Unreadable), ["c2 List", "c1"], None, &[]),
        (
            Ok(Some(text)),
            ["c2 List", "c1"],
            None,
            &[
                "malformed 40.1 Some(Properties)",
                "rules unjudged Malformed",
            ],
        ),
    ] {
        let mut rig = Rig::listening_with(&[APP]);
        begins(&mut rig, &rules);
        let row = rows().remove(0);
        assert_eq!(focused(&mut rig, vec![row]), ["ask 40 Ancestors"]);
        let did = answers_with(&mut rig, vec![found_above(2..3)]);
        assert_eq!(did, ["ask 40 Read"], "{value:?}");
        let asked = rig.steps_asked.concat();
        assert!(asked.contains("ApplicationVersion"), "{asked}");
        let did = answers_with(&mut rig, told(value.clone()));
        assert_eq!(said(&did), first, "{value:?}");
        assert_eq!(rig.decided(), logged);
        let did = focused_on(&mut rig, 3, Vec::new(), ReaderCrossingWalkEnd::Before(1));
        match next {
            Some(next) => assert_eq!(said(&did), [next], "{value:?}"),
            None => assert_eq!(did, ["ask 40 Read"], "{value:?}"),
        }
    }
}
