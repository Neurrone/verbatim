//! NVDA's foreground object, `api.getForegroundObject()` (`api.py` 160 to 175),
//! written by the commit's foreground steps as NVDA's `doPreGainFocus` writes
//! it (`eventHandler.py` 395 to 413). This
//! is the one module that reaches its fields: it is judged by
//! [`Foreground::is`], and hands out only the copies of its window's handle and
//! server that the hook's view is derived from ([`Foreground::in_front`]), so
//! no job keeps it.

use verbatim_model::WindowHandle;
use verbatim_model::objects::EventIds;
use verbatim_protocol::peer::{Identity, NodeWindow, ServedBy};

use crate::core::NotSend;

/// The foreground object.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Foreground {
    object: ForegroundObject,
    _not_send: NotSend,
}

/// The foreground object, as the last foreground steps wrote it.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
enum ForegroundObject {
    /// Before the first commit at a difference level of 1 or less.
    #[default]
    Unset,
    /// The window in front's own object, read live, and so made after the
    /// focus ancestors: `identity` `None` when nothing tells it from another,
    /// as for an ancestry entry.
    Read {
        identity: Option<Identity>,
        window: NodeWindow,
    },
    /// The outermost entry of the focus's ancestry, since the window in front
    /// could not be read: an object the ancestry holds, and no other.
    Outermost {
        identity: Option<Identity>,
        window: NodeWindow,
    },
}

impl Foreground {
    /// Writes the window in front's object, which the foreground steps read.
    pub(crate) fn set_read(&mut self, identity: Option<Identity>, window: NodeWindow) {
        self.object = ForegroundObject::Read { identity, window };
    }

    /// Writes the outermost entry of the focus's ancestry, NVDA's fallback for
    /// a window in front that cannot be read.
    pub(crate) fn set_outermost(&mut self, identity: Option<Identity>, window: NodeWindow) {
        self.object = ForegroundObject::Outermost { identity, window };
    }

    /// NVDA's `isForegroundObject` (`eventHandler.py` 240 to 242): whether
    /// `identity` is the foreground object's, by NVDA's `==`.
    pub(crate) fn is(&self, identity: &Identity) -> bool {
        match &self.object {
            ForegroundObject::Read { identity: own, .. }
            | ForegroundObject::Outermost { identity: own, .. } => {
                own.as_ref().is_some_and(|own| own.is(identity))
            }
            ForegroundObject::Unset => false,
        }
    }

    /// Whether an event of the ids `ids` names it, an MSAA object, in the place
    /// of the focus ancestor of the same ids: only one read, since the
    /// outermost entry is that ancestor itself.
    pub(crate) fn hides_ancestor(&self, ids: EventIds) -> bool {
        match &self.object {
            ForegroundObject::Read { identity: own, .. } => {
                own.as_ref().and_then(Identity::event_ids) == Some(ids)
            }
            ForegroundObject::Outermost { .. } | ForegroundObject::Unset => false,
        }
    }

    /// The window the hook's view names and the process serving it: the
    /// object's top-level window, the one `GetForegroundWindow` gives for the
    /// window in front, also when the object is a fallback whose own window
    /// is a child; `None` before the first foreground steps wrote one.
    pub(crate) const fn in_front(&self) -> Option<(WindowHandle, ServedBy)> {
        match &self.object {
            ForegroundObject::Read { window, .. } | ForegroundObject::Outermost { window, .. } => {
                Some((window.top_level, window.process))
            }
            ForegroundObject::Unset => None,
        }
    }

    /// Whether one is set, for a test.
    #[cfg(test)]
    pub(crate) const fn is_set(&self) -> bool {
        !matches!(self.object, ForegroundObject::Unset)
    }
}
