//! The rules on a change of a control of the focus ancestry, which wait for its turn.

use std::sync::Arc;

use verbatim_model::window::RawWindow;
use verbatim_protocol::peer::{Identity, NodeRef, NodeWindow};
use verbatim_rule_matcher::{Answer, Happened, Told};
use verbatim_rule_types::{MsaaKind, Property};

use super::{Brought, Left, Rounds, Wanted, element_told, msaa_found, settled};
use crate::control_behaviours::behaviours::Through;
use crate::machinery::commands_and_events::event::Event;
use crate::machinery::commands_and_events::event_data::On;
use crate::machinery::commands_and_events::event_judging::Tried;
use crate::machinery::commands_and_events::event_names::{ChangedProperty, Named};
use crate::machinery::cx::Cx;
use crate::machinery::focus::still_current::AsOf;
use crate::machinery::focus::{Focus, Place};
use crate::machinery::jobs::failure::OrEmpty as _;
use crate::machinery::object::Control;
use crate::machinery::reducer::ByRule;

/// A change of a control of the focus ancestry, on which alone a rule waits for the
/// turn.
#[derive(Debug)]
pub(in crate::machinery) struct OfChange<'a> {
    /// The control's entry there.
    at: AsOf<Focus, Place>,
    came: Came<'a>,
}

/// Where a change came from.
#[derive(Clone, Copy, Debug)]
enum Came<'a> {
    /// A reader told it, by whose rules it is judged.
    Told(&'a Event),
    /// Core made it, of this property, and it is judged by the rules in force.
    Made(ChangedProperty),
}

impl<'a> OfChange<'a> {
    /// The change that a reader told as `event` of `on`, `None` for one of another control.
    pub(in crate::machinery) fn told(event: &'a Event, on: &On) -> Option<Self> {
        let at = on.ancestry_entry()?;
        let came = Came::Told(event);
        Some(Self { at, came })
    }

    /// A change of `changed` that Core made of `on`: a selection's event, which NVDA
    /// handles as a change of states, or one of a focus found late. `None` for one of
    /// another control.
    pub(in crate::machinery) fn made(on: &On, changed: ChangedProperty) -> Option<Self> {
        let at = on.ancestry_entry()?;
        let came = Came::Made(changed);
        Some(Self { at, came })
    }
}

/// A change of a control and what Core holds of it, all of it of the one control.
struct Changing<'a> {
    change: Change<'a>,
    /// What Core holds of it that is so still.
    held: Vec<Told>,
    identity: Option<Identity>,
    window: NodeWindow,
    node: Option<NodeRef>,
}

/// The change, as its rules judge it.
enum Change<'a> {
    /// A reader told it.
    Told(&'a Event),
    /// Core made it.
    Made {
        happened: Happened,
        /// The control's window as its own read gave it.
        raw: Option<RawWindow>,
    },
}

/// The rule that refuses this change of a control of the focus ancestry, once Core has
/// made the read that it makes for one. What the event brought answers first, so a rule
/// that this rules out asks nothing; while one is possible, its facts of the control are
/// one request more, and each of its steps to another control is one.
pub(in crate::machinery) async fn refused_change(
    cx: &mut Cx,
    change: OfChange<'_>,
) -> Result<Option<ByRule>, Left> {
    let OfChange { at, came } = change;
    let named = match came {
        Came::Told(event) => event.named(),
        Came::Made(changed) => Named::Change(changed),
    };
    let changing = cx.with(false, |shared| {
        let focus = shared.core.focus();
        let control = focus.entry(&at)?.control();
        let (change, mut held) = match came {
            Came::Told(event) => (Change::Told(event), Vec::new()),
            Came::Made(changed) => {
                let (happened, held) = made(changed, control)?;
                let raw = control.read.raw_window().or_empty().cloned();
                (Change::Made { happened, raw }, held)
            }
        };
        // Core has just read both for a change of the states, and neither for another.
        if named == Named::Change(ChangedProperty::States) {
            let read = &control.read;
            held.extend([settled::role(read.role()), settled::states(read.states())]);
        }
        let node = focus.node_at(&at)?.if_found();
        Some(Changing {
            change,
            held,
            identity: control.identity.clone(),
            window: control.window().clone(),
            node: node.map(|node| node.node().clone()),
        })
    });
    let Some(changing) = changing else {
        return Ok(None);
    };
    let window = &changing.window;
    let in_force = cx.with(false, |shared| Arc::clone(shared.core.rules.newest()));
    let (by, happened, program, brought, wanted) = match changing.change {
        Change::Told(event) => {
            let Some(event) = event.for_rules(window) else {
                return Ok(None);
            };
            let wanted = match event.tried() {
                Tried::AsItArrived => Wanted::TurnRefusal,
                Tried::ByNobody => Wanted::AnyRefusal,
            };
            let (by, happened, program) = (event.by(), event.happened(), event.program());
            (by, happened, program, Brought::Event(event), wanted)
        }
        Change::Made { happened, raw } => {
            let brought = Brought::Read { facts: None, raw };
            let program = window.program.name();
            (&*in_force, happened, program, brought, Wanted::AnyRefusal)
        }
    };
    let about = (changing.identity, window, changing.node);
    let mut rounds = Rounds::on(cx, by, (happened, program, brought), about);
    rounds.tell(changing.held);
    rounds.matching(cx, wanted).await
}

/// What the rules know of a change of `changed` that Core made of `control`, as the reader
/// of that one's API tells one: which property of an element's states changed is not known.
/// `None` for a plain window, which tells none. With it is what an element's own read gave
/// that no event of it changes, and its role: Core holds what each event brings, but not
/// whether its name has changed since.
fn made(changed: ChangedProperty, control: &Control) -> Option<(Happened, Vec<Told>)> {
    match control.class.through() {
        Through::Msaa { .. } | Through::Ia2 => {
            let kind = match changed {
                ChangedProperty::Name => MsaaKind::NameChange,
                ChangedProperty::Value => MsaaKind::ValueChange,
                ChangedProperty::States => MsaaKind::StateChange,
                ChangedProperty::Description => MsaaKind::DescriptionChange,
            };
            let ids = control.identity.as_ref().and_then(Identity::event_ids);
            Some((msaa_found(kind, ids), Vec::new()))
        }
        Through::Uia(facts) => {
            let happened = match changed {
                ChangedProperty::Name => Happened::UiaChange(Property::Name),
                ChangedProperty::Value => Happened::UiaChange(Property::Value),
                ChangedProperty::States => Happened::UiaStatesChange,
                ChangedProperty::Description => Happened::UiaChange(Property::HelpText),
            };
            let mut held = element_told(facts, control);
            let role = control.read.role().or_empty();
            held.extend(role.map(|role| Told::Role(Answer::Is(*role))));
            Some((happened, held))
        }
        Through::Window => None,
    }
}
