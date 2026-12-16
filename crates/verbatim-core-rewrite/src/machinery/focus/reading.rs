//! The reads before a focus is committed: its ancestry, and the text of a
//! dialog it enters.

use std::marker::PhantomData;

use verbatim_model::objects::EventIds;
use verbatim_protocol::peer::batch::{MAX_DEPTH, Redirect, Subject, WalkEnd};
use verbatim_protocol::peer::step::{Ancestors, Read as ReadStep, Walked};
use verbatim_protocol::peer::{
    CoreRef, Failure, Identity, MsaaNodeRef, NodeRef, NotRead, Plan, StepFailed, UiaNode,
    Unanswered, property_set, props,
};

use super::record::Kept;
use super::{Commit, NodeFound, Ran, Unnamed, commit_and_run, pumped_watch};
use crate::features::announcement::dialog;
use crate::features::{ControlRead, EnteredRead};
use crate::machinery::cx::Cx;
use crate::machinery::failure::{GaveUp, OrEmpty as _};
use crate::machinery::reducer::{Decision, NoDialogText};
use crate::machinery::thing::Thing;
use crate::objects::behaviours::{self, Is, Rules};

property_set! {
    /// What an MSAA focus's window is asked when no verdict on it stands.
    pub(super) struct ProviderRead, ProviderReadFields { provider: props::UiaProvider }
}

property_set! {
    /// What the live walk for `shouldAllowIAccessibleFocusEvent` reads.
    pub(super) struct StatesRead, StatesReadFields { states: props::States }
}

/// The ancestry a walk that read none commits, by its failure, one arm each
/// (`docs/design/live-focus.md`, section 6.4): the focus's own parent read
/// with no window to go on from, as NVDA's chain goes on to the desktop,
/// commits no ancestors; a due passed ends the job with nothing committed,
/// `None`; anything else is a broken rule, which ends it logged.
pub(super) fn read_no_ancestry<S, N>(failed: StepFailed) -> Result<Option<Walked<S, N>>, GaveUp> {
    match failed {
        StepFailed::NotThere | StepFailed::Failed(Failure::Call(_)) => Ok(Some(Walked {
            ancestors: Vec::new(),
            end: WalkEnd::Top,
            probes: Vec::new(),
        })),
        StepFailed::Failed(Failure::PastDue) => Ok(None),
        StepFailed::Failed(Failure::Defect | Failure::NoUnit) | StepFailed::Refused(_) => {
            Err(failed.into())
        }
    }
}

/// Whether a commit of a node runs ADR 0003's narrow ordering rule, the
/// committed focus's watch pumped when the walk met it: a drawn focus keeps
/// it; [`Cx::focus_now`], NVDA's `executeEvent`, skips it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NarrowRule {
    Kept,
    Skipped,
}

/// Reads `node` and its ancestors up to the ancestry held, and commits it, as
/// NVDA's `doPreGainFocus` reads the focus's ancestors as the event runs
/// (`eventHandler.py` 386, `api.py` 80 to 150): read again when another
/// commit replaced that ancestry during the read or the watch's pump.
pub(super) async fn read_and_commit(
    cx: &mut Cx,
    node: NodeRef,
    narrow: NarrowRule,
) -> Result<(), GaveUp> {
    // Whether this commit tried ran the committed focus's waiting watch
    // items: once per commit tried, as in `gain_element`.
    let mut pumped = false;
    loop {
        let held = cx.read(|core| core.focus.held());
        let mut plan = Plan::new();
        let read = plan.add(ReadStep::<ControlRead>::of(Subject::from(&node)).with_node());
        let ancestry = plan.add(Ancestors::<EnteredRead> {
            subject: Subject::from(&node),
            until: held.until,
            depth: MAX_DEPTH,
            include_subject: false,
            set: PhantomData,
        });
        let mut got = cx.ask(&node, plan).await?;
        let found = got.get(read)?;
        let ancestry = match got.get(ancestry) {
            Ok(ancestry) => ancestry,
            Err(failed) => match read_no_ancestry(failed)? {
                Some(ancestry) => ancestry,
                None => return Ok(()),
            },
        };
        let met = held.held.met(ancestry.end)?;
        if narrow == NarrowRule::Kept
            && !pumped
            && met == Some(0)
            && let Some(mark) = cx.read(pumped_watch)
        {
            pumped = true;
            cx.run_watch_pending(mark.pump()).await;
            if !cx.still(&mark) {
                continue;
            }
        }
        let end = ancestry.end;
        let walked = ancestry.ancestors.into_iter().map(|found| {
            let node = Kept::Node(found.node.clone());
            (Unnamed::of(found), node)
        });
        let mut commit = Commit {
            focus: Unnamed::of(found),
            walked: walked.collect(),
            met,
            end,
            held: held.held,
        };
        read_dialogs(cx, &mut commit, Some(&node)).await?;
        if commit_and_run(cx, NodeFound::Node(node.clone()), commit).await == Ran::Stale {
            // Another focus was committed: its watch is not the one pumped.
            pumped = false;
            continue;
        }
        return Ok(());
    }
}

/// Reads the text of each dialog `commit` brings into the ancestry with no
/// description of its own, the focus or a walked ancestor, NVDA's
/// `Dialog._get_description` (`NVDAObjects/behaviors.py` 184 to 189), in one
/// ask while the job holds the ancestry's nodes, and writes it as its
/// description (`docs/design/live-focus.md`, section 13.5). The focus's
/// node is `focus`, when found. A dialog whose walk fails, or whose reader
/// ended, is said without its text.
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
    let mut entries: Vec<(&mut Unnamed, Option<&NodeRef>)> = Vec::new();
    if wants(&commit.focus) {
        entries.push((&mut commit.focus, focus));
    }
    for (unnamed, kept) in &mut commit.walked {
        if wants(unnamed) {
            let node = match kept {
                Kept::Node(node) => Some(&*node),
                Kept::Unkept => None,
            };
            entries.push((unnamed, node));
        }
    }
    let Some((first, _)) = entries.first() else {
        return Ok(());
    };
    // An ancestry's walk ends at a process boundary, so every entry is served
    // by the focus's program.
    let about = Thing::from(&first.window);
    let mut plan = Plan::new();
    let mut steps = Vec::new();
    for (unnamed, node) in &entries {
        // A node of the outpost, else the MSAA object by its ids, else a
        // UI Automation element the listener read, by its window, which is
        // the dialog only when the window's element is: its identity is
        // checked below. An MSAA dialog the reader did not keep, whose ids
        // name no window, is walked from there too: the window's element
        // never compares equal to it, so it is said without its text.
        let ids = unnamed.identity.as_ref().and_then(Identity::event_ids);
        let (subject, include_subject) = match (node, ids.and_then(EventIds::msaa_ids)) {
            (Some(node), _) => (Subject::<NodeRef>::from(*node), false),
            (None, Some(ids)) => (
                Subject::<MsaaNodeRef>::event(ids, Redirect::No).into(),
                false,
            ),
            (None, None) => (
                Subject::<CoreRef<UiaNode>>::window(unnamed.window.handle).into(),
                true,
            ),
        };
        steps.push((
            plan.add(dialog::walk(subject, include_subject)),
            include_subject,
        ));
    }
    let mut got = match cx.ask(about, plan).await {
        Ok(got) => got,
        Err(why @ (Unanswered::NotResponding | Unanswered::Left)) => return Err(why.into()),
        Err(why @ (Unanswered::NotThere | Unanswered::ReaderEnded | Unanswered::Malformed)) => {
            cx.log(Decision::NoDialogText(NoDialogText::Unread(
                NotRead::Unanswered(why),
            )));
            return Ok(());
        }
    };
    for ((unnamed, _), (step, include_subject)) in entries.into_iter().zip(steps) {
        let tree = match got.get(step) {
            Ok(tree) => tree,
            Err(failed) => {
                cx.log(Decision::NoDialogText(NoDialogText::Unread(NotRead::Step(
                    failed,
                ))));
                continue;
            }
        };
        if include_subject {
            let walked = tree
                .nodes
                .first()
                .and_then(|root| root.node.identity.as_ref());
            let same = match (walked, unnamed.identity.as_ref()) {
                (Some(walked), Some(dialog)) => walked.is(dialog),
                (None | Some(_), None) | (None, Some(_)) => false,
            };
            if !same {
                cx.log(Decision::NoDialogText(NoDialogText::NotTheWindows));
                continue;
            }
        }
        let Some(text) = dialog::text(&tree, include_subject).filter(|text| !text.is_empty())
        else {
            continue;
        };
        unnamed.read = unnamed.read.described(text);
    }
    Ok(())
}
