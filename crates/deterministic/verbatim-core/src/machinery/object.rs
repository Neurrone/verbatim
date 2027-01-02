//! An object as it is presented: the one way Core reads a control, whether a
//! focus enters it or an event is about it. What was read of it becomes an
//! [`Control`], its kind chosen once, and [`correct`] then makes the reads its
//! kind's corrections need, as a property of NVDA's overlay classes reads
//! another object (`Dialog._get_description`, `NVDAObjects/behaviors.py` 184
//! to 189). So a control costs one request, and more only when its kind has a
//! correction that reads. What one makes is kept beside what was read, never
//! written into it ([`Control`]).
//!
//! A correction that reads nothing is a behaviour's override
//! ([`PRESENT`](crate::control_behaviours::behaviours::PRESENT)), applied as the object
//! is presented.

mod dialogs;

pub(in crate::machinery) use dialogs::{Described, Undescribed, described};

use std::ops::Deref;

use verbatim_model::Backend;
use verbatim_protocol::peer::batch::Redirect;
use verbatim_protocol::peer::step::{Found, Read};
use verbatim_protocol::peer::{
    AppFailure, Failure, Identity, MsaaNodeRef, NodeApi, NodeRef, NodeWindow, ProcessKey,
    ProcessRun, ProgramOf, StepFailed, Subject, Unanswered,
};

use super::commands_and_events::event::EventObject;
use super::commands_and_events::event_data::On;
use super::commands_and_events::event_names::ChangedProperty;
use super::control::{ControlRef, Lasting};
use super::cx::Cx;
use super::focus::rule_rounds::{RuledControl, ToRule, ruled};
use super::focus::still_current::AsOf;
use super::focus::{Focus, MenuItem, Place};
use super::jobs::failure::{GaveUp, OrEmpty as _};
use super::reducer::Shared;
use super::settings_apps_and_rules::rules::Generation;
use super::settings_apps_and_rules::settings::AppName;
use super::tracked_controls::ControlNumber;
use crate::control_behaviours::behaviours::{self, Behaviours, ClassFacts, ClassRead, Is, Judged};
use crate::core::Core;
use crate::features::announcement::presentation::{Presentation, presentation};
use crate::features::announcement::{ObjectKind, Presented, Reported, Shape};
use crate::features::{
    AncestryRead, ControlRead, DescriptionRead, FailedReads, FocusRead, FocusReadFields, NameRead,
    ParentRead, Placed, StatesRead, ValueRead, role_kept,
};

/// A control as it was read: which it is, what was read of it, raw, and what its
/// behaviours are chosen from. The focus ancestry keeps one for
/// each of its entries, and a job has one of an event's object. Its behaviours stand
/// beside it, those chosen of it until the rules have judged it ([`UnruledControl`]) and
/// those it has from then on ([`RuledControl`]), by which it is presented. It
/// holds no reader's id, so it outlives the reader that read it.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct Control {
    pub(in crate::machinery) identity: Option<Identity>,
    #[serde(flatten)]
    pub(in crate::machinery) lasting: Lasting,
    /// What it reads as, as last read, raw: what the application said, so reads
    /// alone write it. One of the focus ancestry is read by its commit, and each
    /// property since by the last change that told it whose read did not fail
    /// ([`FocusView::read_again`](crate::FocusView::read_again)).
    pub(in crate::machinery) read: FocusRead,
    /// Its text, for a dialog whose description was last read as blank or could
    /// not be read ([`Undescribed`]). While held it is what the dialog is
    /// described by, whatever description `read` holds: that one may be from
    /// before a read that failed. `None` for any other control, and until the
    /// text is read; an answered read of the description drops it
    /// ([`Focus::write_text`]).
    pub(in crate::machinery) text: Option<String>,
    /// What its place alone reads.
    pub(in crate::machinery) placed: Placed,
    /// Whether it is a table's cell.
    pub(in crate::machinery) cell: bool,
    /// What its behaviours were chosen from beside what it reads as, its identity
    /// and its window ([`ClassRead`]).
    pub(in crate::machinery) class: ClassFacts,
}

/// A control read whole, with the behaviours chosen of it, which no rule has judged.
#[derive(Debug)]
pub(crate) struct UnruledControl {
    control: Control,
    chosen: Behaviours,
}

impl Deref for UnruledControl {
    type Target = Control;
    fn deref(&self) -> &Control {
        &self.control
    }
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

/// Which of the two interfaces that a window is read through `api` is of, an
/// `IAccessible2` object being an MSAA one too; `None` for a plain window, which neither
/// reads and no rule is on.
pub(in crate::machinery) const fn backend_of(api: NodeApi) -> Option<Backend> {
    match api {
        NodeApi::Uia => Some(Backend::Uia),
        NodeApi::Msaa | NodeApi::Ia2 => Some(Backend::Msaa),
        NodeApi::Window => None,
    }
}

impl UnruledControl {
    /// What was `found`, as [`Self::made`] makes it by the rules in force.
    pub(in crate::machinery) fn of<S: AncestryRead, N: OfApi>(found: Found<S, N>, cx: &Cx) -> Self {
        cx.with(false, |shared| {
            let core = &shared.core;
            Self::made(found, core.own, core.rules.newest())
        })
    }

    /// What was `found`, with its kind chosen as far as it does not depend on
    /// its parent ([`Self::under`]), its window seen by `rules`. Core's own
    /// process is `own`.
    pub(in crate::machinery) fn made<S: AncestryRead, N: OfApi>(
        found: Found<S, N>,
        own: ProcessRun,
        rules: &Generation,
    ) -> Self {
        let api = found.node.api();
        let rules = rules.on(found.window.program.name());
        let (read, placed, class) = found.read.split(api, rules);
        let chosen_from = ClassRead::of_control(&class, &read, found.identity.as_ref())
            .in_own_program(found.window.process.is(ProcessKey::Run(own)));
        let chosen = behaviours::of(&chosen_from);
        let control = Control {
            cell: found.read.is_cell(),
            identity: found.identity,
            lasting: Lasting::read_in(found.window),
            read,
            text: None,
            placed,
            class,
        };
        Self { control, chosen }
    }

    /// The same, its kind chosen again now that its parent is known, whose
    /// automation id is `parent`: `None` for one that has none or was not read.
    /// Core's own process is `own`.
    pub(in crate::machinery) fn under(self, parent: Option<&str>, own: ProcessRun) -> Self {
        let chosen_from = ClassRead::of_control(&self.class, &self.read, self.identity.as_ref())
            .in_own_program(self.is_served_by(own))
            .under(parent);
        Self {
            chosen: behaviours::of(&chosen_from),
            ..self
        }
    }

    /// Tells it what is above it, `item`, where it is a menu's item.
    pub(in crate::machinery) fn is_item(&mut self, item: Option<MenuItem>) {
        if let Some(item) = item {
            self.control.lasting.is_item(item);
        }
    }

    /// The same, an element of the program `program`, `None` where it is of its window's.
    pub(in crate::machinery) fn element_of(mut self, program: Option<ProcessKey>) -> Self {
        if let Some(program) = program {
            self.control.lasting.is_element_of(program);
        }
        self
    }

    /// The control, and the behaviours chosen of it.
    pub(in crate::machinery) fn into_parts(self) -> (Control, Behaviours) {
        (self.control, self.chosen)
    }

    /// The behaviours chosen of it.
    #[cfg(test)]
    pub(crate) const fn chosen(&self) -> Behaviours {
        self.chosen
    }
}

impl Control {
    /// The same control, reading as `read` now, all else of it as it is held.
    pub(in crate::machinery) fn reading(&self, read: FocusRead) -> Self {
        Self {
            identity: self.identity.clone(),
            lasting: self.lasting.clone(),
            read,
            text: self.text.clone(),
            placed: self.placed.clone(),
            cell: self.cell,
            class: self.class.clone(),
        }
    }

    /// Its window.
    pub(in crate::machinery) const fn window(&self) -> &NodeWindow {
        &self.lasting.window
    }

    /// The program it is of, as [`Lasting::program`].
    pub(in crate::machinery) const fn program(&self) -> Option<ProcessKey> {
        self.lasting.program()
    }

    /// The API it was read through.
    pub(in crate::machinery) const fn api(&self) -> NodeApi {
        self.class.api()
    }

    /// The interface it was read through, as [`backend_of`] answers, whether or not it
    /// has an identity.
    pub(in crate::machinery) const fn backend(&self) -> Option<Backend> {
        backend_of(self.api())
    }

    /// The name of the program serving its window, a console window's client, as
    /// NVDA names it, not its serving process, which routes requests.
    pub(in crate::machinery) const fn app(&self) -> &AppName {
        match &self.window().program {
            ProgramOf::Owner(program) => &program.name,
            ProgramOf::Unreadable | ProgramOf::NotRead => &AppName::NotRead,
        }
    }

    /// Its automation id, as its children's kinds are chosen by it.
    pub(in crate::machinery) fn automation_id(&self) -> Option<&str> {
        self.class.automation_id_if_read()
    }

    /// Whether the process `run` serves its window.
    pub(crate) fn is_served_by(&self, run: ProcessRun) -> bool {
        self.window().process.is(ProcessKey::Run(run))
    }

    /// Whether both have one identity.
    pub(in crate::machinery) fn is_same_as(&self, other: &Self) -> bool {
        Identity::same(self.identity.as_ref(), other.identity.as_ref())
    }

    /// Whether both read the same by what tells one item of a list from the
    /// next: states, role, position, set size, name and value. A value answered
    /// as none is the same as another so answered; one that failed, as no other.
    pub(in crate::machinery) fn reads_the_same(&self, other: &Self) -> bool {
        fn same<T: PartialEq>(
            one: Result<Option<&T>, AppFailure>,
            other: Result<Option<&T>, AppFailure>,
        ) -> bool {
            one.ok()
                .zip(other.ok())
                .is_some_and(|(one, other)| one == other)
        }
        let (one, other) = (&self.read, &other.read);
        same(one.states(), other.states())
            && same(one.role(), other.role())
            && same(one.position_in_set(), other.position_in_set())
            && same(one.set_size(), other.set_size())
            && same(one.name(), other.name())
            && same(one.value(), other.value())
    }

    /// It with `node`, to hold across a wait.
    pub(in crate::machinery) fn held<N>(&self, node: N) -> ControlRef<N> {
        ControlRef::new(self.identity.clone(), self.lasting.clone(), node)
    }
}

impl RuledControl {
    /// What it is there for, NVDA's `presentationType`, as the rules correct it.
    pub(in crate::machinery) fn presentation(&self) -> Presentation {
        presentation(&self.presented(), self.shape())
    }

    /// What the presentability rules read of it: by the API that read it, with UI
    /// Automation's content flag or MSAA's address and its window's system menu, a
    /// failed read of either taken as absent.
    pub(crate) fn shape(&self) -> Shape {
        let flag = |read: Result<Option<&bool>, _>| read.or_empty() == Some(&true);
        let identity = self.identity.as_ref();
        match self.api() {
            NodeApi::Msaa | NodeApi::Ia2 => Shape::Object {
                role: self.read.role().or_empty().copied(),
                at: identity.and_then(Identity::event_ids),
                system_menu: flag(self.read.system_menu()),
                kind: if self.composed().has(Is::PageObject) {
                    ObjectKind::OfPage
                } else if self.composed().has(Is::GenericClient) {
                    ObjectKind::GenericClient
                } else {
                    ObjectKind::Other
                },
            },
            NodeApi::Uia => Shape::Element {
                content: flag(self.read.is_content()),
            },
            NodeApi::Window => Shape::Unknown,
        }
    }
}

/// Makes the reads that the corrections of `control` need, whose node is `node`
/// when a job holds it, and writes what they answer beside what was read of it.
/// A correction whose reads fail leaves the control as it was read.
async fn correct(
    cx: &mut Cx,
    control: &mut RuledControl,
    node: Option<NodeRef>,
) -> Result<(), GaveUp> {
    let held = control.held(node.into());
    let dialog = Undescribed::of(control, &control.read, held);
    if let Some(dialog) = dialog {
        control.set_text(dialogs::text(cx, &dialog).await?);
    }
    Ok(())
}

/// What the control `on` names is presented as, with its behaviours, read
/// now: `None` for a focus whose node was not found. A focus-ancestry entry's
/// behaviours are those kept since its commit, so once that is no longer held it is
/// presented as nothing: [`Unanswered::NotThere`].
///
/// A dialog with no description of its own has its whole text walked for one.
pub(crate) async fn presented(cx: &mut Cx, on: &On) -> Result<Option<(Presented, Judged)>, GaveUp> {
    let Some((control, node)) = uncorrected(cx, on).await? else {
        return Ok(None);
    };
    let read = match on.ancestry_entry() {
        Some(at) => {
            let (control, _) = control.into_parts();
            let read = cx.with(false, |shared| {
                Some(shared.core.focus().entry(&at)?.control().read_as(control))
            });
            read.ok_or(Unanswered::NotThere)?
        }
        None => ToRule::New(control),
    };
    let mut control = ruled(cx, read, node.clone()).await?;
    correct(cx, &mut control, node).await?;
    Ok(Some((
        control.presented(),
        Judged::chosen(control.behaviours()),
    )))
}

/// A control read now: it with its node, what it is presented as, and its behaviours.
pub(crate) struct Seen {
    object: ControlRef,
    presented: Presented,
    behaviours: Behaviours,
}

impl Seen {
    pub(crate) fn into_parts(self) -> (ControlRef, Presented, Behaviours) {
        (self.object, self.presented, self.behaviours)
    }
}

/// What the control `number` of the table is presented as, read now, with its behaviours,
/// those it has been kept with, and it with its node. What is kept of it is as it was
/// read before: nothing that a focus is compared with is from this read.
///
/// # Errors
///
/// [`Unanswered::NotThere`] once no record holds it, or its node is kept no more.
pub(crate) async fn presented_now(cx: &mut Cx, number: ControlNumber) -> Result<Seen, GaveUp> {
    let held = cx.with(false, |shared| shared.core.object_of(number));
    let held = held.ok_or(Unanswered::NotThere)?;
    let read = |subject| Read::<ControlRead>::of(subject).with_node();
    let found = cx.one_of(&held, read).await?;
    let (control, _) = UnruledControl::of(found, cx).into_parts();
    let read = cx.with(false, |shared| {
        let kept = shared.core.holders.read(number)?;
        Some(kept.control().read_as(control))
    });
    let read = read.ok_or(Unanswered::NotThere)?;
    let control = ruled(cx, read, Some(held.node().clone())).await?;
    Ok(corrected(cx, control, held.node()).await?.1)
}

/// `control`, whose node is `node`, with the reads that its corrections need made, and
/// what it is presented as then.
pub(in crate::machinery) async fn corrected(
    cx: &mut Cx,
    mut control: RuledControl,
    node: &NodeRef,
) -> Result<(RuledControl, Seen), GaveUp> {
    correct(cx, &mut control, Some(node.clone())).await?;
    let seen = Seen {
        object: control.held(()).found(node.clone()),
        presented: control.presented(),
        behaviours: control.behaviours(),
    };
    Ok((control, seen))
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
    changed: ChangedProperty,
) -> Result<Option<(Presented, Judged)>, GaveUp> {
    let Some(at) = on.ancestry_entry() else {
        let Some((control, node)) = uncorrected(cx, on).await? else {
            return Ok(None);
        };
        let mut control = ruled(cx, ToRule::New(control), node.clone()).await?;
        if changed == ChangedProperty::Description {
            correct(cx, &mut control, node).await?;
        }
        let behaviours = Judged::chosen(control.behaviours());
        return Ok(Some((control.presented(), behaviours)));
    };
    let kept = cx.with(false, |shared| {
        let focus = shared.core.focus();
        Some((focus.entry(&at)?.control().api(), focus.node_at(&at)?))
    });
    let (api, kept) = kept.ok_or(Unanswered::NotThere)?;
    let node = match on {
        On::Focus(focus) => match focus.control().if_found() {
            Some(node) => node,
            None => return Ok(None),
        },
        On::Ancestor(_) | On::Element(_) => kept.if_found().ok_or(Unanswered::NotThere)?,
    };
    let failed = match changed {
        ChangedProperty::States => {
            let now = cx
                .one_of(&node, Read::<StatesRead>::of)
                .await?
                .into_fields();
            let states = caught(api, now.states)?;
            write(cx, (&at, &node), |read| {
                // The role that they are said by.
                let held = read.role.or_empty();
                read.role = role_kept(api, now.role, states.as_ref().map(Option::as_ref), held);
                read.states = states;
            })
            .await?
        }
        ChangedProperty::Name => {
            let now = cx.one_of(&node, Read::<NameRead>::of).await?.into_fields();
            write(cx, (&at, &node), |read| read.name = now.name).await?
        }
        ChangedProperty::Value => {
            let now = cx.one_of(&node, Read::<ValueRead>::of).await?.into_fields();
            let value = caught(api, now.value)?;
            write(cx, (&at, &node), |read| read.value = value).await?
        }
        ChangedProperty::Description => {
            let now = cx
                .one_of(&node, Read::<DescriptionRead>::of)
                .await?
                .into_fields();
            let answered = now.description.is_ok();
            let failed = write(cx, (&at, &node), |read| read.description = now.description).await?;
            if answered {
                write_text(cx, &at, None)?;
            }
            failed
        }
    };
    let mut walked = None;
    if changed == ChangedProperty::Description {
        let dialog = cx.with(false, |shared| {
            Undescribed::at(shared.core.focus(), &at, Some(&failed))
        });
        if let Some(dialog) = dialog {
            walked = dialogs::text(cx, &dialog).await?;
        }
        if walked.is_some() {
            write_text(cx, &at, walked.clone())?;
        }
    }
    let presented = cx.with(false, |shared| {
        let control = shared.core.focus().entry(&at)?.control();
        // A description that could not be read is none, whatever the record
        // keeps, unless the text was read now.
        let text = match changed {
            ChangedProperty::Description => walked.as_deref(),
            ChangedProperty::States | ChangedProperty::Name | ChangedProperty::Value => {
                control.text.as_deref()
            }
        };
        Some((control.presented_as(&failed, text), control.behaviours()))
    });
    let (presented, behaviours) = presented.ok_or(Unanswered::NotThere)?;
    Ok(Some((presented, Judged::chosen(behaviours))))
}

/// Writes what the ancestry entry `at` names reads as now, `now` changing what
/// it last read as, into the focus's record, its one owner, in one step with what the
/// rules in force make of it ([`Focus::write`]), and answers which reads failed.
///
/// # Errors
///
/// [`Unanswered::NotThere`] once its commit is no longer held, and
/// [`Unanswered::Left`] where the user left the program while a rule asked it.
async fn write(
    cx: &mut Cx,
    (at, node): (&AsOf<Focus, Place>, &ControlRef),
    now: impl FnOnce(&mut FocusReadFields),
) -> Result<FailedReads, Unanswered> {
    let read = cx.with(false, |shared| shared.core.focus().read_again(at, now));
    let (read, failed) = read.ok_or(Unanswered::NotThere)?;
    let control = ruled(cx, read, Some(node.node().clone())).await?;
    cx.with(true, |shared| {
        (shared.core.holders).change(|all| all.focus.write(&mut all.controls, at, control))
    })
    .ok_or(Unanswered::NotThere)?;
    Ok(failed)
}

/// Writes `text` as the text of the dialog the ancestry entry `at` names
/// ([`Focus::write_text`]).
///
/// # Errors
///
/// [`Unanswered::NotThere`] once its commit is no longer held.
fn write_text(
    cx: &mut Cx,
    at: &AsOf<Focus, Place>,
    text: Option<String>,
) -> Result<(), Unanswered> {
    cx.with(true, |shared| write_text_in(shared, at, text))
        .ok_or(Unanswered::NotThere)
}

/// The same in Core's state, `None` once its commit is no longer held.
fn write_text_in(shared: &mut Shared, at: &AsOf<Focus, Place>, text: Option<String>) -> Option<()> {
    (shared.core.holders).change(|all| all.focus.write_text(&mut all.controls, at, text))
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

/// What was said of the ancestry entry `at` names.
pub(in crate::machinery) fn reported_at(core: &Core, at: &AsOf<Focus, Place>) -> Option<Reported> {
    Some(core.focus().entry(at)?.reported().clone())
}

/// `now` was last said of the ancestry entry `at` names, if its commit is held.
pub(crate) fn report_at(core: &mut Core, at: &AsOf<Focus, Place>, now: Reported) {
    core.holders.change(|all| {
        if let Some(reported) = all.focus.reported_mut(&mut all.controls, at) {
            *reported = now;
        }
    });
}

/// What the ancestry entry `at` names is presented as, from what the ancestry
/// kept.
pub(crate) fn presented_at(core: &Core, at: &AsOf<Focus, Place>) -> Option<Presented> {
    Some(core.focus().entry(at)?.control().presented())
}

/// The behaviours the focus ancestry keeps of the entry `at` names, while its
/// commit is held.
pub(in crate::machinery) fn behaviours_at(
    core: &Core,
    at: &AsOf<Focus, Place>,
) -> Option<Behaviours> {
    Some(core.focus().entry(at)?.control().behaviours())
}

/// One read of the control `on` names, with its node when a job holds it, and
/// no correction made yet; `None` for a focus whose node was not found. An
/// ancestor no program's reader keeps has nothing to read, and what was kept
/// of it differs from nothing said, so the read fails.
///
/// An element that an event brought is read here by tests alone: no event of one runs a
/// handler that reads it yet. The first that does, as an alert or a tool tip will, keeps by
/// [`role_kept`] the role that came with its event, which this read does not look at.
pub(crate) async fn uncorrected(
    cx: &mut Cx,
    on: &On,
) -> Result<Option<(UnruledControl, Option<NodeRef>)>, GaveUp> {
    let read = |subject| Read::<ControlRead>::of(subject).with_node();
    let found = match on {
        On::Focus(focus) => {
            let Some(node) = focus.node() else {
                return Ok(None);
            };
            cx.one(&node, read).await?
        }
        On::Ancestor(at) => {
            let kept = cx.read_for(|core, at| core.focus().node_at(at), at.clone());
            let kept = kept.and_then(|kept| kept.if_found());
            cx.one_of(&kept.ok_or(Unanswered::NotThere)?, read).await?
        }
        On::Element(EventObject::Element(element)) => {
            // The listener keeps the element, not a job.
            let (found, parent) = cx.read_event::<ControlRead, ParentRead>(element).await?;
            let parent = parent.as_ref().and_then(|it| it.automation_id().or_empty());
            let own = cx.with(false, |shared| shared.core.own);
            let control = UnruledControl::of(found, cx).under(parent.map(String::as_str), own);
            return Ok(Some((control, None)));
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
    Ok(Some((UnruledControl::of(found, cx), Some(node))))
}
