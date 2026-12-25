// A part of NonVisual Desktop Access (NVDA)
// Copyright (C) 2006-2026 NV Access Limited, Peter Vágner, Aleksey Sadovoy, Babbage B.V., Bill Dengler,
// Julien Cochuyt, Derek Riemer, Cyrille Bougot, Leonard de Ruijter, Łukasz Golonka, Cary-rowen
// This file may be used under the terms of the GNU General Public License, version 2 or later, as modified by the NVDA license.
// For full terms and any additional permissions, see the NVDA license file: https://github.com/nvaccess/nvda/blob/master/copying.txt

//! The selection last read of the focused text, by which a change of it is
//! told: `detectPossibleSelectionChange` and what it keeps
//! (`editableText.py` 418 to 465).

use verbatim_model::objects::EventIds;
use verbatim_protocol::peer::batch::Before;
use verbatim_protocol::peer::{Baseline, CoreRef, NodeApi};

use super::kept_facts::{FocusHandle, FocusNode, Place};
use super::{Focus, Now, Reach, SEAL};
use crate::machinery::as_of::AsOf;
use crate::machinery::cx::Cx;
use crate::machinery::queue::EntryId;
use crate::objects::behaviours::Is;

/// Whether changes of the focus's selection are told, and by what.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery::focus) enum LastSelection {
    /// They are not: what a commit makes. Only the default announcement
    /// starts it, as `initAutoSelectDetection` runs only inside
    /// `event_gainFocus` (`NVDAObjects/behaviors.py` 338 to 340).
    Off,
    /// They are.
    On {
        /// The selection last read, `None` until one was.
        #[serde(with = "crate::machinery::saved::held")]
        held: Option<CoreRef<Baseline>>,
        /// Whether the text changed since a change of the selection was last
        /// judged, NVDA's `hasContentChangedSinceLastSelection`.
        changed: bool,
        /// The last entry in the queue as one was last judged: a change of
        /// the text that joined by then was counted.
        counted: EntryId,
    },
}

impl LastSelection {
    /// Told, from the next read on.
    pub(in crate::machinery::focus) const STARTED: Self = Self::On {
        held: None,
        changed: false,
        counted: EntryId::NONE_YET,
    };
}

/// What a caret event asks to be compared.
#[derive(Debug)]
pub(crate) struct SelectionHeld {
    /// The selection last read, `None` until one was.
    pub(crate) before: Option<Before>,
    /// Whether the text is a classic edit control's, whose words may be
    /// general.
    pub(crate) classic: bool,
    /// Whether the text is known to have changed since a change of the
    /// selection was last judged, so that a change of it now is told in
    /// general words.
    pub(crate) changed: bool,
}

/// How a selection just read compares with the one held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Compared {
    /// None was held, or the two could not be compared.
    Not,
    /// Both ends are where they were.
    Unchanged,
    /// An end moved; `text_waits` when a change of the text waits in the queue.
    Changed { text_waits: bool },
}

/// The form of the words of a changed selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Words {
    /// What became selected and unselected.
    Parts,
    /// The whole new selection, since the text changed too: NVDA's
    /// `generalize` (`speech/speech.py` 1393 to 1417).
    General,
}

impl Focus {
    /// What is kept of the selection of the focus `of`, while it is held.
    fn last_selection(&mut self, of: &FocusNode) -> Option<&mut LastSelection> {
        if !self.generation.still(of, &SEAL) {
            return None;
        }
        let Now::Live(live) = &mut self.now else {
            return None;
        };
        match &mut live.reach {
            Reach::Watched { selection, .. } => Some(selection),
            Reach::Unfound | Reach::Unanswered => None,
        }
    }

    /// Whether the committed focus is a classic edit control's text, the one
    /// kind here whose value change is a change of its text
    /// (`NVDAObjects/window/edit.py` 1082 to 1083).
    fn is_classic_edit(&self) -> bool {
        self.ancestry().is_some_and(|ancestry| {
            let focus = ancestry.focus();
            focus.api == NodeApi::Msaa && focus.composed.has(Is::SelectionDetected)
        })
    }

    /// The committed focus, when it is a classic edit control's text of the
    /// ids `ids`, which its own events name it by.
    pub(in crate::machinery) fn classic_edit_of(&self, ids: EventIds) -> Option<FocusHandle> {
        let identity = self.ancestry()?.focus().identity.as_ref()?;
        let same = self.is_classic_edit() && identity.event_ids() == Some(ids);
        same.then(|| self.handle()).flatten()
    }

    /// The text of the focus `at` changed, as the entry `by` tells: the next
    /// change of its selection is told in general words, unless `by` had
    /// joined, and so was counted, as the last was judged. UI Automation's
    /// never counts, as NVDA hears a change of the text only from the controls
    /// that are not [`Is::SelectionDetected`] (`UIAHandler/__init__.py` 778 to
    /// 799).
    fn text_changed(&mut self, at: &AsOf<Self, Place>, by: EntryId) {
        if !self.generation.still(at, &SEAL) || !self.is_classic_edit() {
            return;
        }
        if let Now::Live(live) = &mut self.now
            && let Reach::Watched { selection, .. } = &mut live.reach
            && let LastSelection::On {
                changed, counted, ..
            } = selection
        {
            *changed |= by > *counted;
        }
    }

    /// The selection of the focus `of` was read as `now`, which `compared`
    /// says of the one held: it is held from now on, and the form of the words
    /// when it is to be told. `last` is the last entry in the queue.
    fn selection_read(
        &mut self,
        of: &FocusNode,
        now: CoreRef<Baseline>,
        (compared, last): (Compared, EntryId),
    ) -> Option<Words> {
        let LastSelection::On {
            held,
            changed,
            counted,
        } = self.last_selection(of)?
        else {
            return None;
        };
        *held = Some(now);
        let Compared::Changed { text_waits } = compared else {
            return None;
        };
        let general = std::mem::take(changed) || text_waits;
        *counted = last;
        Some(if general {
            Words::General
        } else {
            Words::Parts
        })
    }
}

#[cfg(test)]
impl Focus {
    /// The selection of the focus `of` as a commit leaves it, and as it stays
    /// when a rule stops its announcement.
    pub(crate) fn unannounced(&mut self, of: &FocusNode) {
        *self.last_selection(of).expect("the focus") = LastSelection::Off;
    }
}

impl Cx {
    /// Tells changes of the selection of the focus `of` from now on:
    /// `initAutoSelectDetection` (`editableText.py` 406 to 427).
    pub(in crate::machinery::focus) fn detect_selection(&mut self, of: &FocusNode) {
        self.with(true, |shared| {
            if let Some(selection) = shared.core.focus.last_selection(of) {
                *selection = LastSelection::STARTED;
            }
        });
    }

    /// What a caret event compares the selection of the focus `of` with;
    /// `None` when its changes are not told, or it is no longer the focus.
    pub(crate) fn selection_held(&mut self, of: &FocusNode) -> Option<SelectionHeld> {
        self.with(true, |shared| {
            let focus = &mut shared.core.focus;
            let classic = focus.is_classic_edit();
            let LastSelection::On { held, changed, .. } = focus.last_selection(of)? else {
                return None;
            };
            let before = held.as_ref().map(|held| Before::Baseline(held.into()));
            Some(SelectionHeld {
                before,
                classic,
                changed: *changed,
            })
        })
    }

    /// Holds `now`, the selection just read of the focus `of`, in place of the
    /// one it was `compared` with, and gives the form of the words of a
    /// change of it.
    pub(crate) fn selection_read(
        &mut self,
        of: &FocusNode,
        now: CoreRef<Baseline>,
        compared: Compared,
    ) -> Option<Words> {
        self.with(true, |shared| {
            let last = shared.core.queue.last();
            shared.core.focus.selection_read(of, now, (compared, last))
        })
    }

    /// The running job tells that the text of the focus `at` changed.
    pub(crate) fn text_changed(&mut self, at: &AsOf<Focus, Place>) {
        self.with_turn(true, |shared, turn| {
            let by = turn.borrow().id;
            shared.core.focus.text_changed(at, by);
        });
    }
}
