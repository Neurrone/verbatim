//! Making a run event's data.

use verbatim_protocol::peer::step::Read;
use verbatim_protocol::peer::{Identity, NodeApi, Unanswered};

use super::{
    Alert, Caret, DescriptionChange, ElementSelected, Entered, Hide, Made, MadeByCore, NameChange,
    On, Runnable, Selection, SelectionAdd, SelectionRemove, SelectionWithin, Show, StateChange,
    TextChange, ValueChange, WindowOpened,
};
use crate::core::Core;
use crate::features::announcement::{Presented, Reported, Shape};
use crate::features::{AncestryRead as _, ControlRead};
use crate::machinery::as_of::AsOf;
use crate::machinery::cx::Cx;
use crate::machinery::event::EventObject;
use crate::machinery::failure::GaveUp;
use crate::machinery::focus::{Focus, Place};
use crate::objects::behaviours::{self, Behaviours, Judged, Rules};

/// The behaviours the focus ancestry keeps of the entry `at` names, while its
/// commit is held, as a recorded read.
#[track_caller]
pub(crate) fn kept_behaviours(cx: &Cx, at: Option<AsOf<Focus, Place>>) -> Option<Judged> {
    let kept = cx.read_for(behaviours_at, at?);
    kept.map(Judged::chosen)
}

/// The behaviours the focus ancestry keeps of the entry `at` names.
fn behaviours_at(core: &Core, at: &AsOf<Focus, Place>) -> Option<Behaviours> {
    core.focus.behaviours_at(at)
}

/// What was said of `on`, as Core diffs a change against it, as a recorded
/// read.
#[track_caller]
pub(crate) fn reported<T>(cx: &Cx, on: &On, diff: impl FnOnce(Option<&Reported>) -> T) -> T {
    let reported = on
        .ancestry_entry()
        .and_then(|at| cx.read_for(reported_at, at));
    diff(reported.as_ref())
}

/// What was said of the ancestry entry `at` names.
fn reported_at(core: &Core, at: &AsOf<Focus, Place>) -> Option<Reported> {
    core.focus.reported(at)
}

/// What the ancestry entry `at` names is presented as, from what the ancestry
/// kept.
pub(crate) fn presented_at(core: &Core, at: &AsOf<Focus, Place>) -> Option<Presented> {
    core.focus.presented_at(at)
}

/// What the control `on` names is presented as, with its behaviours: from
/// one fresh read where a reader keeps it, else from what the focus ancestry
/// kept. A focus-ancestry entry's behaviours are those kept since its commit;
/// any other control's are chosen from the read.
pub(super) async fn presented(cx: &mut Cx, on: &On) -> Result<(Presented, Judged), GaveUp> {
    let fresh = fresh(cx, on).await?;
    let at = on.ancestry_entry();
    match (fresh, kept_behaviours(cx, at.clone())) {
        (Some(fresh), kept) => Ok(fresh.presented(kept, &Rules::loaded())),
        (None, Some(behaviours)) => {
            let kept = at.and_then(|at| cx.read_for(presented_at, at));
            let kept = kept.ok_or(Unanswered::NotThere)?;
            Ok((kept, behaviours))
        }
        (None, None) => Err(Unanswered::NotThere.into()),
    }
}

/// A fresh read of a control, with what its behaviours are chosen from: the
/// identity it was read with and the API of the node it was read through.
pub(crate) struct Fresh {
    read: ControlRead,
    identity: Option<Identity>,
    api: NodeApi,
}

impl Fresh {
    /// What it is presented as, with its behaviours: `kept` when its focus
    /// ancestry entry keeps them, else chosen from the read.
    pub(crate) fn presented(&self, kept: Option<Judged>, rules: &Rules<'_>) -> (Presented, Judged) {
        let (read, placed, class) = self.read.split(self.identity.as_ref(), self.api);
        let behaviours = kept.unwrap_or_else(|| Judged::chosen(behaviours::of(&class, rules)));
        (Presented::of(&read, &placed, behaviours, rules), behaviours)
    }
}

/// One fresh read of the control `on` names, `None` where no reader keeps
/// it.
pub(crate) async fn fresh(cx: &mut Cx, on: &On) -> Result<Option<Fresh>, GaveUp> {
    Ok(match on {
        On::Focus(focus) => match focus.node() {
            Some(node) => {
                let mut plan = node.plan();
                let read = plan.about(|subject| Read::<ControlRead>::of(subject).with_node());
                let found = cx.ask_focus(plan).await?.get(read)?;
                Some(Fresh {
                    api: NodeApi::of_held(&found.node),
                    read: found.read,
                    identity: found.identity,
                })
            }
            None => None,
        },
        On::Ancestor(_) => None,
        On::Element(EventObject::Element(element)) => {
            let heard = cx.read_event::<ControlRead>(element).await?;
            Some(Fresh {
                api: heard.node,
                read: heard.read,
                identity: heard.identity,
            })
        }
        // Neither reader keeps such an object, so nothing can read it.
        // TODO(port): MSAA objects, read through their program's reader.
        On::Element(EventObject::Followed(_) | EventObject::Msaa(_)) => {
            return Err(Unanswered::NotThere.into());
        }
    })
}

/// Makes a kind with values from one read and the diff.
fn with_values<'a, E: 'static>(
    cx: &'a mut Cx,
    on: &'a On,
    of: fn(Presented, Option<&Reported>) -> E,
) -> Made<'a, E> {
    Box::pin(async move {
        let (presented, behaviours) = presented(cx, on).await?;
        Ok((
            behaviours,
            reported(cx, on, |reported| of(presented, reported)),
        ))
    })
}

/// Makes a kind that carries nothing, with no read: a focus-ancestry entry's
/// behaviours are those kept since its commit, and any other control's are
/// unread, since nothing tells them.
fn bare<'a, E: 'static>(cx: &'a Cx, on: &'a On, made: fn(MadeByCore) -> E) -> Made<'a, E> {
    let behaviours = kept_behaviours(cx, on.ancestry_entry()).unwrap_or(Judged::UNREAD);
    Box::pin(async move { Ok((behaviours, made(MadeByCore(())))) })
}

impl Runnable for Entered {
    fn make<'a>(cx: &'a mut Cx, on: &'a On) -> Made<'a, Self> {
        Box::pin(async move {
            let (presented, behaviours) = presented(cx, on).await?;
            // A control outside the focus ancestry has no kept identity to
            // tell its API by.
            let shape = match on.ancestry_entry() {
                Some(at) => {
                    let shape = cx.read_for(|core, at| core.focus.shape_at(at), at);
                    shape.ok_or(Unanswered::NotThere)?
                }
                None => Shape::Unknown,
            };
            Ok((behaviours, Self::new(presented, shape)))
        })
    }
}
impl Runnable for StateChange {
    fn make<'a>(cx: &'a mut Cx, on: &'a On) -> Made<'a, Self> {
        with_values(cx, on, Self::of)
    }
}
impl Runnable for NameChange {
    fn make<'a>(cx: &'a mut Cx, on: &'a On) -> Made<'a, Self> {
        with_values(cx, on, Self::of)
    }
}
impl Runnable for ValueChange {
    fn make<'a>(cx: &'a mut Cx, on: &'a On) -> Made<'a, Self> {
        with_values(cx, on, Self::of)
    }
}
impl Runnable for DescriptionChange {
    fn make<'a>(cx: &'a mut Cx, on: &'a On) -> Made<'a, Self> {
        with_values(cx, on, Self::of)
    }
}
impl Runnable for Alert {
    fn make<'a>(cx: &'a mut Cx, on: &'a On) -> Made<'a, Self> {
        bare(cx, on, Self)
    }
}
impl Runnable for Selection {
    fn make<'a>(cx: &'a mut Cx, on: &'a On) -> Made<'a, Self> {
        bare(cx, on, Self)
    }
}
impl Runnable for SelectionAdd {
    fn make<'a>(cx: &'a mut Cx, on: &'a On) -> Made<'a, Self> {
        bare(cx, on, Self)
    }
}
impl Runnable for SelectionRemove {
    fn make<'a>(cx: &'a mut Cx, on: &'a On) -> Made<'a, Self> {
        bare(cx, on, Self)
    }
}
impl Runnable for SelectionWithin {
    fn make<'a>(cx: &'a mut Cx, on: &'a On) -> Made<'a, Self> {
        bare(cx, on, Self)
    }
}
impl Runnable for Show {
    fn make<'a>(cx: &'a mut Cx, on: &'a On) -> Made<'a, Self> {
        bare(cx, on, Self)
    }
}
impl Runnable for Hide {
    fn make<'a>(cx: &'a mut Cx, on: &'a On) -> Made<'a, Self> {
        bare(cx, on, Self)
    }
}
impl Runnable for Caret {
    fn make<'a>(cx: &'a mut Cx, on: &'a On) -> Made<'a, Self> {
        bare(cx, on, Self)
    }
}
impl Runnable for TextChange {
    fn make<'a>(cx: &'a mut Cx, on: &'a On) -> Made<'a, Self> {
        bare(cx, on, Self)
    }
}
impl Runnable for ElementSelected {
    fn make<'a>(cx: &'a mut Cx, on: &'a On) -> Made<'a, Self> {
        bare(cx, on, Self)
    }
}
impl Runnable for WindowOpened {
    fn make<'a>(cx: &'a mut Cx, on: &'a On) -> Made<'a, Self> {
        bare(cx, on, Self)
    }
}
