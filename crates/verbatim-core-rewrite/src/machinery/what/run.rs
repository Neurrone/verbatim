//! Making a run event's data.

use verbatim_protocol::peer::Unanswered;

use super::{
    Alert, Caret, Carried, ChangeOf, Changing, DescriptionChange, ElementSelected, Entered, Hide,
    Made, MadeByCore, NameChange, On, Runnable, Selection, SelectionAdd, SelectionRemove,
    SelectionWithin, Show, StateChange, TextChange, ValueChange, WindowOpened,
};
use crate::core::Core;
use crate::features::announcement::{Presented, Reported, Shape};
use crate::machinery::as_of::AsOf;
use crate::machinery::cx::Cx;
use crate::machinery::events::{Ended, Start};
use crate::machinery::failure::GaveUp;
use crate::machinery::focus::{Focus, Place};
use crate::machinery::named::{ChangedProperty, Named};
use crate::machinery::object;
use crate::objects::behaviours::Judged;

/// The behaviours the focus ancestry keeps of the entry `at` names, while its
/// commit is held, as a recorded read.
#[track_caller]
pub(crate) fn kept_behaviours(cx: &Cx, at: Option<AsOf<Focus, Place>>) -> Option<Judged> {
    let kept = cx.read_for(object::behaviours_at, at?);
    kept.map(Judged::chosen)
}

/// What was said of `on`, as Core judges a change by it, as a recorded read.
#[track_caller]
pub(crate) fn reported(cx: &Cx, on: &On) -> Option<Reported> {
    cx.read_for(reported_at, on.ancestry_entry()?)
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

/// What the control `on` names is presented as, with its behaviours, read
/// now, or from what the focus ancestry kept for a focus whose node was not
/// found.
pub(super) async fn presented(cx: &mut Cx, on: &On) -> Result<(Presented, Judged), GaveUp> {
    match object::presented(cx, on).await? {
        Some(presented) => Ok(presented),
        None => Ok(kept(cx, on.ancestry_entry()).ok_or(Unanswered::NotThere)?),
    }
}

/// What the ancestry entry `at` names is presented as, with its behaviours,
/// from what the focus ancestry kept, while its commit is held.
#[track_caller]
pub(super) fn kept(cx: &Cx, at: Option<AsOf<Focus, Place>>) -> Option<(Presented, Judged)> {
    let behaviours = kept_behaviours(cx, at.clone())?;
    Some((cx.read_for(presented_at, at?)?, behaviours))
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
                On::Ancestor(at) => kept(cx, Some(at.clone())).ok_or(Unanswered::NotThere)?,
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

impl<P: Changing> Runnable for ChangeOf<P> {
    const RUNS: RunKind = RunKind::Change(P::CHANGED);

    fn make<'a>(cx: &'a mut Cx, on: &'a On) -> Made<'a, Self> {
        Box::pin(async move {
            let (presented, behaviours) = match object::presented_after(cx, on, P::CHANGED).await? {
                Some(presented) => presented,
                None => kept(cx, on.ancestry_entry()).ok_or(Unanswered::NotThere)?,
            };
            Ok((behaviours, Self::new(presented, reported(cx, on))))
        })
    }
}

impl ChangedProperty {
    /// Runs the event of its change about `on`, from `start`.
    pub(in crate::machinery) async fn run(
        self,
        cx: &mut Cx,
        on: &On,
        start: Start,
    ) -> Result<(), Ended> {
        match self {
            Self::States => start.run::<StateChange>(cx, on).await,
            Self::Name => start.run::<NameChange>(cx, on).await,
            Self::Value => start.run::<ValueChange>(cx, on).await,
            Self::Description => start.run::<DescriptionChange>(cx, on).await,
        }
    }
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
            /// A change of this property.
            Change(ChangedProperty),
            $(
                #[doc = concat!("[`", stringify!($kind), "`].")]
                $kind,
            )*
        }

        impl RunKind {
            /// NVDA's name for it.
            pub(in crate::machinery) const fn named(self) -> Named {
                match self {
                    Self::Change(of) => Named::Change(of),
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
                    Self::Change(of) => of.run(cx, on, Start::Top).await,
                    $(Self::$kind => cx.run_event::<$kind>(on).await,)*
                }
            }
        }
    };
}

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
