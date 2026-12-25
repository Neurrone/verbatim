//! Reads a rule's match into its typed facts, checking each fact against
//! what the rule's action, backend and events have.

use toml::Value;
use verbatim_model::Backend;

use crate::action::Subject;
use crate::file::Origin;
use crate::moment::Moment;
use crate::names::{Fact, FactOf, Relative, SpokenText, Text, Vocabulary as _, near};
use crate::raw::{
    IDENTIFYING, has_ids_of_content, identifies, is_on_demand, items, key_path, names_directly,
    refuse_misplaced, relatives, shown,
};
use crate::refusal::{Parsed, Refused, Report};
use crate::rule::{
    AttributeTest, Backends, ChildCount, EventFact, EventRuleFact, FirstStepFact, FocusTest,
    Matcher, NearFact, ObjectFact, OneOrMore, RenameFact, RuleFact, Step, Used, Uses as _,
    WindowClass, WindowFact,
};
use crate::values::{Condition, OneOf, TextTest, plain_list, tests};

/// A fact as it is read, before its place says whether it may stand there.
pub(crate) enum Atom {
    Object(ObjectFact),
    Event(EventRuleFact),
    /// The class a part was taken from, which only a rename tests.
    UnwrappedClass(OneOrMore<TextTest>),
}

impl From<WindowFact> for Atom {
    fn from(fact: WindowFact) -> Self {
        Self::Object(ObjectFact::Window(fact))
    }
}

impl From<ObjectFact> for Atom {
    fn from(fact: ObjectFact) -> Self {
        Self::Object(fact)
    }
}

impl From<EventRuleFact> for Atom {
    fn from(fact: EventRuleFact) -> Self {
        Self::Event(fact)
    }
}

impl From<EventFact> for Atom {
    fn from(fact: EventFact) -> Self {
        Self::Event(EventRuleFact::Event(fact))
    }
}

/// The facts one place of a rule can hold. `None` is a fact it cannot.
pub(crate) trait Level: Sized {
    /// The facts of a control one step from here.
    type Near: Level;
    fn atom(atom: Atom) -> Option<Self>;
    fn step(step: Step<Self::Near>) -> Option<Self>;
    fn current_focus(test: FocusTest) -> Option<Self>;
}

/// A level that holds no relative and no focus.
macro_rules! flat {
    ($level:ty, $atom:ident => $body:expr) => {
        impl Level for $level {
            type Near = ObjectFact;
            fn atom($atom: Atom) -> Option<Self> {
                $body
            }
            fn step(_: Step<ObjectFact>) -> Option<Self> {
                None
            }
            fn current_focus(_: FocusTest) -> Option<Self> {
                None
            }
        }
    };
}

flat!(ObjectFact, atom => match atom {
    Atom::Object(fact) => Some(fact),
    Atom::Event(_) | Atom::UnwrappedClass(_) => None,
});

flat!(WindowFact, atom => match atom {
    Atom::Object(ObjectFact::Window(fact)) => Some(fact),
    Atom::Object(_) | Atom::Event(_) | Atom::UnwrappedClass(_) => None,
});

flat!(RenameFact, atom => match atom {
    Atom::UnwrappedClass(tests)
    | Atom::Object(ObjectFact::Window(WindowFact::Class(WindowClass::Raw, tests))) => {
        Some(Self::Class(tests))
    }
    Atom::Object(ObjectFact::Window(fact)) => match fact {
        WindowFact::ControlId(tests) => Some(Self::ControlId(tests)),
        WindowFact::WindowsVersion(tests) => Some(Self::WindowsVersion(tests)),
        WindowFact::ApplicationVersion(tests) => Some(Self::ApplicationVersion(tests)),
        WindowFact::MissingApplicationVersion => Some(Self::MissingApplicationVersion),
        WindowFact::Class(..) | WindowFact::MissingParentClass => None,
    },
    Atom::Object(_) | Atom::Event(_) => None,
});

// The real class, whose part a rule takes.
flat!(OneOrMore<TextTest>, atom => match atom {
    Atom::Object(ObjectFact::Window(WindowFact::Class(WindowClass::Raw, tests))) => Some(tests),
    Atom::Object(_) | Atom::Event(_) | Atom::UnwrappedClass(_) => None,
});

impl<F: Level> Level for NearFact<F> {
    type Near = F;

    fn atom(atom: Atom) -> Option<Self> {
        ObjectFact::atom(atom).map(Self::Object)
    }

    fn step(step: Step<F>) -> Option<Self> {
        Some(Self::Step(step))
    }

    fn current_focus(_: FocusTest) -> Option<Self> {
        None
    }
}

impl Level for RuleFact {
    type Near = FirstStepFact;

    fn atom(atom: Atom) -> Option<Self> {
        ObjectFact::atom(atom).map(Self::Object)
    }

    fn step(step: Step<FirstStepFact>) -> Option<Self> {
        Some(Self::Step(step))
    }

    fn current_focus(test: FocusTest) -> Option<Self> {
        Some(Self::CurrentFocus(test))
    }
}

impl Level for EventRuleFact {
    type Near = FirstStepFact;

    fn atom(atom: Atom) -> Option<Self> {
        match atom {
            Atom::Event(fact) => Some(fact),
            Atom::Object(_) | Atom::UnwrappedClass(_) => RuleFact::atom(atom).map(Self::Control),
        }
    }

    fn step(step: Step<FirstStepFact>) -> Option<Self> {
        RuleFact::step(step).map(Self::Control)
    }

    fn current_focus(test: FocusTest) -> Option<Self> {
        RuleFact::current_focus(test).map(Self::Control)
    }
}

/// How many of `not` and `any-of` may stand inside each other, relatives
/// and `all-of` between them or not: what NVDA's corrections need.
const MOST_NESTED: u8 = 3;

/// How many steps a rule may take from its control to a relative, `missing`
/// ones included, as [`FirstStepFact`] holds them: each may cost a call to
/// the application.
const MOST_STEPS: u8 = 3;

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

/// `missing` or `blank`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Absence {
    Missing,
    Blank,
}

/// Reads one rule's match.
pub(crate) struct MatchParser<'a> {
    pub(crate) report: &'a mut Report,
    pub(crate) subject: Parsed<Subject>,
    pub(crate) backends: Parsed<Backends>,
    /// Every moment the rule may have to wait for, whose facts are all it
    /// may name; empty when a mistake elsewhere hides them.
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

/// Whether what this names holds a matcher on one control, with no relative.
fn holds_no_relative(inside: &str) -> bool {
    matches!(inside, "current-focus" | "redirect-focus")
}

/// Reads which ancestor a `redirect-focus` hands the focus to. Every fact of
/// a control it may name is known when the redirect is judged.
pub(crate) fn redirect_target(
    report: &mut Report,
    backends: Parsed<Backends>,
    value: &Value,
    path: &str,
) -> Parsed<Matcher<ObjectFact>> {
    let mut parser = MatchParser {
        report,
        subject: Ok(Subject::Control),
        backends,
        moments: backends.map_or_default(Moment::of_control),
        kinds: Ok(()),
        names_raw_class: false,
        names_unwrapped_class: false,
    };
    let around = Around {
        inside: Some("redirect-focus"),
        ..Around::default()
    };
    parser.group(value, path, around)
}

impl MatchParser<'_> {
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
                    by_one_of_identifying()
                );
                found.push(Err(self.report.refuse(&here, reason)));
            }
            // Read with the action, whose events it says.
            let is_top_kind = path == "match" && Fact::named(key) == Some(Fact::Kind);
            if !(is_top_kind && matches!(self.subject, Ok(Subject::Event(_)))) {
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
                self.subject?;
                return Err(self.misplaced_kind(here));
            }
            let usable = self.usable(Used::Fact(fact), here, around);
            let atom = self.fact(fact, value, here);
            usable?;
            let atom = atom?;
            if let Atom::Object(object @ ObjectFact::Supports(_)) = &atom {
                self.patterns_are_had(object, here)?;
            }
            return self.placed(L::atom(atom), here);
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
                Ok(Matcher::Not(Box::new(self.group(value, here, around)?)))
            }
            "missing" => self.absent(Absence::Missing, value, here, around),
            "blank" => self.absent(Absence::Blank, value, here, around),
            "current-focus" => {
                let usable = self.usable(Used::CurrentFocus, here, around);
                let around = Around {
                    inside: Some("current-focus"),
                    ..around
                };
                let inner = self.group::<ObjectFact>(value, here, around);
                usable?;
                let test = FocusTest::Is(Box::new(inner?));
                self.placed(L::current_focus(test), here)
            }
            "id" | "backend" | "action" => Err(refuse_misplaced(self.report, here, key)),
            _ => {
                let mut known = known_names();
                known.extend(["any-of", "all-of", "not", "missing", "blank"].map(str::to_owned));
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
        self.subject?;
        fact.map(Matcher::Fact).ok_or_else(|| {
            let reason = "cannot stand here";
            self.report.refuse(here, reason)
        })
    }

    /// Whether this read needs a fact that says which controls the rule is
    /// about. A focus has few parents, and there is one focus an event.
    fn is_costly(&self, key: &str, value: &Value, around: Around) -> bool {
        let is_on_window = matches!(
            self.subject,
            Ok(Subject::ReadWith | Subject::ReadClassAs { .. })
        );
        let is_of_event = Fact::named(key) == Some(Fact::FocusInside) && around.inside.is_some();
        let relatives = relatives(key, value);
        let is_misplaced = around.inside.is_some_and(holds_no_relative) && !relatives.is_empty();
        if is_on_window || is_of_event || is_misplaced {
            return false; // Refused for another reason.
        }
        // With no moments, the kind was refused, and may have been a focus.
        let is_focus = self.subject != Ok(Subject::Control)
            && self.moments.iter().all(|moment| moment.is_of_focus());
        let is_few = !relatives.is_empty()
            && relatives
                .iter()
                .all(|relative| matches!(relative.name(), "parent" | "ancestor"));
        !(is_focus && is_few) && is_on_demand(key, value)
    }

    /// Whether the action, the backend and the moment have this.
    fn usable(&mut self, used: Used, path: &str, around: Around) -> Parsed<()> {
        let of = match used {
            Used::Fact(fact) => Some(fact.of()),
            Used::Pattern(_) | Used::Relative(_) | Used::CurrentFocus => None,
        };
        self.names_raw_class |= used == Used::Fact(Fact::RawWindowClass);
        self.names_unwrapped_class |= used == Used::Fact(Fact::UnwrappedWindowClass);
        let mut result = Ok(());
        if matches!(used, Used::Relative(_)) {
            if let Some(inside) = around.inside.filter(|inside| holds_no_relative(inside)) {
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
        if let Used::Fact(fact) = used {
            self.usable_class(fact, path)?;
        }
        self.usable_backend(of, path)?;
        self.had(used, path)?;
        result
    }

    /// Whether a rule about a window's class may name this fact, and
    /// whether only such a rule may.
    fn usable_class(&mut self, fact: Fact, path: &str) -> Parsed<()> {
        let is_fixed = matches!(self.subject, Ok(Subject::ReadClassAs { is_fixed: true }));
        let takes_part = matches!(self.subject, Ok(Subject::ReadClassAs { is_fixed: false }));
        let is_decided_class = matches!(
            fact,
            Fact::WindowClass | Fact::ParentWindowClass | Fact::TopLevelWindowClass
        );
        if fact == Fact::UnwrappedWindowClass && !is_fixed {
            self.subject?;
            let reason = "is only for `read-class-as` with a fixed name";
            return Err(self.report.refuse(path, reason));
        }
        if is_decided_class && (is_fixed || takes_part) {
            let reason = "is what `read-class-as` rules decide; use `raw-window-class` or \
                          `unwrapped-window-class`";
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
        let is_on_window = matches!(
            self.subject,
            Ok(Subject::ReadWith | Subject::ReadClassAs { .. })
        );
        let needs = match of {
            Some(FactOf::UiaControl | FactOf::UiaEvent) => Backend::Uia,
            Some(FactOf::MsaaControl | FactOf::MsaaEvent | FactOf::Focus) => Backend::Msaa,
            Some(FactOf::Window | FactOf::Control | FactOf::Event) | None => return Ok(()),
        };
        match self.backends {
            Ok(Backends::Only(backend)) if backend != needs && !is_on_window => {
                let reason = format!("is not known with `backend = \"{}\"`", word(backend));
                Err(self.report.refuse(path, reason))
            }
            Ok(Backends::Both) if !is_on_window => {
                let reason = format!(
                    "is not a shared fact; it needs `backend = \"{}\"`",
                    word(needs)
                );
                Err(self.report.refuse(path, reason))
            }
            Ok(_) | Err(Refused { .. }) => Ok(()),
        }
    }

    /// Whether every moment the rule may wait for has this.
    fn had(&mut self, used: Used, path: &str) -> Parsed<()> {
        for moment in &self.moments {
            if let Some(why) = moment.lacks(used) {
                let action = match self.subject? {
                    Subject::Control => "an action on a control".to_owned(),
                    Subject::ReadWith => "`read-with`".to_owned(),
                    Subject::ReadClassAs { .. } => "`read-class-as`".to_owned(),
                    Subject::Event(word) => format!("`{}`", word.name()),
                };
                let reason = format!("cannot be used by {action} {moment}: {why}");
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
        supports.uses(&mut |used| patterns.push(used));
        for pattern in patterns {
            self.had(pattern, path)?;
        }
        Ok(())
    }

    /// The value of a fact.
    fn fact(&mut self, fact: Fact, value: &Value, path: &str) -> Parsed<Atom> {
        let text = |parser: &mut Self, text| {
            let tests = parser.tests(fact, value, path)?;
            Ok(ObjectFact::Text(text, tests).into())
        };
        let class = |parser: &mut Self, class| {
            let tests = parser.tests(fact, value, path)?;
            parser.warn_of_renamed(&tests, path);
            Ok(WindowFact::Class(class, tests).into())
        };
        Ok(match fact {
            Fact::WindowClass => class(self, WindowClass::Own)?,
            Fact::ParentWindowClass => class(self, WindowClass::Parent)?,
            Fact::TopLevelWindowClass => class(self, WindowClass::TopLevel)?,
            Fact::RawWindowClass => {
                WindowFact::Class(WindowClass::Raw, self.tests(fact, value, path)?).into()
            }
            Fact::UnwrappedWindowClass => Atom::UnwrappedClass(self.tests(fact, value, path)?),
            Fact::ControlId => WindowFact::ControlId(self.tests(fact, value, path)?).into(),
            Fact::WindowsVersion => {
                WindowFact::WindowsVersion(self.tests(fact, value, path)?).into()
            }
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
            Fact::IsWindowContent => ObjectFact::IsWindowContent(self.yes_no(value, path)?).into(),
            Fact::ChildCount => ObjectFact::ChildCount(self.child_count(value, path)?).into(),
            Fact::ControlType => ObjectFact::ControlType(self.one_of(fact, value, path)?).into(),
            Fact::Supports => ObjectFact::Supports(self.tests(fact, value, path)?).into(),
            Fact::Attributes => ObjectFact::Attributes(self.attributes(value, path)?).into(),
            Fact::Kind => return Err(self.misplaced_kind(path)),
            Fact::Property => self.property(value, path)?.into(),
            Fact::Activity => EventFact::Activity(self.tests(fact, value, path)?).into(),
            Fact::ObjectId => EventFact::ObjectId(self.tests(fact, value, path)?).into(),
            Fact::ChildId => EventFact::ChildId(self.tests(fact, value, path)?).into(),
            Fact::IsCurrentFocus => EventRuleFact::IsCurrentFocus(self.yes_no(value, path)?).into(),
            Fact::InCurrentFocusWindow => {
                EventRuleFact::InCurrentFocusWindow(self.yes_no(value, path)?).into()
            }
            Fact::FocusInside => EventRuleFact::FocusInside(self.yes_no(value, path)?).into(),
            Fact::WindowFocused => EventRuleFact::WindowFocused(self.yes_no(value, path)?).into(),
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
    fn one_of<T: crate::names::Vocabulary>(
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
        let count = value.as_integer().and_then(ChildCount::new);
        count.ok_or_else(|| {
            let reason = format!(
                "must be one whole number from 0 to {}, not {}",
                ChildCount::MOST_SEEN - 1,
                shown(value)
            );
            self.report.refuse(path, reason)
        })
    }

    /// Warns of a class no control is seen with, in a built-in file. In an
    /// installed one the real name matches too.
    fn warn_of_renamed(&mut self, tests: &OneOrMore<TextTest>, path: &str) {
        if self.report.origin != Origin::BuiltIn {
            return;
        }
        for test in tests.iter() {
            // Only a whole name can be known never to match.
            let TextTest::Is(names) = test else { continue };
            for name in names.iter() {
                let seen = verbatim_window_classes::normalize(name);
                if seen != name {
                    let reason = format!(
                        "\"{name}\" never matches, since a built-in rule renames that class; \
                         use \"{seen}\", or `raw-window-class`"
                    );
                    self.report.warn(path, reason);
                }
            }
        }
    }

    fn attributes(&mut self, value: &Value, path: &str) -> Parsed<OneOrMore<AttributeTest>> {
        let reason = "must be a table of attribute names, each with a test of its text";
        let Some(table) = value.as_table() else {
            return Err(self.report.refuse(path, reason));
        };
        let mut found = Vec::new();
        for (name, value) in table {
            let tests = self.tests(Fact::Attributes, value, &key_path(path, name));
            found.push(tests.map(|tests| AttributeTest {
                name: name.clone(),
                tests,
            }));
        }
        OneOrMore::new(every(found)?).ok_or_else(|| self.report.refuse(path, reason))
    }

    /// The properties of a change, each one some kind of the rule tells.
    fn property(&mut self, value: &Value, path: &str) -> Parsed<EventFact> {
        let properties: OneOrMore<crate::names::Property> =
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

    /// The names in `missing` or `blank`.
    fn absent<L: Level>(
        &mut self,
        absence: Absence,
        value: &Value,
        path: &str,
        around: Around,
    ) -> Parsed<Matcher<L>> {
        let Some(table) = value.as_table() else {
            if value.is_array() {
                return Err(plain_list(self.report, path));
            }
            return self.absent_name(absence, value, path, around);
        };
        let mut found = Vec::new();
        for (key, value) in table {
            let here = key_path(path, key);
            found.push(match key.as_str() {
                "any-of" | "all-of" => self.absent_names(absence, value, key, path, around),
                _ => {
                    let reason = "takes one name, { any-of = [...] } or { all-of = [...] }";
                    Err(self.report.unknown(&here, reason))
                }
            });
        }
        if found.is_empty() {
            let reason = "takes one name, { any-of = [...] } or { all-of = [...] }";
            found.push(Err(self.report.refuse(path, reason)));
        }
        self.combined(found, true, path)
    }

    /// The names in one list of `missing` or `blank`.
    fn absent_names<L: Level>(
        &mut self,
        absence: Absence,
        value: &Value,
        key: &str,
        path: &str,
        around: Around,
    ) -> Parsed<Matcher<L>> {
        let here = format!("{path}.{key}");
        let Some(list) = value.as_array() else {
            return Err(self.report.refuse(&here, "must be a list"));
        };
        if list.is_empty() {
            let reason = "is an empty list, which can never match";
            return Err(self.report.refuse(&here, reason));
        }
        let mut found = Vec::new();
        for name in list {
            found.push(self.absent_name(absence, name, path, around));
        }
        self.combined(found, key == "all-of", path)
    }

    fn absent_name<L: Level>(
        &mut self,
        absence: Absence,
        value: &Value,
        path: &str,
        around: Around,
    ) -> Parsed<Matcher<L>> {
        let Some(name) = value.as_str() else {
            let reason = format!("{} is not the name of a fact or a relative", shown(value));
            return Err(self.report.refuse(path, reason));
        };
        let fact = Fact::named(name);
        let used = if let Some(fact) = fact {
            Used::Fact(fact)
        } else if let Some(relative) = Relative::named(name) {
            Used::Relative(relative)
        } else if name == "current-focus" {
            Used::CurrentFocus
        } else {
            let reason = format!(
                "\"{name}\" is not a fact or a relative{}",
                near(name, &known_names())
            );
            return Err(self.report.unknown(path, &reason));
        };
        let text = Text::named(name);
        let is_text = text.is_some() || fact == Some(Fact::Activity);
        if absence == Absence::Blank && !is_text {
            let reason = format!("\"{name}\" is not a text, so it cannot be blank");
            return Err(self.report.refuse(path, reason));
        }
        let is_missable = match fact {
            None | Some(Fact::ParentWindowClass | Fact::ApplicationVersion) => true,
            Some(_) => is_text,
        };
        if !is_missable {
            let reason = format!("\"{name}\" cannot be missing");
            return Err(self.report.refuse(path, reason));
        }
        if absence == Absence::Missing {
            self.never_missing(name, fact.filter(|_| is_text), path)?;
        }
        self.usable(used, path, around)?;
        let fact = match (absence, used) {
            (Absence::Blank, _) => L::atom(text.map_or_else(
                || EventFact::BlankActivity.into(),
                |text| ObjectFact::Blank(text).into(),
            )),
            (Absence::Missing, Used::Relative(relative)) => L::step(Step::Missing(relative)),
            (Absence::Missing, Used::CurrentFocus) => L::current_focus(FocusTest::Missing),
            (Absence::Missing, Used::Fact(Fact::ParentWindowClass)) => {
                L::atom(WindowFact::MissingParentClass.into())
            }
            (Absence::Missing, Used::Fact(Fact::ApplicationVersion)) => {
                L::atom(WindowFact::MissingApplicationVersion.into())
            }
            (Absence::Missing, Used::Fact(_) | Used::Pattern(_)) => {
                SpokenText::named(name).and_then(|text| L::atom(ObjectFact::Missing(text).into()))
            }
        };
        self.backends?;
        self.placed(fact, path)
    }

    /// Refuses `missing` for a text UI Automation always gives, if the rule
    /// could be judged there.
    fn never_missing(&mut self, name: &str, text: Option<Fact>, path: &str) -> Parsed<()> {
        let Some(text) = text.filter(|text| *text != Fact::Value) else {
            return Ok(());
        };
        let is_shared = matches!(text.of(), FactOf::Control);
        let is_judged_there = match self.backends {
            Ok(Backends::Only(Backend::Uia)) => true,
            Ok(Backends::Both) => is_shared,
            Ok(Backends::Only(Backend::Msaa)) | Err(Refused { .. }) => false,
        };
        if !is_judged_there {
            return Ok(());
        }
        let or = if is_shared {
            ", or `backend = \"msaa\"`"
        } else {
            ""
        };
        let reason = format!(
            "\"{name}\" is never missing in UI Automation, which answers an empty text; write \
             `blank = \"{name}\"`{or}"
        );
        Err(self.report.refuse(path, reason))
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

/// The advice for a rule that reads without saying which controls.
pub(crate) fn by_one_of_identifying() -> String {
    let names: Vec<&str> = IDENTIFYING.iter().map(|fact| fact.name()).collect();
    let content = Fact::IsWindowContent.name();
    let names = names
        .join(", ")
        .replace(content, &format!("{content} = true"));
    format!("by one of {names}")
}

/// A backend's name in a rule file.
pub(crate) const fn word(backend: Backend) -> &'static str {
    match backend {
        Backend::Uia => "uia",
        Backend::Msaa => "msaa",
    }
}
