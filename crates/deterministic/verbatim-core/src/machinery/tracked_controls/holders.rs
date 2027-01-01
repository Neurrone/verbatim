//! Core's records that hold entries of the table, with the table, and the one way to
//! change them.

use verbatim_protocol::peer::PeerGeneration;

use super::{ControlNumber, ReadControl, TrackedControls};
use crate::core::NotSend;
use crate::machinery::focus::foreground_object::{Foreground, ForegroundView};
use crate::machinery::focus::{Focus, FocusView};
use crate::machinery::navigator::Navigator;

/// The records that hold entries of the table, with the table. Only [`Self::change`]
/// lends them to change.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Holders {
    tracked: Tracked,
    _not_send: NotSend,
}

/// The records, lent to change.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) struct Tracked {
    /// The focus's record, which holds the focus and its ancestors.
    pub(in crate::machinery) focus: Focus,
    /// The foreground object's.
    pub(in crate::machinery) foreground: Foreground,
    /// The navigator object's.
    pub(in crate::machinery) navigator: Navigator,
    #[serde(with = "crate::machinery::saved::held")]
    pub(in crate::machinery) controls: TrackedControls,
}

impl Tracked {
    /// The focus's record, to read.
    pub(in crate::machinery) const fn focus(&self) -> FocusView<'_> {
        FocusView::of(&self.focus, &self.controls)
    }
}

impl Holders {
    /// Changes the records, then removes from the table what none of them holds any
    /// more. What it gives back is `Send`, as no [`HeldControl`](super::HeldControl) is.
    /// `change` is not to put one in a variable of its caller, which still compiles.
    pub(in crate::machinery) fn change<T: Send>(
        &mut self,
        change: impl FnOnce(&mut Tracked) -> T,
    ) -> T {
        let changed = change(&mut self.tracked);
        self.tracked.controls.sweep();
        changed
    }

    /// The focus's record, to read.
    pub(crate) const fn focus(&self) -> FocusView<'_> {
        self.tracked.focus()
    }

    /// The foreground object, to read.
    pub(crate) const fn foreground(&self) -> ForegroundView<'_> {
        ForegroundView::of(&self.tracked.foreground, &self.tracked.controls)
    }

    /// The reader's run `ended` ended: each control loses the node that it gave, and a
    /// focus is detached with an ancestry that held one, and the review position goes with
    /// the navigator's. Both are asked before the table takes them.
    pub(in crate::machinery) fn reader_ended(&mut self, ended: PeerGeneration) {
        self.change(|all| {
            all.navigator.reader_ended(&all.controls, ended);
            if all.focus().has_node_of(ended) {
                all.focus.detach(&mut all.controls);
            }
            all.controls.reader_ended(ended);
        });
    }

    /// The control `number`, while a record holds it, if it was read whole.
    pub(in crate::machinery) fn read(&self, number: ControlNumber) -> Option<&ReadControl> {
        self.tracked.controls.read_as(number)
    }

    /// The navigator, to read.
    pub(in crate::machinery) const fn navigator(&self) -> &Navigator {
        &self.tracked.navigator
    }

    /// The table, for a test.
    #[cfg(test)]
    pub(crate) const fn controls(&self) -> &TrackedControls {
        &self.tracked.controls
    }
}
