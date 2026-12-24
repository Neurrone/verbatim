//! Making a run event's data.

use verbatim_protocol::peer::step::Read;
use verbatim_protocol::peer::{Identity, NodeApi, Subject, Unanswered};

use super::{
    Alert, Caret, Carried, DescriptionChange, ElementSelected, Entered, Hide, Made, MadeByCore,
    NameChange, On, Runnable, Selection, SelectionAdd, SelectionRemove, SelectionWithin, Show,
    StateChange, TextChange, ValueChange, WindowOpened,
};
use crate::core::Core;
use crate::features::announcement::{Presented, Reported, Shape};
use crate::features::{AncestryRead as _, ControlRead};
use crate::machinery::as_of::AsOf;
use crate::machinery::cx::Cx;
use crate::machinery::event::EventObject;
use crate::machinery::events::Ended;
use crate::machinery::failure::GaveUp;
use crate::machinery::focus::{Focus, Place};
use crate::machinery::named::Named;
use crate::machinery::thing::Thing;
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
/// one fresh read, or from what the focus ancestry kept for a focus whose node
/// was not found. A focus-ancestry entry's behaviours are those kept since its
/// commit; any other control's are chosen from the read.
pub(super) async fn presented(cx: &mut Cx, on: &On) -> Result<(Presented, Judged), GaveUp> {
    let fresh = fresh(cx, on).await?;
    let at = on.ancestry_entry();
    match fresh {
        Some(fresh) => Ok(fresh.presented(kept_behaviours(cx, at), &Rules::loaded())),
        None => kept(cx, at),
    }
}

/// What the ancestry entry `at` names is presented as, with its behaviours,
/// from what the focus ancestry kept.
#[track_caller]
fn kept(cx: &Cx, at: Option<AsOf<Focus, Place>>) -> Result<(Presented, Judged), GaveUp> {
    let behaviours = kept_behaviours(cx, at.clone()).ok_or(Unanswered::NotThere)?;
    let presented = at.and_then(|at| cx.read_for(presented_at, at));
    Ok((presented.ok_or(Unanswered::NotThere)?, behaviours))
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

/// One fresh read of the control `on` names, `None` for a focus whose node
/// was not found. An ancestor no program's reader keeps has nothing to read,
/// and what was kept of it differs from nothing said, so the read fails.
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
        On::Ancestor(at) => {
            let node = cx.read_for(|core, at| core.focus.ancestor_node(at), at.clone());
            let node = node.ok_or(Unanswered::NotThere)?;
            let read = Read::<ControlRead>::of(Subject::from(&node)).with_node();
            let found = cx.ask(Thing::from(&node), read).await?;
            Some(Fresh {
                api: NodeApi::of_held(&found.node),
                read: found.read,
                identity: found.identity,
            })
        }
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
    const RUNS: RunKind = RunKind::Entered;

    fn make<'a>(cx: &'a mut Cx, on: &'a On) -> Made<'a, Self> {
        Box::pin(async move {
            // An ancestor was read as the focus entered it.
            let (presented, behaviours) = match on {
                On::Ancestor(at) => kept(cx, Some(at.clone()))?,
                On::Focus(_) | On::Element(_) => presented(cx, on).await?,
            };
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

/// Makes each kind of a change with values [`Runnable`].
macro_rules! with_values {
    ($($kind:ident),*) => {$(
        impl Runnable for $kind {
            const RUNS: RunKind = RunKind::$kind;

            fn make<'a>(cx: &'a mut Cx, on: &'a On) -> Made<'a, Self> {
                with_values(cx, on, Self::of)
            }
        }
    )*};
}

/// Makes each kind that carries nothing [`Runnable`].
macro_rules! bare {
    ($($kind:ident),*) => {$(
        impl Runnable for $kind {
            const RUNS: RunKind = RunKind::$kind;

            fn make<'a>(cx: &'a mut Cx, on: &'a On) -> Made<'a, Self> {
                bare(cx, on, Self)
            }
        }
    )*};
}

/// Declares [`RunKind`], one variant for each kind that is [`Runnable`].
macro_rules! run_kinds {
    ($($kind:ident),*) => {
        /// A kind a job runs, held by an event a job queued until its turn: no
        /// other kind can be queued.
        #[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
        pub enum RunKind {
            $(
                #[doc = concat!("[`", stringify!($kind), "`].")]
                $kind,
            )*
        }

        impl RunKind {
            /// NVDA's name for it.
            pub(in crate::machinery) const fn named(self) -> Named {
                match self {
                    $(Self::$kind => <$kind as Carried>::KIND,)*
                }
            }

            /// Runs an event of it about `on`, as [`Cx::run_event`] does.
            pub(in crate::machinery) async fn run(
                self,
                cx: &mut Cx,
                on: &On,
            ) -> Result<(), Ended> {
                match self {
                    $(Self::$kind => cx.run_event::<$kind>(on).await,)*
                }
            }
        }
    };
}

with_values!(StateChange, NameChange, ValueChange, DescriptionChange);
bare!(
    Alert,
    Selection,
    SelectionAdd,
    SelectionRemove,
    SelectionWithin,
    Show,
    Hide,
    Caret,
    TextChange,
    ElementSelected,
    WindowOpened
);
run_kinds!(
    Entered,
    StateChange,
    NameChange,
    ValueChange,
    DescriptionChange,
    Alert,
    Selection,
    SelectionAdd,
    SelectionRemove,
    SelectionWithin,
    Show,
    Hide,
    Caret,
    TextChange,
    ElementSelected,
    WindowOpened
);
