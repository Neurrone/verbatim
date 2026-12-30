//! The correction of a dialog's description, its text: the requests that `features::announcement::dialog`'s rules need.

use verbatim_model::Role;
use verbatim_protocol::peer::batch::{MAX_STEPS, Point, ReadRange, StepRefusal, Subject};
use verbatim_protocol::peer::plan::NoPlace;
use verbatim_protocol::peer::step::{Read as ReadStep, ResumeTree, TreeEnd};
use verbatim_protocol::peer::walk::Budget;
use verbatim_protocol::peer::walk_answers::PauseWhy;
use verbatim_protocol::peer::{
    CoreRef, Failure, Identity, NodeApi, NodeRef, NotRead, Plan, StepFailed, UiaNode, Unanswered,
};

use crate::features::announcement::Presented;
use crate::features::announcement::dialog::{
    self, BasicRead, Descendants, NameRead, Ruled, Text, Words,
};
use crate::features::{FailedReads, FocusRead};
use crate::machinery::as_of::AsOf;
use crate::machinery::control::{ControlRef, Reached, text_subject};
use crate::machinery::cx::Cx;
use crate::machinery::failure::{GaveUp, OrEmpty as _};
use crate::machinery::focus::{Focus, Place};
use crate::machinery::reducer::{Decision, Defect, NoDialogText, PlanFault};
use crate::machinery::rules::rounds::RuledControl;
use crate::machinery::thing::Thing;
use crate::machinery::what::On;
use crate::objects::behaviours::Is;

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
    /// no dialog, or has a description.
    pub(in crate::machinery) fn of(
        control: &RuledControl,
        read: &FocusRead,
        held: ControlRef<Reached>,
    ) -> Option<Self> {
        let own = read.description().or_empty();
        let blank = own.is_none_or(|own| own.trim().is_empty());
        (blank && control.behaviours().has(Is::Dialog)).then(|| Self {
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
    /// The entry is no dialog, or one with a description of its own: nothing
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
/// in the focus's record, when it is a dialog with no description of its own.
/// Why a text could not be read is logged, and the dialog is said without it.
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
    let walk = plan.add(dialog::walk(start));
    let mut got = cx.ask(about.clone(), plan).await?;
    if let Some(found) = found {
        let found = got.get(found)?.identity;
        if !Identity::same(found.as_ref(), dialog_is) {
            return Err(NoText::Dialog(NoDialogText::NotTheWindows));
        }
    }
    let mut part = got.get(walk)?;
    let mut below = Descendants::of(dialog.automation_id.clone());
    loop {
        cx.with(false, |shared| {
            for branch in part.nodes {
                let held = shared
                    .core
                    .focus
                    .ancestor_that_is(branch.node.identity.as_ref());
                let ruled = held.map(|held| Ruled {
                    role: held.presented().role(),
                    is_dialog: held.behaviours().has(Is::Dialog),
                });
                below.take(branch, ruled);
            }
        });
        part = match part.end {
            TreeEnd::Done => break,
            TreeEnd::Stopped(why) => {
                cx.log(Decision::DialogTextCut(why));
                break;
            }
            TreeEnd::Paused {
                why: PauseWhy::Matched,
                walk: _,
            } if below.end_the_text() => return Ok(String::new()),
            TreeEnd::Paused { why: _, walk } => {
                let resumed = ResumeTree::new(walk, Budget::MAX);
                cx.ask(about.clone(), resumed).await?
            }
        };
    }
    let said = said(cx, &about, below.texts()).await?;
    Ok(said.join("\n"))
}

/// What is said of `texts`, the labels of their next siblings left out.
async fn said(cx: &mut Cx, about: &Thing, texts: Vec<Text<'_>>) -> Result<Vec<String>, NoText> {
    let own = names(cx, about, texts.iter().map(Text::node).collect()).await?;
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
                let basic = plan.add(ReadStep::<BasicRead>::of(Subject::from(text.node())));
                let asks = (!text.textless()).then(|| text.node());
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
            let (role, api) = (text.role(), NodeApi::of_held(text.node()));
            let basic = or_gone(got.get(basic))?;
            let read = basic.as_ref();
            let value = read.and_then(|basic| {
                let value = basic.value().map(<Option<&_>>::cloned);
                text.value(value).or_empty()
            });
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
            let words = Words::new(name, value, description, own);
            said.extend(words.said(role));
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

/// The name of each of `nodes`, in order.
async fn names(
    cx: &mut Cx,
    about: &Thing,
    nodes: Vec<&NodeRef>,
) -> Result<Vec<Option<String>>, NoText> {
    let mut names = Vec::with_capacity(nodes.len());
    for nodes in nodes.chunks(MAX_STEPS) {
        let mut plan = Plan::new();
        let reads = nodes
            .iter()
            .map(|node| ReadStep::<NameRead>::of(Subject::from(*node)));
        let asked: Vec<_> = reads.map(|read| plan.add(read)).collect();
        let mut got = cx.ask(about.clone(), plan).await?;
        for name in asked {
            let read = or_gone(got.get(name))?;
            names.push(read.and_then(|read| read.name().or_empty().cloned()));
        }
    }
    Ok(names)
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
