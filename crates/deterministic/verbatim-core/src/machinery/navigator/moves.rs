// A part of NonVisual Desktop Access (NVDA)
// Copyright (C) 2006-2026 NV Access Limited, Peter Vágner, Aleksey Sadovoy, Patrick Zajda, Babbage B.V.,
// Davy Kager, Leonard de Ruijter, Cyrille Bougot
// This file may be used under the terms of the GNU General Public License, version 2 or later, as modified by the NVDA license.
// For full terms and any additional permissions, see the NVDA license file: https://github.com/nvaccess/nvda/blob/master/copying.txt

//! The moves of the navigator along NVDA's relations, `parent`, `next`, `previous` and
//! `firstChild`: one request a move, which reads what is then said too.
//!
//! [`sought`] is which control a move comes to, each on the way judged by the rules. A
//! parent that the focus's own walk entered is one and the same entry with the
//! ancestor's, so that a change of it is told against what the move said; any other
//! control gets an entry of its own, as NVDA makes another object.

use std::marker::PhantomData;

use verbatim_protocol::peer::batch::Subject;
use verbatim_protocol::peer::step::{PathAnswer, PathFrom};
use verbatim_protocol::peer::walk::{RawPath, Relation, StepMove};
use verbatim_protocol::peer::{Identity, NodeRef, StepFailed, Unanswered};

use super::Tracked;
use crate::core::Core;
use crate::features::{ControlRead, ParentRead};
use crate::machinery::control::ControlRef;
use crate::machinery::cx::Cx;
use crate::machinery::focus::rule_rounds::{RuledControl, ToRule, ruled};
use crate::machinery::jobs::failure::{GaveUp, OrEmpty as _};
use crate::machinery::object::{Seen, UnruledControl, corrected};
use crate::machinery::tracked_controls::{ControlNumber, HeldRead};

/// A control come to, which no record holds as this yet.
struct Met {
    control: RuledControl,
    node: NodeRef,
    /// The entry that the focus's ancestry has of it, where it is that very object.
    entry: Option<ControlNumber>,
}

/// Moves the navigator from the control `number`, which it is on, by `step`: the number of
/// where it is then, with what was read there. `None` at an edge, where it stays: nothing
/// is there, or the program did not say, which NVDA's getters take for none
/// (`NVDAObjects/UIA/__init__.py` 2136 to 2210,
/// `NVDAObjects/IAccessible/__init__.py` 1229 to 1369).
///
/// # Errors
///
/// Why there is nothing to say: the user left the program, which had stopped answering,
/// or a defect.
pub(crate) async fn moved(
    cx: &mut Cx,
    number: ControlNumber,
    step: StepMove,
) -> Result<Option<(ControlNumber, Seen)>, GaveUp> {
    let from = cx.with(false, |shared| shared.core.object_of(number));
    let from = from.ok_or(Unanswered::NotThere)?;
    let Some(met) = sought(cx, (Some(number), &from), step).await? else {
        return Ok(None);
    };
    let Met {
        control,
        node,
        entry,
    } = met;
    let (control, seen) = corrected(cx, control, &node).await?;
    let number = cx.with(true, |shared| {
        let entered = |all: &mut Tracked| all.navigate((entry, control), node);
        shared.core.holders.change(entered)
    });
    Ok(Some((number, seen)))
}

/// The control that a move by `step` from `from` comes to: NVDA's full tree, which is one
/// step.
// TODO(port): simple review (`NVDAObjects/__init__.py` 982 to 1018), which goes on from
// each control met that is there for layout alone: here, and nowhere else, by more
// calls of `stepped` from it, its `entry` with it.
async fn sought(
    cx: &mut Cx,
    from: (Option<ControlNumber>, &ControlRef),
    step: StepMove,
) -> Result<Option<Met>, GaveUp> {
    stepped(cx, from, step).await
}

/// The control one `step` from `from`, whose entry, if it has one, is `entry`, judged by
/// the rules. Its kind may depend on its parent's automation id, which an element alone
/// has, and is read of an element's in the same request.
async fn stepped(
    cx: &mut Cx,
    (entry, from): (Option<ControlNumber>, &ControlRef),
    step: StepMove,
) -> Result<Option<Met>, GaveUp> {
    let mut plan = from.plan();
    let to = plan.about(|start| path::<ControlRead>(start, step));
    let parent = match from.node() {
        NodeRef::Uia(_) => {
            let start = plan.earlier(&to)?.into();
            Some(plan.add(path::<ParentRead>(start, StepMove::Parent)))
        }
        NodeRef::Msaa(_) | NodeRef::Window(_) => None,
    };
    let mut got = match cx.ask_node(plan).await {
        Ok(got) => got,
        Err(why @ (Unanswered::Left | Unanswered::Malformed)) => return Err(why.into()),
        Err(Unanswered::NotThere | Unanswered::NotResponding | Unanswered::ReaderEnded) => {
            return Ok(None);
        }
    };
    let found = match got.get(to) {
        Ok(PathAnswer::Node(found)) => found,
        Ok(PathAnswer::Missed { .. })
        | Err(StepFailed::NotThere | StepFailed::Failed(_) | StepFailed::Refused(_)) => {
            return Ok(None);
        }
        // The listener's answer, which no program's outpost gives.
        Ok(PathAnswer::Msaa { .. }) => return Err(Unanswered::Malformed.into()),
    };
    let parent = parent.and_then(|parent| match got.get(parent) {
        Ok(PathAnswer::Node(parent)) => parent.read.automation_id().or_empty().cloned(),
        Ok(PathAnswer::Missed { .. } | PathAnswer::Msaa { .. })
        | Err(StepFailed::NotThere | StepFailed::Failed(_) | StepFailed::Refused(_)) => None,
    });
    let node = found.node.clone();
    let own = cx.with(false, |shared| shared.core.own);
    let control = UnruledControl::of(found, cx).under(parent.as_deref(), own);
    let below = entry.filter(|_| step == StepMove::Parent);
    let (entry, read) = cx.with(false, |shared| {
        let parent =
            below.and_then(|below| (shared.core).parent_walked(below, control.identity.as_ref()));
        match parent.and_then(|it| Some((it, shared.core.holders.read(it)?.control()))) {
            Some((entry, kept)) => (Some(entry), kept.read_as(control.into_parts().0)),
            None => (None, ToRule::New(control)),
        }
    });
    let control = ruled(cx, read, Some(node.clone())).await?;
    Ok(Some(Met {
        control,
        node,
        entry,
    }))
}

/// The path of one `step` from `start`, whose end is read for `S`.
fn path<S: verbatim_protocol::peer::PropertySet>(
    start: Subject<NodeRef>,
    step: StepMove,
) -> PathFrom<S> {
    PathFrom {
        start,
        path: RawPath::of([Relation::Move(step)]),
        set: PhantomData,
    }
}

impl Tracked {
    /// The navigator goes to `control`, whose node is `node`, and which is the entry
    /// `entry` of the focus's ancestry where that is given: the number of its entry. An
    /// entry of the ancestry gets the node where it has none, as of an element that the
    /// listener read, which keeps nothing for Core; all else of it stays, by which a later
    /// focus is told from it.
    fn navigate(
        &mut self,
        (entry, control): (Option<ControlNumber>, RuledControl),
        node: NodeRef,
    ) -> ControlNumber {
        let shared = entry.and_then(|entry| self.focus.held(entry));
        let object = match shared {
            Some(shared) => {
                if self.controls.read(&shared).node().is_none() {
                    self.controls.kept_as(&shared, Some(node));
                }
                shared
            }
            None => self.controls.enter(control, Some(node)),
        };
        let number = object.number();
        self.navigator.set(object);
        number
    }
}

impl Core {
    /// The ancestor of the focus that is the very object NVDA has as the `parent` of the
    /// control `below`, one of the same ancestry: `None` where another walk than the one
    /// that entered `below` entered it, or it is not what its program, asked now, says
    /// the parent is, `identity`, as a group box is not.
    fn parent_walked(
        &self,
        below: ControlNumber,
        identity: Option<&Identity>,
    ) -> Option<ControlNumber> {
        let number = HeldRead::number(self.focus().walked_above(below)?);
        let walked = self.holders.read(number)?.control().identity.as_ref();
        Identity::same(walked, identity).then_some(number)
    }
}
