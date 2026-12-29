//! The refusals that the listener judges before it tells Core of an event
//! ("When each rule is judged" in `docs/design/extension-rules.md`).

use verbatim_model::class::Class;
use verbatim_model::objects::{CHILDID_SELF, objid};
use verbatim_rule_types::{
    EarlyRefusal, EarlyText, Event, MsaaEarlyFact, Named, Origin, Text, UiaEarlyFact, WindowRule,
};

use crate::holds::Holds;
use crate::judging::{Judging, Subject};
use crate::question::Price;
use crate::table::{Answer, Told};
use crate::truth::Truth;
use crate::values::{Passes as _, is_blank};
use crate::windows::{OneWindow, open, text};
use crate::{
    ControlNumber, Happened, Judge, KnownWindow, Near, OpenWindow, Outcome, SeenClass, WindowJudge,
    WindowOutcome,
};

/// An event with all that the listener has of it.
#[derive(Clone, Copy, Debug)]
pub struct EarlyEvent<'a> {
    /// What happened.
    pub happened: &'a Happened,
    /// The window it is of.
    pub window: EarlyWindow<'a>,
    /// The texts its element came with, of a UI Automation event.
    pub texts: &'a [(EarlyText, Answer<Option<String>>)],
}

/// The window of an event, as far as it is known.
#[derive(Clone, Copy, Debug)]
pub enum EarlyWindow<'a> {
    /// It is still to be found.
    NotAsked,
    /// There is none.
    None,
    /// It could not be found, so nothing of it is known.
    Unreadable,
    /// One of this real class, all else of it still to be read.
    Raw(&'a Class),
    /// This one, which its rules have seen as `class`.
    Seen {
        /// The window.
        window: KnownWindow<'a>,
        /// The class it is seen as.
        class: &'a SeenClass,
        /// Its parent.
        parent: Near<'a>,
        /// The top-level window it is in.
        top_level: Near<'a>,
    },
}

impl Holds<&Happened> for MsaaEarlyFact {
    fn holds(&self, judging: &mut Judging<'_>, happened: &Happened) -> Truth {
        let (object, child) = match happened {
            Happened::Msaa {
                object_id,
                child_id,
                ..
            } => (*object_id, *child_id),
            Happened::Uia(_) | Happened::UiaChange(_) | Happened::UiaNotification { .. } => {
                return Truth::of(false);
            }
        };
        match self {
            Self::Class(fact) => fact.holds(judging, judging.own()),
            Self::ObjectId(tests) => Truth::of(tests.passes(&i64::from(object))),
            Self::ChildId(tests) => Truth::of(tests.passes(&i64::from(child))),
            Self::IsWindowContent => Truth::of(object == objid::CLIENT && child == CHILDID_SELF),
        }
    }

    fn price(&self) -> Price {
        Price::Own
    }
}

impl Holds<Subject> for UiaEarlyFact {
    fn holds(&self, judging: &mut Judging<'_>, of: Subject) -> Truth {
        match self {
            Self::Class(fact) => fact.holds(judging, of),
            Self::Text(text, tests) => judging.text(of, full(*text), |text| {
                text.is_some_and(|text| tests.passes(text))
            }),
            Self::Blank(text) => judging.text(of, full(*text), |text| text.is_none_or(is_blank)),
        }
    }

    fn price(&self) -> Price {
        Price::Own
    }
}

/// The same among every text.
const fn full(text: EarlyText) -> Text {
    match text {
        EarlyText::AutomationId => Text::AutomationId,
        EarlyText::UiaClassName => Text::UiaClassName,
    }
}

/// Whether the refusal is of events such as this one, whatever it tests of
/// them.
#[must_use]
pub fn is_of(refusal: &EarlyRefusal, happened: &Happened) -> bool {
    let event = happened.event();
    match refusal {
        EarlyRefusal::ByWindow { events, .. } => events.iter().any(|each| *each == event),
        EarlyRefusal::ByMsaa { kinds, .. } => kinds.iter().any(|kind| Event::Msaa(*kind) == event),
        EarlyRefusal::ByUia { kinds, .. } => {
            kinds.iter().any(|kind| Event::Uia(kind.get()) == event)
        }
    }
}

impl Judge<'_> {
    /// Whether an early refusal applies to the event, whose window's facts are
    /// those of the control `of`.
    fn early(&self, of: ControlNumber, rule: &EarlyRefusal, happened: &Happened) -> Outcome<()> {
        if !is_of(rule, happened) {
            return Outcome::Not;
        }
        let judging = &mut self.judging(of);
        let own = judging.own();
        let truth = match rule {
            EarlyRefusal::ByWindow { when: None, .. } => Truth::of(true),
            EarlyRefusal::ByWindow {
                when: Some(when), ..
            } => when.holds(judging, own),
            EarlyRefusal::ByMsaa { when, .. } => when.holds(judging, happened),
            EarlyRefusal::ByUia { when, .. } => when.holds(judging, own),
        };
        truth.map(|_| ()).into()
    }
}

impl<'a, R: Iterator<Item = &'a WindowRule> + Clone> WindowJudge<'_, R> {
    /// The first of `refusals` that refuses the event, `None` where none does.
    /// One that is still open leaves the event open only where no other
    /// refuses it.
    pub fn refusal<'r>(
        &self,
        event: EarlyEvent<'_>,
        refusals: impl Iterator<Item = &'r Named<EarlyRefusal>>,
    ) -> WindowOutcome<Option<&'r Named<EarlyRefusal>>> {
        let (table, own) = match self.of_event(event) {
            WindowOutcome::Judged(told) => told,
            WindowOutcome::Open(open) => return WindowOutcome::Open(open),
        };
        let judge = Judge::new(&table, Origin::BuiltIn);
        let mut asked: Option<OpenWindow> = None;
        for refusal in refusals {
            match judge.early(own, &refusal.rule, event.happened) {
                Outcome::Matched(()) => return WindowOutcome::Judged(Some(refusal)),
                // It looks at no other control.
                Outcome::Not | Outcome::OverLimit => {}
                Outcome::Open(questions) => {
                    let open = open(questions.iter());
                    asked = Some(asked.unwrap_or_default().and(open));
                }
            }
        }
        asked.map_or(WindowOutcome::Judged(None), WindowOutcome::Open)
    }

    /// A table with what is known of the event's window and element.
    fn of_event(&self, event: EarlyEvent<'_>) -> WindowOutcome<(OneWindow, ControlNumber)> {
        let empty = || {
            let mut table = self.empty();
            let own = table.control(());
            (table, own)
        };
        let (mut table, own) = match event.window {
            EarlyWindow::NotAsked => empty(),
            EarlyWindow::None => unknown(empty(), Answer::Is(None)),
            EarlyWindow::Unreadable => unknown(empty(), Answer::Unreadable),
            EarlyWindow::Raw(class) => {
                let (mut table, own) = empty();
                table.tell(own, Told::RawWindowClass(text(class)));
                (table, own)
            }
            EarlyWindow::Seen {
                window,
                class,
                parent,
                top_level,
            } => match self.seen_table(window, class, parent, top_level) {
                WindowOutcome::Judged(told) => told,
                WindowOutcome::Open(open) => return WindowOutcome::Open(open),
            },
        };
        for (text, answer) in event.texts {
            table.tell(own, Told::Text(full(*text), answer.clone()));
        }
        WindowOutcome::Judged((table, own))
    }
}

/// The table with a window of which nothing is known but `parent`.
fn unknown(
    (mut table, own): (OneWindow, ControlNumber),
    parent: Answer<Option<crate::Class>>,
) -> (OneWindow, ControlNumber) {
    for told in [
        Told::RawWindowClass(Answer::Unreadable),
        Told::WindowClass(Answer::Unreadable),
        Told::ParentWindowClass(parent),
        Told::TopLevelWindowClass(Answer::Unreadable),
    ] {
        table.tell(own, told);
    }
    (table, own)
}
