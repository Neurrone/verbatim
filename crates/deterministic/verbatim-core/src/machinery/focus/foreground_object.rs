//! NVDA's foreground object, `api.getForegroundObject()` (`api.py` 160 to 175),
//! written by the commit's foreground steps as NVDA's `doPreGainFocus` writes
//! it (`eventHandler.py` 395 to 413): a control of the [table](TrackedControls), which
//! this record holds. This is the one module that reaches it: it is judged by
//! [`ForegroundView::is`], and lent only as the copies of its window's handle and
//! server that the hook's view is derived from ([`ForegroundView::in_front`]), so
//! no job keeps it. It is not which window is in front: that fact is Windows',
//! asked for when it is needed, and Core keeps no copy of it.

use verbatim_model::WindowHandle;
use verbatim_protocol::peer::ServedBy;

use crate::machinery::control::ControlRef;
use crate::machinery::focus::WhichControl;
use crate::machinery::tracked_controls::{HeldControl, TrackedControl, TrackedControls};

/// The foreground object, as the last foreground steps wrote it; `None` before the
/// first commit at a difference level of 1 or less.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Foreground(#[serde(with = "crate::machinery::saved::held")] Option<HeldControl>);

impl Foreground {
    /// Writes the window in front's object, which the foreground steps read live: made
    /// after the focus's ancestors, it takes its event ids from one of the same.
    pub(in crate::machinery) fn set_read(
        &mut self,
        controls: &mut TrackedControls,
        object: ControlRef<()>,
    ) {
        self.0 = Some(controls.enter_named(object));
    }

    /// Writes `object`, a control of the focus's ancestry, for a window in front that
    /// cannot be read.
    pub(in crate::machinery) fn set_shared(&mut self, object: HeldControl) {
        self.0 = Some(object);
    }
}

/// The foreground object with the table it is in, to read.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ForegroundView<'a> {
    foreground: &'a Foreground,
    controls: &'a TrackedControls,
}

impl<'a> ForegroundView<'a> {
    pub(in crate::machinery) const fn of(
        foreground: &'a Foreground,
        controls: &'a TrackedControls,
    ) -> Self {
        Self {
            foreground,
            controls,
        }
    }

    /// The object, `None` before the first was written.
    fn object(self) -> Option<&'a TrackedControl> {
        Some(self.controls.control(self.foreground.0.as_ref()?))
    }

    /// NVDA's `isForegroundObject` (`eventHandler.py` 240 to 242): whether
    /// `which` is the foreground object, by NVDA's `is` or `==`.
    pub(in crate::machinery) fn is(self, which: &WhichControl) -> bool {
        let Some(held) = &self.foreground.0 else {
            return false;
        };
        let identity = self.controls.control(held).identity().cloned();
        WhichControl::object(held.number(), identity).is(which)
    }

    /// The window the hook's view names and the process serving it: the
    /// object's top-level window, the one `GetForegroundWindow` gives for the
    /// window in front, also when the object is a fallback whose own window
    /// is a child; `None` before the first foreground steps wrote one.
    pub(in crate::machinery) fn in_front(self) -> Option<(WindowHandle, ServedBy)> {
        let window = self.object()?.window();
        Some((window.top_level, window.process))
    }

    /// Whether one is set, for a test.
    #[cfg(test)]
    pub(crate) const fn is_set(self) -> bool {
        self.foreground.0.is_some()
    }
}
