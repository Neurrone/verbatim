//! NVDA's foreground object, `api.getForegroundObject()` (`api.py` 160 to 175),
//! written by the commit's foreground steps as NVDA's `doPreGainFocus` writes
//! it (`eventHandler.py` 395 to 413). This
//! is the one module that reaches its fields: it is judged by
//! [`Foreground::is`], and hands out only the copies of its window's handle and
//! server that the hook's view is derived from ([`Foreground::in_front`]), so
//! no job keeps it. It is not which window is in front: that fact is Windows',
//! asked for when it is needed, and Core keeps no copy of it.

use verbatim_model::WindowHandle;
use verbatim_model::objects::EventIds;
use verbatim_protocol::peer::{Identity, ServedBy};

use crate::core::NotSend;
use crate::machinery::control::ControlRef;
use crate::machinery::focus::WhichControl;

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
    /// focus ancestors.
    Read(ControlRef<()>),
    /// The outermost entry of the focus's ancestry, since the window in front
    /// could not be read: an object the ancestry holds, and no other.
    Outermost(ControlRef<()>),
}

impl Foreground {
    /// Writes the window in front's object, which the foreground steps read.
    pub(crate) fn set_read(&mut self, object: ControlRef<()>) {
        self.object = ForegroundObject::Read(object);
    }

    /// Writes the outermost entry of the focus's ancestry, NVDA's fallback for
    /// a window in front that cannot be read.
    pub(crate) fn set_outermost(&mut self, object: ControlRef<()>) {
        self.object = ForegroundObject::Outermost(object);
    }

    /// NVDA's `isForegroundObject` (`eventHandler.py` 240 to 242): whether
    /// `which` is the foreground object, by NVDA's `==`.
    pub(crate) fn is(&self, which: &WhichControl) -> bool {
        let own = self.object().and_then(ControlRef::identity);
        WhichControl::told(own.cloned()).is(which)
    }

    /// Whether an event of the ids `ids` names it, an MSAA object, in the place
    /// of the focus ancestor of the same ids: only one read, since the
    /// outermost entry is that ancestor itself.
    pub(crate) fn hides_ancestor(&self, ids: EventIds) -> bool {
        match &self.object {
            ForegroundObject::Read(own) => {
                own.identity().and_then(Identity::event_ids) == Some(ids)
            }
            ForegroundObject::Outermost(_) | ForegroundObject::Unset => false,
        }
    }

    /// The window the hook's view names and the process serving it: the
    /// object's top-level window, the one `GetForegroundWindow` gives for the
    /// window in front, also when the object is a fallback whose own window
    /// is a child; `None` before the first foreground steps wrote one.
    pub(crate) fn in_front(&self) -> Option<(WindowHandle, ServedBy)> {
        let window = self.object()?.window();
        Some((window.top_level, window.process))
    }

    /// The object, however it was found.
    const fn object(&self) -> Option<&ControlRef<()>> {
        match &self.object {
            ForegroundObject::Read(object) | ForegroundObject::Outermost(object) => Some(object),
            ForegroundObject::Unset => None,
        }
    }

    /// Whether one is set, for a test.
    #[cfg(test)]
    pub(crate) const fn is_set(&self) -> bool {
        !matches!(self.object, ForegroundObject::Unset)
    }
}
