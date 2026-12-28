//! Which facts each place of a rule can hold: a window rule's match, a
//! control's, an event's, or one of another control so many steps away.

use crate::rule::{
    EventFact, EventRuleFact, FirstStepFact, FocusTest, NearFact, ObjectFact, OneOrMore,
    RenameFact, RuleFact, Step, WindowClass, WindowFact,
};
use crate::values::TextTest;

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
        WindowFact::WindowControlId(tests) => Some(Self::WindowControlId(tests)),
        WindowFact::WindowsBuild(tests) => Some(Self::WindowsBuild(tests)),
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
