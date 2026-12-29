//! Whether a match holds, fact by fact.

use verbatim_rule_types::{
    AttributeFact, AttributeTest, ClassFact, ClassStep, EventFact, EventRuleFact, FocusTest,
    FurtherFact, Matcher, ModelName, NearFact, ObjectFact, OneOrMore, Origin, RenameFact, RuleFact,
    SetTest, Step, TextTest, WindowClass, WindowFact, window_facts,
};

use super::Happened;
use super::judging::{Judging, Subject};
use super::question::Price;
use super::table::Ask;
use super::truth::{Truth, every, some};
use super::values::{Passes as _, is_blank};

/// Something that holds or not of an `S`.
pub(super) trait Holds<S> {
    fn holds(&self, judging: &mut Judging<'_>, of: S) -> Truth;

    /// The dearest thing it may ask.
    fn price(&self) -> Price;
}

/// The parts in the order of their price, and otherwise as written.
fn cheapest_first<S, P: Holds<S>>(parts: &OneOrMore<P>) -> impl Iterator<Item = &P> {
    Price::ALL
        .into_iter()
        .flat_map(|price| parts.iter().filter(move |part| part.price() == price))
}

impl<S: Copy, F: Holds<S>> Holds<S> for Matcher<F> {
    fn holds(&self, judging: &mut Judging<'_>, of: S) -> Truth {
        match self {
            Self::Fact(fact) => fact.holds(judging, of),
            Self::All(parts) => every(cheapest_first(parts).map(|part| part.holds(judging, of))),
            Self::Any(parts) => some(cheapest_first(parts).map(|part| part.holds(judging, of))),
            Self::Not(inner) => inner.holds(judging, of).not(),
        }
    }

    fn price(&self) -> Price {
        match self {
            Self::Fact(fact) => fact.price(),
            Self::All(parts) | Self::Any(parts) => {
                let prices = parts.iter().map(Self::price);
                prices.max().unwrap_or(Price::Own)
            }
            Self::Not(inner) => inner.price(),
        }
    }
}

/// What [`WindowRule::TakePart`](verbatim_rule_types::WindowRule::TakePart)
/// tests: the real class.
impl Holds<()> for OneOrMore<TextTest> {
    fn holds(&self, judging: &mut Judging<'_>, (): ()) -> Truth {
        judging.raw_window_class(judging.own(), self)
    }

    fn price(&self) -> Price {
        Price::Own
    }
}

impl Holds<ClassStep> for RenameFact {
    fn holds(&self, judging: &mut Judging<'_>, step: ClassStep) -> Truth {
        let own = judging.own();
        match self {
            Self::Class(tests) => match step {
                ClassStep::Raw => judging.raw_window_class(own, tests),
                ClassStep::Unwrapped => judging.told(
                    own,
                    Ask::UnwrappedWindowClass,
                    |facts| facts.unwrapped_window_class.as_ref(),
                    |class| tests.passes(class),
                ),
            },
            Self::Further(fact) => fact.holds(judging, own),
        }
    }

    fn price(&self) -> Price {
        match self {
            Self::Class(_) => Price::Own,
            Self::Further(fact) => fact.price(),
        }
    }
}

impl Holds<Subject> for ClassFact {
    fn holds(&self, judging: &mut Judging<'_>, of: Subject) -> Truth {
        let (window, tests) = match self {
            Self::Is(window, tests) => (*window, tests),
            Self::MissingParent => {
                return judging.told(
                    of,
                    Ask::ParentWindowClass,
                    |facts| facts.parent_window_class.as_ref(),
                    Option::is_none,
                );
            }
        };
        // A class that a later Verbatim renames breaks no installed file.
        let by_either = match judging.origin {
            Origin::BuiltIn => false,
            Origin::Installed | Origin::DeveloperFolder => true,
        };
        match window {
            WindowClass::Raw => judging.raw_window_class(of, tests),
            WindowClass::Own => {
                let seen = judging.told(
                    of,
                    Ask::WindowClass,
                    |facts| facts.window_class.as_ref(),
                    |seen| tests.passes(seen),
                );
                if by_either {
                    let raw = judging.raw_window_class(of, tests);
                    some([seen, raw].into_iter())
                } else {
                    seen
                }
            }
            WindowClass::Parent => judging.told(
                of,
                Ask::ParentWindowClass,
                |facts| facts.parent_window_class.as_ref(),
                |class| {
                    class.as_ref().is_some_and(|class| {
                        tests.passes(&class.seen) || (by_either && tests.passes(&class.raw))
                    })
                },
            ),
            WindowClass::TopLevel => judging.told(
                of,
                Ask::TopLevelWindowClass,
                |facts| facts.top_level_window_class.as_ref(),
                |class| tests.passes(&class.seen) || (by_either && tests.passes(&class.raw)),
            ),
        }
    }

    fn price(&self) -> Price {
        Price::Own
    }
}

impl Holds<Subject> for WindowFact {
    fn holds(&self, judging: &mut Judging<'_>, of: Subject) -> Truth {
        match self {
            Self::Class(fact) => fact.holds(judging, of),
            Self::Further(fact) => fact.holds(judging, of),
        }
    }

    fn price(&self) -> Price {
        match self {
            Self::Class(_) => Price::Own,
            Self::Further(fact) => fact.price(),
        }
    }
}

/// Judges each row of [`window_facts`]: of a window by what its control's facts
/// hold, and of Windows by what is known before any control.
macro_rules! further_holds {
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
        Windows { $(
            $(#[$windows_doc:meta])+
            $windows:ident = $windows_name:literal: $windows_test:ty,
                $windows_field:ident: $windows_answer:ty;
        )+ }
    ) => {
        impl Holds<Subject> for FurtherFact {
            fn holds(&self, judging: &mut Judging<'_>, of: Subject) -> Truth {
                match self {
                    $(Self::$fact(test) => {
                        judging.told(
                            of,
                            Ask::$fact,
                            |facts| facts.$field.as_ref(),
                            |is| test.passes(is),
                        )
                    })+
                    $(Self::$program(test) => {
                        judging.told(
                            of,
                            Ask::$program,
                            |facts| facts.$program_field.as_ref(),
                            |is| test.passes(is),
                        )
                    })+
                    $(Self::$windows(test) => {
                        judging.of_windows(|known| &known.$windows_field, |is| test.passes(is))
                    })+
                }
            }

            fn price(&self) -> Price {
                match self {
                    $(Self::$fact(_) => Ask::$fact.price(),)+
                    $(Self::$program(_) => Ask::$program.price(),)+
                    $(Self::$windows(_) => Price::Own,)+
                }
            }
        }
    };
}

window_facts! { further_holds! {} }

/// Whether a set in which `holds` says what there is passes a test of it.
fn in_set<T>(test: &SetTest<T>, holds: impl FnMut(&T) -> Truth) -> Truth {
    match test {
        SetTest::AnyOf(names) => some(names.iter().map(holds)),
        SetTest::AllOf(names) => every(names.iter().map(holds)),
    }
}

impl Holds<Subject> for ObjectFact {
    fn holds(&self, judging: &mut Judging<'_>, of: Subject) -> Truth {
        match self {
            Self::Window(fact) => fact.holds(judging, of),
            Self::Role(names) => judging.told(
                of,
                Ask::Role,
                |facts| facts.role.as_ref(),
                |role| names.iter().any(|name| *name == ModelName::Model(*role)),
            ),
            Self::States(tests) => judging.told(
                of,
                Ask::States,
                |facts| facts.states.as_ref(),
                |states| {
                    let has = |name: &ModelName<_>| match name {
                        ModelName::Model(state) => states.contains(*state),
                        ModelName::Planned(_) => false,
                    };
                    tests.iter().all(|test| match test {
                        SetTest::AnyOf(names) => names.iter().any(has),
                        SetTest::AllOf(names) => names.iter().all(has),
                    })
                },
            ),
            Self::Text(text, tests) => judging.text(of, *text, |text| {
                text.is_some_and(|text| tests.passes(text))
            }),
            Self::Missing(text) => judging.text(of, (*text).into(), |text| text.is_none()),
            Self::Blank(text) => judging.text(of, *text, |text| text.is_none_or(is_blank)),
            Self::Presentation(names) => judging.told(
                of,
                Ask::Presentation,
                |facts| facts.presentation.as_ref(),
                |is| names.iter().any(|name| name == is),
            ),
            Self::IsWindowContent => judging.yes(of, Ask::IsWindowContent, |facts| {
                facts.is_window_content.as_ref()
            }),
            Self::ChildCount(count) => judging.has_children(of, *count),
            Self::ControlType(names) => judging.told(
                of,
                Ask::ControlType,
                |facts| facts.control_type.as_ref(),
                |is| names.iter().any(|name| name == is),
            ),
            Self::Supports(tests) => every(tests.iter().map(|test| {
                in_set(test, |pattern| {
                    judging.yes(of, Ask::Supports(*pattern), |facts| {
                        facts.supports.get(pattern)
                    })
                })
            })),
            Self::Attribute(AttributeFact { name, test }) => judging.told(
                of,
                Ask::Attributes,
                |facts| facts.attributes.as_ref(),
                |attributes| {
                    let text = attributes.get(name);
                    match test {
                        AttributeTest::Text(tests) => text.is_some_and(|text| tests.passes(text)),
                        AttributeTest::Missing => text.is_none(),
                        AttributeTest::Blank => text.is_none_or(|text| is_blank(text)),
                    }
                },
            ),
        }
    }

    fn price(&self) -> Price {
        match self {
            Self::Window(fact) => fact.price(),
            Self::ChildCount(_) => Price::Nearby,
            Self::Supports(tests) => {
                let patterns = tests.iter().flat_map(|test| match test {
                    SetTest::AnyOf(patterns) | SetTest::AllOf(patterns) => patterns.iter(),
                });
                let prices = patterns.map(|pattern| Ask::Supports(*pattern).price());
                prices.max().unwrap_or(Price::Own)
            }
            Self::Role(_)
            | Self::States(_)
            | Self::Text(..)
            | Self::Missing(_)
            | Self::Blank(_)
            | Self::Presentation(_)
            | Self::IsWindowContent
            | Self::ControlType(_)
            | Self::Attribute(_) => Price::Own,
        }
    }
}

impl<F: Holds<Subject>> Holds<Subject> for Step<F> {
    fn holds(&self, judging: &mut Judging<'_>, of: Subject) -> Truth {
        match self {
            Self::Is(relative, matcher) => judging.step(of, *relative, &**matcher),
            Self::Missing(relative) => judging.is_missing(of, *relative),
        }
    }

    fn price(&self) -> Price {
        match self {
            Self::Is(_, matcher) => matcher.price().max(Price::Nearby),
            Self::Missing(_) => Price::Nearby,
        }
    }
}

impl<F: Holds<Subject>> Holds<Subject> for NearFact<F> {
    fn holds(&self, judging: &mut Judging<'_>, of: Subject) -> Truth {
        match self {
            Self::Object(fact) => fact.holds(judging, of),
            Self::Step(step) => step.holds(judging, of),
        }
    }

    fn price(&self) -> Price {
        match self {
            Self::Object(fact) => fact.price(),
            Self::Step(step) => step.price(),
        }
    }
}

impl Holds<Subject> for RuleFact {
    fn holds(&self, judging: &mut Judging<'_>, of: Subject) -> Truth {
        match self {
            Self::Object(fact) => fact.holds(judging, of),
            Self::Step(step) => step.holds(judging, of),
            Self::CurrentFocus(FocusTest::Missing) => Truth::of(judging.known.focus.is_none()),
            Self::CurrentFocus(FocusTest::Is(matcher)) => match judging.known.focus {
                Some(focus) => matcher
                    .holds(judging, Subject::Here(focus))
                    .no_cheaper_than(Price::Nearby),
                None => Truth::No,
            },
        }
    }

    fn price(&self) -> Price {
        match self {
            Self::Object(fact) => fact.price(),
            Self::Step(step) => step.price(),
            Self::CurrentFocus(FocusTest::Is(matcher)) => matcher.price().max(Price::Nearby),
            Self::CurrentFocus(FocusTest::Missing) => Price::Own,
        }
    }
}

impl Holds<&Happened> for EventRuleFact {
    fn holds(&self, judging: &mut Judging<'_>, happened: &Happened) -> Truth {
        let own = judging.own();
        match self {
            Self::Control(fact) => fact.holds(judging, own),
            Self::Event(fact) => Truth::of(is_told(fact, happened)),
            Self::IsCurrentFocus => judging.yes(own, Ask::IsCurrentFocus, |facts| {
                facts.is_current_focus.as_ref()
            }),
            Self::InCurrentFocusWindow => judging.yes(own, Ask::InCurrentFocusWindow, |facts| {
                facts.in_current_focus_window.as_ref()
            }),
            Self::FocusInside => {
                judging.yes(own, Ask::FocusInside, |facts| facts.focus_inside.as_ref())
            }
            Self::WindowFocused => judging.yes(own, Ask::WindowFocused, |facts| {
                facts.window_focused.as_ref()
            }),
        }
    }

    fn price(&self) -> Price {
        match self {
            Self::Control(fact) => fact.price(),
            Self::Event(_) => Price::Own,
            Self::IsCurrentFocus => Ask::IsCurrentFocus.price(),
            Self::InCurrentFocusWindow => Ask::InCurrentFocusWindow.price(),
            Self::FocusInside => Ask::FocusInside.price(),
            Self::WindowFocused => Ask::WindowFocused.price(),
        }
    }
}

/// Whether the event says this of itself. A rule names no fact that one of its
/// events does not have.
fn is_told(fact: &EventFact, happened: &Happened) -> bool {
    match (fact, happened) {
        (EventFact::Property(names), Happened::UiaChange(property)) => {
            names.iter().any(|name| name == property)
        }
        (EventFact::Activity(tests), Happened::UiaNotification { activity }) => {
            tests.passes(activity)
        }
        (EventFact::BlankActivity, Happened::UiaNotification { activity }) => is_blank(activity),
        (EventFact::ObjectId(tests), Happened::Msaa { object_id, .. }) => {
            tests.passes(&i64::from(*object_id))
        }
        (EventFact::ChildId(tests), Happened::Msaa { child_id, .. }) => {
            tests.passes(&i64::from(*child_id))
        }
        (
            EventFact::Property(_),
            Happened::Msaa { .. } | Happened::Uia(_) | Happened::UiaNotification { .. },
        )
        | (
            EventFact::Activity(_) | EventFact::BlankActivity,
            Happened::Msaa { .. } | Happened::Uia(_) | Happened::UiaChange(_),
        )
        | (
            EventFact::ObjectId(_) | EventFact::ChildId(_),
            Happened::Uia(_) | Happened::UiaChange(_) | Happened::UiaNotification { .. },
        ) => false,
    }
}
