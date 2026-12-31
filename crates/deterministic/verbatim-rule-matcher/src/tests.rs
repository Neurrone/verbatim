use std::collections::BTreeSet;

use verbatim_model::objects::objid;
use verbatim_model::property::Attribute;
use verbatim_model::{Backend, ProgramVersion, Role, State};
use verbatim_rule_types::{
    ChildCount, ControlFlag, FocusFlag, MsaaKind, OneStep, Pattern, Property, SpokenText, Text,
    UiaPlainKind,
};

use super::*;
use verbatim_extension_rules::{Module, Supported, load};

mod early;
mod rounds;
mod windows;

/// A control by its number, or one that nothing tells from another.
type Id = Option<u64>;

fn same(one: &Id, other: &Id) -> bool {
    one.is_some() && one == other
}

type Table = super::Table<Id, u64>;

/// The first control of a table without a focus.
const OWN: ControlNumber = ControlNumber(0);
const NAME: Ask = Ask::Text(Text::Name);

fn keys(of: &Id) -> Vec<u64> {
    of.iter().copied().collect()
}

/// The table of control 0, with no focus.
fn table() -> Table {
    let mut table = Table::new(Answer::Is(22_631), keys, same, None);
    assert_eq!(table.control(Some(0)), OWN);
    table
}

fn module(kind: &str, backend: &str, matched: &str, action: &str) -> Module {
    let text = format!(
        "applications = [\"a\"]\n[[{kind}]]\nid = \"a\"\n{backend}\n[{kind}.match]\n{matched}\n\
         [{kind}.action]\n{action}\n"
    );
    load(&text, Origin::BuiltIn, &Supported::whole_format())
        .unwrap_or_else(|refusals| panic!("{refusals:#?}"))
}

/// What the table says of an MSAA control rule.
fn control(table: &Table, matched: &str, action: &str) -> Outcome<Copied> {
    let module = module("control-rules", "backend = \"msaa\"", matched, action);
    let rule = &module.control_rules.first().unwrap().rule;
    Judge::new(table, Origin::BuiltIn).control(OWN, rule, Backend::Msaa)
}

/// The same of a match alone.
fn matched(table: &Table, matched: &str) -> Outcome<()> {
    match control(table, matched, "clear = \"name\"") {
        Outcome::Matched(_) => Outcome::Matched(()),
        Outcome::Not => Outcome::Not,
        Outcome::Unjudged(why) => Outcome::Unjudged(why),
        Outcome::Open(questions) => Outcome::Open(questions),
    }
}

fn asks<T: std::fmt::Debug>(outcome: Outcome<T>) -> BTreeSet<Question> {
    open(outcome).iter().collect()
}

fn open<T: std::fmt::Debug>(outcome: Outcome<T>) -> Questions {
    match outcome {
        Outcome::Open(questions) => questions,
        other => panic!("not open: {other:?}"),
    }
}

fn role(role: Role) -> Told {
    Told::Role(Answer::Is(role))
}

fn name(name: &str) -> Told {
    Told::Text(Text::Name, Answer::Is(Some(name.to_owned())))
}

fn states(states: &[State]) -> Told {
    Told::States(Answer::Is(states.iter().copied().collect()))
}

/// A way with the facts wanted there.
fn way(from: ControlNumber, way: Way, there: &[Ask]) -> BTreeSet<Question> {
    let there = there.iter().map(|ask| Question::There(from, way, *ask));
    there.chain([Question::Way(from, way)]).collect()
}

const CHILDREN: Way = Way::Many(Many::Children);

#[test]
fn missing_empty_unreadable_and_open_are_four_things() {
    let given = |answer: Option<Answer<Option<String>>>| {
        let mut table = table();
        table.tell(OWN, role(Role::List));
        if let Some(answer) = answer {
            table.tell(OWN, Told::Text(Text::Name, answer));
        }
        table
    };
    let is = |text: &str| Some(Answer::Is(Some(text.to_owned())));
    // Each name, with whether `missing`, `blank`, `= ""` and `= "a"` hold.
    let answered = [
        (Some(Answer::Is(None)), [true, true, false, false]),
        (is(""), [false, true, true, false]),
        (is(" \u{a0}\t"), [false, true, false, false]),
        (is("a"), [false, false, false, true]),
        (Some(Answer::Unreadable), [false; 4]),
    ];
    let tests = [
        "name.missing = true",
        "name.blank = true",
        "name = \"\"",
        "name = \"a\"",
    ];
    // Around a test that is `$0`: what it gives if the test holds, and if not.
    let around = [
        ("$0", true, false),
        ("not.$0", false, true),
        ("role = \"list\"\n$0", true, false),
        ("any-of = [{ $0 }, { role = \"button\" }]", true, false),
        ("any-of = [{ $0 }, { role = \"list\" }]", true, true),
        ("all-of = [{ $0 }, { role = \"list\" }]", true, false),
        ("all-of = [{ $0 }, { role = \"button\" }]", false, false),
        ("not.all-of = [{ $0 }, { role = \"list\" }]", false, true),
        ("not.any-of = [{ $0 }, { role = \"button\" }]", false, true),
    ];
    let verdict = |is| {
        if is {
            Outcome::Matched(())
        } else {
            Outcome::Not
        }
    };
    for (shape, if_holds, if_not) in around {
        for (at, test) in tests.iter().enumerate() {
            let text = shape.replace("$0", test);
            for (answer, holds) in &answered {
                let expected = verdict(if holds[at] { if_holds } else { if_not });
                assert_eq!(
                    matched(&given(answer.clone()), &text),
                    expected,
                    "{text}, {answer:?}"
                );
            }
            // Open decides nothing, but where the other part decides alone.
            let open = matched(&given(None), &text);
            if if_holds == if_not {
                assert_eq!(open, verdict(if_holds), "{text}");
            } else {
                assert_eq!(asks(open), [Question::Fact(OWN, NAME)].into(), "{text}");
            }
        }
    }
}

#[test]
fn a_missing_attribute_passes_no_test_of_its_text() {
    let mut told = table();
    let parts = [("a".to_owned(), "b".to_owned())];
    let attributes = [
        ("tag".to_owned(), Attribute::Text("p".to_owned())),
        ("formula".to_owned(), Attribute::Parts(parts.into())),
    ];
    told.tell(OWN, Told::Attributes(Answer::Is(attributes.into())));
    let mut unreadable = table();
    unreadable.tell(OWN, Told::Attributes(Answer::Unreadable));
    for (test, is, is_unreadable) in [
        ("attributes.tag = \"p\"", true, false),
        ("attributes.level = \"\"", false, false),
        ("attributes.level.missing = true", true, false),
        ("attributes.level.blank = true", true, false),
        ("attributes.tag.missing = false", true, true),
        ("attributes.formula = \"b\"", false, false),
        ("attributes.formula.missing = true", false, false),
        ("attributes.formula.blank = true", false, false),
    ] {
        assert_eq!(matched(&told, test) == Outcome::Matched(()), is, "{test}");
        let unreadable = matched(&unreadable, test) == Outcome::Matched(());
        assert_eq!(unreadable, is_unreadable, "{test}");
    }
}

#[test]
fn each_test_of_a_text_passes_the_texts_it_says() {
    let mut table = table();
    table.tell(OWN, name("a quick fox"));
    for (test, is) in [
        ("name = [\"a\", \"a quick fox\"]", true),
        ("name = \"a quick\"", false),
        ("name.prefix = [\"b\", \"a qui\"]", true),
        ("name.prefix = \"quick\"", false),
        ("name.contains = [\"b\", \"ick f\"]", true),
        ("name.contains = \"slow\"", false),
        ("name.has-word = [\"slow\", \"quick\"]", true),
        ("name.has-word = \"qui\"", false),
        ("name = { prefix = \"a\", contains = \"slow\" }", false),
    ] {
        assert_eq!(matched(&table, test) == Outcome::Matched(()), is, "{test}");
    }
}

/// `at-least` takes the number or the version it names, and `below` does not.
#[test]
fn a_bound_is_in_at_least_and_not_in_below() {
    let mut table = table();
    let version = ProgramVersion::written("16.0.1");
    table.tell(OWN, Told::ApplicationVersion(Answer::Is(version)));
    table.tell(OWN, role(Role::List));
    for (test, is) in [
        ("application-version.at-least = \"16.0.1\"", true),
        ("application-version.at-least = \"16.0.2\"", false),
        ("application-version.below = \"16.0.1\"", false),
        ("application-version.below = \"16.0.2\"", true),
        ("windows-build.at-least = 22631", true),
        ("windows-build.at-least = 22632", false),
        ("windows-build.below = 22631", false),
        ("windows-build.below = 22632", true),
    ] {
        let rule = format!("role = \"list\"\n{test}");
        assert_eq!(matched(&table, &rule) == Outcome::Matched(()), is, "{test}");
    }
}

/// Each pattern is a fact of its own, so a set of them is tested apart from
/// [`a_set_is_tested_whole`].
#[test]
fn a_set_of_patterns_is_tested_whole() {
    let mut table = table();
    table.tell(OWN, role(Role::List));
    for (pattern, is) in [
        (Pattern::Value, true),
        (Pattern::Text, true),
        (Pattern::Selection, false),
        (Pattern::Table, false),
    ] {
        table.tell(OWN, Told::Supports(pattern, Answer::Is(is)));
    }
    for (test, is) in [
        ("any-of = [\"selection\", \"value\"]", true),
        ("any-of = [\"selection\", \"table\"]", false),
        ("all-of = [\"value\", \"text\"]", true),
        ("all-of = [\"value\", \"selection\"]", false),
    ] {
        let rule = format!("role = \"list\"\nsupports.{test}");
        let module = module(
            "control-rules",
            "backend = \"uia\"",
            &rule,
            "clear = \"name\"",
        );
        let rule = &module.control_rules.first().unwrap().rule;
        let judged = Judge::new(&table, Origin::BuiltIn).control(OWN, rule, Backend::Uia);
        assert_eq!(matches!(judged, Outcome::Matched(_)), is, "{test}");
    }
}

#[test]
fn a_set_is_tested_whole() {
    let mut table = table();
    table.tell(OWN, states(&[State::Focused, State::Selected]));
    for (test, is) in [
        ("states.any-of = [\"checked\", \"focused\"]", true),
        ("states.any-of = [\"checked\", \"busy\"]", false),
        ("states.all-of = [\"selected\", \"focused\"]", true),
        ("states.all-of = [\"selected\", \"checked\"]", false),
    ] {
        assert_eq!(matched(&table, test) == Outcome::Matched(()), is, "{test}");
    }
}

#[test]
fn the_cheaper_is_asked_first() {
    let rule = "application-version.below = \"2\"\nname = \"a\"\nrole = \"list\"\n\
                parent.role = \"window\"\nchild-count = 1";
    let mut table = table();
    let own = [Question::Fact(OWN, NAME), Question::Fact(OWN, Ask::Role)];
    assert_eq!(asks(matched(&table, rule)), own.into());

    table.tell(OWN, role(Role::List));
    let mut no_longer_possible = table.clone();
    no_longer_possible.tell(OWN, name("b"));
    assert_eq!(matched(&no_longer_possible, rule), Outcome::Not);

    table.tell(OWN, name("a"));
    let parent = Way::One(OneStep::Parent);
    let relatives = asks(matched(&table, rule));
    let mut expected = way(OWN, parent, &[Ask::Role]);
    let counted: Vec<Question> = relatives.difference(&expected).copied().collect();
    let [Question::Way(OWN, Way::Many(Many::ChildrenPast(count)))] = counted[..] else {
        panic!("{relatives:?}");
    };
    assert_eq!(count.get(), 1);
    expected.extend(counted);
    assert_eq!(relatives, expected);

    let above = table.reach(OWN, OneStep::Parent, Some(Some(1))).unwrap();
    table.tell(above, role(Role::Window));
    table.list(OWN, Many::ChildrenPast(count), [Some(2)], End::Whole);
    let version = Question::Fact(OWN, Ask::ApplicationVersion);
    assert_eq!(asks(matched(&table, rule)), [version].into());

    let version = |text| Told::ApplicationVersion(Answer::Is(ProgramVersion::written(text)));
    let mut newer = table.clone();
    newer.tell(OWN, version("2.0"));
    assert_eq!(matched(&newer, rule), Outcome::Not);
    table.tell(OWN, version("1.9"));
    assert_eq!(matched(&table, rule), Outcome::Matched(()));
}

#[test]
fn a_path_is_asked_a_step_at_a_time() {
    let mut table = table();
    let rule = "role = \"list\"\nnext.first-child.name = \"a\"\nnext.role = \"button\"";
    table.tell(OWN, role(Role::List));
    let next = Way::One(OneStep::Next);
    assert_eq!(asks(matched(&table, rule)), way(OWN, next, &[Ask::Role]));
    let after = table.reach(OWN, OneStep::Next, Some(Some(1))).unwrap();
    table.tell(after, role(Role::Button));
    let first = Way::One(OneStep::FirstChild);
    assert_eq!(asks(matched(&table, rule)), way(after, first, &[NAME]));
    // The button is there, and no longer answers.
    let mut gone = table.clone();
    let questions = open(matched(&gone, rule));
    gone.round(questions, |_, _| {});
    assert_eq!(matched(&gone, rule), Outcome::Not);
    let missing = "role = \"list\"\nnext.first-child.missing = true";
    assert_eq!(matched(&gone, missing), Outcome::Not);
    let mut without = table.clone();
    without.reach(after, OneStep::FirstChild, None);
    assert_eq!(matched(&without, rule), Outcome::Not);
    assert_eq!(matched(&without, missing), Outcome::Matched(()));

    let child = table.reach(after, OneStep::FirstChild, Some(Some(2)));
    table.tell(child.unwrap(), name("a"));
    assert_eq!(matched(&table, rule), Outcome::Matched(()));
    assert_eq!(matched(&table, missing), Outcome::Not);
}

#[test]
fn conditions_in_one_table_are_of_one_child() {
    let mut table = table();
    table.tell(OWN, role(Role::List));
    let children = table.list(OWN, Many::Children, [Some(1), Some(2)], End::Whole);
    table.tell(children[0], role(Role::ListItem));
    table.tell(children[0], states(&[]));
    table.tell(children[1], role(Role::Button));
    let of_one = "role = \"list\"\nchild.role = \"list-item\"\nchild.states = \"focused\"";
    let of_two = "role = \"list\"\nchild.role = \"list-item\"\n\
                  any-of = [{ child.states = \"focused\" }, { child.states = \"selected\" }]";
    // The second child is a button, whatever its states.
    assert_eq!(matched(&table, of_one), Outcome::Not);
    let second = Question::Fact(children[1], Ask::States);
    assert_eq!(asks(matched(&table, of_two)), [second].into());
    table.tell(children[1], states(&[State::Focused]));
    assert_eq!(matched(&table, of_two), Outcome::Matched(()));
}

#[test]
fn the_first_child_that_fits_is_the_one_an_action_names() {
    let rule = "role = \"list\"\nchild.role = \"button\"";
    let action = "set.name = { from = \"child.name\" }";
    let mut table = table();
    table.tell(OWN, role(Role::List));
    // The name is not asked of every child, only of the one found.
    assert_eq!(
        asks(control(&table, rule, action)),
        way(OWN, CHILDREN, &[Ask::Role])
    );
    let children = table.list(OWN, Many::Children, [1, 2, 3].map(Some), End::Whole);
    table.tell(children[0], role(Role::Link));
    table.tell(children[2], role(Role::Button));
    let roles = Question::Fact(children[1], Ask::Role);
    assert_eq!(asks(control(&table, rule, action)), [roles].into());
    table.tell(children[1], role(Role::Button));
    let named = Question::Fact(children[1], NAME);
    assert_eq!(asks(control(&table, rule, action)), [named].into());
    table.tell(children[1], name("a"));
    let copied = Copied {
        texts: [(SpokenText::Name, Some("a".to_owned()))].into(),
        level: None,
    };
    assert_eq!(control(&table, rule, action), Outcome::Matched(copied));
}

#[test]
fn a_copy_is_its_source_or_the_rule_does_nothing() {
    let rule = "role = \"list\"";
    let action = "set.name = { from = \"previous.name\" }\nset.level = { from = \"value\" }";
    let mut table = table();
    let role_first = Question::Fact(OWN, Ask::Role);
    assert_eq!(asks(control(&table, rule, action)), [role_first].into());
    table.tell(OWN, role(Role::List));
    // Every source at once.
    let previous = Way::One(OneStep::Previous);
    let mut expected = way(OWN, previous, &[NAME]);
    expected.insert(Question::Fact(OWN, Ask::Text(Text::Value)));
    assert_eq!(asks(control(&table, rule, action)), expected);

    let value = Told::Text(Text::Value, Answer::Is(Some("3".to_owned())));
    table.tell(OWN, value);
    let mut without = table.clone();
    without.reach(OWN, OneStep::Previous, None);
    assert_eq!(control(&without, rule, action), Outcome::Not);
    let before = table.reach(OWN, OneStep::Previous, Some(Some(1))).unwrap();
    for (answer, expected) in [
        (Answer::Unreadable, None),
        (Answer::Is(None), Some(None)),
        (Answer::Is(Some(String::new())), Some(Some(""))),
        (Answer::Is(Some("a".to_owned())), Some(Some("a"))),
    ] {
        let mut table = table.clone();
        table.tell(before, Told::Text(Text::Name, answer));
        let expected = expected.map_or(Outcome::Not, |name| {
            Outcome::Matched(Copied {
                texts: [(SpokenText::Name, name.map(str::to_owned))].into(),
                level: Some("3".to_owned()),
            })
        });
        assert_eq!(control(&table, rule, action), expected);
    }
}

/// A notification of this activity.
fn notified(activity: &str) -> Happened {
    Happened::UiaNotification {
        activity: activity.to_owned(),
    }
}

const FOCUS: Happened = Happened::Msaa {
    kind: MsaaKind::Focus,
    object_id: objid::CLIENT,
    child_id: 0,
};

/// What the table says of a rule on an MSAA focus.
fn on_focus(table: &Table, matched: &str, action: &str) -> Outcome<()> {
    let module = on_a_focus(matched, action);
    let rule = module.event_rules.first().unwrap().rule.rule();
    Judge::new(table, Origin::BuiltIn).event(OWN, rule, &FOCUS)
}

fn on_a_focus(matched: &str, action: &str) -> Module {
    let matched = format!("kind = \"focus\"\n{matched}");
    module("event-rules", "backend = \"msaa\"", &matched, action)
}

/// Where a rule that gives such a focus away has it go.
fn redirected(table: &Table, matched: &str, action: &str) -> Outcome<ControlNumber> {
    let module = on_a_focus(matched, action);
    let rule = module.event_rules.first().unwrap().rule.rule();
    let rule = Redirect::of(rule).unwrap();
    Judge::new(table, Origin::BuiltIn).redirect(OWN, rule, &FOCUS)
}

#[test]
fn only_a_flag_read_on_demand_waits_for_the_other_facts() {
    let rule = "role = \"list\"\nis-window-content = true\nfocus-inside = true";
    let mut table = table();
    let content = ControlFlag::IsWindowContent;
    let inside = FocusFlag::FocusInside;
    let asked = |table: &Table| asks(on_focus(table, rule, "event = \"refuse\""));
    let first = [Ask::Role, Ask::Flag(content)].map(|ask| Question::Fact(OWN, ask));
    assert_eq!(asked(&table), first.into());
    table.tell(OWN, role(Role::List));
    table.tell(OWN, Told::Flag(content, Answer::Is(true)));
    let last = Question::Fact(OWN, Ask::Focus(inside));
    assert_eq!(asked(&table), [last].into());
}

#[test]
fn a_redirect_needs_its_target() {
    let action = "redirect-focus = \"ancestor.first-child\"";
    let rule = "role = \"list\"\nancestor.role = \"menu\"";
    let mut table = table();
    table.tell(OWN, role(Role::List));
    let ancestors = Way::Many(Many::Ancestors);
    assert_eq!(
        asks(redirected(&table, rule, action)),
        way(OWN, ancestors, &[Ask::Role])
    );
    let above = table.list(OWN, Many::Ancestors, [Some(1), Some(2)], End::Whole);
    table.tell(above[0], role(Role::Pane));
    table.tell(above[1], role(Role::Menu));
    let first = Way::One(OneStep::FirstChild);
    let from_menu = asks(redirected(&table, rule, action));
    assert_eq!(from_menu, way(above[1], first, &[]));
    let mut without = table.clone();
    without.reach(above[1], OneStep::FirstChild, None);
    assert_eq!(redirected(&without, rule, action), Outcome::Not);
    assert_eq!(on_focus(&without, rule, action), Outcome::Not);
    let target = table.reach(above[1], OneStep::FirstChild, Some(Some(3)));
    let target = target.unwrap();
    assert_eq!(redirected(&table, rule, action), Outcome::Matched(target));
}

/// An active child: a list's button that is focused or selected gets the
/// focus.
const ACTIVE: (&str, &str) = ("role = \"list\"", "redirect-focus = \"active-child\"");

fn active(table: &Table) -> Outcome<ControlNumber> {
    redirected(table, ACTIVE.0, ACTIVE.1)
}

#[test]
fn a_named_child_counts_only_as_a_child_that_says_it_is_active() {
    let mut table = table();
    table.tell(OWN, role(Role::List));
    let [focus, selection] = [NamedBy::Focus, NamedBy::Selection].map(Way::Named);
    let mut both = way(OWN, focus, &[Ask::States]);
    both.extend(way(OWN, selection, &[Ask::States]));
    assert_eq!(asks(active(&table)), both);

    let child = |child, parent| {
        let child = Some(child);
        Some(NamedChild { child, parent })
    };
    // Its first answer is another control's child, its second an own one.
    let mut named = table.clone();
    let none = named.name(OWN, NamedBy::Focus, child(1, Some(Some(9))));
    assert_eq!(none, None);
    let own = named.name(OWN, NamedBy::Selection, child(2, Some(Some(0))));
    let own = own.unwrap();
    let is_active = Question::Fact(own, Ask::States);
    assert_eq!(asks(active(&named)), [is_active].into());
    let mut selected = named.clone();
    selected.tell(own, states(&[State::Selected]));
    assert_eq!(active(&selected), Outcome::Matched(own));

    // Neither counts, so the list decides.
    named.tell(own, states(&[]));
    let to_active = Way::Many(Many::ChildrenToActive);
    assert_eq!(asks(active(&named)), way(OWN, to_active, &[Ask::States]));
    let children = [Some(2), Some(3)];
    let children = named.list(OWN, Many::ChildrenToActive, children, End::More);
    assert_eq!(children[0], own);
    named.tell(children[1], states(&[State::Focused]));
    assert_eq!(active(&named), Outcome::Matched(children[1]));

    // A parent that is not told, or that nothing tells from another, is none.
    for parent in [None, Some(None)] {
        assert_eq!(
            table.clone().name(OWN, NamedBy::Focus, child(1, parent)),
            None
        );
    }
}

/// A list of `count` buttons, whose last one alone is named.
fn list_of(count: u64, end: End) -> Table {
    let mut table = table();
    table.tell(OWN, role(Role::List));
    let found = (1..=count).map(Some);
    let children = table.list(OWN, Many::Children, found, end);
    for child in &children {
        table.tell(*child, role(Role::Button));
        table.tell(*child, name(""));
    }
    table
}

#[test]
fn a_rule_looks_at_1000_other_controls_and_no_more() {
    let any = "role = \"list\"\nchild.role = \"button\"";
    let none = "role = \"list\"\nchild.role = \"link\"";
    let no_link = "role = \"list\"\nnot.child.role = \"link\"";
    let at_limit = list_of(1000, End::Whole);
    assert_eq!(matched(&at_limit, none), Outcome::Not);
    assert_eq!(matched(&at_limit, no_link), Outcome::Matched(()));
    // One more, whether it is in the table or not.
    for over in [list_of(1000, End::More), list_of(1001, End::Whole)] {
        // The first that matches ends the search.
        assert_eq!(matched(&over, any), Outcome::Matched(()));
        assert_eq!(matched(&over, none), Outcome::Unjudged(Unjudged::OverLimit));
        assert_eq!(
            matched(&over, no_link),
            Outcome::Unjudged(Unjudged::OverLimit)
        );
    }
    // All a rule's paths together, each control once and its own never.
    let mut table = at_limit;
    let parent = "\nparent.role = \"window\"";
    let next = "\nnext.role = \"window\"";
    let above = table.reach(OWN, OneStep::Parent, Some(Some(1))).unwrap();
    assert_eq!(matched(&table, &format!("{no_link}{parent}")), Outcome::Not);
    let both = format!("{no_link}\nparent.role = \"button\"\nparent.parent.role = \"list\"");
    assert_eq!(
        table.reach(above, OneStep::Parent, Some(Some(0))),
        Some(OWN)
    );
    assert_eq!(matched(&table, &both), Outcome::Matched(()));
    let after = table.reach(OWN, OneStep::Next, Some(Some(5000))).unwrap();
    table.tell(after, role(Role::Window));
    let outcome = matched(&table, &format!("{no_link}{next}"));
    assert_eq!(outcome, Outcome::Unjudged(Unjudged::OverLimit));
}

#[test]
fn the_action_counts_in_the_limit() {
    let rule = "role = \"list\"\nnot.child.role = \"link\"";
    let action = "set.name = { from = \"next.name\" }";
    let judged = |count| {
        let mut table = list_of(count, End::Whole);
        let next = table.reach(OWN, OneStep::Next, Some(Some(5000))).unwrap();
        table.tell(next, name("a"));
        control(&table, rule, action)
    };
    assert!(matches!(judged(999), Outcome::Matched(_)));
    assert_eq!(judged(1000), Outcome::Unjudged(Unjudged::OverLimit));
}

#[test]
fn children_are_counted_no_further_than_needed() {
    let rule = |count: u16| format!("role = \"list\"\nchild-count = {count}");
    for (count, end, is) in [
        (1, End::Whole, false),
        (2, End::Whole, true),
        (3, End::Whole, false),
        // Stopped by the count itself.
        (3, End::More, false),
    ] {
        let table = list_of(count, end);
        let is_two = matched(&table, &rule(2)) == Outcome::Matched(());
        assert_eq!(is_two, is, "{count}, {end:?}");
    }
    // Those read before a failure have no number.
    for count in [0, 2] {
        let mut table = table();
        table.tell(OWN, role(Role::List));
        let past = Many::ChildrenPast(ChildCount::new(count).unwrap());
        let found = (1..=u64::from(count)).map(Some);
        table.list(OWN, past, found, End::Unread);
        assert_eq!(matched(&table, &rule(count)), Outcome::Not);
    }
    // As many as a rule may look at, of which the reader left some out.
    let short = list_of(2, End::More);
    assert_eq!(
        matched(&short, &rule(2)),
        Outcome::Unjudged(Unjudged::OverLimit)
    );
    // Only the first of a thousand is looked at.
    let table = list_of(1000, End::More);
    let first = format!("{}\nchild.role = \"button\"", rule(0));
    assert_eq!(matched(&table, &first), Outcome::Not);
}

#[test]
fn a_control_reached_twice_is_one() {
    let mut table = table();
    let above = table.list(OWN, Many::Ancestors, [Some(1), Some(2)], End::Whole);
    table.tell(OWN, role(Role::List));
    table.tell(above[0], role(Role::Window));
    // The nearest ancestor is the parent, and above the last, whose program's edge
    // that may be, is none once no window is past it.
    let rule = "role = \"list\"\nparent.role = \"window\"\nparent.parent.parent.missing = true";
    let parent = way(above[1], Way::One(OneStep::Parent), &[]);
    assert_eq!(asks(matched(&table, rule)), parent);
    table.list(above[1], Many::AncestorsPastEdge, [], End::Whole);
    assert_eq!(matched(&table, rule), Outcome::Matched(()));
    assert_eq!(table.reach(above[1], OneStep::Parent, Some(Some(7))), None);
    // Another control where one was found has no number, or what is told of it
    // would be told of the first.
    let parent = |table: &mut Table, of| table.reach(OWN, OneStep::Parent, Some(Some(of)));
    assert_eq!(parent(&mut table, 1), Some(above[0]));
    assert_eq!(parent(&mut table, 8), None);
    let again = |table: &mut Table, of: [Id; 2]| table.list(OWN, Many::Ancestors, of, End::Whole);
    assert_eq!(again(&mut table, [Some(1), Some(2)]), above);
    assert_eq!(again(&mut table, [Some(1), Some(8)]), []);
    assert_eq!(table.reach(OWN, OneStep::Next, Some(Some(3))).unwrap(), {
        let next = table.reach(above[0], OneStep::LastChild, Some(Some(3)));
        next.unwrap()
    });
    // What nothing tells from another stays its own.
    let one = table.reach(above[0], OneStep::Next, Some(None));
    let other = table.reach(above[0], OneStep::Previous, Some(None));
    assert_ne!(one, other);
}

/// A window past the edge of the control's program that could not be read may be the
/// ancestor, whether some of them were read or none.
#[test]
fn an_unread_window_past_the_edge_leaves_a_rule_unjudged() {
    let no_window = "role = \"list\"\nnot.ancestor.role = \"window\"";
    let past = Way::Many(Many::AncestorsPastEdge);
    for some_read in [true, false] {
        let mut table = table();
        table.tell(OWN, role(Role::List));
        let above = table.list(OWN, Many::Ancestors, [Some(1)], End::Whole)[0];
        table.tell(above, role(Role::Pane));
        assert_eq!(
            asks(matched(&table, no_window)),
            way(above, past, &[Ask::Role])
        );
        if some_read {
            let read = table.list(above, Many::AncestorsPastEdge, [Some(2)], End::Unread)[0];
            table.tell(read, role(Role::Pane));
        } else {
            let asked = open(matched(&table, no_window));
            table.round(asked, |_, _| {});
        }
        let unread = Outcome::Unjudged(Unjudged::WindowUnread);
        assert_eq!(matched(&table, no_window), unread, "{some_read}");
    }
}

#[test]
fn an_installed_rule_names_either_class_and_a_built_in_one_the_seen() {
    let mut table = table();
    let class = |text: &str| Answer::Is(text.to_owned());
    table.tell(OWN, Told::RawWindowClass(class("TEdit")));
    table.tell(OWN, Told::WindowClass(class("Edit")));
    let parent = Class {
        raw: "TPanel".to_owned(),
        seen: "Panel".to_owned(),
    };
    table.tell(OWN, Told::ParentWindowClass(Answer::Is(Some(parent))));
    for (rule, built_in, installed) in [
        ("window-class = \"Edit\"", true, true),
        ("window-class = \"TEdit\"", false, true),
        ("raw-window-class = \"Edit\"", false, false),
        ("parent-window-class = \"TPanel\"", false, true),
    ] {
        let module = module("window-rules", "", rule, "read-with = \"uia\"");
        let rule = &module.window_rules.first().unwrap().rule;
        for (origin, is) in [
            (Origin::BuiltIn, built_in),
            (Origin::Installed, installed),
            (Origin::DeveloperFolder, installed),
        ] {
            let outcome = Judge::new(&table, origin).window(OWN, rule);
            assert_eq!(outcome == Outcome::Matched(()), is, "{rule:?} {origin:?}");
        }
    }
}

#[test]
fn the_current_focus_is_no_step() {
    /// The focus is numbered first.
    const OWN: ControlNumber = ControlNumber(1);
    let on_focus = |table: &Table, matched: &str| {
        let matched = format!("kind = \"focus\"\n{matched}");
        let module = module(
            "event-rules",
            "backend = \"msaa\"",
            &matched,
            "event = \"silent\"",
        );
        let rule = module.event_rules.first().unwrap().rule.rule();
        Judge::new(table, Origin::BuiltIn).event(OWN, rule, &FOCUS)
    };
    let on = "ancestor.role = \"window\"\ncurrent-focus.role = \"list\"";
    let without = "ancestor.role = \"window\"\ncurrent-focus.missing = true";
    let mut table = Table::new(Answer::Is(22_631), keys, same, Some(Some(1)));
    assert_eq!(table.control(Some(0)), OWN);
    let above = table.list(OWN, Many::Ancestors, [Some(2)], End::Whole);
    table.tell(above[0], role(Role::Window));
    let focus = table.focus().unwrap();
    let role_of_it = Question::Fact(focus, Ask::Role);
    assert_eq!(asks(on_focus(&table, on)), [role_of_it].into());
    assert_eq!(on_focus(&table, without), Outcome::Not);
    table.tell(focus, role(Role::List));
    assert_eq!(on_focus(&table, on), Outcome::Matched(()));
}

/// An event that Core made of what it found is judged by its kind, and passes no test
/// of what it cannot say.
#[test]
fn an_event_that_says_less_passes_no_test_of_the_rest() {
    let table = table();
    let judged = |backend: &str, matched: &str, happened: &Happened| {
        let backend = format!("backend = \"{backend}\"");
        let module = module("event-rules", &backend, matched, "event = \"refuse\"");
        let rule = module.event_rules.first().unwrap().rule.rule();
        Judge::new(&table, Origin::BuiltIn).event(OWN, rule, happened)
    };
    for (happened, backend, kind, more) in [
        (
            Happened::MsaaUnnamed(MsaaKind::Show),
            "msaa",
            "show",
            "object-id.below = 9",
        ),
        (
            Happened::MsaaUnnamed(MsaaKind::Show),
            "msaa",
            "show",
            "child-id.below = 9",
        ),
        (
            Happened::MsaaToElement(MsaaStart::MenuStart),
            "msaa",
            "menu-start",
            "child-id.below = 9",
        ),
        (
            Happened::UiaStatesChange,
            "uia",
            "state-change",
            "property = \"toggle-state\"",
        ),
    ] {
        let of_kind = format!("kind = \"{kind}\"");
        assert_eq!(
            judged(backend, &of_kind, &happened),
            Outcome::Matched(()),
            "{happened:?}"
        );
        let more = format!("{of_kind}\n{more}");
        assert_eq!(
            judged(backend, &more, &happened),
            Outcome::Not,
            "{happened:?}: {more}"
        );
    }
    let foreground = Happened::MsaaToElement(MsaaStart::Foreground);
    assert_eq!(
        judged("msaa", "kind = \"menu-start\"", &foreground),
        Outcome::Not
    );
}

#[test]
fn a_rule_is_for_its_own_events_and_interfaces() {
    let table = table();
    let judge = Judge::new(&table, Origin::BuiltIn);
    let rule = "kind = \"notification\"\nactivity.blank = true";
    let events = module(
        "event-rules",
        "backend = \"uia\"",
        rule,
        "event = \"refuse\"",
    );
    let of = |happened| {
        judge.event(
            OWN,
            events.event_rules.first().unwrap().rule.rule(),
            &happened,
        )
    };
    assert_eq!(of(notified(" ")), Outcome::Matched(()));
    assert_eq!(of(notified("a")), Outcome::Not);
    assert_eq!(of(Happened::Uia(UiaPlainKind::Alert)), Outcome::Not);
    let changes = module(
        "event-rules",
        "backend = \"uia\"",
        "kind = \"state-change\"\nproperty = \"toggle-state\"",
        "event = \"refuse\"",
    );
    let of = |property| {
        let rule = changes.event_rules.first().unwrap().rule.rule();
        judge.event(OWN, rule, &Happened::UiaChange(property))
    };
    assert_eq!(of(Property::ToggleState), Outcome::Matched(()));
    assert_eq!(of(Property::IsEnabled), Outcome::Not);
    assert_eq!(of(Property::Name), Outcome::Not);
    let ids = module(
        "event-rules",
        "backend = \"msaa\"",
        "kind = \"show\"\nobject-id = -4\nchild-id = 3",
        "event = \"refuse\"",
    );
    let of = |object_id, child_id| {
        let happened = Happened::Msaa {
            kind: MsaaKind::Show,
            object_id,
            child_id,
        };
        judge.event(OWN, ids.event_rules.first().unwrap().rule.rule(), &happened)
    };
    assert_eq!(of(objid::CLIENT, 3), Outcome::Matched(()));
    for (object_id, child_id) in [
        (objid::CLIENT, 2),
        (objid::CLIENT, 4),
        (3, -4),
        (objid::WINDOW, 3),
    ] {
        assert_eq!(of(object_id, child_id), Outcome::Not);
    }
    let controls = module(
        "control-rules",
        "backend = \"uia\"",
        "role = \"list\"",
        "clear = \"name\"",
    );
    let rule = &controls.control_rules.first().unwrap().rule;
    assert_eq!(judge.control(OWN, rule, Backend::Msaa), Outcome::Not);
    let role = Question::Fact(OWN, Ask::Role);
    assert_eq!(asks(judge.control(OWN, rule, Backend::Uia)), [role].into());
}
