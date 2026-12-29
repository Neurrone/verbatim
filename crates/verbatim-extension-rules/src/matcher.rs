//! Reads a rule's match into its typed facts, checking each fact against
//! what the rule's action, backend and events have.

use toml::Value;
use verbatim_model::Backend;
use verbatim_rule_types::{
    AttributeFact, AttributeTest, Backends, ChildCount, ClassFact, EventFact, EventRuleFact,
    FocusTest, MOST_STEPS, Matcher, ObjectFact, OneOrMore, OneStep, Origin, Relative, SpokenText,
    Step, Text, TextTest, Vocabulary as _, WindowClass, WindowFact,
};

use crate::absence::{Absence, Tested, is_only_absence, split};
use crate::action::{OnWindow, Subject, is_event_word, kind_with};
use crate::advice::{by_one_of_identifying, denial, denied_child, outside};
use crate::built_in::seen_by_built_in_rules;
use crate::denial::{denies_one, only_denied};
use crate::level::{Atom, Level};
use crate::moment::Moment;
use crate::names::{Fact, FactOf, RuleKind, near};
use crate::raw::{
    has_ids_of_content, identifies, items, key_path, names_directly, needs_identifying,
    plain_names, refuse_misplaced, shown,
};
use crate::reads::Place;
use crate::refusal::{Parsed, Refused, Report};
use crate::uses::{Used, Uses as _};
use crate::values::{Condition, OneOf, tests};

/// How many of `not` and `any-of` may stand inside each other, relatives
/// and `all-of` between them or not: what NVDA's corrections need.
const MOST_NESTED: u8 = 3;

/// What stands around a table.
#[derive(Clone, Copy, Default)]
struct Around {
    /// The steps to relatives.
    steps: u8,
    /// The `not` and `any-of` that hold it.
    nested: u8,
    /// The relative or `current-focus` that holds it.
    inside: Option<&'static str>,
    /// Whether what is around it says which controls it is read of.
    is_identified: bool,
}

/// Reads one rule's match.
pub(crate) struct MatchParser<'a, 's> {
    pub(crate) report: &'a mut Report<'s>,
    /// What the rule is about, whose kind fixes the facts there are.
    pub(crate) subject: Subject,
    pub(crate) backends: Parsed<Backends>,
    /// Every moment an event rule may have to wait for, whose facts are all
    /// it may name; empty when a mistake elsewhere hides them.
    pub(crate) moments: Vec<Moment>,
    /// Whether the kinds at the top of the match were read.
    pub(crate) kinds: Parsed<()>,
    pub(crate) names_raw_class: bool,
    pub(crate) names_unwrapped_class: bool,
}

/// How the parts of a group combine.
type Combine<L> = fn(OneOrMore<Matcher<L>>) -> Matcher<L>;

const fn combine<L>(is_all: bool) -> Combine<L> {
    if is_all { Matcher::All } else { Matcher::Any }
}

/// Each result, or the proof of the first mistake among them.
fn every<T>(results: Vec<Parsed<T>>) -> Parsed<Vec<T>> {
    results.into_iter().collect()
}

impl MatchParser<'_, '_> {
    /// The whole match, `None` when it holds nothing beside the kind of
    /// event.
    pub(crate) fn top<L: Level>(&mut self, value: &Value) -> Parsed<Option<Matcher<L>>> {
        self.table(value, "match", Around::default())
    }

    /// The whole match of a rule with no kind of event.
    pub(crate) fn whole<L: Level>(&mut self, value: &Value) -> Parsed<Matcher<L>> {
        self.group(value, "match", Around::default())
    }

    fn group<L: Level>(&mut self, value: &Value, path: &str, around: Around) -> Parsed<Matcher<L>> {
        self.table(value, path, around)?
            .ok_or_else(|| self.empty(path))
    }

    fn empty(&mut self, path: &str) -> Refused {
        self.report
            .refuse(path, "holds no fact, so it would match everything")
    }

    /// The facts of a table, which must all hold.
    fn table<L: Level>(
        &mut self,
        value: &Value,
        path: &str,
        around: Around,
    ) -> Parsed<Option<Matcher<L>>> {
        let Some(table) = value.as_table() else {
            let reason = "must be a table of facts";
            return Err(self.report.refuse(path, reason));
        };
        if table.is_empty() {
            return Err(self.empty(path));
        }
        let mut found = Vec::new();
        // A table inside that has both refuses them itself.
        let is_inside = items(table.get("all-of")).iter().any(has_ids_of_content);
        if has_ids_of_content(value) && !is_inside {
            let reason = "-4 with `child-id = 0` is written `is-window-content = true`";
            let path = format!("{path}.object-id");
            found.push(Err(self.report.refuse(&path, reason)));
        }
        let around = Around {
            is_identified: around.is_identified || names_directly(value, identifies),
            ..around
        };
        for (key, value) in table {
            let here = key_path(path, key);
            if !around.is_identified && self.is_costly(key, value, around) {
                let reason = format!(
                    "is read on demand, so the rule must also directly say which controls it \
                     is about, {}",
                    by_one_of_identifying(|fact| self.is_known(fact))
                );
                found.push(Err(self.report.refuse(&here, reason)));
            }
            // Read apart, in `kinds.rs`.
            let is_top_kind = path == "match" && Fact::named(key) == Some(Fact::Kind);
            if !(is_top_kind && self.subject.kind() == RuleKind::Event) {
                found.push(self.entry(key, value, &here, around));
            }
        }
        Ok(OneOrMore::new(every(found)?).map(all))
    }

    fn entry<L: Level>(
        &mut self,
        key: &str,
        value: &Value,
        here: &str,
        around: Around,
    ) -> Parsed<Matcher<L>> {
        if let Some(relative) = Relative::named(key) {
            let usable = self.usable(Used::Relative(relative), here, around);
            if let Some(is) = self.no_relative(relative, value, here)? {
                usable?;
                return Ok(held(
                    self.placed(L::step(Step::Missing(relative)), here)?,
                    is,
                ));
            }
            let denied = value.get("not").map(|_| format!("{here}.not"));
            let denied = denied.or_else(|| only_denied(value, here));
            if let Some(place) = denied.filter(|_| relative == Relative::Child) {
                usable?;
                let reason = denied_child(value, here, &place);
                return Err(self.report.refuse(&place, reason));
            }
            let around = Around {
                steps: around.steps.saturating_add(1),
                inside: Some(relative.name()),
                ..around
            };
            let inner = self.group::<L::Near>(value, here, around);
            usable?;
            let step = Step::Is(relative, Box::new(inner?));
            return self.placed(L::step(step), here);
        }
        if let Some(fact) = Fact::named(key) {
            if fact == Fact::Kind {
                self.usable(Used::Fact(fact), here, around)?;
                return Err(self.misplaced_kind(here));
            }
            let usable = self.usable(Used::Fact(fact), here, around);
            if is_only_absence(value) {
                usable?;
            }
            let read = self.fact_and_absence(fact, value, here);
            usable?;
            let mut found = Vec::new();
            for (atom, is) in read? {
                if let Atom::Object(object @ ObjectFact::Supports(_)) = &atom {
                    self.patterns_are_had(object, here)?;
                }
                found.push(self.placed(L::atom(atom), here).map(|fact| held(fact, is)));
            }
            return OneOrMore::new(every(found)?)
                .map(all)
                .ok_or_else(|| self.report.refuse(here, "holds no test"));
        }
        match key {
            "any-of" | "all-of" => {
                let Some(list) = value.as_array().filter(|list| !list.is_empty()) else {
                    let reason = "must be a list of one or more tables of facts";
                    return Err(self.report.refuse(here, reason));
                };
                let around = if key == "any-of" {
                    self.nested(around, here)?
                } else {
                    around
                };
                let mut found = Vec::new();
                for (number, each) in (1_usize..).zip(list) {
                    found.push(self.group(each, &format!("{here}[{number}]"), around));
                }
                self.combined(found, key == "all-of", here)
            }
            "not" => {
                let around = self.nested(around, here)?;
                let denied = self.group(value, here, around);
                denies_one(self.report, value, here)?;
                Ok(Matcher::Not(Box::new(denied?)))
            }
            "missing" => Err(self.absence_first(Absence::Missing, value, here)),
            "blank" => Err(self.absence_first(Absence::Blank, value, here)),
            "current-focus" => {
                let usable = self.usable(Used::CurrentFocus, here, around);
                let around = Around {
                    inside: Some("current-focus"),
                    ..around
                };
                let is_alone = value.as_table().is_some_and(|table| table.len() == 1);
                if let Some(is) = value.get("missing").and_then(Value::as_bool)
                    && is_alone
                {
                    usable?;
                    let fact = L::current_focus(FocusTest::Missing);
                    return Ok(held(self.placed(fact, here)?, is));
                }
                let inner = self.group::<ObjectFact>(value, here, around);
                usable?;
                let test = FocusTest::Is(Box::new(inner?));
                self.placed(L::current_focus(test), here)
            }
            _ if matches!(key, "id" | "backend" | "action")
                || kind_with(key).is_some()
                || is_event_word(key) =>
            {
                let kind = self.subject.kind();
                Err(refuse_misplaced(self.report, kind, here, key))
            }
            _ => {
                let mut known = known_names();
                known.extend(["any-of", "all-of", "not"].map(str::to_owned));
                let reason = format!("is not a fact{}", near(key, &known));
                Err(self.report.unknown(here, &reason))
            }
        }
    }

    /// What stands around the tables of a `not` or an `any-of`.
    fn nested(&mut self, around: Around, here: &str) -> Parsed<Around> {
        if around.nested >= MOST_NESTED {
            let reason = format!(
                "stands inside {MOST_NESTED} of `not` and `any-of`, the most there may be; split \
                 the rule into several, or write the denial in fewer"
            );
            return Err(self.report.refuse(here, reason));
        }
        Ok(Around {
            nested: around.nested.saturating_add(1),
            ..around
        })
    }

    /// The parts of a group, as one.
    fn combined<L>(
        &mut self,
        found: Vec<Parsed<Matcher<L>>>,
        is_all: bool,
        here: &str,
    ) -> Parsed<Matcher<L>> {
        let found = OneOrMore::new(every(found)?);
        found.map(combine(is_all)).ok_or_else(|| self.empty(here))
    }

    /// The fact in its place. Every fact out of place has been refused by
    /// [`Self::usable`], with its own reason, but for a rule whose action
    /// could not be read; this is what is left.
    fn placed<L>(&mut self, fact: Option<L>, here: &str) -> Parsed<Matcher<L>> {
        self.subject.is_known()?;
        fact.map(Matcher::Fact).ok_or_else(|| {
            let reason = "cannot stand here";
            self.report.refuse(here, reason)
        })
    }

    /// Whether this read needs a fact that says which controls the rule is
    /// about. A focus has few parents, and there is one focus an event.
    fn is_costly(&self, key: &str, value: &Value, around: Around) -> bool {
        let is_of_event = Fact::named(key) == Some(Fact::FocusInside) && around.inside.is_some();
        let relative = Relative::named(key);
        let is_misplaced = around.inside == Some("current-focus") && relative.is_some();
        let kind = self.subject.kind();
        if kind == RuleKind::Window || is_of_event || is_misplaced {
            return false; // Refused for another reason.
        }
        // With no moments, the kind was refused, and may have been a focus.
        let is_focus =
            kind == RuleKind::Event && self.moments.iter().all(|moment| moment.is_of_focus());
        let is_few = matches!(
            relative,
            Some(Relative::One(OneStep::Parent) | Relative::Ancestor)
        );
        !(is_focus && is_few) && needs_identifying(key, value)
    }

    /// Whether the action, the backend and the moment have this.
    fn usable(&mut self, used: Used, path: &str, around: Around) -> Parsed<()> {
        let of = match used {
            Used::Fact(fact) => Some(fact.of()),
            Used::Pattern(_) | Used::Relative(_) | Used::CurrentFocus => None,
        };
        self.names_raw_class |= used == Used::Fact(Fact::RawWindowClass);
        self.names_unwrapped_class |= used == Used::Fact(Fact::UnwrappedWindowClass);
        self.has(used, path)?;
        let mut result = Ok(());
        if matches!(used, Used::Relative(_)) {
            if let Some(inside) = around.inside.filter(|inside| *inside == "current-focus") {
                let reason = format!("cannot stand in `{inside}`, which holds no relative");
                return Err(self.report.refuse(path, reason));
            }
            if around.steps >= MOST_STEPS {
                let reason = format!(
                    "is one step too many: a rule goes at most {MOST_STEPS} steps to a relative"
                );
                result = Err(self.report.refuse(path, reason));
            }
        }
        let is_of_event = used == Used::CurrentFocus
            || matches!(
                of,
                Some(FactOf::Event | FactOf::UiaEvent | FactOf::MsaaEvent | FactOf::Focus)
            );
        if let Some(inside) = around.inside.filter(|_| is_of_event) {
            let reason = format!("belongs to the event, so it cannot stand in `{inside}`");
            return Err(self.report.refuse(path, reason));
        }
        self.report.needs(path, used);
        if let Used::Fact(fact) = used {
            self.usable_class(fact, path)?;
        }
        self.usable_backend(of, path)?;
        self.had(used, path)?;
        result
    }

    /// Whether a rule of this kind can use this at all.
    fn has(&mut self, used: Used, path: &str) -> Parsed<()> {
        let of = match used {
            Used::Fact(fact) => Some(fact.of()),
            Used::Pattern(_) | Used::Relative(_) | Used::CurrentFocus => None,
        };
        let kind = self.subject.kind();
        let why = match (kind, of) {
            (RuleKind::Window, Some(FactOf::Window)) => return Ok(()),
            (RuleKind::Window, _) => "only facts of its window",
            (
                RuleKind::Control,
                Some(FactOf::Event | FactOf::UiaEvent | FactOf::MsaaEvent | FactOf::Focus),
            ) => "a fact of an event",
            (RuleKind::Control | RuleKind::Event, _) => return Ok(()),
        };
        // The key ends its path, but for the number of an entry.
        let name = path.rsplit('.').next().unwrap_or(path);
        let reason = format!("{} cannot use `{name}`, {why}", kind.a_rule());
        Err(self.report.refuse(path, reason))
    }

    /// Whether a rule about a window's class may name this fact, and
    /// whether only such a rule may.
    fn usable_class(&mut self, fact: Fact, path: &str) -> Parsed<()> {
        let is_a_class_rule = |fixed| match self.subject {
            Subject::Window(Ok(OnWindow::ReadClassAs { is_fixed })) => is_fixed == fixed,
            Subject::Window(_) | Subject::Event(_) | Subject::Control => false,
        };
        let is_fixed = is_a_class_rule(true);
        let takes_part = is_a_class_rule(false);
        if fact == Fact::UnwrappedWindowClass && !is_fixed {
            self.subject.is_known()?;
            let reason = "is only for `read-class-as` with a fixed name";
            return Err(self.report.refuse(path, reason));
        }
        if is_fixed && fact == Fact::WindowClass {
            let reason = "is what `read-class-as` rules decide; use `raw-window-class` or \
                          `unwrapped-window-class`";
            return Err(self.report.refuse(path, reason));
        }
        if is_fixed && matches!(fact, Fact::ParentWindowClass | Fact::TopLevelWindowClass) {
            let reason = "is what `read-class-as` rules decide, so such a rule cannot name it";
            return Err(self.report.refuse(path, reason));
        }
        if takes_part && fact != Fact::RawWindowClass {
            let reason = "is not allowed: a rule taking a part of the class names only \
                          `raw-window-class`";
            return Err(self.report.refuse(path, reason));
        }
        Ok(())
    }

    /// Whether the rule's backend has a fact of this kind.
    fn usable_backend(&mut self, of: Option<FactOf>, path: &str) -> Parsed<()> {
        let Some(needs) = of.and_then(only_with) else {
            return Ok(());
        };
        match self.backends {
            Ok(Backends::Only(backend)) if backend != needs => {
                let reason = format!("is not known with `backend = \"{}\"`", word(backend));
                Err(self.report.refuse(path, reason))
            }
            Ok(Backends::Both) => {
                let reason = format!(
                    "is not a shared fact; it needs `backend = \"{}\"`",
                    word(needs)
                );
                Err(self.report.refuse(path, reason))
            }
            Ok(_) | Err(Refused { .. }) => Ok(()),
        }
    }

    /// Whether the rule can name this fact of the control it is about.
    fn is_known(&self, fact: Fact) -> bool {
        let used = Used::Fact(fact);
        let is_had = self.moments.iter().all(|each| each.lacks(used).is_none());
        is_had && is_of(fact.of(), self.backends)
    }

    /// Whether every moment the rule may wait for has this.
    fn had(&mut self, used: Used, path: &str) -> Parsed<()> {
        // Only an event rule waits for one.
        let Subject::Event(Ok(does)) = self.subject else {
            return Ok(());
        };
        for moment in &self.moments {
            if let Some(why) = moment.lacks(used) {
                let reason = format!("cannot be used by `{}` {moment}: {why}", does.name());
                return Err(self.report.refuse(path, reason));
            }
        }
        Ok(())
    }

    /// Refuses a `kind` that is not at the top of a rule on an event, unless
    /// what is there was refused already.
    fn misplaced_kind(&mut self, path: &str) -> Refused {
        if let Err(refused) = self.kinds {
            return refused;
        }
        let reason = "must stand at the top of the match, not in a group";
        self.report.refuse(path, reason)
    }

    /// Whether every moment the rule may wait for has the patterns it
    /// tests: an event carries only whether the control has text.
    fn patterns_are_had(&mut self, supports: &ObjectFact, path: &str) -> Parsed<()> {
        let mut patterns = Vec::new();
        supports.uses(&Place::OWN, &mut |_, used| patterns.push(used));
        for pattern in patterns {
            self.had(pattern, path)?;
            self.report.needs(path, pattern);
        }
        Ok(())
    }

    /// What a fact's value asks: each atom, and whether it must hold or
    /// must not. A `false` is a `not`, so that both count a question that
    /// could not be answered alike.
    fn fact_and_absence(
        &mut self,
        fact: Fact,
        value: &Value,
        path: &str,
    ) -> Parsed<Vec<(Atom, bool)>> {
        if fact == Fact::Attributes {
            return self.attributes(value, path);
        }
        let Tested { absences, rest } = split(self.report, value, path, || {
            denial(outside(path, fact.name()), fact.name())
        })?;
        let mut found = Vec::new();
        for (absence, is) in absences {
            if absence == Absence::Missing && !absence.is_of(fact) {
                let reason = format!("`{}` cannot be missing", fact.name());
                return Err(self.report.refuse(&format!("{path}.missing"), reason));
            }
            found.push((self.absence(fact, absence, is, path)?, is));
        }
        if let Some(rest) = rest {
            let is = rest.as_bool() != Some(false);
            found.push((self.fact(fact, &rest, path)?, is));
        }
        Ok(found)
    }

    /// The value of a fact.
    fn fact(&mut self, fact: Fact, value: &Value, path: &str) -> Parsed<Atom> {
        let text = |parser: &mut Self, text| {
            let tests = parser.tests(fact, value, path)?;
            Ok(ObjectFact::Text(text, tests).into())
        };
        let class = |parser: &mut Self, class| {
            let tests = parser.tests(fact, value, path)?;
            parser.warn_of_renamed(class, &tests, path);
            Ok(WindowFact::Class(ClassFact::Is(class, tests)).into())
        };
        Ok(match fact {
            Fact::WindowClass => class(self, WindowClass::Own)?,
            Fact::ParentWindowClass => class(self, WindowClass::Parent)?,
            Fact::TopLevelWindowClass => class(self, WindowClass::TopLevel)?,
            Fact::RawWindowClass => WindowFact::Class(ClassFact::Is(
                WindowClass::Raw,
                self.tests(fact, value, path)?,
            ))
            .into(),
            Fact::UnwrappedWindowClass => Atom::UnwrappedClass(self.tests(fact, value, path)?),
            Fact::WindowControlId => {
                WindowFact::WindowControlId(self.tests(fact, value, path)?).into()
            }
            Fact::WindowsBuild => WindowFact::WindowsBuild(self.tests(fact, value, path)?).into(),
            Fact::ApplicationVersion => {
                WindowFact::ApplicationVersion(self.tests(fact, value, path)?).into()
            }
            Fact::Role => ObjectFact::Role(self.one_of(fact, value, path)?).into(),
            Fact::States => ObjectFact::States(self.tests(fact, value, path)?).into(),
            Fact::Name => text(self, Text::Name)?,
            Fact::Value => text(self, Text::Value)?,
            Fact::Description => text(self, Text::Description)?,
            Fact::AutomationId => text(self, Text::AutomationId)?,
            Fact::UiaClassName => text(self, Text::UiaClassName)?,
            Fact::Framework => text(self, Text::Framework)?,
            Fact::ProviderDescription => text(self, Text::ProviderDescription)?,
            Fact::Presentation => ObjectFact::Presentation(self.one_of(fact, value, path)?).into(),
            Fact::IsWindowContent => self
                .yes_no(value, path)
                .map(|_| ObjectFact::IsWindowContent.into())?,
            Fact::ChildCount => ObjectFact::ChildCount(self.child_count(value, path)?).into(),
            Fact::ControlType => ObjectFact::ControlType(self.one_of(fact, value, path)?).into(),
            Fact::Supports => ObjectFact::Supports(self.tests(fact, value, path)?).into(),
            // Read apart, since it holds a fact for each of its names.
            Fact::Attributes | Fact::Kind => return Err(self.misplaced_kind(path)),
            Fact::Property => self.property(value, path)?.into(),
            Fact::Activity => EventFact::Activity(self.tests(fact, value, path)?).into(),
            Fact::ObjectId => EventFact::ObjectId(self.tests(fact, value, path)?).into(),
            Fact::ChildId => EventFact::ChildId(self.tests(fact, value, path)?).into(),
            Fact::IsCurrentFocus => self
                .yes_no(value, path)
                .map(|_| EventRuleFact::IsCurrentFocus.into())?,
            Fact::InCurrentFocusWindow => self
                .yes_no(value, path)
                .map(|_| EventRuleFact::InCurrentFocusWindow.into())?,
            Fact::FocusInside => self
                .yes_no(value, path)
                .map(|_| EventRuleFact::FocusInside.into())?,
            Fact::WindowFocused => self
                .yes_no(value, path)
                .map(|_| EventRuleFact::WindowFocused.into())?,
        })
    }

    fn tests<C: Condition>(
        &mut self,
        fact: Fact,
        value: &Value,
        path: &str,
    ) -> Parsed<OneOrMore<C>> {
        tests(self.report, fact, value, path)
    }

    /// The names of a fact with one value.
    fn one_of<T: verbatim_rule_types::Vocabulary>(
        &mut self,
        fact: Fact,
        value: &Value,
        path: &str,
    ) -> Parsed<OneOrMore<T>> {
        // Only `any-of` tests it, so there is one test.
        Ok(self.tests::<OneOf<T>>(fact, value, path)?.into_first().0)
    }

    fn yes_no(&mut self, value: &Value, path: &str) -> Parsed<bool> {
        value.as_bool().ok_or_else(|| {
            let reason = "must be true or false";
            self.report.refuse(path, reason)
        })
    }

    /// One exact number: a rule needs to know no more of the children.
    fn child_count(&mut self, value: &Value, path: &str) -> Parsed<ChildCount> {
        let count = value
            .as_integer()
            .and_then(|count| u16::try_from(count).ok())
            .and_then(ChildCount::new);
        count.ok_or_else(|| {
            let reason = format!(
                "must be one whole number from 0 to {}, not {}",
                verbatim_rule_types::MOST_CONTROLS_SEEN - 1,
                shown(value)
            );
            self.report.refuse(path, reason)
        })
    }

    /// Warns of a class no control is seen with, in a built-in file. In an
    /// installed one the real name matches too.
    fn warn_of_renamed(&mut self, class: WindowClass, tests: &OneOrMore<TextTest>, path: &str) {
        if self.report.origin != Origin::BuiltIn {
            return;
        }
        let raw = if class == WindowClass::Own {
            ", or `raw-window-class`"
        } else {
            ""
        };
        for test in tests.iter() {
            // Only a whole name can be known never to match.
            let TextTest::Is(names) = test else { continue };
            for name in names.iter() {
                let window = seen_by_built_in_rules(name);
                let Some(seen) = window.name() else { continue };
                if seen != name {
                    let reason = format!(
                        "\"{name}\" never matches, since a built-in rule renames that class; \
                         use \"{seen}\"{raw}"
                    );
                    self.report.warn(path, reason);
                }
            }
        }
    }

    fn attributes(&mut self, value: &Value, path: &str) -> Parsed<Vec<(Atom, bool)>> {
        let reason = "must be a table of attribute names, each with a test of its text";
        let Some(table) = value.as_table() else {
            return Err(self.report.refuse(path, reason));
        };
        if table.is_empty() {
            return Err(self.report.refuse(path, reason));
        }
        let mut found = Vec::new();
        let mut wrong = Ok(());
        for (name, value) in table {
            let here = key_path(path, name);
            let mut add = |test, is| {
                let name = name.clone();
                found.push((
                    ObjectFact::Attribute(AttributeFact { name, test }).into(),
                    is,
                ));
            };
            let Tested { absences, rest } = match split(self.report, value, &here, || {
                denial(outside(path, "attributes"), &key_path("attributes", name))
            }) {
                Ok(tested) => tested,
                Err(refused) => {
                    wrong = Err(refused);
                    continue;
                }
            };
            for (absence, is) in absences {
                add(
                    match absence {
                        Absence::Missing => AttributeTest::Missing,
                        Absence::Blank => AttributeTest::Blank,
                    },
                    is,
                );
            }
            if let Some(rest) = rest {
                match self.tests(Fact::Attributes, &rest, &here) {
                    Ok(tests) => add(AttributeTest::Text(tests), true),
                    Err(refused) => wrong = Err(refused),
                }
            }
        }
        wrong.map(|()| found)
    }

    /// The properties of a change, each one some kind of the rule tells.
    fn property(&mut self, value: &Value, path: &str) -> Parsed<EventFact> {
        let properties: OneOrMore<verbatim_rule_types::Property> =
            self.one_of(Fact::Property, value, path)?;
        let is_told = |property| {
            self.moments
                .iter()
                .any(|moment| moment.properties().contains(property))
        };
        let untold: Vec<_> = properties.iter().filter(|each| !is_told(each)).collect();
        let mut result = Ok(());
        // With no property at all, its own refusal says so.
        if self
            .moments
            .iter()
            .all(|moment| !moment.properties().is_empty())
            && !self.moments.is_empty()
        {
            for each in untold {
                let reason = format!("\"{}\" changes with none of the rule's kinds", each.name());
                result = Err(self.report.refuse(path, reason));
            }
        }
        result.map(|()| EventFact::Property(properties))
    }

    /// A `missing` or `blank` of a fact, which its value holds.
    fn absence(&mut self, fact: Fact, absence: Absence, is: bool, path: &str) -> Parsed<Atom> {
        let name = fact.name();
        let here = format!("{path}.{}", absence.name());
        let text = Text::named(name);
        let is_text = text.is_some() || fact == Fact::Activity;
        if absence == Absence::Blank {
            return match text {
                Some(text) => Ok(ObjectFact::Blank(text).into()),
                None if fact == Fact::Activity => Ok(EventFact::BlankActivity.into()),
                None => {
                    let reason = format!("`{name}` is not a text, so it cannot be blank");
                    Err(self.report.refuse(&here, reason))
                }
            };
        }
        if is_text {
            self.never_missing(fact, is, &here)?;
        }
        self.backends?;
        match (fact, SpokenText::named(name)) {
            (Fact::ParentWindowClass, _) => Ok(WindowFact::Class(ClassFact::MissingParent).into()),
            (Fact::ApplicationVersion, _) => Ok(WindowFact::MissingApplicationVersion.into()),
            (_, Some(text)) => Ok(ObjectFact::Missing(text).into()),
            (_, None) => Err(self
                .report
                .refuse(&here, format!("`{name}` is never missing"))),
        }
    }

    /// `missing` of a relative, if that is what the table asks.
    fn no_relative(
        &mut self,
        relative: Relative,
        value: &Value,
        path: &str,
    ) -> Parsed<Option<bool>> {
        let Some(table) = value.as_table() else {
            return Ok(None);
        };
        // The old order has its own refusal, which shows the new one.
        let is_name = |value: &Value| value.is_str() || value.is_array() || value.is_table();
        let Some(value) = table.get("missing").filter(|value| !is_name(value)) else {
            return Ok(None);
        };
        let here = format!("{path}.missing");
        let is = self.yes_no(value, &here)?;
        let instead = match (relative, is) {
            (Relative::Child, true) => "child-count = 0",
            (Relative::Child, false) => "not.child-count = 0",
            (Relative::Ancestor, true) => "parent.missing = true",
            (Relative::Ancestor, false) => "parent.missing = false",
            (Relative::One(OneStep::LastChild), true) => "first-child.missing = true",
            (Relative::One(OneStep::LastChild), false) => "first-child.missing = false",
            _ if table.len() > 1 => {
                let reason = format!(
                    "must stand alone: any other condition on `{}` already needs one",
                    relative.name()
                );
                return Err(self.report.refuse(&here, reason));
            }
            _ => return Ok(Some(is)),
        };
        let reason = format!("is written `{}{instead}`", outside(path, relative.name()));
        Err(self.report.refuse(&here, reason))
    }

    /// Refuses the old order, in which `missing` or `blank` came first.
    fn absence_first(&mut self, absence: Absence, value: &Value, here: &str) -> Refused {
        let word = absence.name();
        if value.is_bool() {
            let reason = match absence {
                Absence::Blank => "is a test of a text, as in `name.blank = true`",
                Absence::Missing if here.ends_with("current-focus.missing") => {
                    "must stand alone: any other condition on it already needs one"
                }
                Absence::Missing => {
                    "stands after the fact or control it tests, as in `next.missing = true`"
                }
            };
            return self.report.refuse(here, reason);
        }
        let outside = outside(here, word);
        let is_blank = |name| {
            Fact::named(name)
                .is_some_and(|fact| Text::named(name).is_some() && self.is_never_missing(fact))
        };
        let mut tests: Vec<String> = plain_names(value)
            .into_iter()
            .map(|name| match (absence, name) {
                (Absence::Missing, "child") => "child-count = 0".to_owned(),
                (Absence::Missing, "ancestor") => "parent.missing = true".to_owned(),
                (Absence::Missing, "last-child") => "first-child.missing = true".to_owned(),
                (Absence::Missing, _) if is_blank(name) => format!("{name}.blank = true"),
                _ => format!("{name}.{word} = true"),
            })
            .collect();
        if tests.is_empty() {
            tests.push("name.blank = true".to_owned());
        }
        // A list asks for any of its names.
        let is_any = tests.len() > 1 && value.get("all-of").is_none();
        let written = if is_any {
            format!("`{outside}any-of = [{{ {} }}]`", tests.join(" }, { "))
        } else {
            let lines = tests.iter().map(|test| format!("`{outside}{test}`"));
            lines.collect::<Vec<_>>().join(", ")
        };
        let reason = format!("stands after what it tests: {written}");
        self.report.refuse(here, reason)
    }

    /// Whether this text is one UI Automation always gives, in a rule that
    /// could be judged there.
    fn is_never_missing(&self, text: Fact) -> bool {
        let is_judged_there = match self.backends {
            Ok(Backends::Only(Backend::Uia)) => true,
            Ok(Backends::Both) => text.of() == FactOf::Control,
            Ok(Backends::Only(Backend::Msaa)) | Err(Refused { .. }) => false,
        };
        text != Fact::Value && is_judged_there
    }

    /// Refuses `missing` for a text UI Automation always gives, if the rule
    /// could be judged there.
    fn never_missing(&mut self, text: Fact, is: bool, path: &str) -> Parsed<()> {
        if !self.is_never_missing(text) {
            return Ok(());
        }
        let name = text.name();
        let or = if text.of() == FactOf::Control {
            ", or `backend = \"msaa\"`"
        } else {
            ""
        };
        let reason = format!(
            "is never true of `{name}` in UI Automation, which answers an empty text; write \
             `{}blank = {is}`{or}",
            outside(path, "missing")
        );
        Err(self.report.refuse(path, reason))
    }
}

/// The fact, or its denial.
fn held<L>(fact: Matcher<L>, is: bool) -> Matcher<L> {
    if is {
        fact
    } else {
        Matcher::Not(Box::new(fact))
    }
}

/// One fact as it is, or several as all of them.
fn all<L>(facts: OneOrMore<Matcher<L>>) -> Matcher<L> {
    if facts.iter().count() == 1 {
        facts.into_first()
    } else {
        Matcher::All(facts)
    }
}

/// The facts and relatives a match may name.
fn known_names() -> Vec<String> {
    let mut known = Fact::names();
    known.extend(Relative::names());
    known.push("current-focus".to_owned());
    known
}

/// The one backend that knows facts of this, if it is not both.
const fn only_with(of: FactOf) -> Option<Backend> {
    match of {
        FactOf::UiaControl | FactOf::UiaEvent => Some(Backend::Uia),
        FactOf::MsaaControl | FactOf::MsaaEvent | FactOf::Focus => Some(Backend::Msaa),
        FactOf::Window | FactOf::Control | FactOf::Event => None,
    }
}

/// Whether a rule for these backends can name facts of this.
pub(crate) fn is_of(of: FactOf, backends: Parsed<Backends>) -> bool {
    only_with(of).is_none_or(|needs| match backends {
        Ok(Backends::Only(backend)) => backend == needs,
        Ok(Backends::Both) => false,
        Err(Refused { .. }) => true,
    })
}

/// A backend's name in a rule file.
pub(crate) const fn word(backend: Backend) -> &'static str {
    match backend {
        Backend::Uia => "uia",
        Backend::Msaa => "msaa",
    }
}
