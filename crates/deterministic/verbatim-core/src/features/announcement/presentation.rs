//! Whether an ancestor the focus enters is spoken: NVDA's
//! `_get_presentationType` (`NVDAObjects/__init__.py` 909 to 979) and
//! `_get_isPresentableFocusAncestor` (1164 to 1178), with the UI Automation
//! and MSAA overrides outside the web classes and app modules, each in its
//! API's module (`control_behaviours::uia`, `control_behaviours::iaccessible`).
// TODO(port): the overrides of app modules and of the web and Office
// classes, each in its phase: `appModules/explorer.py`, `itunes.py`,
// `lockapp.py`, `logonui.py`, `nlnotes.py`, `nvda.py`, `powerpnt.py`,
// `taskmgr.py`, `tween.py`; `NVDAObjects/IAccessible/ia2Web.py`,
// `MSHTML.py`, `mozilla.py`, `msOffice.py`, `mscandui.py`, `winword.py`;
// `NVDAObjects/UIA/excel.py`; and the classic task list's
// (`NVDAObjects/IAccessible/__init__.py` 2479 to 2480, 2875 to 2876), which
// needs its window's class kept in the ancestry.
// TODO(port): the focus phase's `Dialog` item: a dialog's
// dialog text and a group box's label text as its description
// (`NVDAObjects/behaviors.py` 189 to 194; `NVDAObjects/IAccessible/__init__.py`
// 2389 to 2398).

use verbatim_model::objects::EventIds;
use verbatim_model::{Role, State};

use super::{Name, Presented};
use crate::control_behaviours::{iaccessible, uia};

/// What the rules read of an ancestor beyond what it presents: which API
/// read it, with UI Automation's content flag or MSAA's address and its
/// window's system menu, each a failed read taken as absent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// A UI Automation element, which UI Automation counts both a control
    /// and a content element or not.
    Element {
        /// Both a control and a content element.
        content: bool,
    },
    /// An MSAA object.
    Object {
        /// The role that the application gave it, by which MSAA's rules judge it, as NVDA's
        /// read `IAccessibleRole` and choose its classes: no rule of an extension changes
        /// what an object is, only what it is said as.
        role: Option<Role>,
        /// Its event ids, none for one with no address of its own.
        at: Option<EventIds>,
        /// Whether its window has a system menu (`WS_SYSMENU`).
        system_menu: bool,
        /// Whether it is an object of a web page
        /// ([`Is::PageObject`](crate::control_behaviours::behaviours::Is::PageObject)).
        page: bool,
    },
    /// A plain window, an element that nothing tells from another, or a control
    /// outside the focus ancestry: no override applies.
    Unknown,
}

/// NVDA's presentation types.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Presentation {
    Unavailable,
    Layout,
    Content,
}

/// NVDA's `presentationType`, with UI Automation's override
/// ([`uia::presentation`]). The three settings it reads,
/// `reportLandmarks`, `reportTables` and `reportTableCellCoords`, are at
/// their schema defaults, all true (`config/configSpec.py`), so none makes a
/// role layout.
// TODO(port): the settings once the settings file carries them; and a
// `roleText` of a page's own (`roledescription`).
pub(super) fn presentation(presented: &Presented, shape: Shape) -> Presentation {
    if let Some(ruled) = presented.presentation {
        return ruled;
    }
    if presented.states.contains(State::Invisible) {
        return Presentation::Unavailable;
    }
    // A role text, which a landmark has, is something to say (921 to 924).
    if presented.landmark.is_some() {
        return Presentation::Content;
    }
    let blank = |text: Option<&str>| text.is_none_or(|text| text.trim().is_empty());
    // TODO(port): a landmark or region is layout when landmarks are not
    // reported (916 to 919), with that setting.
    let found = match presented.role {
        // TODO(port): NVDA reads the static text's whole text
        // (`makeTextInfo(POSITION_ALL)`); its name stands for it here.
        Some(Role::StaticText) => {
            if presented.name.as_ref().is_none_or(Name::is_blank) {
                Presentation::Layout
            } else {
                Presentation::Content
            }
        }
        Some(
            Role::Unknown
            | Role::Pane
            | Role::TextFrame
            | Role::RootPane
            | Role::LayeredPane
            | Role::ScrollPane
            | Role::SplitPane
            | Role::Section
            | Role::Paragraph
            | Role::TitleBar
            | Role::Label
            | Role::Whitespace
            | Role::Border,
        )
        | None => Presentation::Layout,
        Some(role) => {
            let unnamed = presented.name.as_ref().is_none_or(Name::is_blank)
                && blank(presented.description());
            let container = matches!(
                role,
                Role::Window
                    | Role::Panel
                    | Role::PropertyPage
                    | Role::Group
                    | Role::OptionPane
                    | Role::InternalFrame
                    | Role::Form
                    | Role::TableBody
                    | Role::Region
            );
            if unnamed && container {
                Presentation::Layout
            } else {
                Presentation::Content
            }
        }
    };
    match shape {
        Shape::Element { content } => uia::presentation(found, content),
        Shape::Object { .. } | Shape::Unknown => found,
    }
}

/// NVDA's `isPresentableFocusAncestor`, by [`whatever_it_says`] or else by its
/// presentation.
pub(super) fn presentable(presented: &Presented, shape: Shape) -> bool {
    if let Some(verdict) = whatever_it_says(presented, shape) {
        return verdict;
    }
    match presentation(presented, shape) {
        Presentation::Layout | Presentation::Unavailable => false,
        Presentation::Content => !matches!(
            presented.role,
            Some(Role::TreeItem | Role::ListItem | Role::ProgressBar | Role::EditableText)
        ),
    }
}

/// Whether an entered ancestor is announced, where neither its name nor its description has
/// a part in that: by a rule, or else by MSAA's overrides ([`iaccessible::presentable`]).
/// The text of a dialog that is not, as a window's own object is not, is not read, as NVDA
/// does not (`GenericWindow.isPresentableFocusAncestor`).
pub(crate) fn whatever_it_says(presented: &Presented, shape: Shape) -> Option<bool> {
    if let Some(ruled) = presented.announced_as_container {
        return Some(ruled);
    }
    match shape {
        // `ia2Web.py` 187 to 192: a page's row, whose cells say it.
        Shape::Object { page: true, .. } if presented.role == Some(Role::Row) => Some(false),
        Shape::Object {
            role,
            at,
            system_menu,
            page: _,
        } => iaccessible::presentable(role, at, system_menu),
        Shape::Element { .. } | Shape::Unknown => None,
    }
}

#[cfg(test)]
#[path = "presentation_tests.rs"]
mod tests;
