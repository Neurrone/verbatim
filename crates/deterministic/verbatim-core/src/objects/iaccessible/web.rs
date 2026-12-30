// A part of NonVisual Desktop Access (NVDA)
// Copyright (C) 2006-2026 NV Access Limited, Babbage B.V.
// This file may be used under the terms of the GNU General Public License, version 2 or later, as modified by the NVDA license.
// For full terms and any additional permissions, see the NVDA license file: https://github.com/nvaccess/nvda/blob/master/copying.txt

//! What a browser's page objects are, beyond their `IAccessible2` role: the
//! overlays of `NVDAObjects/IAccessible/ia2Web.py`, which `mozilla.py` and
//! `chromium.py` build on. A page's own markup tells them apart, by the ARIA
//! role that is the first of the attribute `xml-roles`.
// TODO(port): the rest of `ia2Web.findExtraOverlayClasses` (474 to 534) and
// Chromium's own (182 to 205): tree grids, articles, figures by their ARIA role,
// math, documents, editors, presentational lists and combo box items. Block quotes
// and Chromium's figures by their tag are built-in rules.

use verbatim_model::{Role, State};

use super::super::behaviours::{Behaviours, ClassRead, Is};
use crate::features::announcement::Presented;

/// The part of `findOverlayClasses` for a browser's window (665 and 727),
/// seen as `window_class`.
pub(super) fn choose(read: &ClassRead, window_class: Option<&str>, chosen: &mut Behaviours) {
    let Some(class) = window_class.filter(|_| read.is_ia2()) else {
        return;
    };
    let chromium = class.starts_with("Chrome_");
    if !chromium && !class.starts_with("Mozilla") {
        return;
    }
    chosen.add(Is::PageObject);
    if chromium && read.role() == Some(Role::ToggleButton) {
        chosen.add(Is::ChromiumToggleButton);
    }
    match read.aria_role() {
        Some("region") => chosen.add(Is::Region),
        Some("switch") => chosen.add(Is::Switch),
        Some(_) | None => {}
    }
}

/// NVDA's `Region` (`ia2Web.py` 280 and 281), which only a region with a name
/// is (493).
pub(in crate::objects) fn region(presented: &mut Presented) {
    if presented.name().is_some() {
        presented.set_role(Some(Role::Region));
    }
}

/// NVDA's `ToggleButton._get_states` (`chromium.py` 135 to 139).
pub(in crate::objects) fn chromium_toggle_button(presented: &mut Presented) {
    let mut states = presented.states();
    states.remove(State::Checkable);
    presented.set_states(states);
}

/// NVDA's `Switch` (`ia2Web.py` 458 to 471).
pub(in crate::objects) fn switch(presented: &mut Presented) {
    let mut states = presented.states();
    states.remove(State::Pressed);
    states.remove(State::Checkable);
    if states.contains(State::Checked) {
        states.remove(State::Checked);
        states.insert(State::On);
    }
    presented.set_role(Some(Role::Switch));
    presented.set_states(states);
}
