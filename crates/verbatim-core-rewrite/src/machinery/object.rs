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

pub(in crate::machinery) use dialogs::{Described, Undescribed, described};

use verbatim_model::{Role, StateSet};
use verbatim_protocol::peer::batch::Redirect;
use verbatim_protocol::peer::step::{Found, Read};
use verbatim_protocol::peer::{
    AppFailure, Failure, Identity, MsaaNodeRef, NodeApi, NodeRef, NodeWindow, ProcessRun,
    PropertySet, StepFailed, Subject, Unanswered,
};

use super::as_of::AsOf;
use super::cx::Cx;
use super::event::EventObject;
use super::failure::{GaveUp, OrEmpty as _};
use super::focus::{Focus, FocusNode, Place};
use super::thing::Thing;
use super::what::On;
use crate::core::Core;
use crate::features::announcement::Presented;
use crate::features::{
    AncestryRead, ControlRead, DescriptionRead, FocusRead, NameRead, ParentRead, Placed,
    StatesRead, ValueRead, own_program,
};
use crate::objects::behaviours::{self, Behaviours, ClassRead, Judged, Rules};
use crate::objects::uia;

/// A control as read, with its kind.
pub(crate) struct Object {
    pub(in crate::machinery) identity: Option<Identity>,
    pub(in crate::machinery) window: NodeWindow,
    pub(in crate::machinery) read: FocusRead,
    pub(in crate::machinery) placed: Placed,
    /// Whether it is a table's cell.
    pub(in crate::machinery) cell: bool,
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
            cell: found.read.is_cell(),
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

/// Makes the reads that the corrections of `object` need, whose node is `node`
/// when a job holds it, and writes what they answer into it. A correction
/// whose reads fail leaves the object as it was read.
async fn correct(cx: &mut Cx, object: &mut Object, node: Option<NodeRef>) -> Result<(), GaveUp> {
    let dialog = Undescribed::of(
        (&object.read, object.behaviours()),
        node,
        (&object.window, object.identity.as_ref()),
    );
    if let Some(dialog) = dialog
        && let Some(text) = dialogs::text(cx, &dialog).await?
    {
        object.read = object.read.described(text);
    }
    Ok(())
}

/// What the control `on` names is presented as, with its behaviours, read
/// now: `None` for a focus whose node was not found. A focus-ancestry entry's
/// behaviours are those kept since its commit.
///
/// A dialog with no description of its own has its whole text walked for one.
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
    correct(cx, &mut object, node).await?;
    Ok(Some((
        object.presented(),
        Judged::chosen(object.behaviours()),
    )))
}

/// The property that a change tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::machinery) enum Changed {
    States,
    Name,
    Value,
    Description,
}

/// What the control `on` names is presented as after a change of `changed`,
/// with its behaviours: `None` for a focus whose node was not found. Of the
/// focus or an ancestor that property alone is read now, as NVDA's handlers
/// say it alone (`NVDAObjects/__init__.py` 1341 to 1419), and written into the
/// focus's record, so the record keeps what the control was last read as; what
/// was said of it is kept apart, for the change is told against that. The rest
/// is as it was last read. A read that failed is presented as one, and leaves
/// the record as it was: NVDA keeps no property past the event, only what was
/// said, and whatever needs the property next reads it again, or, as its check
/// for a repeated focus does (`UIAHandler/__init__.py` 902 to 922), needs none;
/// so what was last read stands in for that read. A dialog's text is walked only for a change of its
/// description, as NVDA reads a description only when it is asked for
/// (`Dialog._get_description`, `NVDAObjects/behaviors.py` 189 to 194).
pub(in crate::machinery) async fn presented_after(
    cx: &mut Cx,
    on: &On,
    changed: Changed,
) -> Result<Option<(Presented, Judged)>, GaveUp> {
    let Some(at) = on.ancestry_entry() else {
        let Some((mut object, node)) = uncorrected(cx, on).await? else {
            return Ok(None);
        };
        if changed == Changed::Description {
            correct(cx, &mut object, node).await?;
        }
        let behaviours = Judged::chosen(object.behaviours());
        return Ok(Some((object.presented(), behaviours)));
    };
    let kept = cx.with(false, |shared| shared.core.focus.reached_at(&at));
    let (api, node) = kept.ok_or(Unanswered::NotThere)?;
    let node = match on {
        On::Focus(focus) => {
            let Some(node) = focus.node() else {
                return Ok(None);
            };
            Asked::Focus(node)
        }
        On::Ancestor(_) | On::Element(_) => Asked::Ancestor(node.ok_or(Unanswered::NotThere)?),
    };
    let now = Now::read(cx, (&node, api), changed).await?;
    let own = cx.read(own);
    let mut told = write(cx, &at, |read, window| {
        own_program::named(now.into_read(read), window, own)
    })?;
    if changed == Changed::Description {
        let dialog = cx.with(false, |shared| shared.core.focus.undescribed_as(&at, &told));
        if let Some(dialog) = dialog
            && let Some(text) = dialogs::text(cx, &dialog).await?
        {
            told = write(cx, &at, |read, _| read.described(text))?;
        }
    }
    let presented = cx.with(false, |shared| {
        let focus = &shared.core.focus;
        focus.presented_as(&at, &told).zip(focus.behaviours_at(&at))
    });
    let (presented, behaviours) = presented.ok_or(Unanswered::NotThere)?;
    Ok(Some((presented, Judged::chosen(behaviours))))
}

/// Writes what the ancestry entry `at` names reads as now, `now` of what it
/// last read as and its window, into the focus's record, its one owner, and
/// answers it ([`Focus::read_again`]).
///
/// # Errors
///
/// [`Unanswered::NotThere`] once its commit is no longer held.
fn write(
    cx: &mut Cx,
    at: &AsOf<Focus, Place>,
    now: impl FnOnce(&FocusRead, &NodeWindow) -> FocusRead,
) -> Result<FocusRead, Unanswered> {
    cx.with(true, |shared| shared.core.focus.read_again(at, now))
        .ok_or(Unanswered::NotThere)
}

/// What a change's read found of a control.
enum Now {
    /// Its states, and its role, by which they are said: `None` for a UI
    /// Automation element whose role could not be read, which keeps the one it
    /// had, as NVDA keeps the control type its element was made with
    /// (`NVDAObjects/UIA/__init__.py` 1898 to 1902).
    States {
        states: Result<Option<StateSet>, AppFailure>,
        role: Option<Result<Option<Role>, AppFailure>>,
    },
    Name(Result<Option<String>, AppFailure>),
    Value(Result<Option<String>, AppFailure>),
    Description(Result<Option<String>, AppFailure>),
}

impl Now {
    /// `changed` as `node` has it now, read through `api`.
    async fn read(
        cx: &mut Cx,
        (node, api): (&Asked, NodeApi),
        changed: Changed,
    ) -> Result<Self, GaveUp> {
        Ok(match changed {
            Changed::States => {
                let read = one::<StatesRead>(cx, node).await?;
                let role = read.role().map(<Option<&_>>::copied);
                Self::States {
                    states: caught(api, read.states().map(<Option<&_>>::copied))?,
                    role: Some(role).filter(|role| role.is_ok() || api != NodeApi::Uia),
                }
            }
            Changed::Name => {
                let read = one::<NameRead>(cx, node).await?;
                Self::Name(read.name().map(<Option<&_>>::cloned))
            }
            Changed::Value => {
                let read = one::<ValueRead>(cx, node).await?;
                let value = uia::value_of(
                    api,
                    read.class_name().or_empty().map(String::as_str),
                    read.value().map(<Option<&_>>::cloned),
                );
                Self::Value(caught(api, value)?)
            }
            Changed::Description => {
                let read = one::<DescriptionRead>(cx, node).await?;
                Self::Description(read.description().map(<Option<&_>>::cloned))
            }
        })
    }

    /// `last`, the control as it was last read, as it is now, a failure
    /// included.
    fn into_read(self, last: &FocusRead) -> FocusRead {
        let mut fields = last.copied();
        match self {
            Self::States { states, role } => {
                fields.states = states;
                fields.role = role.unwrap_or(fields.role);
            }
            Self::Name(name) => fields.name = name,
            Self::Value(value) => fields.value = value,
            Self::Description(description) => fields.description = description,
        }
        FocusRead::new(fields)
    }
}

/// A changed value or changed states as `read` through `api`. One of a UI
/// Automation element that failed gives the change up, so that what was said
/// is held: NVDA's getter of the value does not catch it
/// (`NVDAObjects/UIA/__init__.py` 2358 to 2375), and states fail only where the
/// type they are made by does. An MSAA object's is none, as its getters answer
/// (`NVDAObjects/IAccessible/__init__.py` 979 to 984 and 1081 to 1086).
fn caught<T>(
    api: NodeApi,
    read: Result<Option<T>, AppFailure>,
) -> Result<Result<Option<T>, AppFailure>, GaveUp> {
    match (api, read) {
        (NodeApi::Uia, Err(why)) => Err(StepFailed::Failed(Failure::Call(why)).into()),
        (NodeApi::Uia | NodeApi::Msaa | NodeApi::Ia2 | NodeApi::Window, read) => Ok(read),
    }
}

/// The control of the focus ancestry a change's read is asked of: the focus,
/// whose ask ends with its commit, or an ancestor.
enum Asked {
    Focus(FocusNode),
    Ancestor(NodeRef),
}

/// One read of `node`.
async fn one<S: PropertySet>(cx: &mut Cx, node: &Asked) -> Result<S, GaveUp> {
    Ok(match node {
        Asked::Focus(focus) => {
            let mut plan = focus.plan();
            let read = plan.about(Read::<S>::of);
            cx.ask_focus(plan).await?.get(read)?
        }
        Asked::Ancestor(node) => {
            let read = Read::<S>::of(Subject::from(node));
            cx.ask(Thing::from(node), read).await?
        }
    })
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
