//! The rules on a change of a control of the focus ancestry, which wait for its turn.

use std::sync::Arc;

use verbatim_protocol::peer::tell::{Changed, StateBy};
use verbatim_protocol::peer::{Identity, NodeRef, NodeWindow, UiaEvent};
use verbatim_rule_matcher::{Answer, Happened, Told};
use verbatim_rule_types::{MsaaKind, Property};

use super::{Brought, Left, Rounds, Wanted, element_told, kind_told, msaa_found};
use crate::control_behaviours::behaviours::Through;
use crate::machinery::commands_and_events::event::{Event, Said};
use crate::machinery::commands_and_events::event_data::On;
use crate::machinery::commands_and_events::event_judging::NearWindow;
use crate::machinery::commands_and_events::event_names::{ChangedProperty, Named};
use crate::machinery::cx::Cx;
use crate::machinery::focus::still_current::AsOf;
use crate::machinery::focus::{Focus, Place};
use crate::machinery::jobs::failure::OrEmpty as _;
use crate::machinery::object::Control;
use crate::machinery::reducer::ByRule;
use crate::machinery::settings_apps_and_rules::rules::Generation;
use crate::machinery::settings_apps_and_rules::rules::source::is_of_outpost;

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
    Told(&'a Event<On>),
    /// Core made it, of this property, and it is judged by the rules in force.
    Made(ChangedProperty),
}

impl<'a> OfChange<'a> {
    /// The change that a reader told as `event`, `None` for one of another control.
    pub(in crate::machinery) fn told(event: &'a Event<On>) -> Option<Self> {
        let at = event.object().ancestry_entry()?;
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

/// A change of a control as its rules judge it, all of it made of the one control.
struct Changing<'a> {
    by: &'a Generation,
    happened: Happened,
    brought: Brought<'a>,
    /// What Core holds of it that is so still.
    held: Vec<Told>,
    identity: Option<Identity>,
    window: NodeWindow,
    node: Option<NodeRef>,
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
    let in_force = cx.with(false, |shared| Arc::clone(shared.core.rules.newest()));
    let changing = cx.with(false, |shared| {
        let focus = shared.core.focus();
        let control = focus.entry(&at)?.control();
        let (by, named, happened, brought, mut held) = match came {
            Came::Told(event) => {
                let brought = Brought::Change {
                    window: NearWindow::told(event.window())?,
                    cached: event.cached(),
                };
                let happened = told(event, control.identity.as_ref())?;
                let (by, named) = (event.generation(), event.named());
                (by, named, happened, brought, Vec::new())
            }
            Came::Made(changed) => {
                let (happened, held) = made(changed, control)?;
                let brought = Brought::Read {
                    facts: None,
                    raw: control.read.raw_window().or_empty().cloned(),
                };
                let named = Named::Change(changed);
                (&*in_force, named, happened, brought, held)
            }
        };
        // Core has just read both for a change of the states, and neither for another.
        if named == Named::Change(ChangedProperty::States) {
            held.extend(kind_told(
                control.read.role().or_empty().copied(),
                control.read.states().or_empty().copied(),
            ));
        }
        let node = focus.node_at(&at)?.if_found();
        Some(Changing {
            by,
            happened,
            brought,
            held,
            identity: control.identity.clone(),
            window: control.window().clone(),
            node: node.map(|node| node.node().clone()),
        })
    });
    let Some(changing) = changing else {
        return Ok(None);
    };
    // The gate and the listener judged none of these as it arrived.
    let is_ungated = match came {
        Came::Told(_) => is_of_outpost(changing.happened.event()),
        Came::Made(_) => true,
    };
    let program = changing.window.program.name();
    let judged = (changing.happened, program, changing.brought);
    let about = (changing.identity, &changing.window, changing.node);
    let mut rounds = Rounds::on(cx, changing.by, judged, about);
    rounds.tell(changing.held);
    let wanted = if is_ungated {
        Wanted::AnyRefusal
    } else {
        Wanted::TurnRefusal
    };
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

/// What the rules know of `event`, a change of the control `identity`, `None` for a
/// kind that none is judged on.
fn told(event: &Event<On>, identity: Option<&Identity>) -> Option<Happened> {
    let changed = match event.said() {
        Said::Win(win) => {
            let ids = identity.and_then(Identity::event_ids);
            return Some(msaa_found(win.rule_kind()?, ids));
        }
        Said::Uia(UiaEvent::PropertyChanged(changed)) => changed,
        Said::Uia(_) | Said::UiaFocus | Said::Terminal | Said::Hung => return None,
    };
    Some(Happened::UiaChange(match changed {
        Changed::Name => Property::Name,
        Changed::Value => Property::Value,
        Changed::Description => Property::HelpText,
        Changed::ItemStatus => Property::ItemStatus,
        Changed::States(StateBy::ToggleState) => Property::ToggleState,
        Changed::States(StateBy::IsEnabled) => Property::IsEnabled,
        Changed::States(StateBy::ExpandState) => Property::ExpandState,
        Changed::Suggestions => return None,
    }))
}
