//! Whether an ancestor the focus enters is spoken: NVDA's
//! `_get_presentationType` (`NVDAObjects/__init__.py` 909 to 979) and
//! `_get_isPresentableFocusAncestor` (1164 to 1178), with the UI Automation
//! and MSAA overrides outside the web classes and app modules
//! (`docs/design/live-focus.md`, section 6.7).
// TODO(port): the overrides of app modules and of the web and Office
// classes, each in its phase: `appModules/explorer.py`, `itunes.py`,
// `lockapp.py`, `logonui.py`, `nlnotes.py`, `nvda.py`, `powerpnt.py`,
// `taskmgr.py`, `tween.py`; `NVDAObjects/IAccessible/ia2Web.py`,
// `MSHTML.py`, `mozilla.py`, `msOffice.py`, `mscandui.py`, `winword.py`;
// `NVDAObjects/UIA/excel.py`; and the classic task list's
// (`NVDAObjects/IAccessible/__init__.py` 2479 to 2480, 2875 to 2876), which
// needs its window's class kept in the line.
// TODO(port): the `Dialog` item (`docs/roadmap/product.md`): a dialog's
// dialog text and a group box's label text as its description
// (`NVDAObjects/behaviors.py` 189 to 194; `NVDAObjects/IAccessible/__init__.py`
// 2389 to 2398).

use verbatim_model::request::MsaaIds;
use verbatim_model::{Role, State};

use super::{Name, Presented};

/// `OBJID_CLIENT`.
const CLIENT: i32 = -4;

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
    /// An MSAA object at these ids.
    Object {
        /// Its ids.
        at: MsaaIds,
        /// Whether its window has a system menu (`WS_SYSMENU`).
        system_menu: bool,
    },
    /// No identity tells which API read it: no override applies.
    Unknown,
}

/// NVDA's presentation types.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Presentation {
    Unavailable,
    Layout,
    Content,
}

/// NVDA's `presentationType`, with UI Automation's override
/// (`NVDAObjects/UIA/__init__.py` 2121 to 2128). The three settings it reads,
/// `reportLandmarks`, `reportTables` and `reportTableCellCoords`, are at
/// their schema defaults, all true (`config/configSpec.py`), so none makes a
/// role layout.
// TODO(port): the settings once the settings file carries them; the
// landmark and `roleText`, set only by the web classes.
pub(super) fn presentation(presented: &Presented, shape: Shape) -> Presentation {
    if presented.states.contains(State::Invisible) {
        return Presentation::Unavailable;
    }
    let blank = |text: Option<&str>| text.is_none_or(|text| text.trim().is_empty());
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
        // TODO(port): `TEXTFRAME`, `ROOTPANE`, `LAYEREDPANE`, `SCROLLPANE`,
        // `SPLITPANE`, `SECTION`, `PARAGRAPH` and `LABEL`, which Verbatim's
        // `Role` lacks.
        Some(Role::Unknown | Role::Pane | Role::TitleBar | Role::Whitespace | Role::Border)
        | None => Presentation::Layout,
        Some(role) => {
            let unnamed = presented.name.as_ref().is_none_or(Name::is_blank)
                && blank(presented.description.as_deref());
            // TODO(port): `PANEL`, `TEXTFRAME`, `OPTIONPANE`,
            // `INTERNALFRAME`, `FORM`, `TABLEBODY` and `REGION`.
            if unnamed && matches!(role, Role::Window | Role::PropertyPage | Role::Group) {
                Presentation::Layout
            } else {
                Presentation::Content
            }
        }
    };
    match (found, shape) {
        (Presentation::Content, Shape::Element { content: false }) => Presentation::Layout,
        (found, Shape::Element { .. } | Shape::Object { .. } | Shape::Unknown) => found,
    }
}

/// NVDA's `isPresentableFocusAncestor`, with MSAA's top-level client
/// (`NVDAObjects/IAccessible/__init__.py` 2095 to 2106) and its window
/// objects (753 to 754, 2300 to 2306). Verbatim's role map merges MSAA's
/// client and pane into the pane role, so an MSAA pane at the client's
/// place is taken for the client (`docs/parity/focus-context.md`).
pub(super) fn presentable(presented: &Presented, shape: Shape) -> bool {
    if let Shape::Object { at, system_menu } = shape {
        let client = presented.role == Some(Role::Pane) && at.object == CLIENT && at.child == 0;
        if client && system_menu {
            return true;
        }
        if presented.role == Some(Role::Window) && at.child == 0 {
            return false;
        }
    }
    match presentation(presented, shape) {
        Presentation::Layout | Presentation::Unavailable => false,
        Presentation::Content => !matches!(
            presented.role,
            Some(Role::TreeItem | Role::ListItem | Role::ProgressBar | Role::EditableText)
        ),
    }
}

#[cfg(test)]
#[path = "presentation_tests.rs"]
mod tests;
