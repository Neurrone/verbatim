//! The read of a focus and its ancestry, before it is committed.

use std::marker::PhantomData;

use verbatim_model::property::TextSummary;
use verbatim_protocol::peer::batch::Subject;
use verbatim_protocol::peer::step::{
    Ancestors, CrossingWalkAnswer, Found, Read as ReadStep, ReadNode,
};
use verbatim_protocol::peer::walk::UpBy;
use verbatim_protocol::peer::walk_answers::CrossingWalkEnd;
use verbatim_protocol::peer::{Failure, Handle, NodeRef, Plan, StepFailed, property_set, props};

use super::dialogs::read_dialogs;
use super::kept::text_subject;
use super::record::{Kept, MOST_ANCESTORS};
use super::{Commit, NodeFound, Ran, Unnamed, commit_and_run, pumped_watch};
use crate::features::{ControlRead, ControlReadFields, EnteredRead};
use crate::machinery::cx::Cx;
use crate::machinery::failure::GaveUp;
use crate::machinery::failure::OrEmpty as _;

property_set! {
    /// What an MSAA focus's window is asked when no verdict on it stands.
    pub(super) struct ProviderRead, ProviderReadFields { provider: props::UiaProvider }
}

property_set! {
    /// What a focus with text is read with as it is committed: its
    /// [`ControlRead`] and its
    /// [`FocusTextRead`](crate::features::FocusTextRead) in one step, so that the
    /// reader reads a field both judge once, as a classic edit's
    /// `accState`, which its states and its text's read both take. Asked
    /// only here; [`CommitRead::split`] names each field, so a field added
    /// to [`ControlRead`] fails to compile until it is added here.
    struct CommitRead, CommitReadFields {
        name: props::Name,
        role: props::Role,
        value: props::Value,
        states: props::States,
        description: props::Description,
        keyboard_shortcut: props::KeyboardShortcut,
        position_in_set: props::PositionInSet,
        set_size: props::SetSize,
        level: props::Level,
        is_content: props::IsContent,
        system_menu: props::SystemMenu,
        window_class: props::WindowClass,
        text_pattern: props::HasTextPattern,
        class_name: props::ClassName,
        automation_id: props::AutomationId,
        client_children: props::ClientChildCount,
        text: props::TextSummary,
    }
}

impl CommitRead {
    /// The control's read, and what its text says, none for a focus with
    /// no text or whose text's read failed, as a property's failed read
    /// says nothing.
    fn split(self) -> (ControlRead, Option<TextSummary>) {
        let CommitReadFields {
            name,
            role,
            value,
            states,
            description,
            keyboard_shortcut,
            position_in_set,
            set_size,
            level,
            is_content,
            system_menu,
            window_class,
            text_pattern,
            class_name,
            automation_id,
            client_children,
            text,
        } = self.into_fields();
        let control = ControlRead::new(ControlReadFields {
            name,
            role,
            value,
            states,
            description,
            keyboard_shortcut,
            position_in_set,
            set_size,
            level,
            is_content,
            system_menu,
            window_class,
            text_pattern,
            class_name,
            automation_id,
            client_children,
        });
        (control, text.or_empty())
    }
}

/// The focus's read in a commit's plan: with its text where a text step
/// reads its node, else alone: no plain window's, and no `IAccessible2`
/// object's until the `IAccessible2` text item.
enum FocusStep {
    WithText(Handle<ReadNode<CommitRead>>),
    Alone(Handle<ReadNode<ControlRead>>),
}

/// The ancestry a walk that read none commits, by its failure, one arm each
/// (`docs/design/live-focus.md`, section 6.4): the focus's own parent read
/// with no window to go on from, as NVDA's chain goes on to the desktop,
/// commits no ancestors; a due passed ends the job with nothing committed,
/// `None`; anything else is a broken rule, which ends it logged.
pub(super) fn read_no_ancestry<S, N>(
    failed: StepFailed,
) -> Result<Option<CrossingWalkAnswer<S, N>>, GaveUp> {
    match failed {
        StepFailed::NotThere | StepFailed::Failed(Failure::Call(_)) => {
            Ok(Some(CrossingWalkAnswer {
                nodes: Vec::new(),
                end: CrossingWalkEnd::Exhausted,
                probes: Vec::new(),
            }))
        }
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

/// Reads `node`, its text and its ancestors up to the ancestry held, and
/// commits it, as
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
        let read = if text_subject(&node).is_ok() {
            FocusStep::WithText(plan.add(ReadStep::of(Subject::from(&node)).with_node()))
        } else {
            FocusStep::Alone(plan.add(ReadStep::of(Subject::from(&node)).with_node()))
        };
        let ancestry = plan.add(Ancestors::<EnteredRead> {
            start: Subject::from(&node),
            up: UpBy::Container,
            include_start: false,
            stop: held.stop(MOST_ANCESTORS),
            set: PhantomData,
        });
        let mut got = cx.ask(&node, plan).await?;
        let (found, text) = match read {
            FocusStep::WithText(read) => {
                let Found {
                    node,
                    window,
                    identity,
                    read,
                } = got.get(read)?;
                let (read, text) = read.split();
                let found = Found {
                    node,
                    window,
                    identity,
                    read,
                };
                (found, text)
            }
            FocusStep::Alone(read) => (got.get(read)?, None),
        };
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
        let walked = ancestry.nodes.into_iter().map(|found| {
            let node = Kept::Node(found.node.clone());
            (Unnamed::of(found), node)
        });
        let mut commit = Commit {
            focus: Unnamed::of(found),
            text,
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
