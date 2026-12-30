//! The read of a focus and its ancestry, before it is committed.

use std::marker::PhantomData;

use verbatim_protocol::peer::batch::Subject;
use verbatim_protocol::peer::plan::Handle;
use verbatim_protocol::peer::step::{
    Ancestors, CrossingWalkAnswer, Found, Read as ReadStep, ReadMsaaNode, ReadNode,
};
use verbatim_protocol::peer::walk::UpBy;
use verbatim_protocol::peer::walk_answers::CrossingWalkEnd;
use verbatim_protocol::peer::{
    CoreRef, Failure, MsaaNodeRef, NodeRef, PlainWindow, Plan, StepFailed, property_set, props,
};

use super::record::{Kept, MOST_ANCESTORS, Walk};
use super::{
    Commit, Instance, NewFocus, NodeFound, Ran, commit_and_run, corrected, left_of, pumped_watch,
};
use crate::features::{EnteredRead, FocusedRead};
use crate::machinery::cx::Cx;
use crate::machinery::failure::GaveUp;
use crate::machinery::object::Control;
use crate::machinery::queue::last_focus::{Started, Swapped};
use crate::machinery::reducer::Decision;
use crate::machinery::thing::Thing;

property_set! {
    /// What an MSAA focus's window is asked when no verdict on it stands.
    pub(super) struct ProviderRead, ProviderReadFields { provider: props::UiaProvider }
}

/// The ancestry a walk that read none commits, by its failure, one arm each: the
/// focus's own parent read with no window to go on from, as NVDA's chain goes
/// on to the desktop, commits no ancestors; a due passed ends the job with
/// nothing committed, `None`; anything else is a broken rule, which ends it
/// logged.
pub(super) fn read_no_ancestry<S, N>(
    failed: StepFailed,
) -> Result<Option<CrossingWalkAnswer<S, N>>, GaveUp> {
    match failed {
        StepFailed::NotThere | StepFailed::Failed(Failure::Call(_)) => {
            Ok(Some(CrossingWalkAnswer {
                nodes: Vec::new(),
                end: CrossingWalkEnd::Exhausted,
                probes: Vec::new(),
            }))
        }
        StepFailed::Failed(Failure::PastDue) => Ok(None),
        StepFailed::Failed(Failure::Defect | Failure::NoUnit) | StepFailed::Refused(_) => {
            Err(failed.into())
        }
    }
}

/// A node to commit as the focus, and so whether its commit runs ADR 0003's narrow
/// ordering rule, the committed focus's watch pumped when the walk met it.
#[derive(Debug)]
pub(super) enum ToCommit {
    /// The object of a foreground or a menu start, which keeps the rule.
    Started(MsaaNodeRef, Started),
    /// The object of a focus, or with the focus, which keeps it too.
    Focus(NodeRef),
    /// A focus in the place of this control: it has that one's name and
    /// shortcut to everything that reads it, and its ancestors begin with the content of
    /// that one's window. That one's own parent is not asked, since the answer is wrong
    /// (`NVDAObjects/IAccessible/msOffice.py` 38 to 48).
    InPlace(MsaaNodeRef, Swapped),
    /// That of [`Cx::focus_now`], NVDA's `executeEvent`, which skips the rule.
    Now(NodeRef),
}

impl ToCommit {
    /// Its node.
    fn node(&self) -> NodeRef {
        match self {
            Self::Started(node, _) | Self::InPlace(node, _) => node.clone().into(),
            Self::Focus(node) | Self::Now(node) => node.clone(),
        }
    }

    /// The control that it is in the place of, if it is in one's.
    const fn in_place(&self) -> Option<&Swapped> {
        match self {
            Self::InPlace(_, swapped) => Some(swapped),
            Self::Started(..) | Self::Focus(_) | Self::Now(_) => None,
        }
    }

    /// Whether its commit runs the ordering rule.
    const fn is_narrow(&self) -> bool {
        match self {
            Self::Started(..) | Self::Focus(_) | Self::InPlace(..) => true,
            Self::Now(_) => false,
        }
    }
}

/// The read of the focus itself in the request of [`read_and_commit`].
enum Asked {
    Started(MsaaNodeRef, Handle<ReadMsaaNode<FocusedRead>>, Started),
    Focus(Handle<ReadNode<FocusedRead>>),
}

/// Reads the node of `focus` and its ancestors up to the ancestry held, and
/// commits it, as
/// NVDA's `doPreGainFocus` reads the focus's ancestors as the event runs
/// (`eventHandler.py` 386, `api.py` 80 to 150): read again when another
/// commit replaced that ancestry during the read or the watch's pump. One that
/// reads the same as the committed focus queued as `may_repeat` ends here,
/// neither committed nor said ([`Focus::repeated`](super::Focus::repeated)).
pub(super) async fn read_and_commit(
    cx: &mut Cx,
    (instance, focus): (Instance, ToCommit),
    may_repeat: Option<Instance>,
) -> Result<(), GaveUp> {
    // Whether this commit tried ran the committed focus's waiting watch
    // items: once per commit tried, as in `gain_element`.
    let mut pumped = false;
    let (node, in_place) = (focus.node(), focus.in_place());
    loop {
        let held = cx.read(|core| core.focus.held());
        let mut plan = Plan::new();
        let read = match &focus {
            ToCommit::Started(node, by) => {
                let read = plan.add(ReadMsaaNode::of(Subject::from(node)));
                Asked::Started(node.clone(), read, *by)
            }
            ToCommit::Focus(_) | ToCommit::InPlace(..) | ToCommit::Now(_) => {
                Asked::Focus(plan.add(ReadStep::of(Subject::from(&node)).with_node()))
            }
        };
        let ancestry = plan.add(Ancestors::<EnteredRead> {
            start: in_place.map_or_else(
                || Subject::from(&node),
                |of| Subject::<MsaaNodeRef>::window(of.window).into(),
            ),
            up: UpBy::Container,
            include_start: in_place.is_some(),
            stop: held.stop(MOST_ANCESTORS),
            set: PhantomData,
        });
        let mut got = cx.ask(&node, plan).await?;
        let new = match read {
            Asked::Started(node, read, by) => {
                NewFocus::started((node, made(got.get(read)?)?), by, cx)
            }
            Asked::Focus(read) => {
                let mut found = made(got.get(read)?)?;
                if let Some(of) = in_place {
                    let name = of.read.name().map(Option::<&_>::cloned);
                    let shortcut = of.read.shortcut().map(Option::<&_>::cloned);
                    found.read = found.read.called(name, shortcut);
                }
                NewFocus::focus(Control::of(found, cx), NodeFound::Node(node.clone()))
            }
        };
        if let Some(last) = may_repeat
            && cx.with(true, |shared| {
                shared.core.focus.repeated(last, (instance, new.control()))
            })
        {
            cx.note(Decision::Repeat);
            return Ok(());
        }
        let ancestry = match got.get(ancestry) {
            Ok(ancestry) => ancestry,
            Err(failed) => match read_no_ancestry(failed)? {
                Some(ancestry) => ancestry,
                None => return Ok(()),
            },
        };
        let mut end = ancestry.end;
        let walked = ancestry.nodes.into_iter().map(|found| {
            let node = Kept::Node(found.node.clone());
            (Control::of(found, cx), node)
        });
        let mut walked: Vec<_> = walked.collect();
        // A plain focus below another window is only a hung window's, read by
        // `with_focus::object_with_focus`.
        // TODO(port): go on so from a hung window met above any other focus.
        if matches!(node, NodeRef::Window(_)) {
            end = match plain_above(cx, &held, &mut walked, end).await? {
                Some(end) => end,
                None => return Ok(()),
            };
        }
        let met = held.held.met(end)?;
        if focus.is_narrow()
            && !pumped
            && met == Some(0)
            && let Some(mark) = cx.read(pumped_watch)
        {
            pumped = true;
            cx.run_watch_pending(mark.pump()).await;
            if !cx.still(&mark) {
                continue;
            }
        }
        let commit = Commit {
            instance,
            focus: new,
            walked,
            met,
            end,
            held: held.held,
        };
        let commit = corrected(cx, commit);
        if commit_and_run(cx, commit).await == Ran::Stale {
            // Another focus was committed: its watch is not the one pumped.
            pumped = false;
            continue;
        }
        return Ok(());
    }
}

/// `found`, if NVDA would have made an object of what was read.
fn made<N>(found: Found<FocusedRead, N>) -> Result<Found<FocusedRead, N>, GaveUp> {
    match found.read.unmade() {
        Some(why) => Err(why.into()),
        None => Ok(found),
    }
}

/// Goes on with a plain window's walk, which ended at `end`, adding the
/// windows above to `walked`, each read as NVDA's plain `Window` by the
/// listener's plain worker, as `Window._get_parent` makes each hung one
/// (`NVDAObjects/window/__init__.py` 287 to 293), up to a plain window held,
/// which the worker finds by its handle: where the walk ends then, or
/// `None` when the job's due has passed. One whose own thread answers is read
/// plain too, where NVDA reads it through its API (`docs/parity/focus-events.md`,
/// "Reads of the focus NVDA makes itself").
async fn plain_above(
    cx: &mut Cx,
    held: &Walk,
    walked: &mut Vec<(Control, Kept)>,
    mut end: CrossingWalkEnd,
) -> Result<Option<CrossingWalkEnd>, GaveUp> {
    while let CrossingWalkEnd::PlainFrom(window) = end {
        let Some(left) = left_of(MOST_ANCESTORS, walked.len()) else {
            return Ok(Some(CrossingWalkEnd::Most));
        };
        let window = || Subject::<CoreRef<PlainWindow>>::plain(window);
        let mut plan = Plan::new();
        let read = plan.add(ReadStep::<EnteredRead>::of(window()).with_node());
        let above = plan.add(Ancestors::<EnteredRead> {
            start: window().into(),
            up: UpBy::Container,
            include_start: false,
            stop: held.stop(left),
            set: PhantomData,
        });
        let mut got = cx.ask(Thing::plain(), plan).await?;
        let both = match got.get(read) {
            Ok(found) => got.get(above).map(|above| (found, above.end)),
            Err(failed) => Err(failed),
        };
        end = match both {
            Ok((found, above)) => {
                let node = Kept::Node(found.node.clone());
                walked.push((Control::of(found, cx), node));
                above
            }
            // A window gone since ends the chain, as a parent not read does.
            Err(failed) => match read_no_ancestry::<EnteredRead, NodeRef>(failed)? {
                Some(none) => none.end,
                None => return Ok(None),
            },
        };
    }
    Ok(Some(end))
}
