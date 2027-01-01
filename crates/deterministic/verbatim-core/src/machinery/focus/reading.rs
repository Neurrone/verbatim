//! The read of a focus and its ancestry, before it is committed.

use std::marker::PhantomData;

use verbatim_model::WindowHandle;
use verbatim_protocol::peer::StepFailed::{Failed, NotThere, Refused};
use verbatim_protocol::peer::batch::{Known, Subject};
use verbatim_protocol::peer::plan::{Completed, Handle, completion};
use verbatim_protocol::peer::step::{Ancestors, Found, Read as ReadStep, ReadMsaaNode, ReadNode};
use verbatim_protocol::peer::walk::{Steps, UpBy};
use verbatim_protocol::peer::walk_answers::{CrossingWalkEnd, HeardWalkEnd};
use verbatim_protocol::peer::{
    AppFailure, CoreRef, MsaaNodeRef, NoAnswer, NodeRef, NotRead, PlainWindow, Plan, Unanswered,
    property_set, props,
};

use super::Instance;
use super::commit::{Commit, NewFocus};
use super::finding::{NodeFound, ProgramFocus, by_focus, by_window};
use super::last_queued_focus::{Started, Swapped};
use super::proposal::Pump;
use super::record::{MOST_ANCESTORS, Walk};
use crate::features::{EnteredRead, FocusedRead};
use crate::machinery::commands_and_events::event::{Event, EventElement};
use crate::machinery::commands_and_events::event_data::with_type_told;
use crate::machinery::cx::Cx;
use crate::machinery::jobs::failure::GaveUp;
use crate::machinery::object::UnruledControl;
use crate::machinery::processes::question_subject::Thing;

property_set! {
    /// What an MSAA focus's window is asked when no verdict on it stands.
    pub(super) struct ProviderRead, ProviderReadFields { provider: props::UiaProvider }
}

/// A node to read as the focus.
pub(super) enum ToRead<'a> {
    /// The object of a foreground or a menu start.
    Started(&'a MsaaNodeRef, Started),
    /// The object of a focus, or with the focus.
    Focus(NodeRef),
    /// A focus in the place of this control: it has that one's name and
    /// shortcut to everything that reads it, and its ancestors begin with the content of
    /// that one's window. That one's own parent is not asked, since the answer is wrong
    /// (`NVDAObjects/IAccessible/msOffice.py` 38 to 48).
    InPlace(&'a MsaaNodeRef, &'a Swapped),
}

/// The read of the focus itself in the request of [`read`].
enum Asked {
    Started(Handle<ReadMsaaNode<FocusedRead>>, Started),
    Focus(Handle<ReadNode<FocusedRead>>),
}

/// How a failed walk of a focus's ancestors ends: short of a parent, as the last window it
/// reached or was to go on from, `window`, shows that there is one to lack. Core reads only
/// that a window is named, not which. An end at the desktop would take a focus inside the
/// same window for a change of window.
pub(super) const fn lacks_parent(window: WindowHandle) -> CrossingWalkEnd {
    CrossingWalkEnd::ParentFailed {
        why: NoAnswer::Failed(AppFailure::Unreadable),
        from: Some(window),
    }
}

/// Reads the node of `focus` and its ancestors, up to the ancestry held, as the commit of
/// it.
pub(super) async fn read(
    cx: &mut Cx,
    instance: Instance,
    focus: ToRead<'_>,
) -> Result<Commit, GaveUp> {
    let held = cx.read(|core| core.focus().held());
    let mut plan = Plan::new();
    let mut whole =
        |node: &NodeRef| Asked::Focus(plan.add(ReadStep::of(Subject::from(node)).with_node()));
    let (node, read, in_place) = match focus {
        ToRead::Focus(node) => {
            let read = whole(&node);
            (node, read, None)
        }
        ToRead::InPlace(node, swapped) => {
            let node = NodeRef::from(node.clone());
            let read = whole(&node);
            (node, read, Some(swapped))
        }
        ToRead::Started(node, by) => {
            let read = plan.add(ReadMsaaNode::of(Subject::from(node)));
            (node.clone().into(), Asked::Started(read, by), None)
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
        Asked::Started(read, by) => NewFocus::started(made(got.get(read)?)?, by, cx),
        Asked::Focus(read) => {
            let mut found = made(got.get(read)?)?;
            if let Some(of) = in_place {
                let name = of.read.name().map(Option::<&_>::cloned);
                let shortcut = of.read.shortcut().map(Option::<&_>::cloned);
                found.read = found.read.called(name, shortcut);
            }
            NewFocus::focus(found, cx)
        }
    };
    let (nodes, mut end) = match got.get(ancestry) {
        Ok(ancestry) => (ancestry.nodes, ancestry.end),
        Err(NotThere | Failed(_) | Refused(_)) => {
            (Vec::new(), lacks_parent(new.control().window().handle))
        }
    };
    let mut walked: Vec<_> = nodes.into_iter().map(|found| kept(found, cx)).collect();
    // A plain focus below another window is only a hung window's, read by
    // `with_focus::object_with_focus`.
    // TODO(port): go on so from a hung window met above any other focus.
    if matches!(node, NodeRef::Window(_)) {
        end = plain_above(cx, &held, &mut walked, end).await?;
    }
    let met = held.held.met(end)?;
    Ok(Commit {
        instance,
        focus: new,
        walked,
        met,
        end,
        held: held.held,
    })
}

/// The ancestor `found`, with the node its reader keeps of it.
fn kept(found: Found<EnteredRead>, cx: &Cx) -> (UnruledControl, Option<NodeRef>) {
    let node = found.node.clone();
    (UnruledControl::of(found, cx), Some(node))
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
/// which the worker finds by its handle: where the walk ends then. One whose own
/// thread answers is read plain too, where NVDA reads it through its API
/// (`docs/parity/focus-events.md`, "Reads of the focus NVDA makes itself").
async fn plain_above(
    cx: &mut Cx,
    held: &Walk,
    walked: &mut Vec<(UnruledControl, Option<NodeRef>)>,
    mut end: CrossingWalkEnd,
) -> Result<CrossingWalkEnd, GaveUp> {
    while let CrossingWalkEnd::PlainFrom(window) = end {
        let Some(left) = left_of(MOST_ANCESTORS, walked.len()) else {
            return Ok(CrossingWalkEnd::Most);
        };
        let subject = || Subject::<CoreRef<PlainWindow>>::plain(window);
        let mut plan = Plan::new();
        let read = plan.add(ReadStep::<EnteredRead>::of(subject()).with_node());
        let above = plan.add(Ancestors::<EnteredRead> {
            start: subject().into(),
            up: UpBy::Container,
            include_start: false,
            stop: held.stop(left),
            set: PhantomData,
        });
        let mut got = cx.ask(Thing::plain(), plan).await?;
        let found = got.get(read);
        let above = got.get(above);
        end = match (found, above) {
            (Ok(found), Ok(above)) => {
                walked.push(kept(found, cx));
                above.end
            }
            // A window gone since ends the chain, as a parent not read does.
            (Err(NotThere | Failed(_) | Refused(_)), _)
            | (_, Err(NotThere | Failed(_) | Refused(_))) => lacks_parent(window),
        };
    }
    Ok(end)
}

/// Reads the focus that `event` tells and its ancestors, up to the ancestry held, by the
/// listener, and by the program's outpost where the listener's walk stopped, then finds its
/// node there. `None` when another commit replaced that ancestry as `pump` ran the
/// committed focus's waiting changes. With it, the points its walk was to stop at, whose
/// nodes the program's outpost keeps until they are dropped.
pub(super) async fn heard(
    cx: &mut Cx,
    instance: Instance,
    event: &Event<EventElement>,
    pump: &mut Pump,
) -> Result<Option<(Commit, Vec<Known>)>, GaveUp> {
    let held = cx.read(|core| core.focus().held());
    // The read, its walk stopping at the ancestry held or at a window that
    // the listener does not read.
    let stop = held.stop(MOST_ANCESTORS);
    let heard = cx.read_focus_event::<FocusedRead, EnteredRead>(event.object(), stop);
    let mut heard = heard.await?;
    heard.element.read = with_type_told(heard.element.read, event.cached());
    if let Some(why) = heard.element.read.unmade() {
        return Err(why.into());
    }
    let window = heard.element.window.handle;
    let (nodes, ended) = match heard.ancestors {
        Ok(ancestry) => (ancestry.nodes, ancestry.end),
        Err(NotThere | Failed(_) | Refused(_)) => {
            (Vec::new(), HeardWalkEnd::Ended(lacks_parent(window)))
        }
    };
    let mut walked: Vec<_> = nodes
        .into_iter()
        .map(|found| (UnruledControl::of(found, cx), None))
        .collect();
    // The program's focus, with the walk on from a window that the
    // listener's stopped at (ADR 0003, "A UI Automation focus read").
    let (end, found) = match ended {
        HeardWalkEnd::Ended(end) => (end, None),
        HeardWalkEnd::StoppedAt { window, api } => match left_of(MOST_ANCESTORS, walked.len()) {
            Some(left) => {
                let asked = completion::<(), EnteredRead>(window, api, held.stop(left));
                let completed = cx.ask_prepared(Thing::from(event), asked).await;
                completed_walk(cx, &mut walked, window, completed)?
            }
            None => (CrossingWalkEnd::Most, None),
        },
    };
    let met = held.held.met(end)?;
    if !pump.run(cx, met).await {
        return Ok(None);
    }
    // The node: the program's focus, when it is the element read, or else
    // the event's own window's element, when it is: by now the
    // program's focus may have moved on for a moment, as Notepad's does
    // while its window comes to the front.
    // TODO(port): find an element inside a larger window by its path (ADR
    // 0001, "The outpost's own element"); until then its focus has no node
    // when its program reports another element as focused.
    let own_identity = heard.element.identity.as_ref();
    let mut node = match found {
        Some(found) => NodeFound::of(own_identity, found)?,
        None => by_focus(cx, Thing::from(event), own_identity).await?,
    };
    // With no identity, no element could be shown to be the event's.
    if matches!(node, NodeFound::Unfound)
        && let Some(own_identity) = own_identity
    {
        let above = walked.first().map(|(control, _)| control.window().handle);
        let above = above.or_else(|| {
            cx.with(false, |shared| {
                let entry = shared.core.focus().entry_met(&held.held, met)?;
                Some(entry.control().window().handle)
            })
        });
        let about = Thing::from(event);
        node = by_window(cx, about, own_identity, window, above).await?;
    }
    // TODO(port): the application switch and its hooks (ADR 0003,
    // "Extensions").
    let commit = Commit {
        instance,
        focus: NewFocus::sought_apart(UnruledControl::of(heard.element, cx), node),
        walked,
        met,
        end,
        held: held.held,
    };
    Ok(Some((commit, held.before)))
}

/// The end of a walk that the listener stopped at `window`, once the program's outpost
/// answered `completed`, whose ancestors join `walked`; with it the program's focus, or
/// why it has none, `None` where the request read nothing of it.
///
/// Where the walk on from the window failed, the listener's part stands, which goes no
/// higher and meets nothing.
fn completed_walk(
    cx: &mut Cx,
    walked: &mut Vec<(UnruledControl, Option<NodeRef>)>,
    window: WindowHandle,
    completed: Result<Completed<(), EnteredRead>, Unanswered>,
) -> Result<(CrossingWalkEnd, Option<ProgramFocus>), GaveUp> {
    let lacks_parent = lacks_parent(window);
    Ok(match completed {
        Ok(completed) => {
            let end = match completed.ancestors {
                Ok(ancestry) => {
                    walked.extend(ancestry.nodes.into_iter().map(|found| kept(found, cx)));
                    ancestry.end
                }
                Err(NotThere | Failed(_) | Refused(_)) => lacks_parent,
            };
            let focus = completed
                .focus
                .map(|found| (found.identity, found.node, found.read));
            (end, Some(focus.map_err(NotRead::Step)))
        }
        Err(why @ Unanswered::Left) => return Err(why.into()),
        Err(why @ Unanswered::NotResponding) => (lacks_parent, Some(Err(NotRead::Unanswered(why)))),
        Err(Unanswered::NotThere | Unanswered::ReaderEnded | Unanswered::Malformed) => {
            (lacks_parent, None)
        }
    })
}

/// How many of `most` ancestors are left to take after `taken`; `None` when
/// none is.
fn left_of(most: Steps, taken: usize) -> Option<Steps> {
    let left = most.get().checked_sub(taken)?;
    Steps::new(u8::try_from(left).ok()?)
}
