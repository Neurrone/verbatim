// A part of NonVisual Desktop Access (NVDA)
// Copyright (C) 2006-2026 NV Access Limited, Peter Vágner, Aleksey Sadovoy, Patrick Zajda, Babbage B.V.,
// Davy Kager, Leonard de Ruijter, Cyrille Bougot
// This file may be used under the terms of the GNU General Public License, version 2 or later, as modified by the NVDA license.
// For full terms and any additional permissions, see the NVDA license file: https://github.com/nvaccess/nvda/blob/master/copying.txt

//! NVDA's navigator object, `api.getNavigatorObject()`, with the review position in it:
//! a control of the [table](TrackedControls), which this record holds.
//!
//! It follows each focus committed, and each that repeats the committed one, while the
//! setting [`FollowFocus`] is on, and else stays where it is. Whether it is on the focus is
//! stored nowhere: both then hold one entry. What only names it, as a job does, has its
//! [`ControlNumber`], and finds the control while it is kept, whatever has become of the
//! focus and wherever the navigator went since.

mod moves;

use verbatim_protocol::peer::PeerGeneration;

#[cfg(test)]
pub(crate) use moves::MOST;
pub(crate) use moves::{Moved, moved};

use super::control::ControlRef;
use super::focus::{FocusHandle, FocusNode, WhichControl};
use super::text::HeldRange;
use super::tracked_controls::{ControlNumber, HeldRead, Tracked, TrackedControls};
use crate::core::Core;
use crate::features::announcement::Reported;
use crate::machinery::settings_apps_and_rules::settings::FollowFocus;

/// The navigator; `None` until it first goes to a focus.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) struct Navigator(Option<At>);

/// Where it is.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct At {
    #[serde(with = "crate::machinery::saved::held")]
    object: HeldRead,
    review: Review,
}

/// The review position in the navigator object. Each move of the navigator starts it
/// `Unset`, one onto the object it was on too (`api.py` 332 to 334). The range's node is
/// the reach's own.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum Review {
    /// None is stored, NVDA's `reviewPosition` of `None`: a press makes one
    /// from the caret, else the start (`review.py` 19 to 38).
    Unset,
    /// This range of the object's text, boxed so that an unset position
    /// costs the record no room.
    Text {
        /// The range.
        range: Box<HeldRange>,
    },
}

impl Navigator {
    /// NVDA's `setNavigatorObject` (`api.py` 317 to 356).
    pub(in crate::machinery) fn set(&mut self, object: HeldRead) {
        self.0 = Some(At {
            object,
            review: Review::Unset,
        });
    }

    /// The reader's run `ended` ended, and with it the text that the review position is in.
    /// The object is kept, and has a node again where the focus it shares is attached
    /// again. To be told before the table takes the node.
    pub(in crate::machinery) fn reader_ended(
        &mut self,
        controls: &TrackedControls,
        ended: PeerGeneration,
    ) {
        if let Some(at) = &mut self.0 {
            let node = controls.read(&at.object).node();
            if node.is_some_and(|node| node.object().of() == ended) {
                at.review = Review::Unset;
            }
        }
    }
}

impl Tracked {
    /// Writes `review` as the review position, if the navigator is on the focus `of`,
    /// committed still and with its node; otherwise gives it back. A range is anchored in
    /// one commit's node, so the two are compared by number. NVDA compares with `==`
    /// (`review.py` 175), so there the caret also writes it while the navigator is on an
    /// equal object that a move came to.
    pub(in crate::machinery) fn review_to(
        &mut self,
        of: &FocusNode,
        review: Review,
    ) -> Result<(), Review> {
        let named = self.focus().number_reached(of);
        match &mut self.navigator.0 {
            Some(at) if named == Some(at.object.number()) => {
                at.review = review;
                Ok(())
            }
            _ => Err(review),
        }
    }
}

impl Core {
    /// The navigator object, while its node is kept: `None` with no navigator, and once
    /// nothing can be asked of it.
    pub(crate) fn navigator_object(&self) -> Option<ControlNumber> {
        let number = self.holders.navigator().0.as_ref()?.object.number();
        self.holders.read(number)?.node()?;
        Some(number)
    }

    /// The control `number`, with its node, while it is kept with one.
    pub(in crate::machinery) fn object_of(&self, number: ControlNumber) -> Option<ControlRef> {
        let kept = self.holders.read(number)?;
        Some(kept.control().held(()).found(kept.node()?.clone()))
    }

    /// The navigator goes to the focus.
    pub(crate) fn navigate_to_focus(&mut self) {
        self.holders.change(|all| {
            if let Some(focus) = all.focus.object() {
                all.navigator.set(focus);
            }
        });
    }

    /// The navigator goes to the focus just set, if it follows the focus (`api.py` 189 to
    /// 190). To be called once the settings are those in force for that focus.
    pub(in crate::machinery) fn navigator_follows(&mut self) {
        if self.setting::<FollowFocus>() {
            self.navigate_to_focus();
        }
    }

    /// The focus, where the control `number` is it, NVDA's `==`.
    pub(crate) fn focus_that_is(&self, number: ControlNumber) -> Option<FocusHandle> {
        let control = self.holders.read(number)?.control();
        let which = WhichControl::object(number, control.identity.clone());
        let focus = self.focus().handle()?;
        self.focus().which(&focus).is(&which).then_some(focus)
    }

    /// What was last said of the control `number`, while a record holds it.
    pub(crate) fn reported_of(&self, number: ControlNumber) -> Option<Reported> {
        Some(self.holders.read(number)?.reported().clone())
    }

    /// `now` was last said of the control `number`, if a record holds it.
    pub(crate) fn report_of(&mut self, number: ControlNumber, now: Reported) {
        self.holders.change(|all| {
            if let Some(control) = all.controls.read_mut(number) {
                *control.reported_mut() = now;
            }
        });
    }
}

#[cfg(test)]
mod for_tests {
    use super::{Core, Navigator, Review};

    impl Core {
        /// The review position, `None` with no navigator.
        pub(crate) fn review(&self) -> Option<&Review> {
            self.holders.navigator().now().map(|at| &at.review)
        }

        /// Whether the navigator is on the focus's own entry.
        pub(crate) fn navigator_is_focus(&self) -> bool {
            let navigator = self.holders.navigator().now();
            navigator.map(|at| at.object.number()) == self.focus().number()
        }
    }

    impl Navigator {
        pub(super) const fn now(&self) -> Option<&super::At> {
            self.0.as_ref()
        }
    }
}
