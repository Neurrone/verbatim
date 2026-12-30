//! Every ported rule is judged to its end, by a world of a few controls and by
//! answers chosen so that the rule applies.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;
use verbatim_extension_rules::Module;
use verbatim_model::property::Attribute;
use verbatim_model::{ProgramVersion, Role, State, StateSet};
use verbatim_rule_matcher::{
    Answer, Ask, Class, ControlNumber, End, Happened, Judge, Many, NamedBy, NamedChild, Outcome,
    Question, Questions, Told, Way,
};
use verbatim_rule_types::{
    ControlRule, ControlType, Event, EventRule, OneStep, Origin, Pattern, Presentation, Rule, Says,
    StateName, Text, UiaKind, UiaPlainKind, Vocabulary as _, WindowRule, window_facts,
};

use crate::files::ported;

type Table = verbatim_rule_matcher::Table<u64, u64>;

const WINDOWS_BUILD: u32 = 22_631;

/// The most rounds a ported rule takes, whatever is answered: its own facts, and
/// then two steps, or the two rounds of an `active-child`.
const MOST_ROUNDS: usize = 3;

#[derive(Clone, Copy)]
enum AnyRule<'a> {
    Window(&'a WindowRule),
    Event(&'a EventRule),
    Control(&'a ControlRule),
}

/// Every ported rule with the name a failure gives it.
fn all_rules(modules: &[(String, Module)]) -> Vec<(String, AnyRule<'_>)> {
    fn with_name<'a, R>(
        place: &str,
        rules: &'a [Rule<R>],
        any: fn(&'a R) -> AnyRule<'a>,
    ) -> Vec<(String, AnyRule<'a>)> {
        let name = |rule: &Rule<R>| format!("{} in {place}", rule.id.as_str());
        let named = rules.iter().map(|rule| (name(rule), any(&rule.rule)));
        named.collect()
    }
    let mut found = Vec::new();
    for (place, module) in modules {
        found.extend(with_name(place, &module.window_rules, AnyRule::Window));
        found.extend(with_name(place, &module.event_rules, |placed| {
            AnyRule::Event(placed.rule())
        }));
        found.extend(with_name(place, &module.control_rules, AnyRule::Control));
    }
    found
}

/// What the table says of the rule, without what its action takes.
fn judged(
    rule: AnyRule<'_>,
    happened: Option<&Happened>,
    table: &Table,
    own: ControlNumber,
) -> Outcome<()> {
    fn without<T>(outcome: Outcome<T>) -> Outcome<()> {
        match outcome {
            Outcome::Matched(_) => Outcome::Matched(()),
            Outcome::Not => Outcome::Not,
            Outcome::Unjudged(why) => Outcome::Unjudged(why),
            Outcome::Open(questions) => Outcome::Open(questions),
        }
    }
    let judge = Judge::new(table, Origin::BuiltIn);
    match rule {
        AnyRule::Window(rule) => judge.window(own, rule),
        AnyRule::Event(rule) => without(judge.event(own, rule, happened.unwrap())),
        AnyRule::Control(rule) => {
            without(judge.control(own, rule, *rule.backends.each().first().unwrap()))
        }
    }
}

/// The events to judge a rule for: its kinds, with each fact of their own that
/// it may name.
fn events(rule: AnyRule<'_>, words: &Words) -> Vec<Option<Happened>> {
    let AnyRule::Event(rule) = rule else {
        return vec![None];
    };
    let mut found = Vec::new();
    for event in rule.action.events() {
        match event {
            Event::Msaa(kind) => {
                for (object_id, child_id) in pairs(&words.numbers) {
                    found.push(Some(Happened::Msaa {
                        kind,
                        object_id,
                        child_id,
                    }));
                }
            }
            Event::Uia(kind) => {
                let plain = UiaPlainKind::ALL.iter().find(|plain| plain.kind() == kind);
                found.extend(plain.map(|plain| Some(Happened::Uia(*plain))));
                let changes = kind.properties().iter();
                found.extend(changes.map(|property| Some(Happened::UiaChange(*property))));
                if kind == UiaKind::Notification {
                    found.extend(words.texts.iter().map(|activity| {
                        let activity = activity.clone();
                        Some(Happened::UiaNotification { activity })
                    }));
                }
            }
        }
    }
    found
}

/// Judges a rule until nothing is open. `answer` answers each round, and what it
/// leaves out has no answer.
fn drive(
    name: &str,
    rule: AnyRule<'_>,
    happened: Option<&Happened>,
    (table, own): (&mut Table, ControlNumber),
    mut answer: impl FnMut(&mut Table, &Questions),
) -> Outcome<()> {
    let mut asked = BTreeSet::new();
    let mut rounds = 0;
    loop {
        let questions = match judged(rule, happened, table, own) {
            Outcome::Open(questions) => questions,
            end @ (Outcome::Matched(()) | Outcome::Not | Outcome::Unjudged(_)) => {
                return end;
            }
        };
        rounds += 1;
        assert!(rounds <= MOST_ROUNDS, "{name}: {questions:?}");
        for question in questions.iter() {
            assert!(asked.insert(question), "{name} asks {question:?} again");
        }
        // Its own facts alone first, and the version alone last.
        let price = |question| match question {
            Question::Fact(_, Ask::ApplicationVersion) => 2,
            Question::Fact(of, Ask::Supports(Pattern::Selection | Pattern::Table)) if of == own => {
                1
            }
            Question::Fact(of, Ask::Flag(flag)) if of == own => u8::from(flag.says() == Says::Asks),
            Question::Fact(of, Ask::Focus(flag)) if of == own => {
                u8::from(flag.says() == Says::Asks)
            }
            Question::Fact(of, _) if of == own => 0,
            Question::Fact(..) | Question::Way(..) | Question::There(..) => 1,
        };
        let prices: BTreeSet<u8> = questions.iter().map(price).collect();
        assert_eq!(prices.len(), 1, "{name}: {questions:?}");
        table.round(questions, &mut answer);
    }
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "a table compares identities of any size"
)]
const fn same(one: &u64, other: &u64) -> bool {
    *one == *other
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "a table takes the keys of identities of any size"
)]
fn keys(of: &u64) -> Vec<u64> {
    vec![*of]
}

/// A table with this focus, and in it the control that rules are judged for.
fn table(own: u64, focus: Option<u64>) -> (Table, ControlNumber) {
    let mut table = Table::new(Answer::Is(WINDOWS_BUILD), keys, same, focus);
    let own = table.control(own);
    (table, own)
}

/// The scripted world: a dialog in a window, with a label, a list of two items
/// whose second is focused, and a button. A control is its place here.
const WORLD: [(Role, &str, &[State], Option<usize>); 7] = [
    (Role::Window, "A program", &[], None),
    (Role::Dialog, "", &[], Some(0)),
    (Role::StaticText, "Files:", &[], Some(1)),
    (Role::List, "", &[State::Focusable], Some(1)),
    (Role::ListItem, "One", &[State::Selectable], Some(3)),
    (
        Role::ListItem,
        "Two",
        &[State::Focused, State::Selected],
        Some(3),
    ),
    (Role::Button, "OK", &[State::Focusable], Some(1)),
];

fn children(of: usize) -> Vec<usize> {
    let is_child = |at: &usize| WORLD[*at].3 == Some(of);
    (0..WORLD.len()).filter(is_child).collect()
}

fn near(of: usize, step: OneStep) -> Option<usize> {
    let beside = |by: isize| {
        let row = children(WORLD[of].3?);
        let at = row.iter().position(|each| *each == of)?;
        row.get(at.checked_add_signed(by)?).copied()
    };
    match step {
        OneStep::Parent => WORLD[of].3,
        OneStep::Previous => beside(-1),
        OneStep::Next => beside(1),
        OneStep::FirstChild => children(of).first().copied(),
        OneStep::LastChild => children(of).last().copied(),
    }
}

fn id(of: usize) -> u64 {
    u64::try_from(of).unwrap()
}

fn place(table: &Table, of: ControlNumber) -> usize {
    usize::try_from(*table.identity(of).unwrap()).unwrap()
}

/// What the world says of a control. The rest is not answered.
fn told_by_world(of: usize, ask: Ask) -> Option<Told> {
    let (role, name, states, _) = WORLD[of];
    Some(match ask {
        Ask::Role => Told::Role(Answer::Is(role)),
        Ask::States => Told::States(Answer::Is(states.iter().copied().collect())),
        Ask::Text(Text::Name) => Told::Text(
            Text::Name,
            Answer::Is((!name.is_empty()).then(|| name.to_owned())),
        ),
        Ask::Text(text) => Told::Text(text, Answer::Is(None)),
        Ask::WindowClass => Told::WindowClass(Answer::Is("AWindow".to_owned())),
        Ask::ParentWindowClass => Told::ParentWindowClass(Answer::Is(None)),
        _ => return None,
    })
}

fn answer_from_world(table: &mut Table, questions: &Questions) {
    for question in questions.iter() {
        let (from, way) = match question {
            Question::Fact(of, ask) => {
                if let Some(told) = told_by_world(place(table, of), ask) {
                    table.tell(of, told);
                }
                continue;
            }
            Question::Way(from, way) => (from, way),
            Question::There(..) => continue,
        };
        let at = place(table, from);
        let found: Vec<ControlNumber> = match way {
            Way::One(step) => {
                let found = table.reach(from, step, near(at, step).map(id));
                found.into_iter().collect()
            }
            // Named by nothing here, so that the list is asked for.
            Way::Named(_) => Vec::new(),
            Way::Many(Many::Ancestors) => {
                let above = std::iter::successors(WORLD[at].3, |of| WORLD[*of].3);
                table.list(from, Many::Ancestors, above.map(id), End::Whole)
            }
            Way::Many(many) => {
                let below = children(at).into_iter().map(id);
                table.list(from, many, below, End::Whole)
            }
        };
        for there in questions.iter() {
            if let Question::There(of, by, ask) = there
                && (of, by) == (from, way)
            {
                for control in &found {
                    if let Some(told) = told_by_world(place(table, *control), ask) {
                        table.tell(*control, told);
                    }
                }
            }
        }
    }
}

#[test]
fn every_ported_rule_is_judged_to_its_end_for_every_control_of_a_world() {
    for (name, rule) in all_rules(&ported()) {
        let words = Words::of(rule);
        for own in 0..WORLD.len() {
            for happened in events(rule, &words) {
                let (mut table, own) = table(id(own), Some(5));
                drive(
                    &name,
                    rule,
                    happened.as_ref(),
                    (&mut table, own),
                    answer_from_world,
                );
            }
        }
    }
}

/// What a rule writes, from which answers that suit it are made.
struct Words {
    texts: Vec<String>,
    numbers: Vec<i32>,
    states: Vec<State>,
    /// Each attribute it names, with the first text it tests that for.
    attributes: BTreeMap<String, String>,
}

/// The answers to a fact of a window beside its classes, by the answer's type, so
/// that a new fact of a type below adds nothing here.
trait Suiting: Sized {
    fn of(words: &Words) -> Vec<Self>;
}

impl Suiting for i32 {
    fn of(words: &Words) -> Vec<Self> {
        words.numbers.clone()
    }
}

impl Suiting for Option<ProgramVersion> {
    fn of(words: &Words) -> Vec<Self> {
        let written = words.texts.iter().map(String::as_str).chain(["0"]);
        let versions = written.filter_map(ProgramVersion::written).map(Some);
        versions.chain([None]).collect()
    }
}

/// The pattern of what is asked of a window beside its classes. What Windows tells
/// of itself is never asked.
macro_rules! asks {
    (
        Window { $(
            $(#[$doc:meta])+
            $fact:ident = $name:literal: $test:ty, $field:ident: $answer:ty;
        )+ }
        Program { $(
            $(#[$program_doc:meta])+
            $program:ident = $program_name:literal: $program_test:ty,
                $program_field:ident: $program_answer:ty;
        )+ }
        Windows $windows:tt
    ) => {
        $(Ask::$fact)|+ $(| Ask::$program)+
    };
}

/// [`further`], from the same rows.
macro_rules! further {
    (
        Window { $(
            $(#[$doc:meta])+
            $fact:ident = $name:literal: $test:ty, $field:ident: $answer:ty;
        )+ }
        Program { $(
            $(#[$program_doc:meta])+
            $program:ident = $program_name:literal: $program_test:ty,
                $program_field:ident: $program_answer:ty;
        )+ }
        Windows $windows:tt
    ) => {
        /// Answers to a fact of a window beside its classes.
        fn further(words: &Words, ask: Ask) -> Vec<Told> {
            fn each<T: Suiting>(words: &Words, told: fn(Answer<T>) -> Told) -> Vec<Told> {
                let answers = T::of(words).into_iter().map(Answer::Is);
                answers.map(told).collect()
            }
            match ask {
                $(Ask::$fact => each(words, Told::$fact),)+
                $(Ask::$program => each(words, Told::$program),)+
                other => panic!("{other:?} is of no window"),
            }
        }
    };
}

window_facts! { further! {} }

fn pairs<T: Copy>(all: &[T]) -> Vec<(T, T)> {
    let each = all.iter().copied();
    each.flat_map(|one| all.iter().map(move |other| (one, *other)))
        .collect()
}

impl Words {
    fn of(rule: AnyRule<'_>) -> Self {
        let rule = match rule {
            AnyRule::Window(rule) => serde_json::to_value(rule),
            AnyRule::Event(rule) => serde_json::to_value(rule),
            AnyRule::Control(rule) => serde_json::to_value(rule),
        };
        let mut words = Self {
            texts: vec![String::new(), "another".to_owned()],
            numbers: vec![0, -4, 1],
            // What an `active-child` has.
            states: vec![State::Focused, State::Selected],
            attributes: BTreeMap::new(),
        };
        words.see(&rule.unwrap());
        words
    }

    /// Takes the words of a rule, or of a part of one, as it is written to the
    /// pipe.
    fn see(&mut self, rule: &Value) {
        match rule {
            Value::String(text) => {
                if let Some(StateName::Model(state)) = StateName::named(text)
                    && !self.states.contains(&state)
                {
                    self.states.push(state);
                }
                self.texts.push(text.clone());
            }
            Value::Number(number) => {
                let number = i32::try_from(number.as_i64().unwrap()).unwrap();
                self.numbers.extend([number, number - 1]);
            }
            Value::Array(list) => {
                for each in list {
                    self.see(each);
                }
            }
            Value::Object(table) => {
                // An `AttributeFact`: its first new text is its test's.
                let before = self.texts.len();
                if let (Some(Value::String(name)), Some(test)) =
                    (table.get("name"), table.get("test"))
                {
                    self.see(test);
                    let text = self.texts.get(before).cloned();
                    let name = name.clone();
                    self.attributes.insert(name, text.unwrap_or_default());
                }
                for each in table.values() {
                    self.see(each);
                }
            }
            Value::Null | Value::Bool(_) => {}
        }
    }

    /// Answers to a fact, of which one may suit the rule.
    fn answers(&self, ask: Ask) -> Vec<Told> {
        let texts = || self.texts.iter().cloned();
        let yes_or_no = || [true, false].map(Answer::Is).into_iter();
        let class = |text: String| Class {
            raw: text.clone(),
            seen: text,
        };
        match ask {
            Ask::RawWindowClass => texts()
                .map(|text| Told::RawWindowClass(Answer::Is(text)))
                .collect(),
            Ask::UnwrappedWindowClass => texts()
                .map(|text| Told::UnwrappedWindowClass(Answer::Is(text)))
                .collect(),
            Ask::WindowClass => texts()
                .map(|text| Told::WindowClass(Answer::Is(text)))
                .collect(),
            Ask::ParentWindowClass => texts()
                .map(|text| Some(class(text)))
                .chain([None])
                .map(|class| Told::ParentWindowClass(Answer::Is(class)))
                .collect(),
            Ask::TopLevelWindowClass => texts()
                .map(|text| Told::TopLevelWindowClass(Answer::Is(class(text))))
                .collect(),
            window_facts! { asks! {} } => further(self, ask),
            Ask::Role => Role::ALL
                .into_iter()
                .map(|role| Told::Role(Answer::Is(role)))
                .collect(),
            Ask::States => {
                // Every set of the states it names.
                let mut sets = vec![StateSet::new()];
                for state in &self.states {
                    let with: Vec<StateSet> = sets.iter().map(|set| set.with(*state)).collect();
                    sets.extend(with);
                }
                sets.into_iter()
                    .map(|set| Told::States(Answer::Is(set)))
                    .collect()
            }
            Ask::Presentation => Presentation::ALL
                .iter()
                .map(|is| Told::Presentation(Answer::Is(*is)))
                .collect(),
            Ask::ControlType => ControlType::ALL
                .iter()
                .map(|is| Told::ControlType(Answer::Is(*is)))
                .collect(),
            Ask::Attributes => {
                let every = |text: String| {
                    self.texts
                        .iter()
                        .map(move |name| (name.clone(), text.clone()))
                };
                let mut each: Vec<BTreeMap<String, String>> =
                    texts().map(|text| every(text).collect()).collect();
                each.extend(texts().flat_map(|name| {
                    texts().map(move |text| BTreeMap::from([(name.clone(), text)]))
                }));
                each.extend([self.attributes.clone(), BTreeMap::new()]);
                let texts = |(name, text)| (name, Attribute::Text(text));
                each.into_iter()
                    .map(|each| each.into_iter().map(texts).collect())
                    .map(|each| Told::Attributes(Answer::Is(each)))
                    .collect()
            }
            Ask::Flag(flag) => yes_or_no().map(|is| Told::Flag(flag, is)).collect(),
            Ask::Focus(flag) => yes_or_no().map(|is| Told::Focus(flag, is)).collect(),
            Ask::Supports(pattern) => yes_or_no().map(|is| Told::Supports(pattern, is)).collect(),
            Ask::Text(text) => texts()
                .map(Some)
                .chain([None])
                .map(|is| Told::Text(text, Answer::Is(is)))
                .collect(),
        }
    }
}

/// Answers a round so that a rule stays possible, if it can.
fn answer_to_suit(
    words: &Words,
    next: &Cell<u64>,
    is_possible: impl Fn(&Table) -> bool,
    table: &mut Table,
    questions: &Questions,
) {
    let tell = |table: &mut Table, of, ask| {
        let suits = words.answers(ask).into_iter().find(|told| {
            let mut tried = table.clone();
            tried.tell(of, told.clone());
            is_possible(&tried)
        });
        if let Some(told) = suits {
            table.tell(of, told);
        }
    };
    for question in questions.iter() {
        let (from, way) = match question {
            Question::Fact(of, ask) => {
                tell(table, of, ask);
                continue;
            }
            Question::Way(from, way) => (from, way),
            Question::There(..) => continue,
        };
        let new = || {
            next.set(next.get() + 1);
            next.get()
        };
        let mut count = 1;
        if let Way::Many(Many::ChildrenPast(past)) = way {
            count = past.get();
        }
        // Some control there, or none.
        let suits = [count, 0].into_iter().find_map(|count| {
            let mut tried = table.clone();
            let found: Vec<ControlNumber> = match way {
                Way::One(step) => {
                    let found = (count > 0).then(new);
                    tried.reach(from, step, found).into_iter().collect()
                }
                Way::Named(by) => {
                    let parent = tried.identity(from).copied();
                    let child = new();
                    let named = (count > 0 && by == NamedBy::Selection)
                        .then_some(NamedChild { child, parent });
                    tried.name(from, by, named).into_iter().collect()
                }
                Way::Many(many) => {
                    let found: Vec<u64> = (0..count).map(|_| new()).collect();
                    tried.list(from, many, found, End::Whole)
                }
            };
            for there in questions.iter() {
                if let Question::There(of, by, ask) = there
                    && (of, by) == (from, way)
                {
                    for of in &found {
                        tell(&mut tried, *of, ask);
                    }
                }
            }
            is_possible(&tried).then_some(tried)
        });
        if let Some(suits) = suits {
            *table = suits;
        }
    }
}

#[test]
fn every_ported_rule_applies_where_its_facts_hold() {
    let mut never = Vec::new();
    for (name, rule) in all_rules(&ported()) {
        let words = Words::of(rule);
        let next = Cell::new(1);
        let applies = events(rule, &words).iter().any(|happened| {
            [Some(1), None].into_iter().any(|focus| {
                let happened = happened.as_ref();
                let (mut table, own) = table(0, focus);
                let is_possible = |table: &Table| {
                    let outcome = judged(rule, happened, table, own);
                    matches!(outcome, Outcome::Open(_) | Outcome::Matched(()))
                };
                let answer = |table: &mut Table, questions: &Questions| {
                    answer_to_suit(&words, &next, is_possible, table, questions);
                };
                let end = drive(&name, rule, happened, (&mut table, own), answer);
                end == Outcome::Matched(())
            })
        });
        if !applies {
            never.push(name);
        }
    }
    assert_eq!(never, Vec::<String>::new());
}
