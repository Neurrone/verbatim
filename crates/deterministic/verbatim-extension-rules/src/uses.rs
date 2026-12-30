//! What a rule asks for, everything inside its match included.

use verbatim_rule_types::{
    ClassFact, ControlFlag, EventFactName, EventRuleFact, FocusTest, Matcher, MsaaEarlyFact,
    NearFact, ObjectFact, OneOrMore, OneStep, Pattern, Relative, RenameFact, RuleFact, SetTest,
    Step, TextTest, UiaEarlyFact, WindowClass, WindowFact,
};

use crate::names::Fact;

/// Something a rule asks of a control or event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Used {
    /// This fact.
    Fact(Fact),
    /// Whether it has this pattern.
    Pattern(Pattern),
    /// This step to another control.
    Relative(Relative),
    /// The committed focus.
    CurrentFocus,
}

impl Used {
    /// Everything the format has.
    pub fn all() -> impl Iterator<Item = Self> {
        let steps = OneStep::ALL.iter().copied().map(Relative::One);
        let relatives = steps.chain([Relative::Ancestor, Relative::Child, Relative::ActiveChild]);
        Fact::all()
            .map(Self::Fact)
            .chain(Pattern::ALL.iter().copied().map(Self::Pattern))
            .chain(relatives.map(Self::Relative))
            .chain([Self::CurrentFocus])
    }

    /// Its name in a rule file.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Fact(fact) => fact.name(),
            Self::Pattern(pattern) => pattern.name(),
            Self::Relative(relative) => relative.name(),
            Self::CurrentFocus => "current-focus",
        }
    }
}

/// What a fact asks for, everything inside it included, each told to `see` with
/// whether it is denied: inside a `not`, or an odd number of them, so that the match
/// can hold where it cannot be read.
pub(crate) trait Uses {
    fn uses(&self, see: &mut dyn FnMut(Used, bool));
}

impl<F: Uses> Uses for Matcher<F> {
    fn uses(&self, see: &mut dyn FnMut(Used, bool)) {
        match self {
            Self::Fact(fact) => fact.uses(see),
            Self::All(each) | Self::Any(each) => each.iter().for_each(|one| one.uses(see)),
            Self::Not(inner) => inner.uses(&mut |used, is_denied| see(used, !is_denied)),
        }
    }
}

impl Uses for ClassFact {
    fn uses(&self, see: &mut dyn FnMut(Used, bool)) {
        see(
            Used::Fact(match self {
                Self::Is(WindowClass::Own, _) => Fact::WindowClass,
                Self::Is(WindowClass::Raw, _) => Fact::RawWindowClass,
                Self::Is(WindowClass::Parent, _) | Self::MissingParent => Fact::ParentWindowClass,
                Self::Is(WindowClass::TopLevel, _) => Fact::TopLevelWindowClass,
            }),
            false,
        );
    }
}

/// The real class, for a rule that takes a part of it.
impl Uses for OneOrMore<TextTest> {
    fn uses(&self, see: &mut dyn FnMut(Used, bool)) {
        see(Used::Fact(Fact::RawWindowClass), false);
    }
}

impl Uses for MsaaEarlyFact {
    fn uses(&self, see: &mut dyn FnMut(Used, bool)) {
        see(
            Used::Fact(match self {
                Self::Class(fact) => return fact.uses(see),
                Self::ObjectId(_) => Fact::Event(EventFactName::ObjectId),
                Self::ChildId(_) => Fact::Event(EventFactName::ChildId),
                Self::IsWindowContent => Fact::Flag(ControlFlag::IsWindowContent),
            }),
            false,
        );
    }
}

impl Uses for UiaEarlyFact {
    fn uses(&self, see: &mut dyn FnMut(Used, bool)) {
        see(
            Used::Fact(match self {
                Self::Class(fact) => return fact.uses(see),
                Self::Text(text, _) | Self::Blank(text) => Fact::Text((*text).into()),
            }),
            false,
        );
    }
}

impl Uses for WindowFact {
    fn uses(&self, see: &mut dyn FnMut(Used, bool)) {
        see(
            Used::Fact(match self {
                Self::Class(fact) => return fact.uses(see),
                Self::Further(fact) => Fact::Further(fact.name()),
            }),
            false,
        );
    }
}

impl Uses for RenameFact {
    fn uses(&self, see: &mut dyn FnMut(Used, bool)) {
        see(
            Used::Fact(match self {
                // The real one if no part was taken.
                Self::Class(_) => Fact::UnwrappedWindowClass,
                Self::Further(fact) => Fact::Further(fact.name()),
            }),
            false,
        );
    }
}

impl Uses for ObjectFact {
    fn uses(&self, see: &mut dyn FnMut(Used, bool)) {
        see(
            Used::Fact(match self {
                Self::Window(fact) => return fact.uses(see),
                Self::Supports(tests) => {
                    for test in tests.iter() {
                        let (SetTest::AnyOf(patterns) | SetTest::AllOf(patterns)) = test;
                        patterns
                            .iter()
                            .for_each(|each| see(Used::Pattern(*each), false));
                    }
                    return;
                }
                Self::Role(_) => Fact::Role,
                Self::States(_) => Fact::States,
                Self::Text(text, _) | Self::Blank(text) => Fact::Text(*text),
                Self::Missing(text) => Fact::Text((*text).into()),
                Self::Presentation(_) => Fact::Presentation,
                Self::Flag(flag) => Fact::Flag(*flag),
                Self::ChildCount(_) => Fact::ChildCount,
                Self::ControlType(_) => Fact::ControlType,
                Self::Attribute(_) => Fact::Attributes,
            }),
            false,
        );
    }
}

impl<F: Uses> Uses for Step<F> {
    fn uses(&self, see: &mut dyn FnMut(Used, bool)) {
        match self {
            Self::Is(relative, matcher) => {
                see(Used::Relative(*relative), false);
                matcher.uses(see);
            }
            Self::Missing(relative) => see(Used::Relative(*relative), false),
        }
    }
}

impl<F: Uses> Uses for NearFact<F> {
    fn uses(&self, see: &mut dyn FnMut(Used, bool)) {
        match self {
            Self::Object(fact) => fact.uses(see),
            Self::Step(step) => step.uses(see),
        }
    }
}

impl Uses for RuleFact {
    fn uses(&self, see: &mut dyn FnMut(Used, bool)) {
        match self {
            Self::Object(fact) => fact.uses(see),
            Self::Step(step) => step.uses(see),
            Self::CurrentFocus(test) => {
                see(Used::CurrentFocus, false);
                match test {
                    FocusTest::Is(matcher) => matcher.uses(see),
                    FocusTest::Missing => {}
                }
            }
        }
    }
}

impl Uses for EventRuleFact {
    fn uses(&self, see: &mut dyn FnMut(Used, bool)) {
        see(
            Used::Fact(match self {
                Self::Control(fact) => return fact.uses(see),
                Self::Event(fact) => Fact::Event(fact.name()),
                Self::Focus(flag) => Fact::Focus(*flag),
            }),
            false,
        );
    }
}
