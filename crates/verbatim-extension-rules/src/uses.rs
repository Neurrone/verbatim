//! What a rule asks for, everything inside its match included.

use verbatim_rule_types::{
    ClassFact, EventFact, EventRuleFact, FocusTest, Matcher, NearFact, ObjectFact, Pattern,
    Relative, RenameFact, RuleFact, SetTest, Step, Text, WindowClass, WindowFact,
};

use crate::names::Fact;

/// Something a rule asks of a control or event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Used {
    Fact(Fact),
    Pattern(Pattern),
    Relative(Relative),
    CurrentFocus,
}

/// What a fact asks for, everything inside it included, each told to `see`.
pub(crate) trait Uses {
    fn uses(&self, see: &mut dyn FnMut(Used));
}

impl<F: Uses> Uses for Matcher<F> {
    fn uses(&self, see: &mut dyn FnMut(Used)) {
        match self {
            Self::Fact(fact) => fact.uses(see),
            Self::All(each) | Self::Any(each) => each.iter().for_each(|one| one.uses(see)),
            Self::Not(inner) => inner.uses(see),
        }
    }
}

impl Uses for WindowFact {
    fn uses(&self, see: &mut dyn FnMut(Used)) {
        see(Used::Fact(match self {
            Self::Class(ClassFact::Is(WindowClass::Own, _)) => Fact::WindowClass,
            Self::Class(ClassFact::Is(WindowClass::Raw, _)) => Fact::RawWindowClass,
            Self::Class(ClassFact::Is(WindowClass::Parent, _) | ClassFact::MissingParent) => {
                Fact::ParentWindowClass
            }
            Self::Class(ClassFact::Is(WindowClass::TopLevel, _)) => Fact::TopLevelWindowClass,
            Self::WindowControlId(_) => Fact::WindowControlId,
            Self::WindowsBuild(_) => Fact::WindowsBuild,
            Self::ApplicationVersion(_) | Self::MissingApplicationVersion => {
                Fact::ApplicationVersion
            }
        }));
    }
}

impl Uses for RenameFact {
    fn uses(&self, see: &mut dyn FnMut(Used)) {
        see(Used::Fact(match self {
            // The real one if no part was taken.
            Self::Class(_) => Fact::UnwrappedWindowClass,
            Self::WindowControlId(_) => Fact::WindowControlId,
            Self::WindowsBuild(_) => Fact::WindowsBuild,
            Self::ApplicationVersion(_) | Self::MissingApplicationVersion => {
                Fact::ApplicationVersion
            }
        }));
    }
}

impl Uses for ObjectFact {
    fn uses(&self, see: &mut dyn FnMut(Used)) {
        see(Used::Fact(match self {
            Self::Window(fact) => return fact.uses(see),
            Self::Supports(tests) => {
                for test in tests.iter() {
                    let (SetTest::AnyOf(patterns) | SetTest::AllOf(patterns)) = test;
                    patterns.iter().for_each(|each| see(Used::Pattern(*each)));
                }
                return;
            }
            Self::Role(_) => Fact::Role,
            Self::States(_) => Fact::States,
            Self::Text(text, _) | Self::Blank(text) => Fact::from(*text),
            Self::Missing(text) => Fact::from(Text::from(*text)),
            Self::Presentation(_) => Fact::Presentation,
            Self::IsWindowContent => Fact::IsWindowContent,
            Self::ChildCount(_) => Fact::ChildCount,
            Self::ControlType(_) => Fact::ControlType,
            Self::Attribute(_) => Fact::Attributes,
        }));
    }
}

impl<F: Uses> Uses for Step<F> {
    fn uses(&self, see: &mut dyn FnMut(Used)) {
        match self {
            Self::Is(relative, matcher) => {
                see(Used::Relative(*relative));
                matcher.uses(see);
            }
            Self::Missing(relative) => see(Used::Relative(*relative)),
        }
    }
}

impl<F: Uses> Uses for NearFact<F> {
    fn uses(&self, see: &mut dyn FnMut(Used)) {
        match self {
            Self::Object(fact) => fact.uses(see),
            Self::Step(step) => step.uses(see),
        }
    }
}

impl Uses for RuleFact {
    fn uses(&self, see: &mut dyn FnMut(Used)) {
        match self {
            Self::Object(fact) => fact.uses(see),
            Self::Step(step) => step.uses(see),
            Self::CurrentFocus(test) => {
                see(Used::CurrentFocus);
                match test {
                    FocusTest::Is(matcher) => matcher.uses(see),
                    FocusTest::Missing => {}
                }
            }
        }
    }
}

impl Uses for EventRuleFact {
    fn uses(&self, see: &mut dyn FnMut(Used)) {
        see(Used::Fact(match self {
            Self::Control(fact) => return fact.uses(see),
            Self::Event(EventFact::Property(_)) => Fact::Property,
            Self::Event(EventFact::Activity(_) | EventFact::BlankActivity) => Fact::Activity,
            Self::Event(EventFact::ObjectId(_)) => Fact::ObjectId,
            Self::Event(EventFact::ChildId(_)) => Fact::ChildId,
            Self::IsCurrentFocus => Fact::IsCurrentFocus,
            Self::InCurrentFocusWindow => Fact::InCurrentFocusWindow,
            Self::FocusInside => Fact::FocusInside,
            Self::WindowFocused => Fact::WindowFocused,
        }));
    }
}
