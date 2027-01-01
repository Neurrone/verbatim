//! The search for the node of a focus the listener read: what each read of the
//! outpost's found, and the search made again for a focus whose program
//! stopped answering, which no job waits for.

use verbatim_model::{TraceId, WindowHandle};
use verbatim_protocol::peer::batch::Subject;
use verbatim_protocol::peer::plan::focus_of;
use verbatim_protocol::peer::step::Read as ReadStep;
use verbatim_protocol::peer::{
    Asks as _, CoreRef, Identity, NodeRef, NotRead, StepFailed, UiaNode, Unanswered,
};

pub(super) use super::record::SoughtFocus;
use super::record::{FocusHandle, FocusNode};
use crate::control_behaviours::behaviours::{Is, Judged};
use crate::features::editable_text::selection;
use crate::machinery::commands_and_events::event_data::{
    DescriptionChange, NameChange, On, StateChange, ValueChange,
};
use crate::machinery::commands_and_events::event_data::{kept_behaviours, reported};
use crate::machinery::cx::Cx;
use crate::machinery::jobs::failure::GaveUp;
use crate::machinery::processes::question_subject::Thing;
use crate::machinery::reducer::Shared;
use crate::machinery::reducer::started::place_of_window;
use verbatim_control_protocol::JobPlace;

/// What the outpost's reads found of the focus a job commits.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(super) enum NodeFound {
    /// Its node.
    Node(#[serde(with = "crate::machinery::saved::held")] NodeRef),
    /// No node: its program reports another element focused and its window's
    /// element is another too, or the reads failed.
    Unfound,
    /// No node, since its program stopped answering before it was found: the
    /// focus is committed and said without its text, and any key pressed in it,
    /// or its being told again, looks for it again
    /// ([`Shared::look_again`](crate::machinery::reducer::Shared::look_again)).
    Unanswered,
    /// No node, since the reader asked ended: the focus is committed
    /// detached, so that the program's new outpost attaches it again.
    ReaderEnded,
}

/// A program's focused element as a read of the outpost's gave it: its identity, its
/// node and nothing else.
pub(super) type ProgramFocus = Result<(Option<Identity>, NodeRef, ()), NotRead>;

impl NodeFound {
    /// What a read of the outpost's, `found`, gives of the element told by
    /// `own`: its node only when the two are one. A program that stops answering
    /// here loses only the focus's node, which is looked for again by `own`:
    /// by now the listener has read the focus whole, and NVDA has set its focus
    /// object before it reads any text of it (`eventHandler.py` 386; ADR 0001,
    /// "A focus is said once it is read whole"). A program that the user left
    /// ends the job.
    pub(super) fn of(own: Option<&Identity>, found: ProgramFocus) -> Result<Self, GaveUp> {
        match found {
            Ok((found, node, ())) if Identity::same(found.as_ref(), own) => Ok(Self::Node(node)),
            Err(NotRead::Unanswered(why @ Unanswered::Left)) => Err(why.into()),
            Err(NotRead::Unanswered(Unanswered::NotResponding)) => Ok(match own {
                Some(_) => Self::Unanswered,
                // With no identity, no element could be shown to be it.
                None => Self::Unfound,
            }),
            Err(NotRead::Unanswered(Unanswered::ReaderEnded)) => Ok(Self::ReaderEnded),
            Ok(_)
            | Err(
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

/// The committed focus, as a caret key is bound to it: found, or still looked
/// for, which only [`Cx::caret_node`] tells apart, so that no job reads the one
/// without looking for the other.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct CaretFocus(#[serde(with = "crate::machinery::saved::held")] FocusHandle);

impl CaretFocus {
    /// `focus`, `None` when it has no node to read or to look for.
    pub(super) fn of(focus: FocusHandle) -> Option<Self> {
        let caret = focus.sought().is_some() || focus.node().is_some();
        caret.then_some(Self(focus))
    }

    /// Whether its node is still looked for.
    pub(crate) fn is_sought(&self) -> bool {
        self.0.sought().is_some()
    }

    /// Its window, for the entry of a job bound to it.
    pub(crate) fn started_place(&self) -> JobPlace {
        self.0.started_place()
    }
}

impl FocusHandle {
    /// The focus as a caret key reads it, `None` when it has no node to read
    /// or to look for.
    #[must_use]
    pub fn caret_focus(&self) -> Option<CaretFocus> {
        CaretFocus::of(self.clone())
    }
}

/// Which element a search asks for: the program's focused one first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Asked {
    /// The program's focus.
    Focus,
    /// The element of the focus's own window.
    Window,
}

/// What a request of the search made again found.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(super) struct Searched {
    #[serde(with = "crate::machinery::saved::held")]
    sought: SoughtFocus,
    asked: Asked,
    found: NodeFound,
}

impl Shared {
    /// Looks again for the node of the committed focus, when its program stopped
    /// answering before it was found and no search for it is out: for a key
    /// pressed in it that is no command, or for the focus told again, on whose
    /// trace `trace` it is asked. No job waits for the answer, as NVDA asks
    /// nothing for such a key: however long the program is silent, a command and
    /// a focus elsewhere run at once, and that focus's commit ends the search.
    pub(in crate::machinery) fn look_again(&mut self, trace: TraceId) {
        if let Some(sought) = self.core.focus().to_search() {
            self.search(trace, sought, Asked::Focus);
        }
    }

    /// Asks for the element `asked` says, as the search for `sought`.
    fn search(&mut self, trace: TraceId, sought: SoughtFocus, asked: Asked) {
        let window = sought.control().window();
        let (about, window) = (Thing::from(window), window.handle);
        let answered = move |found: Result<_, NotRead>| {
            // One the user left has no answer either.
            let found = NodeFound::of(Some(sought.control().told_by()), found);
            let found = found.unwrap_or(NodeFound::Unanswered);
            let searched = Searched {
                sought,
                asked,
                found,
            };
            super::Job(super::Kind::Searched(searched)).into()
        };
        let ticket = match asked {
            Asked::Focus => self.call(trace, about, focus_of::<()>(), |found| {
                answered(found.map(|found| (found.identity, found.node, found.read)))
            }),
            Asked::Window => {
                let window = Subject::<CoreRef<UiaNode>>::window(window);
                let read = ReadStep::<()>::of(window).with_node().prepare();
                self.call(trace, about, read, |found| {
                    answered(found.map(|found| (found.identity, found.node, found.read)))
                })
            }
        };
        (self.core.holders).change(|all| all.focus.searched_by(Some(ticket)));
    }
}

impl Searched {
    /// The window of the focus it was asked for.
    pub(super) const fn place(&self) -> JobPlace {
        place_of_window(self.sought.control().window())
    }

    /// Holds what was found while the focus is still sought, or asks for the
    /// next element. Its ticket goes with the next commit, so another's focus is
    /// never reached.
    pub(super) async fn run(self, mut cx: Cx) -> Result<(), GaveUp> {
        let Self {
            sought,
            asked,
            found,
        } = self;
        match found {
            NodeFound::Node(node) => {
                if let Some(node) = cx.found(&sought, Some(node))
                    && says_changes(&mut cx) == Says::Text
                {
                    return selection::hold(&mut cx, &node).await;
                }
            }
            NodeFound::Unfound => {
                let window = sought.control().window().handle;
                let above = cx.read(|core| core.focus().window_above());
                if asked == Asked::Focus && above != Some(window) {
                    cx.with_turn(true, |shared, turn| {
                        let trace = turn.borrow().trace();
                        shared.search(trace, sought, Asked::Window);
                    });
                } else {
                    // It answered: neither is the focus.
                    cx.found(&sought, None);
                }
            }
            NodeFound::Unanswered | NodeFound::ReaderEnded => {
                cx.with(true, |shared| {
                    (shared.core.holders).change(|all| all.focus.searched_by(None));
                });
            }
        }
        Ok(())
    }
}

/// What a focus found late says of the keys pressed in it before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Says {
    /// Its changes, each compared with what was said.
    Changes,
    /// Nothing until its text's next change, its selection being held.
    Text,
}

/// Compares what was said of the focus, found late and watched now, with what it
/// is, by the events its program may have told before the watch; an edit field
/// is told by its caret instead, once its selection is held. A key pressed in it
/// has gone already: a check box ticked by it says "checked" from whichever of
/// the two comes first, and once.
fn says_changes(cx: &mut Cx) -> Says {
    let Some(handle) = cx.read(|core| core.focus().handle()) else {
        return Says::Changes;
    };
    let on = || On::Focus(handle.clone());
    let behaviours = kept_behaviours(cx, on().ancestry_entry());
    let edit = behaviours.and_then(Judged::known);
    if edit.is_some_and(|behaviours| behaviours.has(Is::EditableText)) {
        return Says::Text;
    }
    // Nothing was said that these could have changed.
    if reported(cx, &on()).is_none_or(|said| said.is_empty()) {
        return Says::Changes;
    }
    cx.raise::<StateChange>(on());
    cx.raise::<NameChange>(on());
    cx.raise::<ValueChange>(on());
    cx.raise::<DescriptionChange>(on());
    Says::Changes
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
        let CaretFocus(focus) = focus;
        let Some(sought) = focus.sought() else {
            return Ok(focus.node());
        };
        if !self.still(&sought) {
            return Ok(None);
        }
        // The key before this one may have found it.
        if let Some(node) = self.read(|core| core.focus().node()) {
            return Ok(Some(node));
        }
        // This search takes the place of one that is out for a key before it.
        self.with(true, |shared| {
            (shared.core.holders).change(|all| all.focus.searched_by(None));
        });
        let (own, window) = (sought.control().told_by(), sought.control().window());
        let mut found = by_focus(self, window.into(), Some(own)).await?;
        if matches!(found, NodeFound::Unfound) {
            let above = self.read(|core| core.focus().window_above());
            found = by_window(self, window.into(), own, window.handle, above).await?;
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
