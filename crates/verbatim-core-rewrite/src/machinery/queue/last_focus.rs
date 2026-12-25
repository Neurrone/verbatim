//! NVDA's last queued focus, `eventHandler.lastQueuedFocusObject`
//! (`eventHandler.py` 40, written at 173 to 183): the reducer's bookkeeping in
//! the queue, written as a focus joins.
//! This is the one module that reaches its fields: every reader judges
//! it through a method here, made at the moment of deciding, and none hands the
//! value out, so none can keep it across a wait. A focus joins through
//! [`Shared::join_focus`] alone, which judges it, writes it and queues its job
//! in one call.

mod arrival;

use verbatim_model::objects::{EventIds, MsaaIds};
use verbatim_model::{Role, WindowHandle};
use verbatim_protocol::cause::Cause;
use verbatim_protocol::peer::step::Found;
use verbatim_protocol::peer::{
    CoreRef, EventKind, Identity, NodeApi, NodeRef, NodeWindow, PeerGeneration, Token, Told,
    UiaFocusTell,
};

use crate::core::Core;
use crate::features::CandidateRead;
use crate::machinery::acceptance::{Background, Requested};
use crate::machinery::failure::OrEmpty as _;
use crate::machinery::focus::{Focus, Instance, Job};
use crate::machinery::kinds::Kind;
use crate::machinery::reducer::{Decision, Refusal, Shared};
use crate::objects::behaviours::ClassRead;

/// The last queued focus, with which focus it is: `None` at start and after a
/// retake that found none. A foreground never empties it, as NVDA's never
/// does.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct LastQueuedFocus(Option<(Instance, QueuedFocus)>);

/// The last queued focus as an MSAA caret event was sent to it, what the event
/// carries, as NVDA queues `caret` on the object itself.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct SentTo {
    instance: Instance,
    /// `None` when nothing tells it from another.
    identity: Option<Identity>,
}

impl SentTo {
    pub(in crate::machinery) const fn identity(&self) -> Option<&Identity> {
        self.identity.as_ref()
    }

    /// Whether the committed focus, `focus` its record, is the control the
    /// event was sent to: the one rule by which the event runs and by which
    /// [`Cx::event_waits`] finds it.
    ///
    /// NVDA asks whether the object `is` its focus object, which a queued focus
    /// always becomes at its turn. Here one whose read fails is refused and
    /// the focus before it stays, so that focus, when it is the same control,
    /// answers for it; and any other never does.
    ///
    /// [`Cx::event_waits`]: crate::machinery::cx::Cx::event_waits
    pub(in crate::machinery) fn is_focus(&self, focus: &Focus) -> bool {
        focus.is_control(self.instance, self.identity.as_ref())
    }
}

/// A focus that joined. Private to this file, so that only the join makes
/// one.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
enum QueuedFocus {
    /// A UI Automation focus, by the listener's token: only
    /// [`arrival::judge`] makes one.
    Element {
        #[serde(with = "crate::machinery::saved::held")]
        token: CoreRef<Token>,
        identity: Identity,
        root: WindowHandle,
        caret: CaretTarget,
    },
    /// An object Core read.
    Object(QueuedObject),
    /// One whose job gave up, as a program that stopped answering ends it, so
    /// that nothing of it was committed: told again it is no repeat, unless the
    /// same control is the committed focus. NVDA has no such one, since each
    /// focus it queues becomes its focus object. It answers all else as
    /// before.
    GaveUp(QueuedObject),
}

impl QueuedFocus {
    /// It as an object with its identity, which names no listener's token.
    fn into_object(self) -> QueuedObject {
        match self {
            Self::Element {
                identity,
                root,
                caret,
                token: _,
            } => QueuedObject {
                identity: Some(identity),
                root,
                role: None,
                caret,
            },
            Self::Object(object) | Self::GaveUp(object) => object,
        }
    }
}

/// An object Core read, to be queued as a focus: an MSAA focus, a menu
/// start's menu or a foreground the drain chose, or the object with the
/// focus, of either API, that the startup, the fake focus, the desktop's
/// return or the retake read; or a UI Automation focus whose listener ended.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct QueuedObject {
    /// Its identity as its read gave it, after the list redirect, `None`
    /// when nothing tells it from another.
    identity: Option<Identity>,
    /// Its top-level window.
    root: WindowHandle,
    /// Its role, `None` when not read.
    role: Option<Role>,
    /// Whether it takes MSAA caret events.
    caret: CaretTarget,
}

impl QueuedObject {
    /// `object` as its read gave it, in the top-level window `root`.
    pub(crate) fn of(
        object: &Found<CandidateRead>,
        root: WindowHandle,
        caret: CaretTarget,
    ) -> Self {
        Self {
            identity: object.identity.clone(),
            root,
            role: object.read.role().or_empty().copied(),
            caret,
        }
    }

    /// One that nothing tells from another, for a test.
    #[cfg(test)]
    pub(crate) fn unnamed(root: WindowHandle, role: Option<Role>, caret: CaretTarget) -> Self {
        Self {
            identity: None,
            root,
            role,
            caret,
        }
    }

    /// The same, told from others by `identity`, for a test.
    #[cfg(test)]
    pub(crate) fn with_identity(self, identity: Identity) -> Self {
        Self {
            identity: Some(identity),
            ..self
        }
    }
}

/// Whether an MSAA caret event goes to the last queued focus, as NVDA's
/// `processGenericWinEvent` judges it by the focus's class
/// (`IAccessibleHandler/__init__.py` 634 to 667).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) enum CaretTarget {
    /// The focus is an element, and nobody has asked yet whether it is an
    /// `IAccessible2` object too, which its nearest window, this one, answers
    /// for. The first MSAA caret event sent to it asks.
    Unasked(Box<NodeWindow>),
    /// What it does with one.
    Judged(CaretEvents),
}

/// What a focus does with an MSAA caret event.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum CaretEvents {
    /// It takes the caret event.
    Takes,
    /// A UI Automation Word document, on which an input method's MSAA
    /// caret events are dropped (#12855, #13098).
    IgnoresWordDocument,
    /// An `IAccessible2` object, which raises caret events of its own (655 to
    /// 660), or an element whose nearest window's own object is one. The MSAA
    /// caret can move first:
    /// a browser moves it as it draws it, up to 60 ms before the text a reader
    /// is given has the new caret, so a caret key's wait that took the event
    /// read the line the caret had left.
    IgnoresIa2,
}

impl CaretEvents {
    /// Whether the object `node` takes one.
    pub(crate) const fn of_object(node: &NodeRef) -> Self {
        match NodeApi::of_held(node) {
            NodeApi::Ia2 => Self::IgnoresIa2,
            NodeApi::Uia | NodeApi::Msaa | NodeApi::Window => Self::Takes,
        }
    }

    /// Why one is refused, if it is.
    pub(crate) const fn refusal(self) -> Option<Refusal> {
        match self {
            Self::Takes => None,
            Self::IgnoresWordDocument => Some(Refusal::WordDocument),
            Self::IgnoresIa2 => Some(Refusal::Ia2Focus),
        }
    }
}

impl CaretTarget {
    /// Whether the element read or told as `class`, whose nearest window is
    /// `window`, takes one.
    pub(crate) fn of_element(class: &ClassRead, window: Option<&NodeWindow>) -> Self {
        match window {
            _ if class.is_word_document() => Self::Judged(CaretEvents::IgnoresWordDocument),
            Some(window) => Self::Unasked(Box::new(window.clone())),
            None => Self::Judged(CaretEvents::Takes),
        }
    }

    /// What it was judged to do, `None` while it is not asked, for a test.
    #[cfg(test)]
    pub(crate) const fn judged(&self) -> Option<CaretEvents> {
        match self {
            Self::Judged(does) => Some(*does),
            Self::Unasked(_) => None,
        }
    }

    /// Whether the object `node`, which is no element, takes one.
    pub(crate) const fn of_object(node: &NodeRef) -> Self {
        Self::Judged(CaretEvents::of_object(node))
    }
}

/// A focus to join, with all that its join judges, so that no answer from
/// before a read can be handed in.
#[derive(Debug)]
pub(in crate::machinery) enum Joining {
    /// A UI Automation focus as the listener told it, judged whole by the
    /// join, as NVDA's handler judges and queues it in one call
    /// (`UIAHandler/__init__.py` 874 to 958).
    Arrived {
        tell: UiaFocusTell,
        background: Background,
        requested: Requested,
    },
    /// An object Core read, of `node`, joining by `rule`.
    Drawn {
        rule: JoinRule,
        object: QueuedObject,
        node: NodeRef,
        /// The kind of the event the drain chose it from, `None` for the
        /// object with the focus, which no event named.
        event: Option<EventKind>,
    },
}

/// The rule an object Core read joins by, judged on what Core holds as it
/// joins.
#[derive(Debug)]
pub(in crate::machinery) enum JoinRule {
    /// A foreground with these event ids: refused by the rules of
    /// [`LastQueuedFocus::drops_foreground`]. NVDA judges them before it
    /// builds the foreground's object (`processForegroundWinEvent`,
    /// `IAccessibleHandler/__init__.py` 843 to 867; `docs/parity/focus-events.md`,
    /// "A focus told while its window's foreground is read").
    Foreground(MsaaIds),
    /// None, as NVDA queues `gainFocus` with no test against a focus its
    /// other thread queued while the object was read:
    /// - an MSAA focus, whose repeat is judged once its object is read
    ///   (`processFocusNVDAEvent`, `IAccessibleHandler/__init__.py` 762 to
    ///   783);
    /// - a menu start (`processMenuStartWinEvent`, 940 to 974);
    /// - the startup focus, which tests that no focus is set before it reads
    ///   the object (`_setInitialFocus`, `core.py` 422 to 435);
    /// - the fake focus, which tests that the focus object is the same before
    ///   it reads the object (`_fakeFocus`, `IAccessibleHandler/__init__.py`
    ///   991 to 1002), and an MSAA one by the repeat too;
    /// - the return to the user's desktop (`_handleUserDesktop`, 809 to 813).
    Unjudged,
}

impl Shared {
    /// Queues a focus and makes it the last queued focus, as NVDA's
    /// `queueEvent("gainFocus", ...)`, if its join allows it now; otherwise
    /// neither, and why, for the caller to log.
    pub(in crate::machinery) fn join_focus(
        &mut self,
        joining: Joining,
        cause: Cause,
    ) -> Result<(), Decision> {
        let job = LastQueuedFocus::join(&mut self.core, joining).inspect_err(|why| {
            // The committed focus may be told again as its program answers.
            if matches!(why, Decision::Refused(Refusal::Repeat)) {
                self.look_again(cause.trace());
            }
        })?;
        self.arrive(Kind::Focus, job.into(), (None, None), cause);
        Ok(())
    }
}

impl LastQueuedFocus {
    /// Makes the focus of `joining` the last queued focus of `core`, if what
    /// `core` holds now allows it, and gives its job; or says why not.
    /// Private to this file, so that only [`Shared::join_focus`], which
    /// queues the job, writes a focus.
    fn join(core: &mut Core, joining: Joining) -> Result<Job, Decision> {
        let last = &core.queue.last_focus;
        let (instance, queued, job) = match joining {
            Joining::Arrived {
                tell,
                background,
                requested,
            } => {
                let Told::Element { token, .. } = &tell.element else {
                    // A follow's focus, which only its watch takes.
                    return Err(Decision::Refused(Refusal::Followed));
                };
                let token = token.clone();
                let queued =
                    arrival::judge((last, &core.focus), (&tell, &token), background, &requested)?;
                let instance = core.focus.new_instance();
                (instance, queued, Job::of_focus(instance, tell, token))
            }
            Joining::Drawn {
                rule,
                object,
                node,
                event,
            } => {
                let refused = match rule {
                    JoinRule::Foreground(ids) => last.drops_foreground(ids),
                    JoinRule::Unjudged => None,
                };
                if let Some(why) = refused {
                    return Err(Decision::Refused(why));
                }
                let instance = core.focus.new_instance();
                let job = Job::drawn(instance, node, event);
                (instance, QueuedFocus::Object(object), job)
            }
        };
        core.queue.last_focus.write(instance, queued);
        Ok(job)
    }

    /// Writes `queued`, as `_trackFocusObject` writes it as a focus is
    /// queued (`eventHandler.py` 173 to 183).
    // TODO(port): not below the lock screen while Windows is locked
    // (177 to 183), once Core keeps the lock record.
    fn write(&mut self, instance: Instance, queued: QueuedFocus) {
        self.0 = Some((instance, queued));
    }

    /// The focus, without which one it is.
    fn focus(&self) -> Option<&QueuedFocus> {
        self.0.as_ref().map(|(_, focus)| focus)
    }

    /// The listener of `generation` ended: a token of it goes, so no record
    /// names an ended generation's id. Its focus stays, as an object with its
    /// identity, so that the next listener's tell of it is a repeat if it was
    /// committed, before the end or since. One never committed was not said,
    /// and [`Self::uia_repeat`] finds no repeat of it.
    pub(crate) fn listener_ended(&mut self, generation: PeerGeneration) {
        self.0 = self.0.take().map(|(instance, focus)| match focus {
            QueuedFocus::Element { ref token, .. } if token.object().of() == generation => {
                (instance, QueuedFocus::Object(focus.into_object()))
            }
            QueuedFocus::Element { .. } | QueuedFocus::Object(_) | QueuedFocus::GaveUp(_) => {
                (instance, focus)
            }
        });
    }

    /// The job of the focus queued as `gave_up` gave up.
    pub(in crate::machinery) fn gave_up(&mut self, gave_up: Instance) {
        self.0 = self.0.take().map(|(instance, focus)| {
            if instance == gave_up {
                (instance, QueuedFocus::GaveUp(focus.into_object()))
            } else {
                (instance, focus)
            }
        });
    }

    /// The focus was read again and nothing queued: `object`, the committed
    /// focus, is the last queued focus as the focus it was committed as, or
    /// none is when none was found.
    pub(in crate::machinery) fn retaken(core: &mut Core, object: Option<QueuedObject>) {
        let committed = core.focus.instance().zip(object);
        core.queue.last_focus.0 =
            committed.map(|(instance, object)| (instance, QueuedFocus::Object(object)));
    }

    /// Whether the UI Automation focus `tell` repeats it: it is an element
    /// that still has the keyboard focus (`UIAHandler/__init__.py` 902 to
    /// 922). A read with no answer is no repeat, as NVDA's `COMError` drops
    /// nothing. Of an object Core read the listener keeps no element, so the
    /// tell's own keyboard focus answers, once that object is committed and
    /// while it reads the same (`docs/parity/focus-events.md`, "A focus told
    /// again on the object Core read itself").
    // TODO(port): an Excel cell's focus is never a repeat
    // (`shouldAllowDuplicateUIAFocusEvent`, `NVDAObjects/UIA/excel.py` 114).
    fn uia_repeat(&self, tell: &UiaFocusTell, committed: &Focus) -> bool {
        match self.focus() {
            Some(QueuedFocus::Element { token, .. }) => {
                tell.checked.kept.of(token) == Some(Ok(true))
            }
            Some(QueuedFocus::Object(object) | QueuedFocus::GaveUp(object)) => {
                let told = tell.element.identity();
                object.identity.as_ref().is_some_and(|last| last.is(&told))
                    && tell.checked.keyboard_focus == Some(Ok(true))
                    && committed.reads_as(&told, &tell.cached)
            }
            None => false,
        }
    }

    /// Whether an MSAA object read as `identity` repeats it, NVDA's
    /// `isDuplicateIAccessibleEvent` (`NVDAObjects/IAccessible/__init__.py`
    /// 863 to 872), judged by the built [`Identity::repeats`].
    pub(crate) fn repeated_by(&self, identity: Option<&Identity>, committed: &Focus) -> bool {
        let last = match self.focus() {
            Some(QueuedFocus::Object(object)) => object.identity.as_ref(),
            Some(QueuedFocus::GaveUp(object)) => {
                let last = object.identity.as_ref();
                last.filter(|last| committed.is_focus(Some(last)))
            }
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
            Some(
                QueuedFocus::Object(QueuedObject { identity, root, .. })
                | QueuedFocus::GaveUp(QueuedObject { identity, root, .. }),
            ) => (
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
            Some(QueuedFocus::Object(object) | QueuedFocus::GaveUp(object)) => {
                object.identity.as_ref().and_then(Identity::event_ids)
            }
            None | Some(QueuedFocus::Element { .. }) => None,
        }
    }

    /// Whether it is an MSAA menu or menu item, so a menu start after a
    /// valid focus needs no handling (`processMenuStartWinEvent`,
    /// `IAccessibleHandler/__init__.py` 951 to 958). A UI Automation one does
    /// not count, nor does one that nothing names.
    pub(crate) fn is_menu(&self) -> bool {
        match self.focus() {
            Some(QueuedFocus::Object(object) | QueuedFocus::GaveUp(object)) => {
                let msaa = object.identity.as_ref().and_then(Identity::event_ids);
                msaa.is_some() && matches!(object.role, Some(Role::Menu | Role::MenuItem))
            }
            None | Some(QueuedFocus::Element { .. }) => false,
        }
    }

    /// Whether one is set.
    pub(crate) const fn is_set(&self) -> bool {
        self.0.is_some()
    }

    /// Where an MSAA caret event goes, with what the event carries of it,
    /// `None` when none is queued.
    pub(crate) fn caret_target(&self) -> Option<(CaretTarget, SentTo)> {
        self.0.as_ref().map(|(instance, focus)| {
            let (caret, identity) = match focus {
                QueuedFocus::Element {
                    caret, identity, ..
                } => (caret.clone(), Some(identity.clone())),
                QueuedFocus::Object(object) | QueuedFocus::GaveUp(object) => {
                    (object.caret.clone(), object.identity.clone())
                }
            };
            let instance = *instance;
            (caret, SentTo { instance, identity })
        })
    }

    /// The window of the focus `to` was asked what it does with an MSAA caret
    /// event, which is `does`: kept, unless another focus was queued meanwhile.
    pub(in crate::machinery) fn caret_judged(&mut self, to: &SentTo, does: CaretEvents) {
        if let Some((instance, focus)) = &mut self.0
            && *instance == to.instance
        {
            let caret = match focus {
                QueuedFocus::Element { caret, .. } => caret,
                QueuedFocus::Object(object) | QueuedFocus::GaveUp(object) => &mut object.caret,
            };
            *caret = CaretTarget::Judged(does);
        }
    }

    /// Makes `object` the last queued focus of `core` by no rule, for a test.
    #[cfg(test)]
    pub(crate) fn set(core: &mut Core, object: QueuedObject) {
        let instance = core.focus.new_instance();
        let queued = QueuedFocus::Object(object);
        core.queue.last_focus.write(instance, queued);
    }

    /// As [`Self::set`], `object` being the committed focus.
    #[cfg(test)]
    pub(crate) fn set_committed(core: &mut Core, object: QueuedObject) {
        Self::retaken(core, Some(object));
    }

    /// Its element's id, for a test.
    #[cfg(test)]
    pub(crate) fn element_id(&self) -> Option<verbatim_protocol::peer::Id> {
        match self.focus() {
            Some(QueuedFocus::Element { token, .. }) => Some(token.id()),
            None | Some(QueuedFocus::Object(_) | QueuedFocus::GaveUp(_)) => None,
        }
    }

    /// It, for a test.
    #[cfg(test)]
    pub(crate) fn shown(&self) -> String {
        match self.focus() {
            None => "none".to_owned(),
            Some(QueuedFocus::Element { token, .. }) => format!("element {:?}", token.id()),
            Some(QueuedFocus::Object(object) | QueuedFocus::GaveUp(object)) => {
                format!("object {:?}", object.identity)
            }
        }
    }
}
