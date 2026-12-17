//! NVDA's last queued focus, `eventHandler.lastQueuedFocusObject`
//! (`eventHandler.py` 40, written at 173 to 183): the reducer's bookkeeping
//! in the queue, written as a focus joins (`docs/design/live-focus.md`,
//! section 6.2). This is the one module that reaches its fields: every
//! reader judges it through a method here, made at the moment of deciding,
//! and none hands the value out, so none can keep it across a wait. A focus
//! that joins writes it through [`LastQueuedFocus::join`] alone, which
//! judges the [`JoinRule`] it joins by in the same call.

use verbatim_model::objects::{EventIds, MsaaIds};
use verbatim_model::{Role, WindowHandle};
use verbatim_protocol::peer::{CoreRef, Identity, Kept, PeerGeneration, Token};

use crate::core::Core;
use crate::features::CaretRead;
use crate::machinery::failure::OrEmpty as _;
use crate::machinery::focus::FocusCommit;
use crate::machinery::reducer::Refusal;

/// The last queued focus: `None` at start and after the listener whose
/// token it held ended. A foreground never empties it, as NVDA's never does
///.
#[derive(Debug, Default)]
pub(crate) struct LastQueuedFocus(Option<(QueuedFocus, FocusCommit)>);

/// A focus that joins, which becomes the last queued focus.
#[derive(Debug)]
pub(crate) enum QueuedFocus {
    /// A UI Automation focus, by the listener's token.
    Element {
        token: CoreRef<Token>,
        root: WindowHandle,
        caret: CaretTarget,
    },
    /// An MSAA focus or a foreground the drain queued, or the object with
    /// the focus of either API that the startup or the desktop's return
    /// queued: its identity as its read gave it, after the list redirect,
    /// `None` when nothing tells it from another; and its role, `None` when
    /// not read.
    Object {
        identity: Option<Identity>,
        root: WindowHandle,
        role: Option<Role>,
        caret: CaretTarget,
    },
}

/// Whether an MSAA caret event goes to the last queued focus, as NVDA's
/// `processGenericWinEvent` judges it by the focus's class
/// (`IAccessibleHandler/__init__.py` 634 to 667; `docs/design/jobs-and-pump.md`,
/// "The caret redirect's exclusions").
// TODO(port): `Ignores` an IAccessible2 object (655 to 660), once a reader
// reads whether an object answers for `IAccessible2`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CaretTarget {
    /// It takes the caret event.
    Takes,
    /// A UI Automation Word document, on which an input method's MSAA
    /// caret events are dropped (#12855, #13098).
    IgnoresWordDocument,
}

impl CaretTarget {
    /// NVDA's choice of `WordDocument` for a UI Automation element
    /// (`NVDAObjects/UIA/__init__.py` 1264 to 1273): one that offers the
    /// text pattern, whose class name or window's class is `_WwG` or whose
    /// automation id starts with `UIA_AutomationId_Word_Content`, with the
    /// document role. A read that failed matches nothing, as NVDA's
    /// cached read that raises leaves the class unchosen.
    pub(crate) fn of_element(read: &CaretRead) -> Self {
        let word =
            |name: Result<Option<&String>, _>| name.or_empty().is_some_and(|name| name == WORD);
        let content = read
            .automation_id()
            .or_empty()
            .is_some_and(|id| id.starts_with("UIA_AutomationId_Word_Content"));
        let word = word(read.class_name()) || word(read.window_class()) || content;
        let text_pattern = read.text_pattern().or_empty() == Some(&true);
        if text_pattern && word && read.role().or_empty() == Some(&Role::Document) {
            Self::IgnoresWordDocument
        } else {
            Self::Takes
        }
    }
}

/// Word's document window class.
const WORD: &str = "_WwG";

/// The rule a focus joins by, with what the rule needs of the focus. Each is
/// judged on what Core holds as the focus joins, so an answer from before a
/// read decides nothing.
#[derive(Debug)]
pub(in crate::machinery) enum JoinRule {
    /// A foreground with these event ids: refused by the rules of
    /// [`LastQueuedFocus::drops_foreground`]. NVDA judges them before it
    /// builds the foreground's object (`processForegroundWinEvent`,
    /// `IAccessibleHandler/__init__.py` 843 to 867; `docs/parity/focus-events.md`,
    /// "A focus told while its window's foreground is read").
    Foreground(MsaaIds),
    /// The startup focus: refused if any focus is set. NVDA tests that
    /// before it reads the object (`_setInitialFocus`, `core.py` 422 to 435;
    /// `docs/parity/focus-events.md`, "A focus told while Core reads the
    /// focus itself").
    Startup,
    /// The fake focus, whose job began at the commit `since`: refused if a
    /// focus waits, or one was committed since. NVDA tests the second alone,
    /// before it reads the object (`_fakeFocus`,
    /// `IAccessibleHandler/__init__.py` 991 to 1002; the same parity entry).
    Fake { since: FocusCommit },
    /// A UI Automation focus, judged at its arrival in the step that joins
    /// it, by its tell and [`LastQueuedFocus::uia_repeat`]
    /// ([`judge_focus`](crate::machinery::focus::judge_focus)), as NVDA's
    /// handler judges and queues it in one call (`UIAHandler/__init__.py`
    /// 874 to 958).
    Arrived,
    /// None, as NVDA queues `gainFocus` with no test against a focus queued
    /// meanwhile: an MSAA focus, whose repeat is judged once its object is
    /// read (`processFocusNVDAEvent`, `IAccessibleHandler/__init__.py` 762 to
    /// 783), a menu start (`processMenuStartWinEvent`, 940 to 974) and the
    /// return to the user's desktop (`_handleUserDesktop`, 809 to 813).
    Unjudged,
}

impl LastQueuedFocus {
    /// Makes `queued` the last queued focus of `core`, if `rule` allows it
    /// on what `core` holds now, or says why not. It takes `core` and not
    /// the record, since the fake focus's rule reads the queue and the
    /// commits too, which own those facts.
    pub(in crate::machinery) fn join(
        core: &mut Core,
        queued: QueuedFocus,
        rule: &JoinRule,
    ) -> Result<(), Refusal> {
        let last = &core.queue.last_focus;
        let refused = match rule {
            JoinRule::Foreground(ids) => last.drops_foreground(*ids),
            JoinRule::Startup => last.is_set().then_some(Refusal::FocusTold),
            JoinRule::Fake { since } => {
                let told = core.queue.focus_waits() || !core.focus.still_at(since);
                told.then_some(Refusal::FocusTold)
            }
            JoinRule::Arrived | JoinRule::Unjudged => None,
        };
        if let Some(why) = refused {
            return Err(why);
        }
        let after = core.focus.this_commit();
        core.queue.last_focus.write(queued, after);
        Ok(())
    }

    /// Writes `queued`, as `_trackFocusObject` writes it as a focus is
    /// queued (`eventHandler.py` 173 to 183). `after` is the commit held as
    /// it is written, so that a later event tells whether any focus was
    /// committed since.
    // TODO(port): not below the lock screen while Windows is locked
    // (177 to 183), once Core keeps the lock record.
    fn write(&mut self, queued: QueuedFocus, after: FocusCommit) {
        self.0 = Some((queued, after));
    }

    /// The focus, without the commit it was written after.
    fn focus(&self) -> Option<&QueuedFocus> {
        self.0.as_ref().map(|(focus, _)| focus)
    }

    /// The listener of `generation` ended: a token of it goes, so no record
    /// names an ended generation's id.
    pub(crate) fn listener_ended(&mut self, generation: PeerGeneration) {
        if let Some(QueuedFocus::Element { token, .. }) = self.focus()
            && token.object().of() == generation
        {
            self.0 = None;
        }
    }

    /// Whether a UI Automation focus whose tell found `kept` repeats it:
    /// it is an element that still has the keyboard focus
    /// (`UIAHandler/__init__.py` 902 to 922). A read with no answer is no
    /// repeat, as NVDA's `COMError` drops nothing.
    pub(crate) fn uia_repeat(&self, kept: &Kept) -> bool {
        match self.focus() {
            Some(QueuedFocus::Element { token, .. }) => kept.of(token) == Some(Ok(true)),
            None | Some(QueuedFocus::Object { .. }) => false,
        }
    }

    /// Whether an MSAA object read as `identity` repeats it, NVDA's
    /// `isDuplicateIAccessibleEvent` (`NVDAObjects/IAccessible/__init__.py`
    /// 863 to 872), judged by the built [`Identity::repeats`].
    pub(crate) fn repeated_by(&self, identity: Option<&Identity>) -> bool {
        let last = match self.focus() {
            Some(QueuedFocus::Object { identity, .. }) => identity.as_ref(),
            None | Some(QueuedFocus::Element { .. }) => None,
        };
        match (last, identity) {
            (Some(last), Some(identity)) => identity.repeats(last),
            (None, _) | (_, None) => false,
        }
    }

    /// Why it drops a foreground with the event ids `ids`, if it does
    /// (`processForegroundWinEvent`, `IAccessibleHandler/__init__.py` 843 to
    /// 867): its window is under the foreground's, which for a window in
    /// front is its own top-level window; or it is an MSAA object with those
    /// event ids.
    pub(crate) fn drops_foreground(&self, ids: MsaaIds) -> Option<Refusal> {
        let (root, same) = match self.focus() {
            None => return None,
            Some(QueuedFocus::Element { root, .. }) => (*root, false),
            Some(QueuedFocus::Object { identity, root, .. }) => (
                *root,
                identity.as_ref().and_then(Identity::event_ids) == Some(ids.event_ids()),
            ),
        };
        if root == ids.window {
            Some(Refusal::FocusWithin)
        } else if same {
            Some(Refusal::SameIds)
        } else {
            None
        }
    }

    /// The MSAA object whose events the limiter always keeps, by its event
    /// ids (`IAccessibleHandler/__init__.py` 1025 to 1031).
    pub(crate) fn always_allowed(&self) -> Option<EventIds> {
        match self.focus() {
            Some(QueuedFocus::Object {
                identity: Some(identity),
                ..
            }) => identity.event_ids(),
            None
            | Some(QueuedFocus::Element { .. } | QueuedFocus::Object { identity: None, .. }) => {
                None
            }
        }
    }

    /// Whether it is an MSAA menu or menu item, so a menu start after a
    /// valid focus needs no handling (`processMenuStartWinEvent`,
    /// `IAccessibleHandler/__init__.py` 951 to 958).
    pub(crate) fn is_menu(&self) -> bool {
        match self.focus() {
            Some(QueuedFocus::Object { role, .. }) => {
                matches!(role, Some(Role::Menu | Role::MenuItem))
            }
            None | Some(QueuedFocus::Element { .. }) => false,
        }
    }

    /// Whether one is set.
    pub(crate) const fn is_set(&self) -> bool {
        self.0.is_some()
    }

    /// Where an MSAA caret event goes, with the commit held as it was
    /// queued, `None` when none is queued.
    pub(crate) fn caret_target(&self) -> Option<(CaretTarget, FocusCommit)> {
        self.0.as_ref().map(|(focus, after)| match focus {
            QueuedFocus::Element { caret, .. } | QueuedFocus::Object { caret, .. } => {
                (*caret, after.clone())
            }
        })
    }

    /// Makes `queued` the last queued focus of `core` by no rule, for a test.
    #[cfg(test)]
    pub(crate) fn set(core: &mut Core, queued: QueuedFocus) {
        Self::join(core, queued, &JoinRule::Unjudged).expect("no rule refuses");
    }

    /// Joins `queued` as the fake focus whose job began at `since`, for a
    /// test.
    #[cfg(test)]
    pub(crate) fn join_fake(
        core: &mut Core,
        queued: QueuedFocus,
        since: FocusCommit,
    ) -> Result<(), Refusal> {
        Self::join(core, queued, &JoinRule::Fake { since })
    }

    /// Its element's id, for a test.
    #[cfg(test)]
    pub(crate) fn element_id(&self) -> Option<verbatim_protocol::peer::Id> {
        match self.focus() {
            Some(QueuedFocus::Element { token, .. }) => Some(token.id()),
            None | Some(QueuedFocus::Object { .. }) => None,
        }
    }

    /// It, for a test.
    #[cfg(test)]
    pub(crate) fn shown(&self) -> String {
        match self.focus() {
            None => "none".to_owned(),
            Some(QueuedFocus::Element { token, .. }) => format!("element {:?}", token.id()),
            Some(QueuedFocus::Object { identity, .. }) => format!("object {identity:?}"),
        }
    }
}
