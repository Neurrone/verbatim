//! When a rule is judged, which facts there are by then, and what the rule
//! makes Verbatim read ("When each rule is judged" and "What needs
//! an identifying fact beside it" in the design).

use std::collections::BTreeSet;
use std::fmt;

use verbatim_model::Backend;
use verbatim_rule_types::{
    ControlRule, Event, EventAction, EventRule, FocusAction, FocusEvent, FocusKind, LevelChange,
    Pattern, Property, Relative, TextChange, TextSource, UiaKind,
};

use crate::action::{EventWord, OnEvent};
use crate::early::early_refusal;
use crate::file::Origin;
use crate::names::{Fact, FactOf};
use crate::uses::{Used, Uses};

/// When a rule is judged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Moment {
    /// As the listener hears the event, before any call to the application.
    Heard(Event),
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

/// A read a rule asks for that Verbatim would not make anyway, made only
/// once everything else in the rule matches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Read {
    /// A nearby control, to match it or to copy a text from it.
    Relative(Relative),
    /// How many children the control has.
    ChildCount,
    /// Whether something inside the control has the focus.
    FocusInside,
    /// A pattern that is not read with the control.
    Pattern(Pattern),
}

impl fmt::Display for Moment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let article = |event: &Event| match event.backend() {
            Backend::Uia => "a",
            Backend::Msaa => "an",
        };
        match self {
            Self::Heard(event) => {
                write!(f, "as the listener hears {} {event} event", article(event))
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

    const fn event(self) -> Option<Event> {
        match self {
            Self::Heard(event) | Self::Arrived(event) | Self::Turn(event) => Some(event),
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

    /// Why this moment of an event lacks what a rule asks for, or `None` if it has it.
    pub(crate) fn lacks(self, used: Used) -> Option<String> {
        let of = match used {
            Used::Fact(fact) => Some(fact.of()),
            Used::Pattern(_) | Used::Relative(_) | Used::CurrentFocus => None,
        };
        let why = |reason: &str| Some(reason.to_owned());
        let of_event = matches!(
            of,
            Some(FactOf::Event | FactOf::UiaEvent | FactOf::MsaaEvent)
        );
        match self.event() {
            Some(event) if used == Used::Fact(Fact::Property) && self.properties().is_empty() => {
                return Some(format!(
                    "a \"{}\" event has no property; only a change has",
                    event.name()
                ));
            }
            Some(event)
                if used == Used::Fact(Fact::Activity)
                    && event != Event::Uia(UiaKind::Notification) =>
            {
                return Some(format!(
                    "a \"{}\" event has no activity; only a notification has",
                    event.name()
                ));
            }
            Some(_) | None => {}
        }
        if of == Some(FactOf::Focus) && !matches!(self, Self::FocusRead(_)) {
            return why("it describes a focus before it is accepted, so it is not known");
        }
        let is_carried_by_all =
            of == Some(FactOf::Window) || of_event || used == Used::Fact(Fact::IsWindowContent);
        match self {
            Self::BackendChosen | Self::Turn(_) | Self::ControlRead(_) => None,
            // The whole rule says that, as an `EarlyRefusal` or as none.
            Self::Heard(_) => why("the listener judges only what it has without a call"),
            Self::Arrived(_) | Self::FocusRead(_) if is_carried_by_all => None,
            Self::Arrived(Event::Uia(UiaKind::Foreground)) => {
                why("Windows tells it of a window, so only the window's facts are known")
            }
            Self::Arrived(Event::Uia(_)) => (!is_carried_by_uia(used)).then(|| {
                "Core makes no read there, so only what the event carries is known".to_owned()
            }),
            Self::Arrived(Event::Msaa(_)) => why(
                "it is judged before any read, so only facts of the window, `object-id`, \
                 `child-id` and `is-window-content` are known",
            ),
            Self::FocusRead(_) => match used {
                Used::Fact(Fact::Name | Fact::Value | Fact::Description | Fact::Presentation) => {
                    why(
                        "name, value, description and presentation are not read before an MSAA \
                     focus is accepted",
                    )
                }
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

/// Whether a UI Automation event other than a foreground carries this,
/// beside its window's facts.
const fn is_carried_by_uia(used: Used) -> bool {
    matches!(
        used,
        Used::Fact(
            Fact::Role
                | Fact::ControlType
                | Fact::Name
                | Fact::UiaClassName
                | Fact::AutomationId
                | Fact::Framework
                | Fact::ProviderDescription
                | Fact::Supports
        ) | Used::Pattern(Pattern::Text)
    )
}

impl Used {
    /// The read this costs, or `None` if Verbatim has it anyway.
    pub(crate) const fn on_demand(self) -> Option<Read> {
        match self {
            Self::Relative(relative) => Some(Read::Relative(relative)),
            Self::Fact(Fact::ChildCount) => Some(Read::ChildCount),
            Self::Fact(Fact::FocusInside) => Some(Read::FocusInside),
            Self::Pattern(pattern @ (Pattern::Selection | Pattern::Table)) => {
                Some(Read::Pattern(pattern))
            }
            Self::Fact(_) | Self::Pattern(_) | Self::CurrentFocus => None,
        }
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

/// What the match of a rule on an event asks for.
fn uses(rule: &EventRule) -> Vec<Used> {
    let mut uses = Vec::new();
    if let Some(when) = &rule.when {
        when.uses(&mut |used| uses.push(used));
    }
    uses
}

/// When the rule is judged for `event`: a refusal as early as what it
/// names is there, and any other action at its one moment.
fn moment(rule: &EventRule, event: Event, origin: Origin) -> Moment {
    let does = does(&rule.action);
    let latest = Moment::latest(does, event);
    if does != OnEvent::Word(EventWord::Refuse) {
        return latest;
    }
    if early_refusal(rule, origin).is_some() {
        return Moment::Heard(event);
    }
    let arrived = Moment::Arrived(event);
    if uses(rule).iter().all(|used| arrived.lacks(*used).is_none()) {
        arrived
    } else {
        latest
    }
}

/// When a rule is judged, and what that costs.
pub trait Judged {
    /// When the rule is judged, once for each event or interface it is about.
    /// `origin` is its module's, since the listener judges only built-in rules.
    fn moments(&self, origin: Origin) -> Vec<Moment>;

    /// What the rule makes Verbatim read that it would not read anyway:
    /// nothing, for most rules. Where a `redirect-focus` goes is read with
    /// the control that then has the focus.
    fn reads(&self) -> BTreeSet<Read>;
}

impl Judged for EventRule {
    fn moments(&self, origin: Origin) -> Vec<Moment> {
        let events = self.action.events().into_iter();
        events.map(|event| moment(self, event, origin)).collect()
    }

    fn reads(&self) -> BTreeSet<Read> {
        let uses = uses(self).into_iter();
        uses.filter_map(Used::on_demand).collect()
    }
}

impl Judged for ControlRule {
    fn moments(&self, _: Origin) -> Vec<Moment> {
        let each = self.backends.each().iter();
        each.map(|backend| Moment::ControlRead(*backend)).collect()
    }

    fn reads(&self) -> BTreeSet<Read> {
        let mut reads = BTreeSet::new();
        let mut see = |used: Used| reads.extend(used.on_demand());
        self.when.uses(&mut see);
        let copied = self.changes.get().texts.values();
        let copied = copied.filter_map(|change| match change {
            TextChange::Set(source, _) => Some(source),
            TextChange::Clear | TextChange::Transform(_) => None,
        });
        let level = match &self.changes.get().level {
            Some(LevelChange::From(source)) => Some(source),
            Some(LevelChange::To(_)) | None => None,
        };
        for source in copied.chain(level) {
            if let TextSource::Of(path, _) = source {
                path.steps().for_each(|step| see(Used::Relative(step)));
            }
        }
        reads
    }
}
