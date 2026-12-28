//! What a rule asks for, everything inside its match included.

use verbatim_rule_types::{
    ClassFact, EventFact, EventRuleFact, FocusTest, Matcher, NearFact, ObjectFact, Pattern,
    Relative, RenameFact, RuleFact, SetTest, Step, Text, WindowClass, WindowFact,
};

use crate::names::Fact;
use crate::reads::Place;

/// Something a rule asks of a control or event, for the checks and for
/// what the rule costs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Used {
    Fact(Fact),
    Pattern(Pattern),
    Relative(Relative),
    CurrentFocus,
}

/// What a fact asks for, everything inside it included. `of` is the control it
/// is a fact of; `see` is told that with each thing asked, and of a relative
/// where the step to it begins.
pub(crate) trait Uses {
    fn uses(&self, of: &Place, see: &mut dyn FnMut(&Place, Used));
}

impl<F: Uses> Uses for Matcher<F> {
    fn uses(&self, of: &Place, see: &mut dyn FnMut(&Place, Used)) {
        match self {
            Self::Fact(fact) => fact.uses(of, see),
            Self::All(each) | Self::Any(each) => each.iter().for_each(|one| one.uses(of, see)),
            Self::Not(inner) => inner.uses(of, see),
        }
    }
}

impl Uses for WindowFact {
    fn uses(&self, of: &Place, see: &mut dyn FnMut(&Place, Used)) {
        see(
            of,
            Used::Fact(match self {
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
            }),
        );
    }
}

impl Uses for RenameFact {
    fn uses(&self, of: &Place, see: &mut dyn FnMut(&Place, Used)) {
        see(
            of,
            Used::Fact(match self {
                // The real one if no part was taken.
                Self::Class(_) => Fact::UnwrappedWindowClass,
                Self::WindowControlId(_) => Fact::WindowControlId,
                Self::WindowsBuild(_) => Fact::WindowsBuild,
                Self::ApplicationVersion(_) | Self::MissingApplicationVersion => {
                    Fact::ApplicationVersion
                }
            }),
        );
    }
}

impl Uses for ObjectFact {
    fn uses(&self, of: &Place, see: &mut dyn FnMut(&Place, Used)) {
        see(
            of,
            Used::Fact(match self {
                Self::Window(fact) => return fact.uses(of, see),
                Self::Supports(tests) => {
                    for test in tests.iter() {
                        let (SetTest::AnyOf(patterns) | SetTest::AllOf(patterns)) = test;
                        patterns
                            .iter()
                            .for_each(|each| see(of, Used::Pattern(*each)));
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
            }),
        );
    }
}

impl<F: Uses> Uses for Step<F> {
    fn uses(&self, of: &Place, see: &mut dyn FnMut(&Place, Used)) {
        match self {
            Self::Is(relative, matcher) => {
                see(of, Used::Relative(*relative));
                matcher.uses(&of.near(*relative), see);
            }
            Self::Missing(relative) => see(of, Used::Relative(*relative)),
        }
    }
}

impl<F: Uses> Uses for NearFact<F> {
    fn uses(&self, of: &Place, see: &mut dyn FnMut(&Place, Used)) {
        match self {
            Self::Object(fact) => fact.uses(of, see),
            Self::Step(step) => step.uses(of, see),
        }
    }
}

impl Uses for RuleFact {
    fn uses(&self, of: &Place, see: &mut dyn FnMut(&Place, Used)) {
        match self {
            Self::Object(fact) => fact.uses(of, see),
            Self::Step(step) => step.uses(of, see),
            Self::CurrentFocus(test) => {
                see(of, Used::CurrentFocus);
                match test {
                    FocusTest::Is(matcher) => matcher.uses(&Place::CURRENT_FOCUS, see),
                    FocusTest::Missing => {}
                }
            }
        }
    }
}

impl Uses for EventRuleFact {
    fn uses(&self, of: &Place, see: &mut dyn FnMut(&Place, Used)) {
        see(
            of,
            Used::Fact(match self {
                Self::Control(fact) => return fact.uses(of, see),
                Self::Event(EventFact::Property(_)) => Fact::Property,
                Self::Event(EventFact::Activity(_) | EventFact::BlankActivity) => Fact::Activity,
                Self::Event(EventFact::ObjectId(_)) => Fact::ObjectId,
                Self::Event(EventFact::ChildId(_)) => Fact::ChildId,
                Self::IsCurrentFocus => Fact::IsCurrentFocus,
                Self::InCurrentFocusWindow => Fact::InCurrentFocusWindow,
                Self::FocusInside => Fact::FocusInside,
                Self::WindowFocused => Fact::WindowFocused,
            }),
        );
    }
}
