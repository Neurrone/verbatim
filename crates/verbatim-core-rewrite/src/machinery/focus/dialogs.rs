//! The text of a dialog a focus enters, read before the focus is committed
//! (`docs/design/live-focus.md`, section 13.5): the requests that
//! `features::announcement::dialog`'s rules need.

use verbatim_model::Role;
use verbatim_protocol::peer::batch::{MAX_STEPS, Point, ReadRange, StepRefusal, Subject};
use verbatim_protocol::peer::plan::NoPlace;
use verbatim_protocol::peer::step::{Read as ReadStep, ResumeTree, TreeEnd};
use verbatim_protocol::peer::walk::Budget;
use verbatim_protocol::peer::walk_answers::PauseWhy;
use verbatim_protocol::peer::{
    CoreRef, Failure, NodeRef, NotRead, Plan, StepFailed, UiaNode, Unanswered,
};

use super::record::Kept;
use super::{Commit, Unnamed};
use crate::features::announcement::dialog::{self, BasicRead, Descendants, NameRead, Text, Words};
use crate::machinery::cx::Cx;
use crate::machinery::failure::{GaveUp, OrEmpty as _};
use crate::machinery::reducer::{Decision, NoDialogText, TextCut};
use crate::machinery::thing::Thing;
use crate::objects::behaviours::{self, Is, Rules};

/// Why a dialog has no text to say.
enum NoText {
    /// The focus's whole job ends, so.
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

/// Reads the text of each dialog `commit` brings into the ancestry with no
/// description of its own, the focus or a walked ancestor, NVDA's
/// `Dialog._get_description` (`NVDAObjects/behaviors.py` 184 to 189), while
/// the job holds the ancestry's nodes, and writes it as its description. The
/// focus's node is `focus`, when found. A dialog whose reads fail, or whose
/// reader ended, is said without its text.
pub(super) async fn read_dialogs(
    cx: &mut Cx,
    commit: &mut Commit<Unnamed>,
    focus: Option<&NodeRef>,
) -> Result<(), GaveUp> {
    let rules = Rules::loaded();
    let wants = |unnamed: &Unnamed| {
        let own = unnamed.read.description().or_empty().cloned();
        behaviours::of(&unnamed.class, &rules).has(Is::Dialog)
            && own.is_none_or(|own| own.trim().is_empty())
    };
    let walked = commit.walked.iter_mut().map(|(unnamed, kept)| {
        let node = match kept {
            Kept::Node(node) => Some(&*node),
            Kept::Unkept => None,
        };
        (unnamed, node)
    });
    let entries = std::iter::once((&mut commit.focus, focus)).chain(walked);
    for (unnamed, node) in entries {
        if !wants(unnamed) {
            continue;
        }
        match text_of(cx, unnamed, node).await {
            Ok(text) if text.is_empty() => {}
            Ok(text) => unnamed.read = unnamed.read.described(text),
            Err(NoText::Dialog(why)) => cx.log(Decision::NoDialogText(why)),
            Err(NoText::Job(why)) => return Err(why),
        }
    }
    Ok(())
}

/// The text of `dialog`, whose node is `node`: NVDA's `getDialogText`, empty
/// when nothing gives text, or the focus in a nested dialog takes it.
///
/// With no node, the dialog is a UI Automation element that the listener
/// read, since the outpost keeps the node of each object it reads: it is
/// found again as the element of its window, which is the dialog only when
/// their identities are one.
async fn text_of(cx: &mut Cx, dialog: &Unnamed, node: Option<&NodeRef>) -> Result<String, NoText> {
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
                cx.log(Decision::DialogTextCut(TextCut::Walk(why)));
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
                let own = match text.node() {
                    NodeRef::Uia(node) => Some(plan.add(ReadRange {
                        subject: Subject::from(node),
                        start: Point::Start,
                        end: Point::End,
                        through: None,
                        trim: false,
                    })),
                    NodeRef::Msaa(_) | NodeRef::Window(_) => None,
                };
                (text.role(), name, basic, own)
            })
            .collect();
        let mut got = cx.ask(about.clone(), plan).await?;
        for (role, name, basic, own) in asked {
            let basic = or_gone(got.get(basic))?;
            let read = basic.as_ref();
            let value = read.and_then(|basic| basic.value().or_empty().cloned());
            let description = read.and_then(|basic| basic.description().or_empty().cloned());
            let own = match own {
                Some(own) => match got.get(own) {
                    Err(StepFailed::Refused(StepRefusal::NoText)) => None,
                    own => or_gone(own)?.map(|own| {
                        if own.truncated {
                            cx.log(Decision::DialogTextCut(TextCut::LongText));
                        }
                        own.text
                    }),
                },
                // TODO(port): the text of an MSAA object's own text model,
                // once text steps take one. An edit field's is its window's,
                // which its proxy gives as its value.
                None if role == Some(Role::EditableText) => value.clone(),
                None => None,
            };
            let words = Words::new(name, value, description, own);
            said.extend(words.said(role));
        }
    }
    Ok(said)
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
