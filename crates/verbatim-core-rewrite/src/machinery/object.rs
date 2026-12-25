//! An object as it is presented: the one way Core reads a control, whether a
//! focus enters it or an event is about it. What was read of it becomes an
//! [`Object`], its kind chosen once, and [`correct`] then makes the reads its
//! kind's corrections need, as a property of NVDA's overlay classes reads
//! another object (`Dialog._get_description`, `NVDAObjects/behaviors.py` 184
//! to 189). So a control costs one request, and more only when its kind has a
//! correction that reads.
//!
//! A correction that reads nothing is a behaviour's override
//! ([`PRESENT`](crate::objects::behaviours::PRESENT)), applied as the object
//! is presented.

mod dialogs;

use verbatim_protocol::peer::batch::Redirect;
use verbatim_protocol::peer::step::{Found, Read};
use verbatim_protocol::peer::{
    Identity, MsaaNodeRef, NodeApi, NodeRef, NodeWindow, ProcessRun, Subject, Unanswered,
};

use super::as_of::AsOf;
use super::cx::Cx;
use super::event::EventObject;
use super::failure::{GaveUp, OrEmpty as _};
use super::focus::{Focus, Place};
use super::thing::Thing;
use super::what::On;
use crate::core::Core;
use crate::features::announcement::Presented;
use crate::features::{AncestryRead, ControlRead, FocusRead, ParentRead, Placed, own_program};
use crate::objects::behaviours::{self, Behaviours, ClassRead, Is, Judged, Rules};

/// A control as read, with its kind.
pub(crate) struct Object {
    pub(in crate::machinery) identity: Option<Identity>,
    pub(in crate::machinery) window: NodeWindow,
    pub(in crate::machinery) read: FocusRead,
    pub(in crate::machinery) placed: Placed,
    /// What its kind was chosen from.
    pub(in crate::machinery) class: ClassRead,
    /// Its kind: chosen from `class`, or kept by the focus ancestry since its
    /// commit.
    pub(in crate::machinery) behaviours: Behaviours,
}

/// A node as a step answered it, or its API alone, as the listener's
/// answers have it: what tells the API a control was read through.
pub(in crate::machinery) trait OfApi {
    fn api(&self) -> NodeApi;
}

impl OfApi for NodeRef {
    fn api(&self) -> NodeApi {
        NodeApi::of_held(self)
    }
}

impl OfApi for NodeApi {
    fn api(&self) -> NodeApi {
        *self
    }
}

impl Object {
    /// What was `found`, with its kind chosen as far as it does not depend on
    /// its parent ([`Object::under`]), and named as the module of
    /// Core's own program, whose process is `own`, names it.
    pub(in crate::machinery) fn of<S: AncestryRead, N: OfApi>(
        found: Found<S, N>,
        own: ProcessRun,
    ) -> Self {
        let api = found.node.api();
        let (read, placed, class) = found.read.split(found.identity.as_ref(), api);
        Self {
            read: own_program::named(read, &found.window, own),
            identity: found.identity,
            window: found.window,
            placed,
            behaviours: behaviours::of(&class, &Rules::loaded()),
            class,
        }
    }

    /// The same, its kind chosen again now that its parent is known, whose
    /// automation id is `parent`: `None` for one that has none or was not read.
    pub(in crate::machinery) fn under(self, parent: Option<&str>) -> Self {
        let class = self.class.under(parent);
        Self {
            behaviours: behaviours::of(&class, &Rules::loaded()),
            class,
            ..self
        }
    }

    /// Its automation id, as its children's kinds are chosen by it.
    pub(in crate::machinery) fn automation_id(&self) -> Option<&str> {
        self.read.automation_id().or_empty().map(String::as_str)
    }

    /// Its kind.
    pub(crate) const fn behaviours(&self) -> Behaviours {
        self.behaviours
    }

    /// What it is presented as.
    fn presented(&self) -> Presented {
        let behaviours = Judged::chosen(self.behaviours());
        Presented::of(&self.read, &self.placed, behaviours, &Rules::loaded())
    }
}

/// Core's own process, for [`Object::of`].
pub(in crate::machinery) const fn own(core: &Core) -> ProcessRun {
    core.own
}

/// Makes the reads that the corrections of each of `objects` need, each with
/// its node when a job holds it, and writes what they answer into it. A
/// correction whose reads fail leaves its object as it was read.
pub(in crate::machinery) async fn correct<'a>(
    cx: &mut Cx,
    objects: impl IntoIterator<Item = (&'a mut Object, Option<&'a NodeRef>)>,
) -> Result<(), GaveUp> {
    for (object, node) in objects {
        let own = object.read.description().or_empty();
        let blank = own.is_none_or(|own| own.trim().is_empty());
        if blank
            && object.behaviours().has(Is::Dialog)
            && let Some(text) = dialogs::text(cx, object, node).await?
        {
            object.read = object.read.described(text);
        }
    }
    Ok(())
}

/// What the control `on` names is presented as, with its behaviours, read
/// now: `None` for a focus whose node was not found. A focus-ancestry entry's
/// behaviours are those kept since its commit.
///
/// A dialog with no description of its own has its whole text walked for one,
/// for any event that reads it, though the event may say no description. NVDA
/// reads a description only when it is asked for (`Dialog._get_description`,
/// `NVDAObjects/behaviors.py` 189 to 194).
pub(crate) async fn presented(cx: &mut Cx, on: &On) -> Result<Option<(Presented, Judged)>, GaveUp> {
    let Some((mut object, node)) = uncorrected(cx, on).await? else {
        return Ok(None);
    };
    let kept = on
        .ancestry_entry()
        .and_then(|at| cx.read_for(behaviours_at, at));
    if let Some(kept) = kept {
        object.behaviours = kept;
    }
    correct(cx, [(&mut object, node.as_ref())]).await?;
    Ok(Some((
        object.presented(),
        Judged::chosen(object.behaviours()),
    )))
}

/// The behaviours the focus ancestry keeps of the entry `at` names, while its
/// commit is held.
pub(in crate::machinery) fn behaviours_at(
    core: &Core,
    at: &AsOf<Focus, Place>,
) -> Option<Behaviours> {
    core.focus.behaviours_at(at)
}

/// One read of the control `on` names, with its node when a job holds it, and
/// no correction made yet; `None` for a focus whose node was not found. An
/// ancestor no program's reader keeps has nothing to read, and what was kept
/// of it differs from nothing said, so the read fails.
pub(crate) async fn uncorrected(
    cx: &mut Cx,
    on: &On,
) -> Result<Option<(Object, Option<NodeRef>)>, GaveUp> {
    let own = cx.read(own);
    let found = match on {
        On::Focus(focus) => {
            let Some(node) = focus.node() else {
                return Ok(None);
            };
            let mut plan = node.plan();
            let read = plan.about(|subject| Read::<ControlRead>::of(subject).with_node());
            cx.ask_focus(plan).await?.get(read)?
        }
        On::Ancestor(at) => {
            let node = cx.read_for(|core, at| core.focus.ancestor_node(at), at.clone());
            let node = node.ok_or(Unanswered::NotThere)?;
            let read = Read::<ControlRead>::of(Subject::from(&node)).with_node();
            cx.ask(Thing::from(&node), read).await?
        }
        On::Element(EventObject::Element(element)) => {
            // The listener keeps the element, not a job.
            let (found, parent) = cx.read_event::<ControlRead, ParentRead>(element).await?;
            let parent = parent.as_ref().and_then(|it| it.automation_id().or_empty());
            let object = Object::of(found, own).under(parent.map(String::as_str));
            return Ok(Some((object, None)));
        }
        On::Element(EventObject::Msaa(object)) => {
            let named = Subject::<MsaaNodeRef>::event(object.ids(), Redirect::No);
            let read = Read::<ControlRead>::of(named).with_node();
            cx.ask(object, read).await?
        }
        // The reader keeps nothing of such an element, so nothing can read it.
        On::Element(EventObject::Followed(_)) => {
            return Err(Unanswered::NotThere.into());
        }
    };
    let node = found.node.clone();
    Ok(Some((Object::of(found, own), Some(node))))
}
