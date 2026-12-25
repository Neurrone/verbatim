//! The search for the node of a focus the listener read: what each read of the
//! outpost's found, and the search made again for a focus whose program
//! stopped answering.

use verbatim_model::WindowHandle;
use verbatim_protocol::peer::batch::Subject;
use verbatim_protocol::peer::plan::focus_of;
use verbatim_protocol::peer::step::Read as ReadStep;
use verbatim_protocol::peer::{
    CoreRef, Identity, NodeRef, NotRead, StepFailed, UiaNode, Unanswered,
};

use super::record::{CaretFocus, FocusNode, SoughtFocus};
use crate::features::editable_text::selection;
use crate::machinery::cx::Cx;
use crate::machinery::failure::GaveUp;
use crate::machinery::thing::Thing;
use crate::machinery::what::kept_behaviours;
use crate::machinery::what::{DescriptionChange, NameChange, On, StateChange, ValueChange};
use crate::objects::behaviours::{Is, Judged};

/// What the outpost's reads found of the focus a job commits.
#[derive(Debug)]
pub(super) enum NodeFound {
    /// Its node.
    Node(NodeRef),
    /// No node: its program reports another element focused and its window's
    /// element is another too, or the reads failed.
    Unfound,
    /// No node, since its program stopped answering before it was found: the
    /// focus is committed and said without its text, and any key pressed in it,
    /// or its being told again, looks for it again ([`again`]).
    Unanswered,
    /// No node, since the reader asked ended: the focus is committed
    /// detached, so that the program's new outpost attaches it again.
    ReaderEnded,
}

impl NodeFound {
    /// What a read of the outpost's, `found`, gives of the element told by
    /// `own`: its node only when the two are one. A program that stops answering
    /// here loses only the focus's node, which is looked for again by `own`:
    /// by now the listener has read the focus whole, and NVDA has set its focus
    /// object before it reads any text of it (`eventHandler.py` 386; ADR 0001,
    /// "A focus is said once it is read whole"). A program that the user left
    /// ends the job.
    pub(super) fn of(
        own: Option<&Identity>,
        found: Result<(Option<Identity>, NodeRef, ()), NotRead>,
    ) -> Result<Self, GaveUp> {
        match found {
            Ok((identity, node, ())) => Ok(match (&identity, own) {
                (Some(found), Some(own)) if found.is(own) => Self::Node(node),
                _ => Self::Unfound,
            }),
            Err(NotRead::Unanswered(why @ Unanswered::Left)) => Err(why.into()),
            Err(NotRead::Unanswered(Unanswered::NotResponding)) => Ok(match own {
                Some(_) => Self::Unanswered,
                // With no identity, no element could be shown to be it.
                None => Self::Unfound,
            }),
            Err(NotRead::Unanswered(Unanswered::ReaderEnded)) => Ok(Self::ReaderEnded),
            Err(
                NotRead::Unanswered(Unanswered::NotThere | Unanswered::Malformed)
                | NotRead::Step(
                    StepFailed::NotThere | StepFailed::Failed(_) | StepFailed::Refused(_),
                ),
            ) => Ok(Self::Unfound),
        }
    }
}

/// The focus of the program `about` names, when it is the one told as `own`.
pub(super) async fn by_focus(
    cx: &mut Cx,
    about: Thing,
    own: Option<&Identity>,
) -> Result<NodeFound, GaveUp> {
    let found = cx.ask_prepared(about, focus_of::<()>()).await;
    NodeFound::of(
        own,
        found.map(|found| (found.identity, found.node, found.read)),
    )
}

/// The element of `window`, asked of the program `about` names, when it is the
/// focus told as `own`, which the program does not report focused. Not asked
/// when the focus's nearest ancestor is in `window` too, `above` being that
/// one's: then its element is the ancestor's or one above it.
pub(super) async fn by_window(
    cx: &mut Cx,
    about: Thing,
    own: &Identity,
    window: WindowHandle,
    above: Option<WindowHandle>,
) -> Result<NodeFound, GaveUp> {
    if above == Some(window) {
        return Ok(NodeFound::Unfound);
    }
    let window = Subject::<CoreRef<UiaNode>>::window(window);
    let found = cx
        .ask(about, ReadStep::<()>::of(window).with_node())
        .await
        .map(|found| (found.identity, found.node, found.read));
    NodeFound::of(Some(own), found)
}

/// Looks again for the node of a committed focus whose program stopped
/// answering, for a key pressed in it that is no command, or for the focus told
/// again. The key has gone already, so once the focus is found and watched, what
/// is said of it is compared with what it is now, by the events its program may
/// have told before the watch: a check box ticked by this key says "checked"
/// from whichever of the two comes first, and once.
pub(super) async fn again(mut cx: Cx) -> Result<(), GaveUp> {
    let Some(on @ CaretFocus::Sought(_)) = cx.read(|core| core.focus.caret_focus()) else {
        return Ok(());
    };
    let Some(node) = cx.caret_node(on).await? else {
        return Ok(());
    };
    let Some(handle) = cx.read(|core| core.focus.handle()) else {
        return Ok(());
    };
    let on = || On::Focus(handle.clone());
    let behaviours = kept_behaviours(&cx, on().ancestry_entry());
    let edit = behaviours.and_then(Judged::known);
    if edit.is_some_and(|behaviours| behaviours.has(Is::EditableText)) {
        return selection::hold(&mut cx, &node).await;
    }
    cx.raise::<StateChange>(on());
    cx.raise::<NameChange>(on());
    cx.raise::<ValueChange>(on());
    cx.raise::<DescriptionChange>(on());
    Ok(())
}

impl Cx {
    /// The node a caret key of `focus`, or one that selects, reads: the one held, or, of a focus
    /// whose program stopped answering before its node was found, the one looked
    /// for again as its commit did. `None` when it cannot be found, or when
    /// another focus was committed since.
    ///
    /// # Errors
    ///
    /// The request's, which has no answer.
    pub(crate) async fn caret_node(
        &mut self,
        focus: CaretFocus,
    ) -> Result<Option<FocusNode>, GaveUp> {
        let sought = match focus {
            CaretFocus::Found(node) => return Ok(Some(node)),
            CaretFocus::Sought(sought) => sought,
        };
        if !self.still(&sought) {
            return Ok(None);
        }
        // The key before this one may have found it.
        if let Some(node) = self.read(|core| core.focus.node()) {
            return Ok(Some(node));
        }
        let (own, window) = sought.sought();
        let mut found = by_focus(self, sought.asked(), Some(own)).await?;
        if matches!(found, NodeFound::Unfound) {
            let above = self.read(|core| core.focus.window_above());
            found = by_window(self, sought.asked(), own, window, above).await?;
        }
        Ok(match found {
            NodeFound::Node(node) => self.found(&sought, Some(node)),
            // It answered: neither is the focus.
            NodeFound::Unfound => self.found(&sought, None),
            NodeFound::Unanswered | NodeFound::ReaderEnded => None,
        })
    }

    /// Writes what the search for `sought` found, its node, watched, or that
    /// it has none, unless another focus was committed since.
    fn found(&mut self, sought: &SoughtFocus, node: Option<NodeRef>) -> Option<FocusNode> {
        self.with_turn(true, |shared, turn| {
            let trace = turn.borrow().trace();
            shared.found(trace, sought, node)
        })
    }
}
