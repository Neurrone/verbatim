//! What an utterance about the focus is about, kept from its `Say` until it ends,
//! by which each commit judges whether it is still current, as NVDA's
//! `FocusLossCancellableSpeechCommand` keeps its object (`eventHandler.py` 186 to
//! 309).

use verbatim_model::Role;
use verbatim_protocol::peer::Identity;

use super::WhichControl;
use super::rule_rounds::RuledControl;
use crate::control_behaviours::behaviours::Is;
use crate::machinery::jobs::failure::OrEmpty as _;
use crate::machinery::object::Control;

/// What an MSAA menu item of the focus ancestry has above it, nearest first, by
/// the walk that read it. NVDA goes up from the item's `parent` as it judges
/// (`eventHandler.py` 281 to 293), by the parents its own walk kept on the objects
/// it read (`NVDAObjects/__init__.py` 684 to 691), and asks only above those.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) struct MenuItem {
    above: Box<[Identity]>,
}

impl MenuItem {
    /// `control`, with `above` above it, where it is an MSAA menu item, a check
    /// or radio one too.
    pub(super) fn of<'a>(
        control: &Control,
        above: impl Iterator<Item = &'a Control>,
    ) -> Option<Self> {
        let is_item = is_msaa(control)
            && matches!(
                control.read.role().or_empty(),
                Some(Role::MenuItem | Role::CheckMenuItem | Role::RadioMenuItem)
            );
        let above = above.filter_map(|control| control.identity.clone());
        is_item.then(|| Self {
            above: above.collect(),
        })
    }

    /// Whether `focus` is an MSAA popup menu above it: NVDA's
    /// `isMenuItemOfCurrentFocus` (`eventHandler.py` 244 to 293), which keeps a
    /// submenu's item announced before its menu's focus.
    fn is_under(&self, focus: &Control) -> bool {
        let is_menu = is_msaa(focus) && focus.read.role().or_empty() == Some(&Role::Menu);
        let is_focus = |above: &Identity| Identity::same(Some(above), focus.identity.as_ref());
        is_menu && self.above.iter().any(is_focus)
    }
}

/// Whether `control` was read as an MSAA menu or menu item, and is no item of a tree
/// view, which has the window's focus whatever it says that it is.
pub(super) fn is_in_menu(control: &RuledControl) -> bool {
    let role = control.read.role().or_empty();
    let is_menus = is_msaa(control) && matches!(role, Some(Role::Menu | Role::MenuItem));
    is_menus && !control.behaviours().has(Is::TreeViewItem)
}

/// Whether `control` was read as an MSAA object.
fn is_msaa(control: &Control) -> bool {
    let identity = control.identity.as_ref();
    identity.and_then(Identity::event_ids).is_some()
}

/// Which control a focus utterance announced, and what tells later that it is a
/// menu's item.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct Subject {
    which: WhichControl,
    menu_item: Option<MenuItem>,
}

impl Subject {
    pub(super) const fn new(which: WhichControl, menu_item: Option<MenuItem>) -> Self {
        Self { which, menu_item }
    }

    /// Which control it is.
    pub(in crate::machinery) const fn which(&self) -> &WhichControl {
        &self.which
    }

    /// Whether it is an item of the menu `focus`.
    pub(super) fn is_item_of(&self, focus: &Control) -> bool {
        let item = self.menu_item.as_ref();
        item.is_some_and(|item| item.is_under(focus))
    }
}
