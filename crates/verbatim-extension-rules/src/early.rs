//! Which rules the listener judges as it hears an event, before any call to
//! the application ("When each rule is judged" in the design).

use verbatim_rule_types::{
    ClassFact, EarlyRefusal, Event, EventAction, EventFact, EventRule, EventRuleFact, HeardText,
    Matcher, MsaaHeardFact, ObjectFact, OneOrMore, RuleFact, Text, UiaHeardFact, UiaKind,
    WindowFact,
};

use crate::file::Origin;

/// The rule as the listener judges it, or `None` for one that Core judges: any
/// but a built-in refusal, and one that tests more than the listener has.
#[must_use]
pub fn early_refusal(rule: &EventRule, origin: Origin) -> Option<EarlyRefusal> {
    let EventAction::Refuse(events) = &rule.action else {
        return None;
    };
    if origin != Origin::BuiltIn {
        return None;
    }
    let Some(when) = &rule.when else {
        return Some(EarlyRefusal::ByWindow {
            events: events.clone(),
            when: None,
        });
    };
    if let Some(when) = every(when, &class) {
        return Some(EarlyRefusal::ByWindow {
            events: events.clone(),
            when: Some(when),
        });
    }
    let msaa = |event: &Event| match event {
        Event::Msaa(kind) => Some(*kind),
        Event::Uia(_) => None,
    };
    if let Some(kinds) = all(events, msaa) {
        let when = every(when, &by_msaa)?;
        return Some(EarlyRefusal::ByMsaa { kinds, when });
    }
    let uia = |event: &Event| match event {
        // Windows tells it of a window, with no element.
        Event::Uia(UiaKind::Foreground) | Event::Msaa(_) => None,
        Event::Uia(kind) => Some(*kind),
    };
    Some(EarlyRefusal::ByUia {
        kinds: all(events, uia)?,
        when: every(when, &by_uia)?,
    })
}

/// Each item through `read`, or `None` if one has no such form.
fn all<T, U>(items: &OneOrMore<T>, read: impl FnMut(&T) -> Option<U>) -> Option<OneOrMore<U>> {
    let read: Option<Vec<U>> = items.iter().map(read).collect();
    OneOrMore::new(read?)
}

/// The same matcher of other facts, or `None` if one has no such form.
fn every<F, G>(matcher: &Matcher<F>, fact: &impl Fn(&F) -> Option<G>) -> Option<Matcher<G>> {
    let each = |matchers| all(matchers, |matcher| every(matcher, fact));
    match matcher {
        Matcher::Fact(one) => fact(one).map(Matcher::Fact),
        Matcher::All(matchers) => each(matchers).map(Matcher::All),
        Matcher::Any(matchers) => each(matchers).map(Matcher::Any),
        Matcher::Not(inner) => every(inner, fact).map(|inner| Matcher::Not(Box::new(inner))),
    }
}

/// A fact of the event's own control.
const fn own(fact: &EventRuleFact) -> Option<&ObjectFact> {
    match fact {
        EventRuleFact::Control(RuleFact::Object(fact)) => Some(fact),
        EventRuleFact::Control(RuleFact::Step(_) | RuleFact::CurrentFocus(_))
        | EventRuleFact::Event(_)
        | EventRuleFact::IsCurrentFocus
        | EventRuleFact::InCurrentFocusWindow
        | EventRuleFact::FocusInside
        | EventRuleFact::WindowFocused => None,
    }
}

fn class(fact: &EventRuleFact) -> Option<ClassFact> {
    match own(fact) {
        Some(ObjectFact::Window(WindowFact::Class(fact))) => Some(fact.clone()),
        _ => None,
    }
}

fn by_msaa(fact: &EventRuleFact) -> Option<MsaaHeardFact> {
    match fact {
        EventRuleFact::Event(EventFact::ObjectId(tests)) => {
            Some(MsaaHeardFact::ObjectId(tests.clone()))
        }
        EventRuleFact::Event(EventFact::ChildId(tests)) => {
            Some(MsaaHeardFact::ChildId(tests.clone()))
        }
        EventRuleFact::Control(RuleFact::Object(ObjectFact::IsWindowContent)) => {
            Some(MsaaHeardFact::IsWindowContent)
        }
        EventRuleFact::Control(_) => class(fact).map(MsaaHeardFact::Class),
        EventRuleFact::Event(
            EventFact::Property(_) | EventFact::Activity(_) | EventFact::BlankActivity,
        )
        | EventRuleFact::IsCurrentFocus
        | EventRuleFact::InCurrentFocusWindow
        | EventRuleFact::FocusInside
        | EventRuleFact::WindowFocused => None,
    }
}

fn by_uia(fact: &EventRuleFact) -> Option<UiaHeardFact> {
    match own(fact) {
        Some(ObjectFact::Text(text, tests)) => {
            Some(UiaHeardFact::Text(heard(*text)?, tests.clone()))
        }
        Some(ObjectFact::Blank(text)) => heard(*text).map(UiaHeardFact::Blank),
        _ => class(fact).map(UiaHeardFact::Class),
    }
}

/// The text among those that come with each event.
const fn heard(text: Text) -> Option<HeardText> {
    match text {
        Text::AutomationId => Some(HeardText::AutomationId),
        Text::UiaClassName => Some(HeardText::UiaClassName),
        Text::Name
        | Text::Value
        | Text::Description
        | Text::Framework
        | Text::ProviderDescription => None,
    }
}
