//! Which events an event rule is about: the `kind` at the top of its match,
//! and the kinds its action and backends allow.

use toml::Table;
use verbatim_model::Backend;
use verbatim_rule_types::{Backends, Event, MsaaKind, OneOrMore, Property, UiaKind, Vocabulary};

use crate::action::{EventWord, OnEvent};
use crate::matcher::word;
use crate::names::Fact;
use crate::refusal::{NOT_YET, Parsed, Refused, Report};
use crate::values::{OneOf, tests};

/// Reads the kinds of one event rule.
pub(crate) struct KindParser<'a, 's> {
    pub(crate) report: &'a mut Report<'s>,
    /// What its action does, whose kinds are then not weighed if it was
    /// refused.
    pub(crate) does: Parsed<OnEvent>,
    pub(crate) backends: Parsed<Backends>,
}

impl KindParser<'_, '_> {
    fn no_kind(&mut self) -> Refused {
        let which = match self.does.map(|does| (does, only_for(does))) {
            Ok((does, Some(kinds))) => format!("`{}` is only for {kinds}", does.name()),
            Ok((_, None)) | Err(Refused { .. }) => "\"any\" covers every kind".to_owned(),
        };
        let reason = format!("is not written at the top of the match; {which}");
        self.report.refuse("match.kind", reason)
    }

    /// The events of a rule on an event, from the `kind` at the top of its
    /// match.
    pub(crate) fn events(&mut self, matched: &Table) -> Events {
        let path = "match.kind";
        let Some(value) = matched.get("kind") else {
            return Events {
                known: Vec::new(),
                all: Err(self.no_kind()),
            };
        };
        let kinds: Vec<KindWord> =
            match tests::<OneOf<KindWord>>(self.report, Fact::Kind, value, path) {
                Ok(kinds) => kinds.into_first().0.iter().copied().collect(),
                Err(refused) => {
                    return Events {
                        known: Vec::new(),
                        all: Err(refused),
                    };
                }
            };
        let mut all = Ok(());
        let mut known: Vec<Event> = Vec::new();
        for kind in kinds {
            if let Err(refused) = self.is_allowed(kind) {
                all = Err(refused);
                continue;
            }
            let Ok(backends) = self.backends else {
                continue;
            };
            let is_of_ui_automation_alone = backends == Backends::Only(Backend::Uia);
            if is_of_ui_automation_alone && kind == KindWord::One(UiaKind::Foreground.name()) {
                let reason = "Windows tells \"foreground\" of a window, by MSAA's event whatever \
                              reads the window, so a rule with `backend = \"uia\"` would never \
                              match; give it a rule with no `backend`";
                all = Err(self.report.refuse(path, reason));
                continue;
            }
            let each = backends.each().iter();
            let mut sent: Vec<Vec<Event>> = each.map(|backend| kind.sent_by(*backend)).collect();
            if is_of_ui_automation_alone {
                for sent in &mut sent {
                    sent.retain(|event| *event != Event::Uia(UiaKind::Foreground));
                }
            }
            if sent.iter().any(Vec::is_empty) {
                all = Err(self.never_sent(kind, backends));
                continue;
            }
            let sent: Vec<Event> = sent.into_iter().flatten().collect();
            let heard = &self.report.supported.events;
            if kind == KindWord::Any && !sent.iter().any(|event| heard.contains(event)) {
                all = Err(self.report.refuse(path, format!("\"any\" {NOT_YET}")));
            }
            for event in sent {
                if kind != KindWord::Any && !self.report.supported.events.contains(&event) {
                    all = Err(self.report.refuse(path, format!("{event} {NOT_YET}")));
                }
                if !known.contains(&event) {
                    known.push(event);
                }
            }
        }
        if let Err(refused) = self.names_a_property_of_each(matched, &known) {
            all = Err(refused);
        }
        let all = self
            .backends
            .and(all)
            .and_then(|()| OneOrMore::new(known.iter().copied()).ok_or_else(|| self.no_kind()));
        Events { known, all }
    }

    /// Whether the action may be written for this kind.
    fn is_allowed(&mut self, kind: KindWord) -> Parsed<()> {
        let Ok(does) = self.does else { return Ok(()) };
        let Some(allowed) = only_for(does) else {
            return Ok(());
        };
        if allowed.split(", ").any(|allowed| allowed == kind.name()) {
            return Ok(());
        }
        let reason = format!(
            "`{}` is only for {allowed}, not \"{}\"{}",
            does.name(),
            kind.name(),
            if matches!(
                does,
                OnEvent::Word(EventWord::Silent | EventWord::SilentInSpeech)
            ) {
                "; to leave out any other event, write `event = \"refuse\"`"
            } else {
                ""
            }
        );
        Err(self.report.refuse("match.kind", reason))
    }

    /// Refuses a kind that one of the rule's backends never sends.
    fn never_sent(&mut self, kind: KindWord, backends: Backends) -> Refused {
        let mut sends = Backends::Both.each().iter().copied();
        let sender = sends.find(|backend| !kind.sent_by(*backend).is_empty());
        let only = sender.map_or_else(String::new, |sender| {
            format!("; only with \"{}\"", word(sender))
        });
        let with = match backends {
            Backends::Only(backend) => format!("with `backend = \"{}\"`", word(backend)),
            Backends::Both => "by both backends, which a rule with no `backend` covers".to_owned(),
        };
        let reason = format!("\"{}\" is never sent {with}{only}", kind.name());
        self.report.refuse("match.kind", reason)
    }

    /// Refuses a change of which the properties at the top of the match
    /// name none, since it would never match.
    fn names_a_property_of_each(&mut self, matched: &Table, events: &[Event]) -> Parsed<()> {
        let Some(value) = matched.get("property") else {
            return Ok(());
        };
        let list = value.as_table().and_then(|table| table.get("any-of"));
        let list = list.unwrap_or(value);
        let named: Vec<Property> = match list.as_array() {
            Some(list) => list.iter().collect(),
            None => vec![list],
        }
        .into_iter()
        .filter_map(|each| each.as_str().and_then(Property::named))
        .collect();
        let of = |event: &Event| match event {
            Event::Uia(kind) => kind.properties(),
            Event::Msaa(_) => &[],
        };
        let is_told = |event: &Event| of(event).iter().any(|each| named.contains(each));
        // Other mistakes have their own refusals.
        if events.iter().any(|event| of(event).is_empty()) || !events.iter().any(is_told) {
            return Ok(());
        }
        let mut result = Ok(());
        for event in events.iter().filter(|event| !is_told(event)) {
            let reason = format!(
                "names no property of \"{}\", so that kind would never match",
                event.name()
            );
            result = Err(self.report.refuse("match.property", reason));
        }
        result
    }
}

/// The kinds an action is for, if it is not for every one.
const fn only_for(does: OnEvent) -> Option<&'static str> {
    match does {
        OnEvent::Word(EventWord::Refuse | EventWord::AllowAnySource) => None,
        OnEvent::Word(EventWord::UseInnerWindow) | OnEvent::RedirectFocus => Some("focus"),
        OnEvent::Word(
            EventWord::Silent
            | EventWord::SilentInSpeech
            | EventWord::TrustFocus
            | EventWord::AllowRepeat,
        ) => Some("focus, foreground, menu-start"),
    }
}

/// The events a rule covers.
pub(crate) struct Events {
    /// Those whose kinds were good, for the checks of the match.
    pub(crate) known: Vec<Event>,
    /// All of them, if every kind was.
    pub(crate) all: Parsed<OneOrMore<Event>>,
}

/// A `kind` as a rule names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KindWord {
    /// Every kind of version 1.0 that the rule's backends send, so with UI
    /// Automation alone not the foreground.
    Any,
    /// One of this name, which one backend or both send.
    One(&'static str),
}

impl KindWord {
    const fn name(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::One(name) => name,
        }
    }

    /// The events it covers of those `backend` sends.
    fn sent_by(self, backend: Backend) -> Vec<Event> {
        match self {
            Self::Any => Event::in_any(backend),
            Self::One(name) => Event::named(backend, name).into_iter().collect(),
        }
    }
}

impl Vocabulary for KindWord {
    fn named(name: &str) -> Option<Self> {
        if name == "any" {
            return Some(Self::Any);
        }
        let msaa = MsaaKind::named(name).map(MsaaKind::name);
        msaa.or_else(|| UiaKind::named(name).map(UiaKind::name))
            .map(Self::One)
    }

    fn names() -> Vec<String> {
        let mut names = MsaaKind::names();
        names.extend(UiaKind::names());
        names.push(Self::Any.name().to_owned());
        names
    }
}
