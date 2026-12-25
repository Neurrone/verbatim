//! The search for the node of a focus the listener read: what each read of the
//! outpost's found, and the search made again for a focus whose program
//! stopped answering.

use verbatim_model::WindowHandle;
use verbatim_protocol::peer::batch::Subject;
use verbatim_protocol::peer::step::Read as ReadStep;
use verbatim_protocol::peer::{
    CoreRef, Identity, NodeRef, NotRead, StepFailed, UiaNode, Unanswered,
};

use super::record::{CaretFocus, FocusNode, SoughtFocus};
use crate::machinery::cx::Cx;
use crate::machinery::failure::GaveUp;
use crate::machinery::thing::Thing;

/// What the outpost's reads found of the focus a job commits.
#[derive(Debug)]
pub(super) enum NodeFound {
    /// Its node.
    Node(NodeRef),
    /// No node: its program reports another element focused and its window's
    /// element is another too, or the reads failed.
    Unfound,
    /// No node, since its program stopped answering as its window's element
    /// was read: the focus is committed and said without its text, and a caret
    /// key asks for that element again.
    Unanswered,
    /// No node, since the reader asked ended: the focus is committed
    /// detached, so that the program's new outpost attaches it again.
    ReaderEnded,
}

impl NodeFound {
    /// What a read of the outpost's, `found`, gives of the element told by
    /// `own`: its node only when the two are one. A program that does not
    /// respond, or that the user left, ends the job (ADR 0001, "A focus read
    /// is complete or nothing").
    pub(super) fn of(
        own: Option<&Identity>,
        found: Result<(Option<Identity>, NodeRef, ()), NotRead>,
    ) -> Result<Self, GaveUp> {
        match found {
            Ok((identity, node, ())) => Ok(match (&identity, own) {
                (Some(found), Some(own)) if found.is(own) => Self::Node(node),
                _ => Self::Unfound,
            }),
            Err(NotRead::Unanswered(why @ (Unanswered::NotResponding | Unanswered::Left))) => {
                Err(why.into())
            }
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

/// The element of `window`, asked of the program `about` names, when it is the
/// focus told as `own`. A program that stops answering here loses only the
/// focus's node: by now the focus is read whole, and NVDA has set its focus
/// object before it reads any text of it (`eventHandler.py` 386).
pub(super) async fn by_window(
    cx: &mut Cx,
    about: Thing,
    own: &Identity,
    window: WindowHandle,
) -> Result<NodeFound, GaveUp> {
    let window = Subject::<CoreRef<UiaNode>>::window(window);
    let found = cx
        .ask(about, ReadStep::<()>::of(window).with_node())
        .await
        .map(|found| (found.identity, found.node, found.read));
    if matches!(found, Err(NotRead::Unanswered(Unanswered::NotResponding))) {
        return Ok(NodeFound::Unanswered);
    }
    NodeFound::of(Some(own), found)
}

impl Cx {
    /// The node a caret key of `focus` reads: the one held, or, of a focus
    /// whose program stopped answering before its node was found, its window's
    /// element, asked for again. `None` when it cannot be found, or when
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
        let found = by_window(self, sought.asked(), own, window).await?;
        Ok(match found {
            NodeFound::Node(node) => self.found(&sought, Some(node)),
            // It answered: the window is no longer the focus's.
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
