//! Where Core gets each thing that a rule asks, at each moment at which Core
//! judges one, and what it does there: the one statement of both, from which
//! [`Core::supported`](crate::Core::supported) is made. When a fact is known, and
//! for which interface, is said by the fact's own row and not here.

use std::collections::BTreeSet;

use verbatim_extension_rules::{Action, Fact, Judges, Moment, Used};
use verbatim_model::Backend;
use verbatim_rule_types::{
    Behaviour, ControlFlag, Event, EventFactName, FocusKind, MsaaKind, ToldBy, UiaKind,
};

/// Where the answer comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    /// The event brought it.
    Event,
    /// What was read of the event's window as it arrived.
    Window,
    /// Core has it from nowhere yet.
    Never,
}

/// Where `used` comes from at `at`, asked only of what its row says is known then:
/// a new one, or a new moment, does not compile unplaced.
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
                // Nothing in Core reads either.
                ToldBy::Program | ToldBy::Windows => Source::Never,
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
        Moment::Early(_)
        | Moment::BackendChosen
        | Moment::Arrived(_)
        | Moment::FocusRead(_)
        | Moment::Turn(_)
        | Moment::ControlRead(_) => match does {
            Action::Window(_) | Action::Event(_) | Action::Control(_) => false,
        },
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
            // Windows tells of the window in front, so it is MSAA's event too.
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
