//! Making a run event's data.

use verbatim_protocol::peer::Unanswered;

use super::{
    Bare, ChangeOf, Changing, DescriptionChange, Entered, Made, NameChange, On, Runnable,
    StateChange, ValueChange,
};
use crate::control_behaviours::behaviours::Judged;
use crate::features::announcement::{Presented, Reported, Shape};
use crate::machinery::commands_and_events::event_names::{ChangedProperty, Named};
use crate::machinery::commands_and_events::events::{Ended, Start};
use crate::machinery::cx::Cx;
use crate::machinery::focus::still_current::AsOf;
use crate::machinery::focus::{Focus, Place};
use crate::machinery::jobs::failure::GaveUp;
use crate::machinery::object;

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
    cx.read_for(object::reported_at, on.ancestry_entry()?)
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
    Some((cx.read_for(object::presented_at, at?)?, behaviours))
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
                    let shape = cx.read_for(
                        |core, at| Some(core.focus().entry(at)?.control().shape()),
                        at,
                    );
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

/// A kind a job runs, held by an event a job queued until its turn: no other
/// kind can be queued.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub enum RunKind {
    /// [`Entered`].
    Entered,
    /// A change of this property.
    Change(ChangedProperty),
    /// One that carries nothing.
    Bare(Bare),
}

impl RunKind {
    /// NVDA's name for it.
    pub(in crate::machinery) const fn named(self) -> Named {
        match self {
            Self::Entered => Named::FocusEntered,
            Self::Change(of) => Named::Change(of),
            Self::Bare(kind) => kind.named(),
        }
    }

    /// Runs an event of it about `on`, as [`Cx::run_event`] does.
    pub(in crate::machinery) async fn run(self, cx: &mut Cx, on: &On) -> Result<(), Ended> {
        match self {
            Self::Entered => cx.run_event::<Entered>(on).await,
            Self::Change(of) => of.run(cx, on, Start::Top).await,
            Self::Bare(kind) => kind.run(cx, on).await,
        }
    }
}
