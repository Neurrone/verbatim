//! What one more fact that only an event has needs of the parser. Each function on
//! [`EventFactName`] or [`EventFact`] is asked of every one.

use toml::Value;
use verbatim_rule_types::{
    Event, EventFact, EventFactName, MsaaEarlyFact, MsaaKnown, OneOrMore, Property, Says, UiaKind,
    UiaKnown,
};

use crate::matcher::MatchParser;
use crate::names::{Fact, FactOf, Row};
use crate::refusal::Parsed;

/// The UI Automation events that alone have a fact.
#[derive(Clone, Copy)]
pub(crate) struct Only {
    is_one: fn(UiaKind) -> bool,
    /// Such an event, as a refusal names it.
    pub(crate) an_event: &'static str,
}

impl Only {
    pub(crate) fn has(self, event: Event) -> bool {
        match event {
            Event::Uia(kind) => (self.is_one)(kind),
            Event::Msaa(_) => false,
        }
    }
}

impl From<EventFactName> for Row {
    fn from(name: EventFactName) -> Self {
        let row = |of, says, only| Self {
            of,
            uia: (of == FactOf::UiaEvent).then_some(UiaKnown::Event),
            msaa: (of == FactOf::MsaaEvent).then_some(MsaaKnown::Event),
            says,
            only,
        };
        match name {
            EventFactName::Property => {
                let changes = Only {
                    is_one: |kind| !kind.properties().is_empty(),
                    an_event: "a change",
                };
                row(FactOf::UiaEvent, Says::Nothing, Some(changes))
            }
            EventFactName::Activity => {
                let notifications = Only {
                    is_one: |kind| matches!(kind, UiaKind::Notification),
                    an_event: "a notification",
                };
                row(FactOf::UiaEvent, Says::Where, Some(notifications))
            }
            EventFactName::ObjectId | EventFactName::ChildId => {
                row(FactOf::MsaaEvent, Says::Nothing, None)
            }
        }
    }
}

/// The test that this one is blank, for one that is a text.
pub(crate) const fn blank(name: EventFactName) -> Option<EventFact> {
    match name {
        EventFactName::Activity => Some(EventFact::BlankActivity),
        EventFactName::Property | EventFactName::ObjectId | EventFactName::ChildId => None,
    }
}

/// The same test as the listener makes it, or `None` for a fact it does not have.
pub(crate) fn early(fact: &EventFact) -> Option<MsaaEarlyFact> {
    match fact {
        EventFact::ObjectId(tests) => Some(MsaaEarlyFact::ObjectId(tests.clone())),
        EventFact::ChildId(tests) => Some(MsaaEarlyFact::ChildId(tests.clone())),
        EventFact::Property(_) | EventFact::Activity(_) | EventFact::BlankActivity => None,
    }
}

impl MatchParser<'_, '_> {
    /// The tests of the fact's value.
    pub(crate) fn event_fact(
        &mut self,
        name: EventFactName,
        value: &Value,
        path: &str,
    ) -> Parsed<EventFact> {
        let fact = Fact::Event(name);
        Ok(match name {
            EventFactName::Property => EventFact::Property(self.properties(fact, value, path)?),
            EventFactName::Activity => EventFact::Activity(self.tests(fact, value, path)?),
            EventFactName::ObjectId => EventFact::ObjectId(self.tests(fact, value, path)?),
            EventFactName::ChildId => EventFact::ChildId(self.tests(fact, value, path)?),
        })
    }

    /// The properties of a change, each one some kind of the rule tells.
    fn properties(&mut self, fact: Fact, value: &Value, path: &str) -> Parsed<OneOrMore<Property>> {
        let properties: OneOrMore<Property> = self.one_of(fact, value, path)?;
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
        result.map(|()| properties)
    }
}
