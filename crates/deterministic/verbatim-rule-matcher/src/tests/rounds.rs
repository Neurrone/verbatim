//! What several rules, or one rule of several controls, ask and are told together,
//! and what a round leaves unanswered.

use super::*;

/// Judges these rules in one round, whose answers `answer` puts in.
fn after_a_round(table: &mut Table, rules: &[&str], answer: impl FnOnce(&mut Table, &Questions)) {
    let questions = rules.iter().map(|rule| open(matched(table, rule)));
    let questions = questions.reduce(Questions::and).unwrap();
    table.round(questions, answer);
}

#[test]
fn a_rule_is_judged_by_the_answer_it_asked_for() {
    let mut listed = table();
    listed.tell(OWN, role(Role::List));
    let one = "role = \"list\"\nchild-count = 1";
    let not_one = "role = \"list\"\nnot.child-count = 1";
    let link = "role = \"list\"\nchild.role = \"link\"";
    let past = Many::ChildrenPast(ChildCount::new(1).unwrap());

    // The children were counted, though the other rule's list failed.
    let mut table = listed.clone();
    after_a_round(&mut table, &[one, link], |table, _| {
        table.list(OWN, past, [Some(1)], End::Whole);
    });
    assert_eq!(matched(&table, one), Outcome::Matched(()));
    assert_eq!(matched(&table, not_one), Outcome::Not);
    assert_eq!(matched(&table, link), Outcome::Not);

    // Where the count alone failed, the other rule's list has it, if whole.
    for (end, is_one) in [(End::Whole, true), (End::Unread, false)] {
        let mut table = listed.clone();
        after_a_round(&mut table, &[one, link], |table, _| {
            let children = table.list(OWN, Many::Children, [Some(1)], end);
            table.tell(children[0], role(Role::Button));
        });
        assert_eq!(matched(&table, one) == Outcome::Matched(()), is_one);
        assert_eq!(matched(&table, not_one) == Outcome::Not, is_one);
    }

    // A rule judged after the list failed still asks for its own.
    let mut table = listed;
    table.list(OWN, Many::Children, [Some(1)], End::Unread);
    let count = way(OWN, Way::Many(past), &[]);
    assert_eq!(asks(matched(&table, one)), count);
}

#[test]
fn an_active_child_is_not_judged_by_another_rules_list() {
    let named = "role = \"list\"\nchild.name = \"b\"";
    let last = "role = \"list\"\nlast-child.previous.states = \"selected\"";
    // Children that nothing tells from another, and those that something does.
    for identity in [(|_| None) as fn(u64) -> Id, Some] {
        let mut table = table();
        table.tell(OWN, role(Role::List));
        table.name(OWN, NamedBy::Focus, None);
        table.name(OWN, NamedBy::Selection, None);
        let questions = open(active(&table)).and(open(matched(&table, named)));
        let mut focused = None;
        table.round(questions, |table, _| {
            let first = [1, 2].map(identity);
            let first = table.list(OWN, Many::ChildrenToActive, first, End::More);
            table.tell(first[0], states(&[]));
            table.tell(first[1], states(&[State::Focused]));
            focused = Some(first[1]);
            let all = (1..=5).map(identity);
            for child in table.list(OWN, Many::Children, all, End::Whole) {
                table.tell(child, name("a"));
            }
        });
        assert_eq!(Some(active(&table)), focused.map(Outcome::Matched));
        assert_eq!(matched(&table, named), Outcome::Not);

        // The states of the fourth child were not asked, so they still are.
        let five = table.reach(OWN, OneStep::LastChild, Some(identity(5)));
        let four = table.reach(five.unwrap(), OneStep::Previous, Some(identity(4)));
        let four = four.unwrap();
        let of_four = Question::Fact(four, Ask::States);
        assert_eq!(asks(matched(&table, last)), [of_four].into());
        table.tell(four, states(&[State::Selected]));
        assert_eq!(matched(&table, last), Outcome::Matched(()));
    }
}

#[test]
fn a_list_that_serves_another_rule_is_asked_what_that_needs() {
    let named = "role = \"list\"\nchild.name = \"b\"";
    let mut table = table();
    table.tell(OWN, role(Role::List));
    table.name(OWN, NamedBy::Focus, None);
    table.name(OWN, NamedBy::Selection, None);
    let questions = open(active(&table)).and(open(matched(&table, named)));
    let mut child = None;
    table.round(questions, |table, _| {
        let children = table.list(OWN, Many::Children, [Some(1)], End::Whole);
        table.tell(children[0], name("a"));
        child = Some(children[0]);
    });
    // Its states were asked only of the shorter list, which has no answer.
    let child = child.unwrap();
    let is_active = Question::Fact(child, Ask::States);
    assert_eq!(asks(active(&table)), [is_active].into());
    table.tell(child, states(&[State::Focused]));
    assert_eq!(active(&table), Outcome::Matched(child));
}

#[test]
fn a_control_that_no_longer_answers_misses_nothing() {
    for (rule, if_none, if_gone) in [
        ("previous.missing = true", true, false),
        ("not.previous.missing = true", false, true),
        ("previous.missing = false", false, true),
        ("previous.role = \"button\"", false, false),
        ("not.previous.role = \"button\"", true, true),
        ("active-child.missing = true", true, false),
        ("active-child.missing = false", false, true),
        ("child-count = 0", true, false),
        ("not.child-count = 0", false, true),
        ("name.missing = true", true, false),
    ] {
        let rule = format!("role = \"list\"\n{rule}");
        let after = |answer: fn(&mut Table, &Questions)| {
            let mut table = table();
            table.tell(OWN, role(Role::List));
            // The children, once the control names none.
            for _ in 0..2 {
                if let Outcome::Open(questions) = matched(&table, &rule) {
                    table.round(questions, answer);
                }
            }
            matched(&table, &rule) == Outcome::Matched(())
        };
        assert_eq!(after(|_, _| {}), if_gone, "{rule}");
        let none = after(|table, asked| {
            for question in asked.iter() {
                match question {
                    Question::Way(of, Way::One(step)) => {
                        assert_eq!(table.reach(of, step, None), None);
                    }
                    Question::Way(of, Way::Named(by)) => {
                        assert_eq!(table.name(of, by, None), None);
                    }
                    Question::Way(of, Way::Many(many)) => {
                        assert_eq!(table.list(of, many, [], End::Whole), []);
                    }
                    Question::Fact(of, _) => {
                        table.tell(of, Told::Text(Text::Name, Answer::Is(None)));
                    }
                    Question::There(..) => {}
                }
            }
        });
        assert_eq!(none, if_none, "{rule}");
    }
}

#[test]
fn a_child_named_first_is_waited_for() {
    let mut table = table();
    table.tell(OWN, role(Role::List));
    let child = |child| {
        let parent = Some(Some(0));
        let child = Some(child);
        Some(NamedChild { child, parent })
    };
    let focused = table.name(OWN, NamedBy::Focus, child(1)).unwrap();
    let selected = table.name(OWN, NamedBy::Selection, child(2)).unwrap();
    table.tell(selected, states(&[State::Selected]));
    let is_focused = Question::Fact(focused, Ask::States);
    assert_eq!(asks(active(&table)), [is_focused].into());
    table.tell(focused, states(&[State::Focused]));
    assert_eq!(active(&table), Outcome::Matched(focused));
}

#[test]
fn counted_children_are_in_the_limit() {
    let counted = |others: &str| {
        let mut table = list_of(999, End::Whole);
        for (step, of) in [(OneStep::Next, 5000), (OneStep::Previous, 5001)] {
            let there = table.reach(OWN, step, Some(Some(of))).unwrap();
            table.tell(there, role(Role::Button));
        }
        matched(
            &table,
            &format!("role = \"list\"\n{others}\nchild-count = 999"),
        )
    };
    // The count comes last, so it is what goes over.
    let next = "next.role = \"button\"";
    let previous = "previous.role = \"button\"";
    assert_eq!(counted(next), Outcome::Matched(()));
    let both = format!("all-of = [{{ {next} }}, {{ {previous} }}]");
    assert_eq!(counted(&both), Outcome::Unjudged(Unjudged::OverLimit));
}

#[test]
fn the_limit_leaves_out_the_control_judged_and_no_other() {
    let rule = "role = \"list-item\"\nparent.child.role = \"button\"";
    // Its parent, the 999 beside it, and itself; then one more.
    for (count, end) in [
        (1000, Outcome::Not),
        (1001, Outcome::Unjudged(Unjudged::OverLimit)),
    ] {
        let mut table = table();
        let row = table.control(Some(1));
        let parent = table.reach(row, OneStep::Parent, Some(Some(5000)));
        let children = (1..=count).map(Some);
        let children = table.list(parent.unwrap(), Many::Children, children, End::Whole);
        for child in children {
            table.tell(child, role(Role::ListItem));
        }
        let (verdicts, rounds) = together(&mut table, &[row], rule, |_, _| {});
        assert_eq!((verdicts, rounds.len()), (vec![end], 0), "{count}");
    }
}

#[test]
fn a_list_of_ancestors_that_goes_on_has_no_top() {
    let top = "role = \"list\"\nparent.parent.parent.missing = true";
    for end in [End::More, End::Unread] {
        let mut table = table();
        table.tell(OWN, role(Role::List));
        let above = table.list(OWN, Many::Ancestors, [Some(1), Some(2)], end);
        let parent = way(above[1], Way::One(OneStep::Parent), &[]);
        assert_eq!(asks(matched(&table, top)), parent, "{end:?}");
    }
}

#[test]
fn the_version_of_a_relative_waits_for_the_rest() {
    let rule = "role = \"list\"\nparent.role = \"window\"\n\
                parent.application-version.below = \"2\"";
    let alone = "role = \"list\"\nparent.application-version.below = \"2\"";
    let mut table = table();
    table.tell(OWN, role(Role::List));
    let parent = Way::One(OneStep::Parent);
    assert_eq!(asks(matched(&table, alone)), way(OWN, parent, &[]));
    assert_eq!(asks(matched(&table, rule)), way(OWN, parent, &[Ask::Role]));
    let above = table.reach(OWN, OneStep::Parent, Some(Some(1))).unwrap();
    table.tell(above, role(Role::Window));
    let version = Question::Fact(above, Ask::ApplicationVersion);
    assert_eq!(asks(matched(&table, rule)), [version].into());
}

/// Judges one rule for all these controls until none is open, and gives what was
/// asked in each round.
fn together(
    table: &mut Table,
    rows: &[ControlNumber],
    rule: &str,
    answer: impl Fn(&mut Table, &Questions),
) -> (Vec<Outcome<()>>, Vec<BTreeSet<Question>>) {
    let module = module(
        "control-rules",
        "backend = \"msaa\"",
        rule,
        "clear = \"name\"",
    );
    let rule = &module.control_rules.first().unwrap().rule;
    let mut rounds = Vec::new();
    loop {
        let judge = Judge::new(table, Origin::BuiltIn);
        let mut verdicts = Vec::new();
        let mut asked: Option<Questions> = None;
        for row in rows {
            match judge.control(*row, rule, Backend::Msaa) {
                Outcome::Matched(_) => verdicts.push(Outcome::Matched(())),
                Outcome::Not => verdicts.push(Outcome::Not),
                Outcome::Unjudged(why) => verdicts.push(Outcome::Unjudged(why)),
                Outcome::Open(more) => {
                    asked = Some(match asked {
                        Some(before) => before.and(more),
                        None => more,
                    });
                }
            }
        }
        let Some(asked) = asked else {
            return (verdicts, rounds);
        };
        rounds.push(asked.iter().collect());
        table.round(asked, &answer);
    }
}

#[test]
fn controls_judged_together_ask_in_one_round() {
    let mut table = table();
    let rows: Vec<_> = (1..=40).map(|row| table.control(Some(row))).collect();
    for row in &rows {
        table.tell(*row, role(Role::ListItem));
    }
    let rule = "role = \"list-item\"\nprevious.role = \"button\"";
    let previous = Way::One(OneStep::Previous);
    // The one before each row is the row before it, and a button the first's.
    let (verdicts, rounds) = together(&mut table, &rows, rule, |table, asked| {
        for question in asked.iter() {
            if let Question::Way(of, _) = question {
                let before = table.identity(of).unwrap().unwrap() - 1;
                let before = (before > 0).then_some(before).or(Some(100));
                let there = table.reach(of, OneStep::Previous, Some(before)).unwrap();
                table.tell(there, role(Role::Button));
            }
        }
    });
    let asked = rows
        .iter()
        .flat_map(|row| way(*row, previous, &[Ask::Role]));
    assert_eq!(rounds, [asked.collect()]);
    assert_eq!(verdicts[0], Outcome::Matched(()));
    // A row's own role was told first.
    assert_eq!(verdicts[1..], [const { Outcome::Not }; 39]);
}

#[test]
fn the_children_of_one_parent_are_asked_once_for_500_rows() {
    let mut table = table();
    let rows: Vec<_> = (1..=500).map(|row| table.control(Some(row))).collect();
    for row in &rows {
        table.tell(*row, role(Role::ListItem));
    }
    let rule = "role = \"list-item\"\nparent.child.role = \"button\"";
    let answer = |table: &mut Table, asked: &Questions| {
        for question in asked.iter() {
            match question {
                Question::Way(of, Way::One(step)) => {
                    table.reach(of, step, Some(Some(0)));
                }
                Question::Way(of, Way::Many(many)) => {
                    // The rows, and then a button.
                    let children = (1..=501).map(Some);
                    let children = table.list(of, many, children, End::Whole);
                    table.tell(children[500], role(Role::Button));
                }
                other => assert!(matches!(other, Question::There(..)), "{other:?}"),
            }
        }
    };
    let (verdicts, rounds) = together(&mut table, &rows, rule, answer);
    let parents = rows
        .iter()
        .map(|row| Question::Way(*row, Way::One(OneStep::Parent)));
    let children = way(OWN, CHILDREN, &[Ask::Role]);
    assert_eq!(rounds, [parents.collect(), children]);
    assert_eq!(verdicts, [const { Outcome::Matched(()) }; 500]);
}
