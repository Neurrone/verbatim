//! NVDA's last queued focus, `eventHandler.lastQueuedFocusObject`
//! (`eventHandler.py` 40, written at 173 to 183): the reducer's bookkeeping
//! in the queue, written as a focus joins (`docs/design/live-focus.md`,
//! section 6.2). This is the one module that reaches its fields: every
//! reader judges it through a method here, made at the moment of deciding,
//! and none hands the value out, so none can keep it across a wait.

use verbatim_model::peer::{IdRef, Identity, Kept, PeerGeneration, Token};
use verbatim_model::request::MsaaIds;
use verbatim_model::{Role, WindowHandle};

/// The last queued focus.
#[derive(Debug, Default)]
pub(crate) enum LastQueuedFocus {
    /// At start, after D2's emptying, and after the listener whose token
    /// it held ended.
    #[default]
    None,
    /// A UI Automation focus, by the listener's token.
    Element {
        token: IdRef<Token>,
        root: RootWindow,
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
    },
}

/// What a focus that joins makes the last queued focus.
#[derive(Debug)]
pub(crate) enum QueuedFocus {
    /// A UI Automation focus.
    Element {
        token: IdRef<Token>,
        root: RootWindow,
    },
    /// An object an outpost read: an MSAA focus or foreground, or the
    /// object with the focus.
    Object {
        identity: Option<Identity>,
        root: RootWindow,
        role: Option<Role>,
    },
}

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
        *self = match queued {
            QueuedFocus::Element { token, root } => Self::Element { token, root },
            QueuedFocus::Object {
                identity,
                root,
                role,
            } => Self::Object {
                identity,
                root,
                role,
            },
        };
    }

    /// D2: a foreground on `window` that reached the arrival empties it
    /// when `window` is unrelated to it, neither its top-level window nor a
    /// window its identity names (ADR 0003, "The ancestors Core already
    /// knows and leaving a window"; Dickson, 2026-12-09).
    pub(crate) fn foreground_arrived(&mut self, window: WindowHandle) {
        let related = match self {
            Self::None => return,
            Self::Element { root, .. } => *root == RootWindow::Known(window),
            Self::Object { identity, root, .. } => {
                let names = identity.as_ref().and_then(Identity::msaa_ids);
                *root == RootWindow::Known(window) || names.is_some_and(|ids| ids.window == window)
            }
        };
        if !related {
            *self = Self::None;
        }
    }

    /// The listener of `generation` ended: a token of it goes, so no record
    /// names an ended generation's id.
    pub(crate) fn listener_ended(&mut self, generation: PeerGeneration) {
        if let Self::Element { token, .. } = self
            && token
                .object()
                .is_some_and(|object| object.of() == generation)
        {
            *self = Self::None;
        }
    }

    /// Whether a UI Automation focus whose tell found `kept` repeats it:
    /// it is an element that still has the keyboard focus
    /// (`UIAHandler/__init__.py` 902 to 922). A read with no answer is no
    /// repeat, as NVDA's `COMError` drops nothing.
    pub(crate) fn uia_repeat(&self, kept: &Kept) -> bool {
        match self {
            Self::Element { token, .. } => kept.of(token) == Some(Ok(true)),
            Self::None | Self::Object { .. } => false,
        }
    }

    /// Whether an MSAA object read as `identity` repeats it, NVDA's
    /// `isDuplicateIAccessibleEvent` (`NVDAObjects/IAccessible/__init__.py`
    /// 863 to 872), judged by the built [`Identity::repeats`].
    pub(crate) fn repeated_by(&self, identity: Option<&Identity>) -> bool {
        match (self, identity) {
            (
                Self::Object {
                    identity: Some(last),
                    ..
                },
                Some(identity),
            ) => identity.repeats(last),
            _ => false,
        }
    }

    /// Why it drops a foreground on `window` with the event ids `ids`, if
    /// it does (`processForegroundWinEvent`, `IAccessibleHandler/__init__.py`
    /// 843 to 865): its window is under that window, which for a window in
    /// front is its own top-level window; or it is an MSAA object with those
    /// event ids.
    pub(crate) fn drops_foreground(&self, window: WindowHandle, ids: MsaaIds) -> Option<Drops> {
        let (root, same) = match self {
            Self::None => return None,
            Self::Element { root, .. } => (*root, false),
            Self::Object { identity, root, .. } => (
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
        match self {
            Self::Object {
                identity: Some(identity),
                ..
            } => {
                let ids = identity.msaa_ids()?;
                Some((ids.window.0, ids.object, ids.child))
            }
            Self::None | Self::Element { .. } | Self::Object { identity: None, .. } => None,
        }
    }

    /// Whether it is an MSAA menu or menu item, so a menu start after a
    /// valid focus needs no handling (`processMenuStartWinEvent`,
    /// `IAccessibleHandler/__init__.py` 951 to 958).
    pub(crate) fn is_menu(&self) -> bool {
        match self {
            Self::Object { role, .. } => matches!(role, Some(Role::Menu | Role::MenuItem)),
            Self::None | Self::Element { .. } => false,
        }
    }

    /// Whether one is set: the startup focus job ends when one is, as
    /// `_setInitialFocus` returns (`core.py` 422 to 435).
    pub(crate) const fn is_set(&self) -> bool {
        !matches!(self, Self::None)
    }

    /// The listener's token it holds, which joins the held view, for the
    /// replay's leak check.
    #[cfg(feature = "sim")]
    pub(crate) const fn token(&self) -> Option<&IdRef<Token>> {
        match self {
            Self::Element { token, .. } => Some(token),
            Self::None | Self::Object { .. } => None,
        }
    }

    /// Its element's id, for a test.
    #[cfg(test)]
    pub(crate) fn element_id(&self) -> Option<verbatim_model::peer::Id> {
        match self {
            Self::Element { token, .. } => Some(token.id()),
            Self::None | Self::Object { .. } => None,
        }
    }

    /// It, for a test.
    #[cfg(test)]
    pub(crate) fn shown(&self) -> String {
        match self {
            Self::None => "none".to_owned(),
            Self::Element { token, .. } => format!("element {:?}", token.id()),
            Self::Object { identity, .. } => format!("object {identity:?}"),
        }
    }
}
