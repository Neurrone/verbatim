//! Where Core gets each thing that a rule asks, at each moment at which Core
//! judges one, and what it does there: the one statement of both, from which
//! [`Core::supported`](crate::Core::supported) is made. When a fact is known, and
//! for which interface, is said by the fact's own row and not here.

use std::collections::{BTreeMap, BTreeSet};

use verbatim_extension_rules::{
    Action, EventWord, Fact, Judged as _, Judges, Moment, OnEvent, Used,
};
use verbatim_model::Backend;
use verbatim_model::objects::{CHILDID_SELF, objid};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::window::RawWindow;
use verbatim_protocol::peer::Cached;
use verbatim_rule_matcher::{
    Answer, Ask, Class, Happened, Judge, KnownWindow, Outcome, Question, Table, Told,
};
use verbatim_rule_types::{
    Behaviour, ControlFlag, ControlType, Event, EventAction, EventFactName, EventRule, FocusAction,
    FocusKind, MsaaKind, Origin, Pattern, ProgramName, Relative, ToldBy, UiaKind, window_facts,
};

use super::Generation;
use crate::machinery::gate::{Arrived, InWindow, RuleOn};

/// Where the answer comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    /// The event brought it.
    Event,
    /// What was read of the event's window as it arrived.
    Window,
    /// The generation of rules holds it.
    Rules,
    /// The read of the event's object, or a request of the rules' own
    /// ([`rounds`](super::rounds)).
    Object,
    /// Core has it from nowhere yet.
    Never,
}

/// Where `used` comes from at `at`: a new one, or a new moment, does not compile
/// unplaced. It holds only of what its row says is known then, since a rule that
/// names anything else there is refused by that row, whatever is said here.
const fn source(used: Used, at: Moment) -> Source {
    match at {
        Moment::Arrived(_) => match used {
            Used::Fact(
                Fact::WindowClass
                | Fact::RawWindowClass
                | Fact::ParentWindowClass
                | Fact::TopLevelWindowClass,
            ) => Source::Window,
            Used::Fact(Fact::Further(fact)) => match fact.told_by() {
                ToldBy::Window => Source::Window,
                ToldBy::Windows => Source::Rules,
                // Nothing in Core reads it.
                ToldBy::Program => Source::Never,
            },
            Used::Fact(
                Fact::Kind
                | Fact::Event(_)
                | Fact::Text(_)
                | Fact::Role
                | Fact::ControlType
                | Fact::Supports
                | Fact::Flag(ControlFlag::IsWindowContent),
            )
            | Used::Pattern(_) => Source::Event,
            // Only a rule that renames a class asks the first, and a read answers the
            // others.
            Used::Fact(
                Fact::UnwrappedWindowClass
                | Fact::States
                | Fact::Presentation
                | Fact::ChildCount
                | Fact::Attributes
                | Fact::Focus(_),
            )
            | Used::Relative(_)
            | Used::CurrentFocus => Source::Never,
        },
        Moment::FocusRead(_) => match used {
            Used::Fact(
                Fact::WindowClass
                | Fact::RawWindowClass
                | Fact::ParentWindowClass
                | Fact::TopLevelWindowClass,
            ) => Source::Window,
            Used::Fact(Fact::Further(fact)) => match fact.told_by() {
                ToldBy::Window => Source::Window,
                ToldBy::Windows => Source::Rules,
                ToldBy::Program => Source::Never,
            },
            Used::Fact(
                Fact::Kind | Fact::Event(EventFactName::ObjectId | EventFactName::ChildId),
            ) => Source::Event,
            Used::Fact(
                Fact::Role
                | Fact::States
                | Fact::Attributes
                | Fact::ChildCount
                | Fact::Flag(ControlFlag::IsWindowContent)
                | Fact::Focus(_),
            )
            | Used::Relative(Relative::Ancestor | Relative::Child | Relative::ActiveChild)
            | Used::CurrentFocus => Source::Object,
            // A rule that names one of these is refused by its own row, but for the
            // relatives at a place, which nothing in Core asks for yet.
            Used::Fact(
                Fact::Event(EventFactName::Activity | EventFactName::Property)
                | Fact::Text(_)
                | Fact::ControlType
                | Fact::Supports
                | Fact::Presentation
                | Fact::UnwrappedWindowClass,
            )
            | Used::Pattern(_)
            | Used::Relative(Relative::One(_)) => Source::Never,
        },
        Moment::Turn(event) => match used {
            _ if !has_turn(event) => Source::Never,
            Used::Fact(
                Fact::WindowClass
                | Fact::RawWindowClass
                | Fact::ParentWindowClass
                | Fact::TopLevelWindowClass,
            ) => Source::Window,
            Used::Fact(Fact::Further(fact)) => match fact.told_by() {
                ToldBy::Window => Source::Window,
                ToldBy::Windows => Source::Rules,
                ToldBy::Program => Source::Never,
            },
            Used::Fact(
                Fact::Kind
                | Fact::Event(
                    EventFactName::ObjectId | EventFactName::ChildId | EventFactName::Property,
                ),
            ) => Source::Event,
            Used::Fact(
                Fact::Text(_)
                | Fact::Role
                | Fact::States
                | Fact::ControlType
                | Fact::Supports
                | Fact::ChildCount
                | Fact::Attributes
                | Fact::Flag(ControlFlag::IsWindowContent),
            )
            | Used::Pattern(Pattern::Text)
            | Used::Relative(_)
            | Used::CurrentFocus => Source::Object,
            Used::Fact(
                Fact::Event(EventFactName::Activity)
                | Fact::Presentation
                | Fact::UnwrappedWindowClass
                | Fact::Focus(_),
            )
            | Used::Pattern(Pattern::Value | Pattern::Selection | Pattern::Table) => Source::Never,
        },
        // The first two are a reader's, which `supported` has beside this.
        Moment::Early(_) | Moment::BackendChosen | Moment::ControlRead(_) => Source::Never,
    }
}

/// Whether an outpost tells this event, of what it watches, and not the listener. It
/// passes no gate as it arrives, so the rules that ask only what it carries, those
/// that the listener has of its own events among them, are judged at its turn too.
pub(super) const fn is_of_outpost(event: Event) -> bool {
    matches!(
        event,
        Event::Uia(
            UiaKind::NameChange
                | UiaKind::ValueChange
                | UiaKind::StateChange
                | UiaKind::DescriptionChange
        )
    )
}

/// Whether a rule may wait for this event's turn: a change that Core acts on, of the
/// focus and its ancestors alone.
// TODO(port): a progress bar's value elsewhere, with its sound (`progress_bar.rs`), and
// a live region's change: each with Core's read of a control outside the focus ancestry.
const fn has_turn(event: Event) -> bool {
    is_of_outpost(event)
        || matches!(
            event,
            Event::Msaa(
                MsaaKind::NameChange
                    | MsaaKind::ValueChange
                    | MsaaKind::StateChange
                    | MsaaKind::DescriptionChange
            )
        )
}

/// Whether Core does this for a rule judged then, a reader's moments aside.
const fn acts(does: Action, at: Moment) -> bool {
    match at {
        Moment::Arrived(event) => match does {
            Action::Event(OnEvent::Word(EventWord::Refuse)) => true,
            // No test of where it comes from is made of what an outpost tells.
            Action::Event(OnEvent::Word(EventWord::AllowAnySource)) => !is_of_outpost(event),
            // No other has a test of a repeat to lift.
            Action::Event(OnEvent::Word(EventWord::AllowRepeat)) => {
                matches!(event, Event::Uia(UiaKind::Focus))
            }
            Action::Event(
                OnEvent::Word(
                    EventWord::Silent
                    | EventWord::SilentInSpeech
                    | EventWord::TrustFocus
                    | EventWord::UseInnerWindow,
                )
                | OnEvent::RedirectFocus,
            )
            | Action::Window(_)
            | Action::Control(_) => false,
        },
        Moment::FocusRead(kind) => match does {
            Action::Event(OnEvent::Word(EventWord::Refuse)) => true,
            // The other two have no test of the focused state or of a repeat to lift, and
            // the last is of a focus alone.
            Action::Event(OnEvent::Word(
                EventWord::TrustFocus | EventWord::AllowRepeat | EventWord::UseInnerWindow,
            )) => matches!(kind, FocusKind::Focus),
            Action::Event(
                OnEvent::Word(
                    EventWord::AllowAnySource | EventWord::Silent | EventWord::SilentInSpeech,
                )
                | OnEvent::RedirectFocus,
            )
            | Action::Window(_)
            | Action::Control(_) => false,
        },
        Moment::Turn(event) => {
            has_turn(event) && matches!(does, Action::Event(OnEvent::Word(EventWord::Refuse)))
        }
        Moment::Early(_) | Moment::BackendChosen | Moment::ControlRead(_) => false,
    }
}

/// Whether a rule is judged on this event, by the listener or by Core.
const fn hears(event: Event) -> bool {
    match event {
        Event::Msaa(
            MsaaKind::Focus
            | MsaaKind::Foreground
            | MsaaKind::MenuStart
            | MsaaKind::MenuEnd
            | MsaaKind::Alert
            | MsaaKind::NameChange
            | MsaaKind::ValueChange
            | MsaaKind::StateChange
            | MsaaKind::DescriptionChange
            | MsaaKind::Selection
            | MsaaKind::SelectionAdd
            | MsaaKind::SelectionRemove
            | MsaaKind::SelectionWithin
            | MsaaKind::Show
            | MsaaKind::Hide
            | MsaaKind::LiveRegionChange,
        )
        | Event::Uia(
            UiaKind::Focus
            // Windows tells of the window in front, and each side judges that as
            // MSAA's event, before it is known what reads the window. So this is
            // never alone: a rule names it only beside MSAA's.
            | UiaKind::Foreground
            | UiaKind::MenuStart
            | UiaKind::Alert
            | UiaKind::Selection
            | UiaKind::SelectionAdd
            | UiaKind::SelectionRemove
            | UiaKind::LiveRegionChange
            | UiaKind::Notification
            | UiaKind::WindowOpen
            | UiaKind::ToolTipOpen
            | UiaKind::NameChange
            | UiaKind::ValueChange
            | UiaKind::StateChange
            | UiaKind::DescriptionChange,
        ) => true,
        // A destroy is told with no class of its window, and Core drops each.
        Event::Msaa(MsaaKind::Destroy)
        // Of these Core judges no refusal yet.
        | Event::Uia(UiaKind::ItemStatusChange | UiaKind::TextChange) => false,
    }
}

/// Whether Core has the behaviour for a rule to give or take.
const fn has(behaviour: Behaviour) -> bool {
    match behaviour {
        Behaviour::EditableText
        | Behaviour::EditableTextWithoutSelectionEvents
        | Behaviour::Dialog
        | Behaviour::TreeViewItem
        | Behaviour::ProgressBar
        | Behaviour::RowNavigation
        | Behaviour::ValueFromSelection
        | Behaviour::ValueAfterListSelection
        | Behaviour::PositionInDescription
        | Behaviour::SpokenWhenShown
        | Behaviour::ValueAfterKeys => false,
    }
}

/// The events that a rule is judged on.
pub(super) fn events() -> BTreeSet<Event> {
    let sent = [Backend::Uia, Backend::Msaa].into_iter();
    let sent = sent.flat_map(Event::sent_by);
    sent.filter(|event| hears(*event)).collect()
}

/// The behaviours that a rule may name.
pub(super) fn behaviours() -> BTreeSet<Behaviour> {
    let all = Behaviour::ALL.iter().copied();
    all.filter(|behaviour| has(*behaviour)).collect()
}

/// What Core can do and ask at each of its own moments at which it does anything.
pub(super) fn judged() -> impl Iterator<Item = (Moment, Judges)> {
    let of_event = |event| [Moment::Arrived(event), Moment::Turn(event)];
    let focuses = FocusKind::ALL.iter().copied().map(Moment::FocusRead);
    let read = [Backend::Uia, Backend::Msaa].map(Moment::ControlRead);
    let moments = events().into_iter().flat_map(of_event);
    let moments = moments.chain(focuses).chain(read);
    let judged = moments.map(|at| (at, judges(at)));
    judged.filter(|(_, judges)| !judges.actions.is_empty())
}

fn judges(at: Moment) -> Judges {
    let mut judges = Judges {
        actions: Action::all().filter(|does| acts(*does, at)).collect(),
        // Core knows whose window it judges a rule for, before it judges any.
        programs: true,
        ..Judges::default()
    };
    for used in Used::all().filter(|used| source(*used, at) != Source::Never) {
        match used {
            Used::Fact(fact) => {
                judges.facts.insert(fact);
            }
            Used::Pattern(pattern) => {
                judges.patterns.insert(pattern);
            }
            Used::Relative(relative) => {
                judges.relatives.insert(relative);
            }
            Used::CurrentFocus => judges.current_focus = true,
        }
    }
    judges
}

/// What the action of a rule does to an event as it arrives, `None` for one that
/// [`acts`] has no place for then.
const fn on_arrival(action: &EventAction) -> Option<OnEvent> {
    match action {
        EventAction::Refuse(_) => Some(OnEvent::Word(EventWord::Refuse)),
        EventAction::AllowAnySource(_) => Some(OnEvent::Word(EventWord::AllowAnySource)),
        EventAction::Focus(FocusAction::AllowRepeat, _) => {
            Some(OnEvent::Word(EventWord::AllowRepeat))
        }
        EventAction::Focus(
            FocusAction::Silent | FocusAction::SilentInSpeech | FocusAction::TrustFocus,
            _,
        )
        | EventAction::UseInnerWindow
        | EventAction::RedirectFocus(..) => None,
    }
}

/// What the action of a rule does to a focus, a foreground or a menu start once its
/// object is read, `None` for one that [`acts`] has no place for then.
pub(super) const fn on_focus_read(action: &EventAction) -> Option<EventWord> {
    match action {
        EventAction::Refuse(_) => Some(EventWord::Refuse),
        EventAction::Focus(FocusAction::TrustFocus, _) => Some(EventWord::TrustFocus),
        EventAction::Focus(FocusAction::AllowRepeat, _) => Some(EventWord::AllowRepeat),
        EventAction::UseInnerWindow => Some(EventWord::UseInnerWindow),
        EventAction::Focus(FocusAction::Silent | FocusAction::SilentInSpeech, _)
        | EventAction::AllowAnySource(_)
        | EventAction::RedirectFocus(..) => None,
    }
}

/// When Core judges a rule on an event. Judged at another moment, what it asks could be
/// unread, so that a `not` around it would match.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum JudgedAt {
    /// As the event reaches Core, which has read nothing for it.
    Arrival,
    /// Once the object of a focus, a foreground or a menu start is read.
    ObjectRead,
    /// At the turn of a change: by more than the event carries, or by anything where an
    /// outpost told it, which passes no gate as it arrives.
    Turn,
}

/// When `rule` is judged on `happened`, `None` for a rule on other events.
pub(super) fn judged_at(rule: &EventRule, happened: &Happened) -> Option<JudgedAt> {
    let event = happened.event();
    if !rule.action.events().contains(&event) {
        return None;
    }
    if is_of_outpost(event) {
        return Some(JudgedAt::Turn);
    }
    let mut moments = rule.moments().into_iter();
    match moments.find(|moment| moment.event() == Some(event))? {
        Moment::Arrived(_) => Some(JudgedAt::Arrival),
        Moment::FocusRead(_) => Some(JudgedAt::ObjectRead),
        Moment::Turn(_) => Some(JudgedAt::Turn),
        // The listener's, and those of the rules on windows and controls.
        Moment::Early(_) | Moment::BackendChosen | Moment::ControlRead(_) => None,
    }
}

/// The questions that a row of [`window_facts`] of the window itself asks.
macro_rules! of_window {
    (
        Window { $(
            $(#[$doc:meta])+
            $fact:ident = $name:literal: $test:ty, $field:ident: $answer:ty;
        )+ }
        $($others:tt)*
    ) => {
        $(Ask::$fact)|+
    };
}

pub(super) use of_window;

/// [`further`], from the same rows.
macro_rules! further {
    (
        Window { $(
            $(#[$doc:meta])+
            $fact:ident = $name:literal: $test:ty, $field:ident: $answer:ty;
        )+ }
        $($others:tt)*
    ) => {
        /// The answer to one of those, the field of the window that holds it;
        /// `None` to any other.
        pub(super) fn further(window: &RawWindow, ask: Ask) -> Option<Told> {
            $(if ask == Ask::$fact {
                return Some(Told::$fact(Answer::Is(window.$field.to_owned())));
            })+
            None
        }
    };
}

window_facts! { further! {} }

impl Generation {
    /// The rules that match `event` as it arrives, the first for each action. An
    /// event that is no rule's kind costs one look at each rule's kinds, and a fact
    /// is worked out only once a rule asks for it.
    pub(in crate::machinery) fn on_arrival(
        &self,
        event: &Arrived<'_>,
    ) -> BTreeMap<OnEvent, RuleOn<'_>> {
        let mut matched = BTreeMap::new();
        let Some(happened) = &event.happened else {
            return matched;
        };
        if matches!(event.window, InWindow::NotRead(_)) {
            return matched;
        }
        let mut table: Table<(), ()> =
            Table::new(self.build(), |()| Vec::new(), |(), ()| false, None);
        let own = table.control(());
        for on in self.event_rules(event.program) {
            let Some(does) = on_arrival(&on.rule.rule.action) else {
                continue;
            };
            let rule = &on.rule.rule;
            if judged_at(rule, happened) != Some(JudgedAt::Arrival) {
                continue;
            }
            // Each round answers all that was asked, so the rule ends.
            let is_matched = loop {
                // Every module that loads yet is built in.
                let judge = Judge::new(&table, Origin::BuiltIn);
                match judge.event(own, rule, happened) {
                    Outcome::Matched(_) => break true,
                    Outcome::Not | Outcome::OverLimit => break false,
                    Outcome::Open(asked) => table.round(asked, |table, asked| {
                        for question in asked.iter() {
                            // Another control has no source then.
                            if let Question::Fact(of, ask) = question
                                && let Some(told) = self.brought(
                                    (event.window, event.program),
                                    event.cached,
                                    happened,
                                    ask,
                                )
                            {
                                table.tell(of, told);
                            }
                        }
                    }),
                }
            };
            if is_matched {
                matched.entry(does).or_insert(on);
            }
        }
        matched
    }

    /// The rules on events for the program `name`, that Core judges.
    pub(super) fn event_rules<'a>(
        &'a self,
        name: Option<&ProgramName>,
    ) -> impl Iterator<Item = RuleOn<'a>> {
        let modules = self.modules.iter();
        let modules = modules.filter(move |(_, module)| module.applications.include(name));
        modules.flat_map(|(module, rules)| {
            let rules = rules.event_rules.iter();
            rules.map(move |rule| RuleOn { module, rule })
        })
    }

    /// The class of a window of the program `name`, `None` for one not read.
    pub(super) fn class(
        &self,
        name: Option<&ProgramName>,
        window: KnownWindow<'_>,
    ) -> Option<Class> {
        let raw = match window {
            KnownWindow::Read(window) => &window.class,
            KnownWindow::OfClass(class) => class,
        };
        Some(Class {
            raw: raw.name()?.to_owned(),
            seen: self.on(name).seen(window)?.name()?.to_owned(),
        })
    }

    /// What answers `ask` of an event `happened` in `window`, of the program beside
    /// it, that brought `cached`, as [`source`] says it does; `None` for what it
    /// lacks, which is then unreadable.
    pub(super) fn brought(
        &self,
        (window, program): (InWindow<'_>, Option<&ProgramName>),
        cached: Option<&Cached>,
        happened: &Happened,
        ask: Ask,
    ) -> Option<Told> {
        let facts = match window {
            InWindow::Of(facts) => Some(facts),
            InWindow::None | InWindow::NotFound | InWindow::Gone | InWindow::NotRead(_) => None,
        };
        let class = |window: &RawWindow| self.class(program, KnownWindow::Read(window));
        // `Some(None)` is that the element has none.
        let value = |id: PropertyId| {
            let read = cached?.answer(id)?;
            read.value.as_ref().ok().map(Option::as_ref)
        };
        match ask {
            Ask::RawWindowClass => {
                let own = class(&facts?.window.raw)?;
                Some(Told::RawWindowClass(Answer::Is(own.raw)))
            }
            Ask::WindowClass => {
                let own = class(&facts?.window.raw)?;
                Some(Told::WindowClass(Answer::Is(own.seen)))
            }
            Ask::ParentWindowClass => {
                let parent = if matches!(window, InWindow::None) {
                    None
                } else {
                    facts?.parent.as_ref()
                };
                let parent = match parent {
                    Some(parent) => Some(class(parent)?),
                    None => None,
                };
                Some(Told::ParentWindowClass(Answer::Is(parent)))
            }
            Ask::TopLevelWindowClass => {
                let top = class(&facts?.root.raw)?;
                Some(Told::TopLevelWindowClass(Answer::Is(top)))
            }
            window_facts! { of_window! {} } => further(&facts?.window.raw, ask),
            Ask::Text(text) => {
                let is = match value(text.property())? {
                    Some(text) => {
                        let PropertyValue::Text(is) = text else {
                            return None;
                        };
                        Some(is.clone())
                    }
                    None => None,
                };
                Some(Told::Text(text, Answer::Is(is)))
            }
            Ask::Role => {
                let PropertyValue::Role(role) = value(PropertyId::Role)?? else {
                    return None;
                };
                Some(Told::Role(Answer::Is(*role)))
            }
            Ask::ControlType => {
                let PropertyValue::Integer(number) = value(PropertyId::ControlType)?? else {
                    return None;
                };
                Some(Told::ControlType(Answer::Is(ControlType::numbered(
                    *number,
                )?)))
            }
            Ask::Supports(Pattern::Text) => {
                let has = value(PropertyId::HasTextPattern)? == Some(&PropertyValue::Flag(true));
                Some(Told::Supports(Pattern::Text, Answer::Is(has)))
            }
            Ask::Flag(flag @ ControlFlag::IsWindowContent) => {
                let is = match happened {
                    Happened::Msaa {
                        object_id,
                        child_id,
                        ..
                    } => *object_id == objid::CLIENT && *child_id == CHILDID_SELF,
                    Happened::MsaaUnnamed(_) => false,
                    // It has a window of its own.
                    Happened::Uia(_)
                    | Happened::UiaChange(_)
                    | Happened::UiaNotification { .. } => {
                        value(PropertyId::NativeWindow)?.is_some()
                    }
                };
                Some(Told::Flag(flag, Answer::Is(is)))
            }
            Ask::UnwrappedWindowClass
            | Ask::ApplicationVersion
            | Ask::States
            | Ask::Presentation
            | Ask::Attributes
            | Ask::Focus(_)
            | Ask::Supports(Pattern::Value | Pattern::Selection | Pattern::Table) => None,
        }
    }
}
