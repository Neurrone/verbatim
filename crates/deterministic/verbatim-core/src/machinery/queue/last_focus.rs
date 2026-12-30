//! NVDA's last queued focus, `eventHandler.lastQueuedFocusObject`
//! (`eventHandler.py` 40, written at 173 to 183): the reducer's bookkeeping in
//! the queue, written as a focus joins.
//! This is the one module that reaches its fields: every reader judges
//! it through a method here, made at the moment of deciding, and none hands the
//! value out, so none can keep it across a wait. A focus joins through
//! [`Shared::join_focus`] alone, which judges it, writes it and queues its job
//! in one call.

mod arrival;

use std::sync::Arc;

use verbatim_model::objects::{EventIds, MsaaIds};
use verbatim_model::{KeySeq, Role, WindowHandle};
use verbatim_protocol::cause::Cause;
use verbatim_protocol::peer::step::Found;
use verbatim_protocol::peer::{
    CoreRef, EventKind, Identity, MsaaNodeRef, NodeApi, NodeRef, NodeWindow, PeerGeneration, Token,
    UiaFocusTell, WinEvent,
};
use verbatim_protocol::peer::{property_set, props};
use verbatim_rule_types::FocusKind;

use crate::core::Core;
use crate::features::CandidateRead;
use crate::machinery::acceptance::Background;
use crate::machinery::failure::OrEmpty as _;
use crate::machinery::focus::{Focus, Instance, Job, MsaaFocus, WhichControl};
use crate::machinery::gate::CameToFront;
use crate::machinery::kinds::Kind;
use crate::machinery::queue::{Arrival, Awaiting};
use crate::machinery::reducer::{Decision, Refusal, Shared};
use crate::machinery::rules::Generation;
use crate::objects::behaviours::ClassRead;

/// The last queued focus, with which focus it is: `None` at start and after a
/// new listener's retake that found none or one that a rule refused. A
/// foreground never empties it, as NVDA's never does.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct LastQueuedFocus(Option<(Instance, QueuedFocus)>);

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
    /// An object Core read, and whether a later focus may repeat it.
    Object(QueuedObject, Repeatable),
    /// One whose job gave up, as a program that stopped answering ends it, so
    /// that nothing of it was committed: told again it is no repeat, unless the
    /// same control is the committed focus. NVDA has no such one, since each
    /// focus it queues becomes its focus object. It answers all else as
    /// before.
    GaveUp(QueuedObject),
}

/// Whether a later MSAA focus on the same list item, or one that a rule hands on to
/// the control that has the focus, may repeat the last queued focus, which the turn of
/// that later focus then judges by what both read as ([`Focus::repeated`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Repeatable {
    /// While this is the newest key press Core took, as it was when the focus
    /// joined: the one its speech is cut by, so a focus is unsaid only
    /// where no key since could have cut the first.
    Until(KeySeq),
    /// No more: another focus was tried since and did not join
    /// ([`LastQueuedFocus::not_joined`]), another window came to the front, a
    /// listener ended, or the focus is one whose join is not known.
    Ended,
}

/// The last queued focus that an MSAA focus may say again, judged as this one joins: no
/// key and no other focus came between. Its turn judges the rest by what both read as
/// ([`Focus::repeated`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) enum MayRepeat {
    /// None: something came between, or a rule lets this one be said again.
    Nothing,
    /// That one, on the same item by its ids.
    Item(Instance),
    /// That one, on another control: only where a rule hands this focus on to it.
    Other(Instance),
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
            Self::Object(object, _) | Self::GaveUp(object) => object,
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

property_set! {
    /// What the content of a window inside takes from the control in whose place a rule
    /// puts it, each as its read answered, a failure too.
    pub(in crate::machinery) struct SwappedRead, SwappedReadFields {
        name: props::Name,
        shortcut: props::KeyboardShortcut,
    }
}

/// What the content of a window inside keeps of the control in whose place a rule put
/// it (`use-inner-window`): all else of the focus is the content's own, the identity
/// that a repeat is judged by among it. It goes with the focus's job, which reads the
/// content as of this name and shortcut, inside this window, and ends with it.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) struct Swapped {
    pub(in crate::machinery) read: SwappedRead,
    pub(in crate::machinery) window: WindowHandle,
}

/// An object Core read, as it is to be queued, with the node that the same read gave,
/// which its job then reads.
#[derive(Debug)]
pub(crate) struct ReadObject<N = NodeRef> {
    object: QueuedObject,
    node: N,
}

impl<N: Clone + Into<NodeRef>> ReadObject<N> {
    /// `found`, by the rules `rules` on its window.
    pub(crate) fn of(found: &Found<CandidateRead, N>, rules: &Generation) -> Self {
        let (window, node) = (&found.window, found.node.clone());
        let caret = match node.clone().into() {
            NodeRef::Uia(_) => {
                let class = found.read.of_element(rules.on(window.program.name()));
                CaretTarget::of_element(&class, Some(window))
            }
            node @ (NodeRef::Msaa(_) | NodeRef::Window(_)) => CaretTarget::of_object(&node),
        };
        let object = QueuedObject {
            identity: found.identity.clone(),
            root: window.top_level,
            role: found.read.role().or_empty().copied(),
            caret,
        };
        Self { object, node }
    }
}

impl QueuedObject {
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
        /// The rules the listener judged it by.
        rules: Arc<Generation>,
        background: Background,
    },
    /// The object of a foreground with these event ids: refused by the rules of
    /// [`LastQueuedFocus::drops_foreground`]. NVDA judges them before it
    /// builds the foreground's object (`processForegroundWinEvent`,
    /// `IAccessibleHandler/__init__.py` 843 to 867; `docs/parity/focus-events.md`,
    /// "A focus told while its window's foreground is read").
    Foreground {
        ids: MsaaIds,
        object: ReadObject<MsaaNodeRef>,
    },
    /// The object of a menu start, which joins with no test, as NVDA queues
    /// `gainFocus` with none against a focus its other thread queued while the
    /// object was read (`processMenuStartWinEvent`, 940 to 974).
    MenuStart {
        start: MenuStart,
        object: ReadObject<MsaaNodeRef>,
    },
    /// The object with the focus, which no event named and which joins with no test
    /// either:
    /// - the startup focus, which tests that no focus is set before it reads
    ///   the object (`_setInitialFocus`, `core.py` 422 to 435);
    /// - the fake focus on an object that is not MSAA, which tests that the
    ///   focus object is the same before it reads the object (`_fakeFocus`,
    ///   `IAccessibleHandler/__init__.py` 991 to 1002);
    /// - the return to the user's desktop (`_handleUserDesktop`, 809 to 813).
    WithFocus(ReadObject),
    /// An MSAA focus.
    MsaaFocus(MsaaFocus),
}

/// The event of a menu that opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) enum MenuStart {
    /// `EVENT_SYSTEM_MENUSTART`.
    Menu,
    /// `EVENT_SYSTEM_MENUPOPUPSTART`.
    Popup,
}

impl MenuStart {
    /// That of `event`, `None` for any other event.
    pub(in crate::machinery) fn of(event: WinEvent) -> Option<Self> {
        if event == WinEvent::MenuStart {
            Some(Self::Menu)
        } else if event == WinEvent::PopupStart {
            Some(Self::Popup)
        } else {
            None
        }
    }
}

/// An MSAA event other than a focus whose object becomes the focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) enum Started {
    Foreground,
    Menu(MenuStart),
}

impl Started {
    /// Its kind.
    pub(in crate::machinery) const fn event(self) -> EventKind {
        match self {
            Self::Foreground => EventKind::Foreground,
            Self::Menu(MenuStart::Menu) => EventKind::MenuStart,
            Self::Menu(MenuStart::Popup) => EventKind::PopupStart,
        }
    }

    /// The same as the rules name it.
    pub(in crate::machinery) const fn kind(self) -> FocusKind {
        match self {
            Self::Foreground => FocusKind::Foreground,
            Self::Menu(_) => FocusKind::MenuStart,
        }
    }
}

/// How an MSAA focus was found.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) enum FoundBy {
    /// It is the object of an MSAA focus event, or its list's focused child.
    Event,
    /// It is the content of a window inside, in the place of the control of an MSAA
    /// focus event: an MSAA object, as NVDA makes it whatever reads its window
    /// (`NVDAObjects/IAccessible/msOffice.py` 67 to 85).
    InPlace(Swapped),
    /// It is the object with the focus, read after a menu.
    AfterMenu,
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
        let mut did = Vec::new();
        let joined = LastQueuedFocus::join(&mut self.core, joining, &mut did);
        for did in did {
            self.log_of(cause.trace(), did);
        }
        let job = joined.inspect_err(|why| {
            self.core.queue.last_focus.not_joined(why);
            // The committed focus may be told again as its program answers.
            if matches!(why, Decision::Refused(Refusal::Repeat)) {
                self.look_again(cause.trace());
            }
        })?;
        self.arrive(Arrival {
            kind: Kind::Focus,
            job: job.into(),
            awaits: Awaiting::Nothing,
            cause,
        });
        Ok(())
    }

    /// Whether an MSAA focus on `now` that joined now would be judged at its turn
    /// as a repeat ([`MsaaFocus`]).
    pub(in crate::machinery) fn may_repeat_item(&self, now: Option<&Identity>) -> bool {
        let queue = &self.core.queue;
        let last = queue.last_focus.may_be_repeated_by(now, queue.newest_key());
        matches!(last, MayRepeat::Item(_))
    }
}

impl LastQueuedFocus {
    /// Makes the focus of `joining` the last queued focus of `core`, if what
    /// `core` holds now allows it, and gives its job; or says why not. What a rule did
    /// to let it in joins `did`.
    /// Private to this file, so that only [`Shared::join_focus`], which
    /// queues the job, writes a focus.
    fn join(core: &mut Core, joining: Joining, did: &mut Vec<Decision>) -> Result<Job, Decision> {
        let last = &core.queue.last_focus;
        let (instance, queued, job) = match joining {
            Joining::Arrived {
                tell,
                rules,
                background,
            } => {
                let (queued, token) =
                    arrival::judge((last, &core.focus), &tell, &rules, background, did)?;
                let instance = core.focus.new_instance();
                (
                    instance,
                    queued,
                    Job::of_focus(instance, (tell, rules), token),
                )
            }
            Joining::Foreground {
                ids,
                object: ReadObject { object, node },
            } => {
                if let Some(why) = last.drops_foreground(ids) {
                    return Err(Decision::Refused(why));
                }
                let newest = core.queue.newest_key();
                let instance = core.focus.new_instance();
                let job = Job::started(instance, node, Started::Foreground);
                let queued = QueuedFocus::Object(object, Repeatable::Until(newest));
                (instance, queued, job)
            }
            Joining::MenuStart {
                start,
                object: ReadObject { object, node },
            } => {
                let newest = core.queue.newest_key();
                let instance = core.focus.new_instance();
                let job = Job::started(instance, node, Started::Menu(start));
                let queued = QueuedFocus::Object(object, Repeatable::Until(newest));
                (instance, queued, job)
            }
            Joining::WithFocus(ReadObject { object, node }) => {
                let newest = core.queue.newest_key();
                let instance = core.focus.new_instance();
                let job = Job::with_focus(instance, node);
                let queued = QueuedFocus::Object(object, Repeatable::Until(newest));
                (instance, queued, job)
            }
            Joining::MsaaFocus(focus) => {
                let (ReadObject { object, node }, may_repeat, from) = focus.into_parts();
                let newest = core.queue.newest_key();
                let may_repeat = if may_repeat {
                    last.may_be_repeated_by(object.identity.as_ref(), newest)
                } else {
                    MayRepeat::Nothing
                };
                let instance = core.focus.new_instance();
                let job = Job::msaa_focus(instance, (node, from), may_repeat);
                let queued = QueuedFocus::Object(object, Repeatable::Until(newest));
                (instance, queued, job)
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
    /// and [`Self::uia_repeat`] finds no repeat of it. What the user did while
    /// none hears is not known, so no later focus repeats an item either.
    pub(crate) fn listener_ended(&mut self, generation: PeerGeneration) {
        self.0 = self.0.take().map(|(instance, focus)| match focus {
            QueuedFocus::Element { ref token, .. } if token.object().of() == generation => {
                let object = focus.into_object();
                (instance, QueuedFocus::Object(object, Repeatable::Ended))
            }
            QueuedFocus::Object(object, _) => {
                (instance, QueuedFocus::Object(object, Repeatable::Ended))
            }
            QueuedFocus::Element { .. } | QueuedFocus::GaveUp(_) => (instance, focus),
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
    pub(in crate::machinery) fn retaken(core: &mut Core, object: Option<ReadObject>) {
        Self::write_committed(core, object.map(|read| read.object));
    }

    fn write_committed(core: &mut Core, object: Option<QueuedObject>) {
        let committed = core.focus.instance().zip(object);
        core.queue.last_focus.0 = committed
            .map(|(instance, object)| (instance, QueuedFocus::Object(object, Repeatable::Ended)));
    }

    /// A focus, a foreground, a menu or a read of the focus was tried and did not
    /// join, for `why`: the user may have been elsewhere, so a later focus on the
    /// same item is a return to it, which is said (Dickson's ruling of
    /// 2026-11-18, ADR 0004), but for what [`Decision::leaves_repeats`] names.
    pub(in crate::machinery) fn not_joined(&mut self, why: &Decision) {
        if !why.leaves_repeats() {
            self.end_repeats();
        }
    }

    /// No later focus repeats this one.
    fn end_repeats(&mut self) {
        if let Some((_, QueuedFocus::Object(_, repeatable))) = &mut self.0 {
            *repeatable = Repeatable::Ended;
        }
    }

    /// The window of `front` came to the front, whatever becomes of its
    /// foreground: when that is not the focus's own, a later focus on the same
    /// item is a return to it, as after [`Self::not_joined`]. Only a foreground
    /// that no rule refused can say so.
    pub(in crate::machinery) fn window_in_front(&mut self, front: CameToFront) {
        if self.drops_foreground(front.ids()).is_none() {
            self.end_repeats();
        }
    }

    /// Which focus the MSAA focus on `now` may repeat as it joins, with `newest`
    /// the newest key press: this one, when no key came and no other focus or
    /// window was tried since it joined. NVDA never
    /// finds a repeat of an item, so it says one twice whose list and itself
    /// both raise a focus
    /// (`docs/parity/focus-events.md`, "Duplicate focus suppression").
    fn may_be_repeated_by(&self, now: Option<&Identity>, newest: KeySeq) -> MayRepeat {
        match &self.0 {
            Some((instance, QueuedFocus::Object(last, Repeatable::Until(key))))
                if *key == newest =>
            {
                let ids = last.identity.as_ref().zip(now);
                if ids.is_some_and(|(last, now)| now.may_repeat_item(last)) {
                    MayRepeat::Item(*instance)
                } else {
                    MayRepeat::Other(*instance)
                }
            }
            None
            | Some((
                _,
                QueuedFocus::Object(..) | QueuedFocus::Element { .. } | QueuedFocus::GaveUp(_),
            )) => MayRepeat::Nothing,
        }
    }

    /// Whether the UI Automation focus `tell` repeats it: it is an element
    /// that still has the keyboard focus (`UIAHandler/__init__.py` 902 to
    /// 922). A read with no answer is no repeat, as NVDA's `COMError` drops
    /// nothing. Of an object Core read the listener keeps no element, so the
    /// tell's own keyboard focus answers, once that object is committed and
    /// while it reads the same (`docs/parity/focus-events.md`, "A focus told
    /// again on the object Core read itself").
    fn uia_repeat(&self, tell: &UiaFocusTell, committed: &Focus) -> bool {
        match self.focus() {
            Some(QueuedFocus::Element { token, .. }) => {
                tell.checked.kept.of(token) == Some(Ok(true))
            }
            Some(QueuedFocus::Object(object, _) | QueuedFocus::GaveUp(object)) => {
                let told = tell.element.identity();
                Identity::same(object.identity.as_ref(), Some(&told))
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
            Some(QueuedFocus::Object(object, _)) => object.identity.as_ref(),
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
                QueuedFocus::Object(QueuedObject { identity, root, .. }, _)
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
            Some(QueuedFocus::Object(object, _) | QueuedFocus::GaveUp(object)) => {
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
            Some(QueuedFocus::Object(object, _) | QueuedFocus::GaveUp(object)) => {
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

    /// Where an MSAA caret event goes, and the control it is sent to, as NVDA
    /// queues `caret` on the object itself; `None` when none is queued.
    pub(crate) fn caret_target(&self) -> Option<(CaretTarget, WhichControl)> {
        self.0.as_ref().map(|(instance, focus)| {
            let (caret, identity) = match focus {
                QueuedFocus::Element {
                    caret, identity, ..
                } => (caret.clone(), Some(identity.clone())),
                QueuedFocus::Object(object, _) | QueuedFocus::GaveUp(object) => {
                    (object.caret.clone(), object.identity.clone())
                }
            };
            (caret, WhichControl::object(*instance, identity))
        })
    }

    /// The window of the focus `to` was asked what it does with an MSAA caret
    /// event, which is `does`: kept, unless another focus was queued meanwhile.
    pub(in crate::machinery) fn caret_judged(&mut self, to: &WhichControl, does: CaretEvents) {
        if let Some((instance, focus)) = &mut self.0
            && to.is_object(*instance)
        {
            let caret = match focus {
                QueuedFocus::Element { caret, .. } => caret,
                QueuedFocus::Object(object, _) | QueuedFocus::GaveUp(object) => &mut object.caret,
            };
            *caret = CaretTarget::Judged(does);
        }
    }

    /// Makes `object` the last queued focus of `core` by no rule, for a test.
    #[cfg(test)]
    pub(crate) fn set(core: &mut Core, object: QueuedObject) {
        let instance = core.focus.new_instance();
        let queued = QueuedFocus::Object(object, Repeatable::Ended);
        core.queue.last_focus.write(instance, queued);
    }

    /// As [`Self::set`], `object` being the committed focus.
    #[cfg(test)]
    pub(crate) fn set_committed(core: &mut Core, object: QueuedObject) {
        Self::write_committed(core, Some(object));
    }

    /// Its element's id, for a test.
    #[cfg(test)]
    pub(crate) fn element_id(&self) -> Option<verbatim_protocol::peer::Id> {
        match self.focus() {
            Some(QueuedFocus::Element { token, .. }) => Some(token.id()),
            None | Some(QueuedFocus::Object(..) | QueuedFocus::GaveUp(_)) => None,
        }
    }

    /// It, for a test.
    #[cfg(test)]
    pub(crate) fn shown(&self) -> String {
        match self.focus() {
            None => "none".to_owned(),
            Some(QueuedFocus::Element { token, .. }) => format!("element {:?}", token.id()),
            Some(QueuedFocus::Object(object, _) | QueuedFocus::GaveUp(object)) => {
                format!("object {:?}", object.identity)
            }
        }
    }
}
