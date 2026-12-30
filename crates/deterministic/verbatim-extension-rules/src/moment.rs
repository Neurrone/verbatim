//! When a rule is judged, and which facts there are by then ("When each rule
//! is judged" in the design).

use std::fmt;

use verbatim_model::Backend;
use verbatim_rule_types::{
    Backends, ControlRule, EarlyRefusal, Event, EventAction, EventRule, FocusAction, FocusEvent,
    FocusKind, MsaaKnown, Origin, Property, Relative, UiaKind, UiaKnown, WindowRule,
};

use crate::action::{EventWord, OnEvent};
use crate::early::early_refusal;
use crate::matcher::is_of;
use crate::names::{Fact, FactOf};
use crate::refusal::Report;
use crate::uses::{Used, Uses};

/// When a rule is judged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Moment {
    /// In the listener, before it tells Core of the event: without a call to
    /// the application, but for the walk that may find a UI Automation
    /// element's window.
    Early(Event),
    /// Where the backend of a window is chosen.
    BackendChosen,
    /// As the event reaches Core, which reads nothing for it.
    Arrived(Event),
    /// Before an MSAA focus is accepted, with the one read of its object.
    FocusRead(FocusKind),
    /// When the event's turn comes.
    Turn(Event),
    /// When a control is read through this interface.
    ControlRead(Backend),
}

impl fmt::Display for Moment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let article = |event: &Event| match event.backend() {
            Backend::Uia => "a",
            Backend::Msaa => "an",
        };
        match self {
            Self::Early(event) => {
                write!(f, "before Core is told of {} {event} event", article(event))
            }
            Self::BackendChosen => f.write_str("when the backend is chosen"),
            Self::Arrived(event) => write!(f, "when {} {event} event arrives", article(event)),
            Self::FocusRead(kind) => {
                write!(f, "before an MSAA \"{}\" event is accepted", kind.name())
            }
            Self::Turn(event) => write!(f, "at the {event} event's turn"),
            Self::ControlRead(_) => f.write_str("when a control is read"),
        }
    }
}

impl Moment {
    /// The latest moment an action on an event is judged at, whose facts
    /// are all its rule may name.
    pub(crate) fn latest(does: OnEvent, event: Event) -> Self {
        match does {
            OnEvent::Word(EventWord::Silent | EventWord::SilentInSpeech)
            | OnEvent::RedirectFocus => Self::Turn(event),
            OnEvent::Word(EventWord::AllowAnySource) => Self::Arrived(event),
            OnEvent::Word(
                EventWord::Refuse
                | EventWord::TrustFocus
                | EventWord::AllowRepeat
                | EventWord::UseInnerWindow,
            ) => match event.focus() {
                Some(focus) if focus.backend == Backend::Msaa => Self::FocusRead(focus.kind),
                Some(_) => Self::Arrived(event),
                None => Self::Turn(event),
            },
        }
    }

    /// The event it is of, if it is of one.
    #[must_use]
    pub const fn event(self) -> Option<Event> {
        match self {
            Self::Early(event) | Self::Arrived(event) | Self::Turn(event) => Some(event),
            Self::FocusRead(kind) => Some(
                FocusEvent {
                    backend: Backend::Msaa,
                    kind,
                }
                .event(),
            ),
            Self::BackendChosen | Self::ControlRead(_) => None,
        }
    }

    /// Whether it is about an event that moves the focus.
    pub(crate) fn is_of_focus(self) -> bool {
        self.event().is_some_and(|event| event.focus().is_some())
    }

    /// The properties whose change its event tells.
    pub(crate) const fn properties(self) -> &'static [Property] {
        match self.event() {
            Some(Event::Uia(kind)) => kind.properties(),
            Some(Event::Msaa(_)) | None => &[],
        }
    }

    /// Whether what a rule asks is never unread then, since the event itself answers it.
    #[must_use]
    pub fn always_tells(self, used: Used) -> bool {
        match (self.event(), used) {
            (Some(event), Used::Fact(fact)) => fact.row().is_answered_by(event),
            (Some(_), Used::Pattern(_) | Used::Relative(_) | Used::CurrentFocus) | (None, _) => {
                false
            }
        }
    }

    /// Why this moment of an event lacks what a rule asks for, or `None` if it has it.
    pub(crate) fn lacks(self, used: Used) -> Option<String> {
        let row = match used {
            Used::Fact(fact) => Some(fact.row()),
            Used::Pattern(_) | Used::Relative(_) | Used::CurrentFocus => None,
        };
        let why = |reason: &str| Some(reason.to_owned());
        if let (Used::Fact(fact), Some(event)) = (used, self.event())
            && let Some(only) = fact.row().only
            && !only.has(event)
        {
            return Some(format!(
                "a \"{}\" event has no {}; only {} has",
                event.name(),
                fact.name(),
                only.an_event
            ));
        }
        if row.is_some_and(|row| row.of == FactOf::Focus) && !matches!(self, Self::FocusRead(_)) {
            return why("it describes a focus before it is accepted, so it is not known");
        }
        match self {
            Self::BackendChosen | Self::Turn(_) | Self::ControlRead(_) => None,
            // The whole rule says that, as an `EarlyRefusal` or as none.
            Self::Early(_) => why("the listener judges only what it has before it tells Core"),
            Self::Arrived(event) if is_carried(event, used) => None,
            Self::Arrived(Event::Uia(UiaKind::Foreground)) => {
                why("Windows tells it of a window, so only the window's facts are known")
            }
            Self::Arrived(Event::Uia(_)) => {
                why("Core makes no read there, so only what the event carries is known")
            }
            Self::Arrived(event @ Event::Msaa(_)) => Some(format!(
                "it is judged before any read, so only facts of the window, {} are known",
                all_carried_by(event)
            )),
            Self::FocusRead(_) => match used {
                Used::Fact(fact) if is_after_focus(fact) => Some(format!(
                    "{} are not read before an MSAA focus is accepted",
                    all_after_focus()
                )),
                Used::Relative(Relative::One(_)) => why(
                    "of other controls only `ancestor`, `child` and `active-child` are known there",
                ),
                Used::Fact(_)
                | Used::Pattern(_)
                | Used::Relative(Relative::Ancestor | Relative::Child | Relative::ActiveChild)
                | Used::CurrentFocus => None,
            },
        }
    }
}

/// Whether an MSAA focus is accepted before this fact is read.
fn is_after_focus(fact: Fact) -> bool {
    fact.row().msaa == Some(MsaaKnown::Turn)
}

/// Every such fact, as a refusal lists them.
fn all_after_focus() -> String {
    let after = Fact::all().filter(|fact| is_after_focus(*fact));
    and(&after.map(|fact| fact.name().to_owned()).collect::<Vec<_>>())
}

/// Every fact that an MSAA event brings of itself, then of its control, as a
/// refusal lists them after those of the window. Every event rule names the kind.
fn all_carried_by(event: Event) -> String {
    let msaa = Ok(Backends::Only(Backend::Msaa));
    let (of_control, of_event): (Vec<_>, Vec<_>) = Fact::all()
        .filter(|fact| fact.row().is_carried_by(event) && is_of(fact.of(), msaa))
        .filter(|fact| fact.of() != FactOf::Window && *fact != Fact::Kind)
        .partition(|fact| matches!(fact.of(), FactOf::Control | FactOf::MsaaControl));
    let names = of_event.into_iter().chain(of_control);
    and(&names
        .map(|fact| format!("`{}`", fact.name()))
        .collect::<Vec<_>>())
}

/// These names as one list in a sentence.
fn and(names: &[String]) -> String {
    match names.split_last() {
        Some((last, before)) if !before.is_empty() => format!("{} and {last}", before.join(", ")),
        Some(_) | None => names.concat(),
    }
}

/// Whether the event carries it.
fn is_carried(event: Event, used: Used) -> bool {
    match used {
        Used::Fact(fact) => fact.row().is_carried_by(event),
        Used::Pattern(pattern) => match event {
            Event::Msaa(_) | Event::Uia(UiaKind::Foreground) => false,
            Event::Uia(_) => pattern.known() == UiaKnown::Event,
        },
        Used::Relative(_) | Used::CurrentFocus => false,
    }
}

/// What a rule file writes for this action.
const fn does(action: &EventAction) -> OnEvent {
    OnEvent::Word(match action {
        EventAction::Refuse(_) => EventWord::Refuse,
        EventAction::AllowAnySource(_) => EventWord::AllowAnySource,
        EventAction::Focus(FocusAction::Silent, _) => EventWord::Silent,
        EventAction::Focus(FocusAction::SilentInSpeech, _) => EventWord::SilentInSpeech,
        EventAction::Focus(FocusAction::TrustFocus, _) => EventWord::TrustFocus,
        EventAction::Focus(FocusAction::AllowRepeat, _) => EventWord::AllowRepeat,
        EventAction::UseInnerWindow => EventWord::UseInnerWindow,
        EventAction::RedirectFocus(..) => return OnEvent::RedirectFocus,
    })
}

/// When Core judges the rule for `event`: a refusal as early as what it names is
/// there, and any other action at its one moment.
fn moment(rule: &EventRule, event: Event) -> Moment {
    let does = does(&rule.action);
    let latest = Moment::latest(does, event);
    if does != OnEvent::Word(EventWord::Refuse) {
        return latest;
    }
    let arrived = Moment::Arrived(event);
    if rule
        .asks()
        .iter()
        .all(|(used, _)| arrived.lacks(*used).is_none())
    {
        arrived
    } else {
        latest
    }
}

/// A rule on an event, with who judges it: decided once, as its file loads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacedRule {
    /// The rule as its author wrote it.
    pub rule: EventRule,
    /// The form in which the listener judges it, or `None` if Core does.
    early: Option<EarlyRefusal>,
}

impl PlacedRule {
    /// The rule of a module of `origin`: the listener's if the format gives the
    /// listener all it names.
    pub(crate) fn new(rule: EventRule, origin: Origin) -> Self {
        let early = early_refusal(&rule, origin);
        Self { rule, early }
    }

    /// The same, but Core's if the listener lacks something that the rule just
    /// read, this one, needs, and Core does not or the listener judges nothing.
    pub(crate) fn placed(self, report: &Report<'_>) -> Self {
        let early = self.moments();
        if self.early.is_none() || report.has_all(&early) {
            return self;
        }
        let of_core = Self {
            early: None,
            ..self.clone()
        };
        if report.has_all(&of_core.moments()) || !report.is_judged(&early) {
            of_core
        } else {
            self
        }
    }

    /// The form in which the listener judges it, or `None` if Core does.
    #[must_use]
    pub const fn early(&self) -> Option<&EarlyRefusal> {
        self.early.as_ref()
    }

    /// The listener's form of it, or the rule itself if it is Core's.
    pub(crate) fn parted(self) -> Result<EarlyRefusal, EventRule> {
        self.early.ok_or(self.rule)
    }
}

/// When a rule is judged, and by what.
pub trait Judged {
    /// When the rule is judged, once for each event or interface it is about.
    fn moments(&self) -> Vec<Moment>;

    /// All that its match asks for, as often as it does, each with whether it is
    /// denied. What cannot be read passes no test, so the match can hold for that
    /// alone where what it asks is denied: inside a `not`, or an odd number of them.
    fn asks(&self) -> Vec<(Used, bool)>;
}

/// All that `when` asks for.
fn asks_of(when: &impl Uses) -> Vec<(Used, bool)> {
    let mut asks = Vec::new();
    when.uses(&mut |used, is_denied| asks.push((used, is_denied)));
    asks
}

impl Judged for WindowRule {
    fn moments(&self) -> Vec<Moment> {
        vec![Moment::BackendChosen]
    }

    fn asks(&self) -> Vec<(Used, bool)> {
        match self {
            Self::ReadWith { when, .. } => asks_of(when),
            Self::TakePart { when, .. } => asks_of(when),
            Self::Rename { when, .. } => asks_of(when),
        }
    }
}

/// As the listener judges it.
impl Judged for EarlyRefusal {
    fn moments(&self) -> Vec<Moment> {
        let events: Vec<Event> = match self {
            Self::ByWindow { events, .. } => events.iter().copied().collect(),
            Self::ByMsaa { kinds, .. } => kinds.iter().copied().map(Event::Msaa).collect(),
            Self::ByUia { kinds, .. } => {
                let kinds = kinds.iter();
                kinds.map(|kind| Event::Uia(kind.get())).collect()
            }
        };
        events.into_iter().map(Moment::Early).collect()
    }

    fn asks(&self) -> Vec<(Used, bool)> {
        match self {
            Self::ByWindow { when, .. } => when.as_ref().map_or_default(asks_of),
            Self::ByMsaa { when, .. } => asks_of(when),
            Self::ByUia { when, .. } => asks_of(when),
        }
    }
}

/// As Core judges it.
impl Judged for EventRule {
    fn moments(&self) -> Vec<Moment> {
        let events = self.action.events().into_iter();
        events.map(|event| moment(self, event)).collect()
    }

    fn asks(&self) -> Vec<(Used, bool)> {
        self.when.as_ref().map_or_default(asks_of)
    }
}

impl Judged for PlacedRule {
    fn moments(&self) -> Vec<Moment> {
        match &self.early {
            Some(early) => early.moments(),
            None => self.rule.moments(),
        }
    }

    fn asks(&self) -> Vec<(Used, bool)> {
        self.rule.asks()
    }
}

impl Judged for ControlRule {
    fn moments(&self) -> Vec<Moment> {
        let each = self.backends.each().iter();
        each.map(|backend| Moment::ControlRead(*backend)).collect()
    }

    fn asks(&self) -> Vec<(Used, bool)> {
        asks_of(&self.when)
    }
}
