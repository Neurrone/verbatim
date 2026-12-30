//! Where Core gets each thing that a rule asks, at each moment at which Core
//! judges one, and what it does there: the one statement of both, from which
//! [`Core::supported`](crate::Core::supported) is made. When a fact is known, and
//! for which interface, is said by the fact's own row and not here.

use std::collections::{BTreeMap, BTreeSet};

use verbatim_extension_rules::{Action, EventWord, Fact, Judges, Moment, OnEvent, Used};
use verbatim_model::Backend;
use verbatim_model::objects::{CHILDID_SELF, objid};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::window::RawWindow;
use verbatim_rule_matcher::{
    Answer, Ask, Class, Happened, Judge, KnownWindow, Outcome, Question, Table, Told,
};
use verbatim_rule_types::{
    Behaviour, ControlFlag, ControlType, Event, EventAction, EventFactName, FocusKind, MsaaKind,
    Origin, Pattern, ToldBy, UiaKind, window_facts,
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
                | Fact::Event(
                    EventFactName::ObjectId | EventFactName::ChildId | EventFactName::Activity,
                )
                | Fact::Text(_)
                | Fact::Role
                | Fact::ControlType
                | Fact::Supports
                | Fact::Flag(ControlFlag::IsWindowContent),
            )
            | Used::Pattern(_) => Source::Event,
            // Only a rule that renames a class asks the first, an outpost tells the
            // second, of which Core judges none, and a read answers the others.
            Used::Fact(
                Fact::UnwrappedWindowClass
                | Fact::Event(EventFactName::Property)
                | Fact::States
                | Fact::Presentation
                | Fact::ChildCount
                | Fact::Attributes
                | Fact::Focus(_),
            )
            | Used::Relative(_)
            | Used::CurrentFocus => Source::Never,
        },
        // The first two are a reader's, which `supported` has beside this.
        Moment::Early(_)
        | Moment::BackendChosen
        | Moment::FocusRead(_)
        | Moment::Turn(_)
        | Moment::ControlRead(_) => Source::Never,
    }
}

/// Whether Core does this for a rule judged then, a reader's moments aside.
const fn acts(does: Action, at: Moment) -> bool {
    match at {
        Moment::Arrived(_) => match does {
            Action::Event(OnEvent::Word(EventWord::Refuse | EventWord::AllowAnySource)) => true,
            Action::Event(
                OnEvent::Word(
                    EventWord::Silent
                    | EventWord::SilentInSpeech
                    | EventWord::TrustFocus
                    | EventWord::AllowRepeat
                    | EventWord::UseInnerWindow,
                )
                | OnEvent::RedirectFocus,
            )
            | Action::Window(_)
            | Action::Control(_) => false,
        },
        Moment::Early(_)
        | Moment::BackendChosen
        | Moment::FocusRead(_)
        | Moment::Turn(_)
        | Moment::ControlRead(_) => false,
    }
}

/// Whether a rule is judged on this event, by the listener or as Core hears of it.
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
            | UiaKind::ToolTipOpen,
        ) => true,
        // A destroy is told with no class of its window, and Core drops each.
        Event::Msaa(MsaaKind::Destroy)
        // An outpost hears a change, of what it watches, and judges no refusal.
        | Event::Uia(
            UiaKind::NameChange
            | UiaKind::ValueChange
            | UiaKind::StateChange
            | UiaKind::DescriptionChange
            | UiaKind::ItemStatusChange
            | UiaKind::TextChange,
        ) => false,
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
        EventAction::Focus(..) | EventAction::UseInnerWindow | EventAction::RedirectFocus(..) => {
            None
        }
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
        fn further(window: &RawWindow, ask: Ask) -> Option<Told> {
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
        let modules = self.modules.iter();
        let modules = modules.filter(|(_, module)| module.applications.include(event.program));
        let rules = modules.flat_map(|(module, rules)| {
            let rules = rules.event_rules.iter();
            rules.map(move |rule| RuleOn { module, rule })
        });
        for on in rules {
            let Some(does) = on_arrival(&on.rule.rule.action) else {
                continue;
            };
            // Each round answers all that was asked, so the rule ends.
            let is_matched = loop {
                // Every module that loads yet is built in.
                let judge = Judge::new(&table, Origin::BuiltIn);
                match judge.event(own, &on.rule.rule, happened) {
                    Outcome::Matched(_) => break true,
                    Outcome::Not | Outcome::OverLimit => break false,
                    Outcome::Open(asked) => table.round(asked, |table, asked| {
                        for question in asked.iter() {
                            // Another control has no source then.
                            if let Question::Fact(of, ask) = question
                                && let Some(told) = self.brought(event, happened, ask)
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

    /// What `event` brought that answers `ask`, as [`source`] says it does; `None`
    /// for what it lacks, which is then unreadable.
    fn brought(&self, event: &Arrived<'_>, happened: &Happened, ask: Ask) -> Option<Told> {
        let facts = match event.window {
            InWindow::Of(facts) => Some(facts),
            InWindow::None | InWindow::NotFound | InWindow::Gone | InWindow::NotRead(_) => None,
        };
        let class = |window: &RawWindow| {
            let seen = self.on(event.program).seen(KnownWindow::Read(window))?;
            Some(Class {
                raw: window.class.name()?.to_owned(),
                seen: seen.name()?.to_owned(),
            })
        };
        // `Some(None)` is that the element has none.
        let cached = |id: PropertyId| {
            let read = event.cached?.answer(id)?;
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
                let parent = if matches!(event.window, InWindow::None) {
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
                let is = match cached(text.property())? {
                    Some(value) => {
                        let PropertyValue::Text(is) = value else {
                            return None;
                        };
                        Some(is.clone())
                    }
                    None => None,
                };
                Some(Told::Text(text, Answer::Is(is)))
            }
            Ask::Role => {
                let PropertyValue::Role(role) = cached(PropertyId::Role)?? else {
                    return None;
                };
                Some(Told::Role(Answer::Is(*role)))
            }
            Ask::ControlType => {
                let PropertyValue::Integer(number) = cached(PropertyId::ControlType)?? else {
                    return None;
                };
                Some(Told::ControlType(Answer::Is(control_type(*number)?)))
            }
            Ask::Supports(Pattern::Text) => {
                let has = cached(PropertyId::HasTextPattern)? == Some(&PropertyValue::Flag(true));
                Some(Told::Supports(Pattern::Text, Answer::Is(has)))
            }
            Ask::Flag(flag @ ControlFlag::IsWindowContent) => {
                let is = match happened {
                    Happened::Msaa {
                        object_id,
                        child_id,
                        ..
                    } => *object_id == objid::CLIENT && *child_id == CHILDID_SELF,
                    // It has a window of its own.
                    Happened::Uia(_)
                    | Happened::UiaChange(_)
                    | Happened::UiaNotification { .. } => {
                        cached(PropertyId::NativeWindow)?.is_some()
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

/// The control type of this number: UI Automation numbers them one after another in
/// the order of the list
/// (<https://learn.microsoft.com/windows/win32/winauto/uiauto-controltype-ids>).
fn control_type(number: i32) -> Option<ControlType> {
    const FIRST: i32 = 50_000;
    let place = usize::try_from(number.checked_sub(FIRST)?).ok()?;
    ControlType::ALL.get(place).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_control_type_is_the_one_of_its_number() {
        let of = [49_999, 50_000, 50_004, 50_032, 50_040, 50_041].map(control_type);
        let named = [
            ControlType::Button,
            ControlType::Edit,
            ControlType::Window,
            ControlType::AppBar,
        ];
        let [button, edit, window, last] = named.map(Some);
        assert_eq!(of, [None, button, edit, window, last, None]);
    }
}
