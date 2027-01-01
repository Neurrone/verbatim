//! A window as one read of a node's properties asks Windows of it.

use super::facts;
use crate::platform::{Apis, Call, CallError, GoneBy, Platform, SeenWindow};
use verbatim_model::WindowHandle;
use verbatim_window_facts::{WindowNow, Windows};

/// The window of a node whose properties are read, with what Windows said of it as the
/// first of them asked, which the others of the same read take too, so that a window is
/// read whole once for each read of a node. Only one with no window above it is asked again
/// ([`Self::read_again`]), and the facts read after that are of then. NVDA's object keeps
/// its window's class likewise (`nvda/source/NVDAObjects/window/__init__.py`
/// 199 to 204), and its other facts of it for one pass of its main loop.
#[derive(Debug)]
pub(crate) struct AskedWindow {
    handle: WindowHandle,
    now: Option<WindowNow>,
}

impl AskedWindow {
    /// `window`, not asked about yet.
    pub(crate) const fn of(window: WindowHandle) -> Self {
        Self {
            handle: window,
            now: None,
        }
    }

    /// Its handle.
    pub(crate) const fn handle(&self) -> WindowHandle {
        self.handle
    }

    /// What Windows said of it, `None` when it does not exist, which is not kept.
    ///
    /// # Errors
    ///
    /// A replay's miss.
    pub(super) fn if_there<P: Windows>(&mut self, platform: &mut P) -> Call<Option<&WindowNow>> {
        if self.now.is_none() {
            self.now = platform
                .window(self.handle)
                .map_err(|miss| CallError::Missed(miss.into()))?;
        }
        Ok(self.now.as_ref())
    }

    /// The same of one that must exist.
    ///
    /// # Errors
    ///
    /// [`CallError::Gone`] when it does not exist.
    pub(super) fn facts<P: Windows>(&mut self, platform: &mut P) -> Call<&WindowNow> {
        self.if_there(platform)?
            .ok_or(CallError::Gone(GoneBy::Check))
    }

    /// Asks Windows of it now, whatever it said before: what tells a window that has
    /// gone since from one with no window above it.
    ///
    /// # Errors
    ///
    /// As [`Self::facts`]'s.
    pub(super) fn read_again<P: Windows>(&mut self, platform: &mut P) -> Call<()> {
        self.now = Some(facts(platform, self.handle)?);
        Ok(())
    }

    /// It with the class the rules have it seen as, `None` when it does not exist.
    ///
    /// # Errors
    ///
    /// [`Platform::seen_window`]'s.
    pub(super) fn seen_if_there<P: Apis>(
        &mut self,
        platform: &mut Platform<P>,
    ) -> Call<Option<SeenWindow>> {
        let Some(now) = self.if_there(platform)?.cloned() else {
            return Ok(None);
        };
        platform.seen_as(self.handle, now).map(Some)
    }

    /// The same of one that must exist.
    ///
    /// # Errors
    ///
    /// As [`Self::facts`]'s.
    pub(crate) fn seen<P: Apis>(&mut self, platform: &mut Platform<P>) -> Call<SeenWindow> {
        self.seen_if_there(platform)?
            .ok_or(CallError::Gone(GoneBy::Check))
    }
}
