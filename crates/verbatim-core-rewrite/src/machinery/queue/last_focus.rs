//! NVDA's last queued focus, `eventHandler.lastQueuedFocusObject`
//! (`eventHandler.py` 40, written at 173 to 183): the reducer's bookkeeping
//! in the queue, written as a focus joins (`docs/design/live-focus.md`,
//! section 6.2). This is the one module that reaches its fields: every
//! reader judges it through a method here, made at the moment of deciding,
//! and none hands the value out, so none can keep it across a wait.

use verbatim_model::peer::{IdRef, Identity, Kept, PeerGeneration, Token};
use verbatim_model::request::MsaaIds;
use verbatim_model::{Role, WindowHandle};

/// The last queued focus: `None` at start, after D2's emptying, and after
/// the listener whose token it held ended.
#[derive(Debug, Default)]
pub(crate) struct LastQueuedFocus(Option<QueuedFocus>);

/// A focus that joins, which becomes the last queued focus.
#[derive(Debug)]
pub(crate) enum QueuedFocus {
    /// A UI Automation focus, by the listener's token.
    Element {
        token: IdRef<Token>,
        root: RootWindow,
        caret: CaretTarget,
    },
    /// An MSAA focus or a foreground the drain queued, or the object with
    /// the focus of either API that the startup or the desktop's return
    /// queued: its identity as its read gave it, after the list redirect,
    /// `None` when nothing tells it from another; and its role, `None` when
    /// not read.
    Object {
        identity: Option<Identity>,
        root: RootWindow,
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
    /// document role. A class name or automation id not read counts as no
    /// match.
    pub(crate) fn of_element(
        text_pattern: bool,
        role: Option<Role>,
        names: [Option<&str>; 3],
    ) -> Self {
        let [class, window_class, automation_id] = names;
        let word = class == Some(WORD)
            || window_class == Some(WORD)
            || automation_id.is_some_and(|id| id.starts_with("UIA_AutomationId_Word_Content"));
        if text_pattern && word && role == Some(Role::Document) {
            Self::IgnoresWordDocument
        } else {
            Self::Takes
        }
    }
}

/// Word's document window class.
const WORD: &str = "_WwG";

/// Why the last queued focus drops a foreground.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Drops {
    /// The last queued focus is within its window.
    Within,
    /// It has the last queued focus's event ids.
    SameIds,
}

/// The top-level window of a focus, as its tell or the drain's read gave
/// it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RootWindow {
    /// This window.
    Known(WindowHandle),
    /// None was found.
    Unknown,
}

impl LastQueuedFocus {
    /// Writes `queued`, as `_trackFocusObject` writes it as a focus is
    /// queued (`eventHandler.py` 173 to 183).
    // TODO(port): not below the lock screen while Windows is locked
    // (177 to 183), once Core keeps the lock record.
    pub(crate) fn queue(&mut self, queued: QueuedFocus) {
        self.0 = Some(queued);
    }

    /// D2: a foreground on `window` that reached the arrival empties it
    /// when `window` is unrelated to it, neither its top-level window nor a
    /// window its identity names (ADR 0003, "The ancestors Core already
    /// knows and leaving a window"; Dickson, 2026-12-09).
    pub(crate) fn foreground_arrived(&mut self, window: WindowHandle) {
        let related = match &self.0 {
            None => return,
            Some(QueuedFocus::Element { root, .. }) => *root == RootWindow::Known(window),
            Some(QueuedFocus::Object { identity, root, .. }) => {
                let names = identity.as_ref().and_then(Identity::msaa_ids);
                *root == RootWindow::Known(window) || names.is_some_and(|ids| ids.window == window)
            }
        };
        if !related {
            self.0 = None;
        }
    }

    /// The listener of `generation` ended: a token of it goes, so no record
    /// names an ended generation's id.
    pub(crate) fn listener_ended(&mut self, generation: PeerGeneration) {
        if let Some(QueuedFocus::Element { token, .. }) = &self.0
            && token
                .object()
                .is_some_and(|object| object.of() == generation)
        {
            self.0 = None;
        }
    }

    /// Whether a UI Automation focus whose tell found `kept` repeats it:
    /// it is an element that still has the keyboard focus
    /// (`UIAHandler/__init__.py` 902 to 922). A read with no answer is no
    /// repeat, as NVDA's `COMError` drops nothing.
    pub(crate) fn uia_repeat(&self, kept: &Kept) -> bool {
        match &self.0 {
            Some(QueuedFocus::Element { token, .. }) => kept.of(token) == Some(Ok(true)),
            None | Some(QueuedFocus::Object { .. }) => false,
        }
    }

    /// Whether an MSAA object read as `identity` repeats it, NVDA's
    /// `isDuplicateIAccessibleEvent` (`NVDAObjects/IAccessible/__init__.py`
    /// 863 to 872), judged by the built [`Identity::repeats`].
    pub(crate) fn repeated_by(&self, identity: Option<&Identity>) -> bool {
        let last = match &self.0 {
            Some(QueuedFocus::Object { identity, .. }) => identity.as_ref(),
            None | Some(QueuedFocus::Element { .. }) => None,
        };
        match (last, identity) {
            (Some(last), Some(identity)) => identity.repeats(last),
            (None, _) | (_, None) => false,
        }
    }

    /// Why it drops a foreground on `window` with the event ids `ids`, if
    /// it does (`processForegroundWinEvent`, `IAccessibleHandler/__init__.py`
    /// 843 to 865): its window is under that window, which for a window in
    /// front is its own top-level window; or it is an MSAA object with those
    /// event ids.
    pub(crate) fn drops_foreground(&self, window: WindowHandle, ids: MsaaIds) -> Option<Drops> {
        let (root, same) = match &self.0 {
            None => return None,
            Some(QueuedFocus::Element { root, .. }) => (*root, false),
            Some(QueuedFocus::Object { identity, root, .. }) => (
                *root,
                identity.as_ref().and_then(Identity::msaa_ids) == Some(ids),
            ),
        };
        if root == RootWindow::Known(window) {
            Some(Drops::Within)
        } else if same {
            Some(Drops::SameIds)
        } else {
            None
        }
    }

    /// The MSAA object whose events the limiter always keeps, by its event
    /// ids (`IAccessibleHandler/__init__.py` 1025 to 1031).
    pub(crate) fn always_allowed(&self) -> Option<(u64, i32, i32)> {
        match &self.0 {
            Some(QueuedFocus::Object {
                identity: Some(identity),
                ..
            }) => {
                let ids = identity.msaa_ids()?;
                Some((ids.window.0, ids.object, ids.child))
            }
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
        match &self.0 {
            Some(QueuedFocus::Object { role, .. }) => {
                matches!(role, Some(Role::Menu | Role::MenuItem))
            }
            None | Some(QueuedFocus::Element { .. }) => false,
        }
    }

    /// Whether one is set: the startup focus job ends when one is, as
    /// `_setInitialFocus` returns (`core.py` 422 to 435).
    pub(crate) const fn is_set(&self) -> bool {
        self.0.is_some()
    }

    /// Where an MSAA caret event goes, `None` when none is queued.
    pub(crate) fn caret_target(&self) -> Option<CaretTarget> {
        match &self.0 {
            Some(QueuedFocus::Element { caret, .. } | QueuedFocus::Object { caret, .. }) => {
                Some(*caret)
            }
            None => None,
        }
    }

    /// The listener's token it holds, which joins the held view, for the
    /// replay's leak check.
    #[cfg(feature = "sim")]
    pub(crate) const fn token(&self) -> Option<&IdRef<Token>> {
        match &self.0 {
            Some(QueuedFocus::Element { token, .. }) => Some(token),
            None | Some(QueuedFocus::Object { .. }) => None,
        }
    }

    /// Its element's id, for a test.
    #[cfg(test)]
    pub(crate) fn element_id(&self) -> Option<verbatim_model::peer::Id> {
        match &self.0 {
            Some(QueuedFocus::Element { token, .. }) => Some(token.id()),
            None | Some(QueuedFocus::Object { .. }) => None,
        }
    }

    /// It, for a test.
    #[cfg(test)]
    pub(crate) fn shown(&self) -> String {
        match &self.0 {
            None => "none".to_owned(),
            Some(QueuedFocus::Element { token, .. }) => format!("element {:?}", token.id()),
            Some(QueuedFocus::Object { identity, .. }) => format!("object {identity:?}"),
        }
    }
}
