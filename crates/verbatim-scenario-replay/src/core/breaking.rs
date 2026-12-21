//! Core broken on purpose in the replay
//! ([`crate::Options::drop_pipes_at`]): a copy of it dropped in one step,
//! with the open pipes of its children, as a fault in that step would drop
//! them.

use std::num::NonZeroU64;

use verbatim_core_rewrite::Reducer;
use verbatim_core_shell_logic::serve::Steps;

use super::Core;

/// Where Core is broken.
#[derive(Debug, Default)]
pub(super) enum Breaking {
    /// Nowhere, or it was already.
    #[default]
    No,
    /// In the first step of its turn at the line of this number.
    At(NonZeroU64),
    /// In the step under way, which drops this copy.
    Now {
        /// The copy.
        _copy: Box<Reducer>,
    },
}

impl Breaking {
    /// A step was made: it drops the copy it was to.
    pub(super) fn step(&mut self) {
        if let Self::Now { .. } = self {
            *self = Self::No;
        }
    }
}

impl Core {
    /// Breaks Core in its turn at the line numbered `at`, if any.
    pub(crate) fn break_in(&mut self, at: Option<NonZeroU64>) {
        self.shell.breaking = at.map_or(Breaking::No, Breaking::At);
    }

    /// Lists that Core was to be broken in a turn it never took, so that no
    /// replay passes for one that was broken.
    pub(crate) fn broken_nowhere(&self) {
        if let Breaking::At(at) = self.shell.breaking {
            self.shell.wrong(format_args!(
                "Core was not broken in its turn at line {at}, which it never took"
            ));
        }
    }

    /// Makes the copy the turn under way is to drop, if it is the one Core
    /// is broken in.
    pub(super) fn break_at(&mut self) {
        let Breaking::At(at) = self.shell.breaking else {
            return;
        };
        if at.get() != self.shell.at {
            return;
        }
        self.shell.breaking = Breaking::No;
        let Some(Ok(saved)) = self.reducer().and_then(Steps::saved) else {
            self.shell.wrong(format_args!(
                "Core could not be broken in its turn at line {at}: it is not quiet"
            ));
            return;
        };
        let tickets = std::mem::take(&mut self.shell.tickets);
        let copy = self.shell.restored(&saved);
        // The copy's own launches never come.
        std::mem::forget(std::mem::replace(&mut self.shell.tickets, tickets));
        match copy {
            Ok(copy) => {
                self.shell.breaking = Breaking::Now {
                    _copy: Box::new(copy),
                };
            }
            Err(error) => self.shell.wrong(error),
        }
    }
}
