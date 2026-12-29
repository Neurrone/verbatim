//! Which rules the listener judges, before it tells Core of an event ("When
//! each rule is judged" in the design).

use verbatim_rule_types::{
    ClassFact, EarlyRefusal, EarlyText, Event, EventAction, EventFact, EventRule, EventRuleFact,
    Matcher, MsaaEarlyFact, MsaaKind, ObjectFact, OneOrMore, Origin, RuleFact, Text, UiaEarlyFact,
    UiaElementKind, UiaKind, WindowFact,
};

/// The rule as the listener judges it, or `None` for one that Core judges: any
/// but a built-in refusal, and one that tests more than the listener has for
/// each of its events. So a rule is judged whole in one place: one for both
/// interfaces that names more than classes is Core's, and one for the foreground
/// of a window read through UI Automation alone.
#[must_use]
pub fn early_refusal(rule: &EventRule, origin: Origin) -> Option<EarlyRefusal> {
    let EventAction::Refuse(events) = &rule.action else {
        return None;
    };
    if origin != Origin::BuiltIn {
        return None;
    }
    // Windows tells of the window in front, by one event whichever interface
    // reads it, which the listener does not know.
    let is_foreground = |event| events.iter().any(|each| *each == event);
    if is_foreground(Event::Uia(UiaKind::Foreground))
        && !is_foreground(Event::Msaa(MsaaKind::Foreground))
    {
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
        Event::Uia(kind) => UiaElementKind::new(*kind),
        Event::Msaa(_) => None,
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

fn by_msaa(fact: &EventRuleFact) -> Option<MsaaEarlyFact> {
    match fact {
        EventRuleFact::Event(EventFact::ObjectId(tests)) => {
            Some(MsaaEarlyFact::ObjectId(tests.clone()))
        }
        EventRuleFact::Event(EventFact::ChildId(tests)) => {
            Some(MsaaEarlyFact::ChildId(tests.clone()))
        }
        EventRuleFact::Control(RuleFact::Object(ObjectFact::IsWindowContent)) => {
            Some(MsaaEarlyFact::IsWindowContent)
        }
        EventRuleFact::Control(_) => class(fact).map(MsaaEarlyFact::Class),
        EventRuleFact::Event(
            EventFact::Property(_) | EventFact::Activity(_) | EventFact::BlankActivity,
        )
        | EventRuleFact::IsCurrentFocus
        | EventRuleFact::InCurrentFocusWindow
        | EventRuleFact::FocusInside
        | EventRuleFact::WindowFocused => None,
    }
}

fn by_uia(fact: &EventRuleFact) -> Option<UiaEarlyFact> {
    match own(fact) {
        Some(ObjectFact::Text(text, tests)) => {
            Some(UiaEarlyFact::Text(early_text(*text)?, tests.clone()))
        }
        Some(ObjectFact::Blank(text)) => early_text(*text).map(UiaEarlyFact::Blank),
        _ => class(fact).map(UiaEarlyFact::Class),
    }
}

/// The text among those that the listener has of each element.
const fn early_text(text: Text) -> Option<EarlyText> {
    match text {
        Text::AutomationId => Some(EarlyText::AutomationId),
        Text::UiaClassName => Some(EarlyText::UiaClassName),
        Text::Name
        | Text::Value
        | Text::Description
        | Text::Framework
        | Text::ProviderDescription => None,
    }
}
