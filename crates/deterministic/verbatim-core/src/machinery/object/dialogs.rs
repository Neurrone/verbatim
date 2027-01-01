//! The correction of a dialog's description, its text: the requests that `features::announcement::dialog`'s rules need.

use verbatim_model::Role;
use verbatim_protocol::peer::batch::{MAX_STEPS, Point, ReadRange, StepRefusal, Subject};
use verbatim_protocol::peer::plan::NoPlace;
use verbatim_protocol::peer::step::{Branch, Read as ReadStep, ResumeTree, TreeAnswer, TreeEnd};
use verbatim_protocol::peer::walk::Budget;
use verbatim_protocol::peer::{
    CoreRef, Failure, Identity, NodeApi, NodeRef, NotRead, Plan, StepFailed, UiaNode, Unanswered,
};

use crate::features::announcement::Presented;
use crate::features::announcement::dialog::{
    self, AskedName, BasicRead, Child, ChildRead, Descendants, NameRead, Text, Walk,
};
use crate::features::{FailedReads, FocusRead};
use crate::machinery::commands_and_events::event_data::On;
use crate::machinery::control::{ControlRef, Reached, text_subject};
use crate::machinery::cx::Cx;
use crate::machinery::focus::rule_rounds::{Left, OnWalk, RuledControl, Walked, in_force};
use crate::machinery::focus::still_current::AsOf;
use crate::machinery::focus::{Focus, Place};
use crate::machinery::jobs::failure::{GaveUp, OrEmpty as _};
use crate::machinery::processes::question_subject::Thing;
use crate::machinery::reducer::{Decision, Defect, NoDialogText, PlanFault};

/// A dialog with no description of its own, whose text is its description,
/// NVDA's `Dialog` (`NVDAObjects/behaviors.py` 184 to 189): what its text is
/// read by.
#[derive(Debug)]
pub(in crate::machinery) struct Undescribed {
    /// With no node when no job and no record holds one.
    control: ControlRef<Reached>,
    automation_id: Option<String>,
}

impl Undescribed {
    /// `control`, held as `held`, when it reads as `read`; `None` for one that is
    /// no dialog, or has a description, of its own or a rule's.
    pub(in crate::machinery) fn of(
        control: &RuledControl,
        read: &FocusRead,
        held: ControlRef<Reached>,
    ) -> Option<Self> {
        let own = read.description().or_empty();
        let blank = own.is_none_or(|own| own.trim().is_empty());
        (blank && control.may_be_described_by_its_text()).then(|| Self {
            control: held,
            automation_id: control.automation_id().map(str::to_owned),
        })
    }
}

impl Undescribed {
    /// The ancestry entry `at` as one, while its commit is held, as it was last read
    /// but for the reads that `failed` just now; `None` with none told of when its text
    /// is already kept.
    pub(super) fn at(
        focus: &Focus,
        at: &AsOf<Focus, Place>,
        failed: Option<&FailedReads>,
    ) -> Option<Self> {
        let control = focus.entry(at)?.control();
        let held = focus.node_at(at)?;
        match failed {
            Some(failed) => Self::of(control, &control.read.failing(failed), held),
            None if control.text.is_some() => None,
            None => Self::of(control, &control.read, held),
        }
    }
}

/// Why a dialog has no text to say.
enum NoText {
    /// Nothing more is answered in the job's time, so.
    Late(Unanswered),
    /// The dialog is said without it, so.
    Dialog(NoDialogText),
    /// Its plan named no step: Core's own defect.
    Defect(NoPlace),
}

impl From<Unanswered> for NoText {
    fn from(why: Unanswered) -> Self {
        match why {
            Unanswered::NotResponding | Unanswered::Left => Self::Late(why),
            Unanswered::NotThere | Unanswered::ReaderEnded | Unanswered::Malformed => {
                Self::Dialog(NoDialogText::Unread(NotRead::Unanswered(why)))
            }
        }
    }
}

impl From<Left> for NoText {
    fn from(left: Left) -> Self {
        Unanswered::from(left).into()
    }
}

impl From<StepFailed> for NoText {
    fn from(why: StepFailed) -> Self {
        Self::Dialog(NoDialogText::Unread(NotRead::Step(why)))
    }
}

impl From<NotRead> for NoText {
    fn from(why: NotRead) -> Self {
        match why {
            NotRead::Unanswered(why) => why.into(),
            NotRead::Step(why) => why.into(),
        }
    }
}

impl From<NoPlace> for NoText {
    fn from(why: NoPlace) -> Self {
        Self::Defect(why)
    }
}

/// The text of `dialog`, for its description, for an event that reads it.
/// `None` when it has none, or its reads failed or its reader ended, which is
/// logged.
pub(super) async fn text(cx: &mut Cx, dialog: &Undescribed) -> Result<Option<String>, GaveUp> {
    match text_of(cx, dialog).await {
        Ok(text) => Ok((!text.is_empty()).then_some(text)),
        Err(NoText::Dialog(why)) => {
            cx.log(Decision::NoDialogText(why));
            Ok(None)
        }
        Err(NoText::Late(why)) => Err(why.into()),
        Err(NoText::Defect(why)) => Err(why.into()),
    }
}

/// What came of reading the text of a dialog in the focus ancestry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::machinery) enum Described {
    /// The entry is no dialog, or one with a description of its own or a rule's: nothing
    /// was asked.
    NothingToRead,
    /// The text was asked for: what the entry is presented as with it, or
    /// `None` when it has none, or it could not be read.
    Read(Option<Presented>),
    /// The text was not read in the job's time, its window did not answer or
    /// the user left it, so no later request of the job's chain can be
    /// answered.
    TimeUsedUp,
}

/// What the ancestry entry `on` is presented as, its text read now and written
/// in the focus's record, when it is a dialog with no description of its own
/// or a rule's. Why a text could not be read is logged, and the dialog is said without it.
pub(in crate::machinery) async fn described(cx: &mut Cx, on: &On) -> Described {
    let Some(at) = on.ancestry_entry() else {
        return Described::NothingToRead;
    };
    let dialog = cx.with(false, |shared| {
        Undescribed::at(&shared.core.focus, &at, None)
    });
    let Some(dialog) = dialog else {
        return Described::NothingToRead;
    };
    let (why, ends) = match text_of(cx, &dialog).await {
        Ok(text) if text.is_empty() => return Described::Read(None),
        Ok(text) => {
            // An ancestry held no longer takes no text.
            return Described::Read(cx.with(true, |shared| {
                let focus = &mut shared.core.focus;
                focus.write_text(&at, Some(text))?;
                Some(focus.entry(&at)?.control().presented())
            }));
        }
        Err(NoText::Late(why)) => {
            let why = NoDialogText::Unread(NotRead::Unanswered(why));
            (why, Described::TimeUsedUp)
        }
        // The reader stopped at the job's due.
        Err(NoText::Dialog(
            why @ NoDialogText::Unread(NotRead::Step(StepFailed::Failed(Failure::PastDue))),
        )) => (why, Described::TimeUsedUp),
        Err(NoText::Dialog(why)) => (why, Described::Read(None)),
        Err(NoText::Defect(why)) => {
            let fault = PlanFault::no_place(why);
            cx.log(Decision::Defect(Defect::Plan(fault)));
            return Described::Read(None);
        }
    };
    cx.log(Decision::NoDialogText(why));
    ends
}

/// The text of `dialog`: NVDA's `getDialogText`, empty when nothing gives text,
/// or the focus in a nested dialog takes it.
///
/// With no node, the dialog is a UI Automation element that the listener
/// read, since the outpost keeps the node of each object it reads: it is
/// found again as the element of its window, which is the dialog only when
/// their identities are one.
async fn text_of(cx: &mut Cx, dialog: &Undescribed) -> Result<String, NoText> {
    let (dialog_is, window) = (dialog.control.identity(), dialog.control.window());
    let about = Thing::from(window);
    let mut plan = Plan::new();
    let (start, found) = if let Some(found) = dialog.control.if_found() {
        (Subject::from(found.node()), None)
    } else {
        let window = Subject::<CoreRef<UiaNode>>::window(window.handle);
        let found = plan.add(ReadStep::<()>::of(window).with_node());
        (plan.earlier(&found)?.into(), Some(found))
    };
    let walked = plan.add(dialog::walk(start));
    let mut got = cx.ask(about.clone(), plan).await?;
    if let Some(found) = found {
        let found = got.get(found)?.identity;
        if !Identity::same(found.as_ref(), dialog_is) {
            return Err(NoText::Dialog(NoDialogText::NotTheWindows));
        }
    }
    let mut part = got.get(walked)?;
    let mut below = Descendants::of(dialog.automation_id.clone());
    let by = in_force(cx);
    let mut rules = OnWalk::new(&by);
    let mut walk = Walk::Dialog;
    loop {
        if take(cx, &mut rules, &mut below, walk, part.nodes).await? {
            return Ok(String::new());
        }
        let resumed = match part.end {
            TreeEnd::Paused {
                why: _,
                walk: paused,
            } => {
                let resumed = ResumeTree::new(paused, Budget::MAX);
                unless_gone(walk, cx.ask(about.clone(), resumed).await)?
            }
            end @ (TreeEnd::Done | TreeEnd::Stopped(_)) => {
                if let TreeEnd::Stopped(why) = end {
                    cx.log(Decision::DialogTextCut(why));
                }
                None
            }
        };
        part = if let Some(part) = resumed {
            part
        } else {
            let next = next_container(cx, &about, &mut below).await?;
            let Some((next, first)) = next else {
                break;
            };
            walk = next;
            first
        };
    }
    let said = said(cx, &about, below.texts()).await?;
    Ok(said.join("\n"))
}

/// The walk of the next container that only the rules make one, with its first part.
async fn next_container(
    cx: &mut Cx,
    about: &Thing,
    below: &mut Descendants,
) -> Result<Option<(Walk, TreeAnswer<ChildRead>)>, NoText> {
    while let Some((walk, node)) = below.unwalked() {
        let into = dialog::walk(Subject::from(node));
        if let Some(first) = unless_gone(walk, cx.ask(about.clone(), into).await)? {
            return Ok(Some((walk, first)));
        }
    }
    Ok(None)
}

/// The part that `walk` answered; `None` for one through a container that is gone or whose
/// call failed, which has no more children, as [`or_gone`] has a text. The dialog's own
/// walk that failed leaves it without its text.
fn unless_gone<T>(walk: Walk, part: Result<T, NotRead>) -> Result<Option<T>, NoText> {
    match (walk, part) {
        (_, Ok(part)) => Ok(Some(part)),
        (Walk::Container { .. }, Err(NotRead::Step(why))) => or_gone(Err(why)),
        (Walk::Dialog | Walk::Container { .. }, Err(why)) => Err(why.into()),
    }
}

/// Takes the next nodes of `walk` as what the rules make of them, and says whether the
/// focus among them ends the text.
async fn take(
    cx: &mut Cx,
    rules: &mut OnWalk<'_>,
    below: &mut Descendants,
    walk: Walk,
    nodes: Vec<Branch<ChildRead>>,
) -> Result<bool, NoText> {
    let chosen = below.chosen(walk, &nodes);
    let walked = cx.with(false, |shared| {
        let focus = &shared.core.focus;
        let walked = nodes.iter().zip(chosen).map(|(branch, chosen)| {
            let held = focus.held_that_is(branch.node.identity.as_ref());
            let is = held.map(|held| Walked::Held(held.made_of()));
            (&branch.node, is.unwrap_or(Walked::New(chosen)))
        });
        walked.collect()
    });
    let judged = rules.judged(cx, walked).await?;
    for (branch, is) in nodes.into_iter().zip(judged) {
        below.take(walk, branch, is);
    }
    Ok(below.end_the_text())
}

/// What is said of `texts`, the labels of their next siblings left out.
async fn said(cx: &mut Cx, about: &Thing, texts: Vec<Text<'_>>) -> Result<Vec<String>, NoText> {
    let own = names(cx, about, texts.iter().map(Text::child).collect()).await?;
    let mut texts: Vec<_> = texts.into_iter().zip(own).collect();
    let next = texts
        .iter()
        .filter_map(|(text, name)| text.compared(name.as_deref()));
    let mut next = names(cx, about, next.collect()).await?.into_iter();
    texts.retain(|(text, name)| {
        text.compared(name.as_deref()).is_none() || next.next().flatten() != *name
    });
    let mut said = Vec::new();
    let mut texts = texts.into_iter().peekable();
    while texts.peek().is_some() {
        let mut plan = Plan::new();
        // Each is read by at most two steps.
        let asked: Vec<_> = texts
            .by_ref()
            .take(MAX_STEPS / 2)
            .map(|(text, name)| {
                let basic = plan.add(ReadStep::<BasicRead>::of(Subject::from(
                    text.child().node(),
                )));
                let asks = (!text.textless()).then(|| text.child().node());
                let own = asks
                    .and_then(|node| text_subject(node).ok())
                    .map(|subject| {
                        plan.add(ReadRange {
                            subject,
                            start: Point::Start,
                            end: Point::End,
                            through: None,
                            trim: false,
                        })
                    });
                (text, name, basic, own)
            })
            .collect();
        let mut got = cx.ask(about.clone(), plan).await?;
        for (text, name, basic, own) in asked {
            // The rules change none of it here: it stands for the text of the control.
            let (role, api) = (text.read_role(), NodeApi::of_held(text.child().node()));
            let basic = or_gone(got.get(basic))?;
            let read = basic.as_ref();
            let value = read.and_then(|basic| basic.value().or_empty().cloned());
            let description = read.and_then(|basic| basic.description().or_empty().cloned());
            let own = match own {
                Some(own) => match got.get(own) {
                    Err(StepFailed::Refused(StepRefusal::NoText)) => {
                        unread_text(api, role, value.as_ref())
                    }
                    own => or_gone(own)?.map(|own| {
                        if own.truncated {
                            cx.log(Decision::DialogTextTooLong);
                        }
                        own.text
                    }),
                },
                None => unread_text(api, role, value.as_ref()),
            };
            said.extend(text.said(name, value, description, own));
        }
    }
    Ok(said)
}

/// What stands for the text of an object of `role` that no text step reads:
/// an MSAA edit field's value, and none for any other, which NVDA too gives
/// no text but its basic one (`NVDAObjectTextInfo`).
// TODO(port): the text of an `IAccessible2` object (`IA2TextTextInfo`) and of
// a rich edit control, once a step reads one.
fn unread_text(api: NodeApi, role: Option<Role>, value: Option<&String>) -> Option<String> {
    match (api, role) {
        (NodeApi::Msaa | NodeApi::Ia2, Some(Role::EditableText)) => value.cloned(),
        _ => None,
    }
}

/// The name of each of `controls`, in order, as the rules leave it. One that a rule has
/// asked for its name is not asked again.
async fn names(
    cx: &mut Cx,
    about: &Thing,
    controls: Vec<&Child>,
) -> Result<Vec<Option<String>>, NoText> {
    let unasked = controls.iter().filter(|child| match child.asked_name() {
        AskedName::NotAsked => true,
        AskedName::Is(_) => false,
    });
    let unasked: Vec<&NodeRef> = unasked.map(|child| child.node()).collect();
    let mut read = Vec::with_capacity(unasked.len());
    for nodes in unasked.chunks(MAX_STEPS) {
        let mut plan = Plan::new();
        let reads = nodes
            .iter()
            .map(|node| ReadStep::<NameRead>::of(Subject::from(*node)));
        let asked: Vec<_> = reads.map(|read| plan.add(read)).collect();
        let mut got = cx.ask(about.clone(), plan).await?;
        for name in asked {
            let name = or_gone(got.get(name))?;
            read.push(name.and_then(|read| read.name().or_empty().cloned()));
        }
    }
    let mut read = read.into_iter();
    let names = controls.into_iter().map(|child| {
        let name = match child.asked_name() {
            AskedName::Is(name) => name.clone(),
            AskedName::NotAsked => read.next().flatten(),
        };
        child.name(name)
    });
    Ok(names.collect())
}

/// What a step read of a descendant, `None` for one gone since its walk or
/// whose call failed, as NVDA's getters empty such a read; any other failure
/// is the dialog's.
fn or_gone<T>(read: Result<T, StepFailed>) -> Result<Option<T>, NoText> {
    match read {
        Ok(read) => Ok(Some(read)),
        Err(StepFailed::NotThere | StepFailed::Failed(Failure::Call(_))) => Ok(None),
        Err(failed @ (StepFailed::Failed(_) | StepFailed::Refused(_))) => Err(failed.into()),
    }
}
