// A part of NonVisual Desktop Access (NVDA)
// Copyright (C) 2006-2026 NV Access Limited, Peter Vágner, Aleksey Sadovoy, Babbage B.V., Bill Dengler,
// Julien Cochuyt, Derek Riemer, Cyrille Bougot, Leonard de Ruijter, Łukasz Golonka, Cary-rowen
// This file may be used under the terms of the GNU General Public License, version 2 or later, as modified by the NVDA license.
// For full terms and any additional permissions, see the NVDA license file: https://github.com/nvaccess/nvda/blob/master/copying.txt

//! The selection last read of the focused text, by which a change of it is
//! told: `detectPossibleSelectionChange` and what it keeps
//! (`editableText.py` 418 to 465).

use verbatim_protocol::peer::batch::Before;
use verbatim_protocol::peer::{Baseline, CoreRef, NodeApi};

#[cfg(test)]
use super::kept_facts::FocusNode;
use super::{Focus, Now, Reach, SEAL};
use crate::machinery::as_of::AsOf;
use crate::machinery::cx::Cx;
use crate::machinery::queue::EntryId;
use crate::objects::behaviours::Is;

/// The selection last read of the focus's text, by which a change of it is
/// told; none before the default announcement starts it, as
/// `initAutoSelectDetection` runs only inside `event_gainFocus`
/// (`NVDAObjects/behaviors.py` 338 to 340).
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct LastSelection {
    /// The selection last read, `None` until one was.
    #[serde(with = "crate::machinery::saved::held")]
    held: Option<CoreRef<Baseline>>,
    /// Whether the text changed since a change of the selection was last
    /// judged, NVDA's `hasContentChangedSinceLastSelection`.
    changed: bool,
    /// The last entry in the queue as one was last judged: a change of the text
    /// that joined by then was counted.
    counted: EntryId,
}

/// What stands beside the focus's selection as a job reaches it, which only
/// what is kept of the selection looks into.
#[derive(Clone, Copy)]
pub(crate) struct Beside {
    /// Whether the text is a classic edit control's, the one kind here whose
    /// value change is a change of its text (`NVDAObjects/window/edit.py` 1082
    /// to 1083), and whose words may be general.
    classic: bool,
    /// The running job's entry.
    running: EntryId,
    /// The last entry in the queue.
    last: EntryId,
}

impl LastSelection {
    /// None read yet.
    pub(in crate::machinery::focus) const STARTED: Self = Self {
        held: None,
        changed: false,
        counted: EntryId::NONE_YET,
    };

    /// What a selection read now is compared with, `None` until one was read.
    pub(crate) fn before(&self) -> Option<Before> {
        self.held.as_ref().map(|held| Before::Baseline(held.into()))
    }

    /// Whether the text is known to have changed since a change of the
    /// selection was last judged, so that a change of it now is told in general
    /// words: `None` for a text whose words are never general.
    pub(crate) fn text_known_changed(&self, beside: Beside) -> Option<bool> {
        beside.classic.then_some(self.changed)
    }

    /// The value changed, as the running entry tells: where that is a change of the
    /// text, the next change of the selection is told in general words, unless
    /// the entry had joined, and so was counted, as the last was judged.
    pub(crate) fn text_changed(&mut self, beside: Beside) {
        self.changed |= beside.classic && beside.running > self.counted;
    }

    /// Holds `now`, the selection just read. A change of it is judged by what
    /// stands beside it, `changed`: whether the text changed too since the last
    /// was.
    pub(crate) fn read(&mut self, now: CoreRef<Baseline>, changed: Option<Beside>) -> bool {
        self.held = Some(now);
        let Some(beside) = changed else {
            return false;
        };
        self.counted = beside.last;
        std::mem::take(&mut self.changed)
    }
}

impl Focus {
    /// What is kept of the selection of the focus `of`, while it is held.
    pub(in crate::machinery::focus) fn selection<T>(
        &mut self,
        of: &AsOf<Self, T>,
    ) -> Option<&mut Option<LastSelection>> {
        if !self.generation.still(of, &SEAL) {
            return None;
        }
        let Now::Live(live) = &mut self.now else {
            return None;
        };
        match &mut live.reach {
            Reach::Watched { selection, .. } => Some(selection),
            Reach::Unfound | Reach::Unanswered(_) => None,
        }
    }

    /// Whether the committed focus is a classic edit control's text.
    fn is_classic_edit(&self) -> bool {
        self.ancestry().is_some_and(|ancestry| {
            let focus = ancestry.focus();
            focus.api == NodeApi::Msaa && focus.composed.has(Is::SelectionDetected)
        })
    }
}

#[cfg(test)]
impl Focus {
    /// The selection of the focus `of` as a commit leaves it, and as it stays
    /// when a rule stops its announcement.
    pub(crate) fn unannounced(&mut self, of: &FocusNode) {
        *self.selection(of).expect("the focus") = None;
    }
}

impl Cx {
    /// Runs `with` on what is kept of the selection of the focus `of`, with
    /// what stands beside it: `None` when its changes are not told, or it is no
    /// longer the focus.
    pub(crate) fn selection<T, R>(
        &mut self,
        of: &AsOf<Focus, T>,
        with: impl FnOnce(&mut LastSelection, Beside) -> R,
    ) -> Option<R> {
        self.with_turn(true, |shared, turn| {
            let core = &mut shared.core;
            let beside = Beside {
                classic: core.focus.is_classic_edit(),
                running: turn.borrow().id,
                last: core.queue.last(),
            };
            let last = core.focus.selection(of)?.as_mut()?;
            Some(with(last, beside))
        })
    }
}
