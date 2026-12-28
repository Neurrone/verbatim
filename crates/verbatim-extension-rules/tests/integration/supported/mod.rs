//! What the Verbatim that loads the tests' files can act on.

use verbatim_extension_rules::{Action, Fact, Judges, Moment, Supported};
use verbatim_model::Backend;
use verbatim_rule_types::{Behaviour, Event, FocusKind, OneStep, Pattern, Relative};

/// Every moment there is.
pub fn moments() -> Vec<Moment> {
    let backends = [Backend::Uia, Backend::Msaa];
    let events = backends.into_iter().flat_map(Event::sent_by);
    let of_event = |event| {
        [
            Moment::Early(event),
            Moment::Arrived(event),
            Moment::Turn(event),
        ]
    };
    let focuses = FocusKind::ALL.iter().copied().map(Moment::FocusRead);
    let each = [Moment::BackendChosen].into_iter();
    each.chain(events.flat_map(of_event))
        .chain(focuses)
        .chain(backends.map(Moment::ControlRead))
        .collect()
}

/// Every step to another control.
pub fn relatives() -> Vec<Relative> {
    let one = OneStep::ALL.iter().copied().map(Relative::One);
    one.chain([Relative::Ancestor, Relative::Child, Relative::ActiveChild])
        .collect()
}

/// Everything the format documents.
pub fn all() -> Supported {
    let backends = [Backend::Uia, Backend::Msaa].into_iter();
    let judges = Judges {
        actions: Action::all().collect(),
        facts: Fact::ALL.iter().copied().collect(),
        patterns: Pattern::ALL.iter().copied().collect(),
        relatives: relatives().into_iter().collect(),
        current_focus: true,
    };
    let judged = moments().into_iter().map(|each| (each, judges.clone()));
    Supported {
        judged: judged.collect(),
        behaviours: Behaviour::ALL.iter().copied().collect(),
        events: backends.flat_map(Event::sent_by).collect(),
        planned_names: true,
        sleep_mode: true,
    }
}

/// The behaviours of Core today that the format names, `Is` in
/// `crates/verbatim-core/src/objects/behaviours.rs`, and the events
/// that move the focus.
pub fn core_of_today() -> Supported {
    let behaviours = [
        Behaviour::EditableText,
        Behaviour::TreeViewItem,
        Behaviour::Dialog,
    ];
    let is_focus = |event: &Event| {
        FocusKind::ALL
            .iter()
            .any(|kind| kind.name() == event.name())
    };
    Supported {
        behaviours: behaviours.into_iter().collect(),
        events: all().events.into_iter().filter(is_focus).collect(),
        planned_names: false,
        ..all()
    }
}

/// A file with these values and no section, which a match may not have.
pub fn inline(file: &toml::Value) -> String {
    let lines = file.as_table().into_iter().flatten();
    let lines: Vec<String> = lines
        .map(|(key, value)| format!("{key:?} = {value}"))
        .collect();
    lines.join("\n")
}
