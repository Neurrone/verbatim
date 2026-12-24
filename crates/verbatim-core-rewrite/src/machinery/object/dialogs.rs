//! The correction of a dialog's description, its text: the requests that `features::announcement::dialog`'s rules need.

use verbatim_model::Role;
use verbatim_protocol::peer::batch::{MAX_STEPS, Point, ReadRange, StepRefusal, Subject};
use verbatim_protocol::peer::plan::NoPlace;
use verbatim_protocol::peer::step::{Read as ReadStep, ResumeTree, TreeEnd};
use verbatim_protocol::peer::walk::Budget;
use verbatim_protocol::peer::walk_answers::PauseWhy;
use verbatim_protocol::peer::{
    CoreRef, Failure, MsaaNodeRef, NodeApi, NodeRef, NotRead, Plan, StepFailed, TextNodeRef,
    UiaNode, Unanswered,
};

use super::Object;
use crate::features::announcement::dialog::{self, BasicRead, Descendants, NameRead, Text, Words};
use crate::machinery::cx::Cx;
use crate::machinery::failure::{GaveUp, OrEmpty as _};
use crate::machinery::reducer::{Decision, NoDialogText};
use crate::machinery::thing::Thing;

/// Why a dialog has no text to say.
enum NoText {
    /// The whole job ends, so.
    Job(GaveUp),
    /// The dialog is said without it, so.
    Dialog(NoDialogText),
}

impl From<Unanswered> for NoText {
    fn from(why: Unanswered) -> Self {
        match why {
            Unanswered::NotResponding | Unanswered::Left => Self::Job(why.into()),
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
        Self::Job(why.into())
    }
}

/// The text of `dialog`, a dialog with no description of its own, whose node
/// is `node`, for its description: NVDA's `Dialog._get_description`
/// (`NVDAObjects/behaviors.py` 184 to 189). `None` when it has none, or its
/// reads failed or its reader ended, which is logged.
pub(super) async fn text(
    cx: &mut Cx,
    dialog: &Object,
    node: Option<&NodeRef>,
) -> Result<Option<String>, GaveUp> {
    match text_of(cx, dialog, node).await {
        Ok(text) => Ok((!text.is_empty()).then_some(text)),
        Err(NoText::Dialog(why)) => {
            cx.log(Decision::NoDialogText(why));
            Ok(None)
        }
        Err(NoText::Job(why)) => Err(why),
    }
}

/// The text of `dialog`, whose node is `node`: NVDA's `getDialogText`, empty
/// when nothing gives text, or the focus in a nested dialog takes it.
///
/// With no node, the dialog is a UI Automation element that the listener
/// read, since the outpost keeps the node of each object it reads: it is
/// found again as the element of its window, which is the dialog only when
/// their identities are one.
async fn text_of(cx: &mut Cx, dialog: &Object, node: Option<&NodeRef>) -> Result<String, NoText> {
    let about = Thing::from(&dialog.window);
    let mut plan = Plan::new();
    let (start, found) = if let Some(node) = node {
        (Subject::from(node), None)
    } else {
        let window = Subject::<CoreRef<UiaNode>>::window(dialog.window.handle);
        let found = plan.add(ReadStep::<()>::of(window).with_node());
        (plan.earlier(&found)?.into(), Some(found))
    };
    let walk = plan.add(dialog::walk(start));
    let mut got = cx.ask(about.clone(), plan).await?;
    if let Some(found) = found {
        let found = got.get(found)?.identity;
        let same = match (&found, &dialog.identity) {
            (Some(found), Some(dialog)) => found.is(dialog),
            (None | Some(_), None) | (None, Some(_)) => false,
        };
        if !same {
            return Err(NoText::Dialog(NoDialogText::NotTheWindows));
        }
    }
    let mut part = got.get(walk)?;
    let mut below = Descendants::default();
    loop {
        for branch in part.nodes {
            below.take(branch);
        }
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
                let own = has_text(text.node()).map(|subject| {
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
            let words = Words::new(name, value, description, own);
            said.extend(words.said(role));
        }
    }
    Ok(said)
}

/// `node` as the subject of a text step, `None` for one of a kind that no text
/// step reads. A plain MSAA object has a text of its own when it is an edit
/// control's; a reader refuses any other, with no call into its application.
fn has_text(node: &NodeRef) -> Option<Subject<TextNodeRef>> {
    match node {
        NodeRef::Uia(node) => Some(Subject::from(node)),
        NodeRef::Msaa(MsaaNodeRef::Plain(node)) => Some(Subject::from(node)),
        NodeRef::Msaa(MsaaNodeRef::Ia2(_)) | NodeRef::Window(_) => None,
    }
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
