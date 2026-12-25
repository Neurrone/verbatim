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
    /// This object: `identity` `None` when nothing tells it from another,
    /// as for an ancestry entry.
    Object {
        identity: Option<Identity>,
        window: NodeWindow,
    },
}

impl Foreground {
    /// Writes the object the foreground steps found.
    pub(crate) fn set(&mut self, identity: Option<Identity>, window: NodeWindow) {
        self.object = ForegroundObject::Object { identity, window };
    }

    /// NVDA's `isForegroundObject` (`eventHandler.py` 240 to 242): whether
    /// `identity` is the foreground object's, by NVDA's `==`.
    pub(crate) fn is(&self, identity: &Identity) -> bool {
        match &self.object {
            ForegroundObject::Object {
                identity: Some(own),
                ..
            } => own.is(identity),
            ForegroundObject::Object { identity: None, .. } | ForegroundObject::Unset => false,
        }
    }

    /// Whether an event of the ids `ids` names it, an MSAA object.
    pub(crate) fn is_named_by(&self, ids: EventIds) -> bool {
        match &self.object {
            ForegroundObject::Object {
                identity: Some(own),
                ..
            } => own.event_ids() == Some(ids),
            ForegroundObject::Object { identity: None, .. } | ForegroundObject::Unset => false,
        }
    }

    /// The window the hook's view names and the process serving it: the
    /// object's top-level window, the one `GetForegroundWindow` gives for the
    /// window in front, also when the object is a fallback whose own window
    /// is a child; `None` before the first foreground steps wrote one.
    pub(crate) const fn in_front(&self) -> Option<(WindowHandle, ServedBy)> {
        match &self.object {
            ForegroundObject::Object { window, .. } => Some((window.top_level, window.process)),
            ForegroundObject::Unset => None,
        }
    }

    /// Whether one is set, for a test.
    #[cfg(test)]
    pub(crate) const fn is_set(&self) -> bool {
        matches!(self.object, ForegroundObject::Object { .. })
    }
}
