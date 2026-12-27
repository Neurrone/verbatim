//! The scripted MSAA provider (the scripted provider of the real-API matrix and of recordings).
//!
//! Every node gets its own `IAccessible` COM object on demand, addressed
//! two ways: the window's default client object (`OBJID_CLIENT`) is always
//! the root, and every node additionally answers `WM_GETOBJECT` under a
//! custom, positive object id (`index + 1`, since positive ids are reserved
//! for application use per the MSAA object-identifier convention) so
//! `NotifyWinEvent` can address any node directly without needing per-node
//! `HWND`s. Deliberately does not answer `WM_GETOBJECT` for the UIA root
//! object id, so [`verbatim_uia::raw_probe`] finds no provider and the
//! window arbitrates to MSAA.
//!
//! A node whose fixture gives it an `ia2` has `IAccessible2` too ([`ia2`]).
//!
//! Roles and states are the inverse of the tables in `verbatim_ia2::map`.

mod handler;
mod ia2;
mod passed_on;

use verbatim_model::{Role, State, StateSet};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Accessibility::{IAccessible, NotifyWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_DESCRIPTIONCHANGE, EVENT_OBJECT_FOCUS, EVENT_OBJECT_NAMECHANGE,
};

use crate::stdin::TreeCommand;
use crate::tree::SharedTree;

pub(crate) use handler::NodeAccessible;

/// The `idChild` MSAA always uses for these objects: every node is its own
/// full object (never addressed as a numbered simple child of another), so
/// self-reference is the only child id ever needed at the `WinEvent` boundary.
const CHILDID_SELF: i32 = 0;

thread_local! {
    /// Each node's one accessible object, by its window and index, handed
    /// out by `WM_GETOBJECT`, `accParent`, `accChild`, `accFocus`, and
    /// `accSelection` alike, as a provider that keeps its objects does. A
    /// client in another process still meets a new object each time:
    /// oleacc wraps every object it delivers in a wrapper of its own.
    /// Objects live on the window thread
    /// that made them.
    static OBJECTS: std::cell::RefCell<std::collections::HashMap<(isize, usize), IAccessible>> =
        std::cell::RefCell::default();
}

/// The accessible object for `index` in `hwnd`'s tree, the same one each
/// time it is asked for ([`OBJECTS`]).
pub(crate) fn node_accessible(tree: &SharedTree, hwnd: HWND, index: usize) -> IAccessible {
    OBJECTS.with(|objects| {
        objects
            .borrow_mut()
            .entry((hwnd.0 as isize, index))
            .or_insert_with(|| {
                let plain: IAccessible = NodeAccessible {
                    tree: tree.clone(),
                    hwnd,
                    index,
                }
                .into();
                let more = tree
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .nodes[index]
                    .ia2
                    .clone();
                match more {
                    Some(answers) => ia2::with(plain, *answers),
                    None => plain,
                }
            })
            .clone()
    })
}

/// `client-identity`: the root's object from now on answers `IAccIdentity`
/// too, with the address of `hwnd`'s client area.
fn give_client_identity(tree: &SharedTree, hwnd: HWND) {
    let root = handler::IdentifiedRoot {
        inner: node_accessible(tree, hwnd, 0),
        hwnd,
    };
    OBJECTS.with(|objects| {
        objects
            .borrow_mut()
            .insert((hwnd.0 as isize, 0), root.into());
    });
}

/// How every object answers `accRole` (`answer-acc-role`).
static ROLE_ANSWER: std::sync::Mutex<crate::stdin::PropertyAnswer> =
    std::sync::Mutex::new(crate::stdin::PropertyAnswer::Usual);

/// How every object answers `accNavigate` (`answer-acc-navigate`).
static NAVIGATE_ANSWER: std::sync::Mutex<crate::stdin::NavigateAnswer> =
    std::sync::Mutex::new(crate::stdin::NavigateAnswer::Usual);

/// The window whose client object the root's `accParent` answers
/// (`answer-acc-parent`), 0 for none.
static PARENT_ANSWER: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// Has the root's `accParent` answer `window`'s client object from now on
/// (`answer-acc-parent`).
pub(crate) fn answer_acc_parent(window: isize) {
    PARENT_ANSWER.store(window, std::sync::atomic::Ordering::Relaxed);
}

/// Has every object answer `accNavigate` as `answer` says from now on
/// (`answer-acc-navigate`).
pub(crate) fn answer_acc_navigate(answer: crate::stdin::NavigateAnswer) {
    *NAVIGATE_ANSWER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = answer;
}

/// Has every object answer `accRole` as `answer` says from now on
/// (`answer-acc-role`).
pub(crate) fn answer_acc_role(answer: crate::stdin::PropertyAnswer) {
    *ROLE_ANSWER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = answer;
}

/// The custom `idObject` mockapp answers `WM_GETOBJECT` with for `index`,
/// letting events address any node directly. Always positive, since
/// negative values are reserved for the standard object identifiers
/// (`OBJID_CLIENT` and friends).
pub(crate) fn objid_for(index: usize) -> i32 {
    i32::try_from(index + 1).unwrap_or(i32::MAX)
}

/// The inverse of [`objid_for`], for `WM_GETOBJECT` dispatch.
pub(crate) fn index_from_objid(objid: i32) -> Option<usize> {
    (objid > 0)
        .then(|| usize::try_from(objid - 1).ok())
        .flatten()
}

/// Applies a parsed stdin [`Command`] against `tree` and raises the matching
/// `WinEvent`. Runs on the window thread.
pub(crate) fn apply_command(
    tree: &SharedTree,
    hwnd: HWND,
    command: TreeCommand,
) -> Result<(), String> {
    let unknown = |id: &str| format!("no node has the id {id}");
    match command {
        TreeCommand::SetName(id, text) => {
            let index = set_name(tree, &id, text).ok_or_else(|| unknown(&id))?;
            notify(hwnd, EVENT_OBJECT_NAMECHANGE, index);
        }
        TreeCommand::SetDescription(id, text) => {
            let index = {
                let mut guard = tree
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let index = guard.index_of(&id).ok_or_else(|| unknown(&id))?;
                guard.nodes[index].description = Some(text);
                index
            };
            notify(hwnd, EVENT_OBJECT_DESCRIPTIONCHANGE, index);
        }
        TreeCommand::SetText(..) => {
            return Err("set-text is not supported on the msaa backend".into());
        }
        TreeCommand::SetValue(..) => {
            return Err("set-value is not supported on the msaa backend".into());
        }
        TreeCommand::ClientIdentity => give_client_identity(tree, hwnd),
        TreeCommand::Focus(id) => {
            let index = tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .focus(&id)?;
            notify(hwnd, EVENT_OBJECT_FOCUS, index);
        }
        TreeCommand::Unlink(..) => {
            return Err("unlink is not supported on the msaa backend".into());
        }
        TreeCommand::Raise(_, _, Some(_)) => {
            return Err("a WinEvent carries no value".into());
        }
        TreeCommand::Raise(id, event, None) => {
            let index = tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .index_of(&id)
                .ok_or_else(|| unknown(&id))?;
            notify(hwnd, event.cast_unsigned(), index);
        }
        TreeCommand::Select(..) => {
            return Err("select is not supported on the msaa backend".into());
        }
        TreeCommand::Caret(_, _, _, true) => {
            return Err("a caret at the selection's end is UIA's TextPattern2 only".into());
        }
        TreeCommand::Caret(id, start, end, false) => {
            // The text is the edit control's, which holds the first node
            // with text, in the control's own offsets.
            let holder = {
                let guard = tree
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let index = guard.index_of(&id).ok_or_else(|| unknown(&id))?;
                guard.nodes.iter().position(|node| node.text.is_some()) == Some(index)
            };
            if !holder {
                return Err(format!("{id} is not the node the edit control holds"));
            }
            let edit = crate::edit::find(hwnd).ok_or("the window hosts no edit control")?;
            crate::tree::check_selection(start, end, crate::edit::length(edit)?)?;
            crate::edit::select(edit, start, end);
        }
        TreeCommand::Disconnect(_, Some(_)) => {
            return Err("disconnect in a method is not supported on the msaa backend".into());
        }
        TreeCommand::Disconnect(id, None) => tree
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .disconnect(&id)?,
        TreeCommand::Loop(id, to) => tree
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .loop_to(&id, &to)?,
    }
    Ok(())
}

fn set_name(tree: &SharedTree, id: &str, name: Option<String>) -> Option<usize> {
    let mut guard = tree
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let index = guard.index_of(id)?;
    guard.nodes[index].name = name;
    Some(index)
}

fn notify(hwnd: HWND, event: u32, index: usize) {
    // SAFETY: `hwnd` is the mockapp window's own live handle; `objid_for`
    // names an object this window's `WM_GETOBJECT` handler answers.
    unsafe {
        NotifyWinEvent(event, hwnd, objid_for(index), CHILDID_SELF);
    }
}

/// The inverse of `verbatim_ia2::map::role_from_msaa`, restricted to roles
/// that map cleanly in both directions. A fixture author who picks
/// [`Role::Pane`] or [`Role::MenuBar`] gets [`Role::Unknown`] back on read,
/// because `verbatim_ia2`'s forward table does not cover those MSAA roles
/// yet (M1 scope); that mirrors the client stack, not a mockapp gap.
fn role_to_msaa(role: Role) -> u32 {
    use windows::Win32::UI::Accessibility::{
        ROLE_SYSTEM_ALERT, ROLE_SYSTEM_CHECKBUTTON, ROLE_SYSTEM_COMBOBOX, ROLE_SYSTEM_DIALOG,
        ROLE_SYSTEM_GROUPING, ROLE_SYSTEM_HELPBALLOON, ROLE_SYSTEM_LINK, ROLE_SYSTEM_LIST,
        ROLE_SYSTEM_LISTITEM, ROLE_SYSTEM_MENUITEM, ROLE_SYSTEM_MENUPOPUP, ROLE_SYSTEM_OUTLINE,
        ROLE_SYSTEM_OUTLINEITEM, ROLE_SYSTEM_PAGETAB, ROLE_SYSTEM_PAGETABLIST,
        ROLE_SYSTEM_PROGRESSBAR, ROLE_SYSTEM_PROPERTYPAGE, ROLE_SYSTEM_PUSHBUTTON,
        ROLE_SYSTEM_RADIOBUTTON, ROLE_SYSTEM_SLIDER, ROLE_SYSTEM_SPINBUTTON,
        ROLE_SYSTEM_STATICTEXT, ROLE_SYSTEM_STATUSBAR, ROLE_SYSTEM_TEXT, ROLE_SYSTEM_TOOLBAR,
        ROLE_SYSTEM_TOOLTIP, ROLE_SYSTEM_WINDOW,
    };
    match role {
        Role::Button => ROLE_SYSTEM_PUSHBUTTON,
        Role::CheckBox => ROLE_SYSTEM_CHECKBUTTON,
        Role::ComboBox => ROLE_SYSTEM_COMBOBOX,
        Role::Slider => ROLE_SYSTEM_SLIDER,
        Role::ListItem => ROLE_SYSTEM_LISTITEM,
        Role::List => ROLE_SYSTEM_LIST,
        Role::MenuItem => ROLE_SYSTEM_MENUITEM,
        Role::Menu => ROLE_SYSTEM_MENUPOPUP,
        Role::Dialog => ROLE_SYSTEM_DIALOG,
        Role::Window => ROLE_SYSTEM_WINDOW,
        Role::StaticText => ROLE_SYSTEM_STATICTEXT,
        Role::EditableText => ROLE_SYSTEM_TEXT,
        Role::PropertyPage => ROLE_SYSTEM_PROPERTYPAGE,
        Role::Group => ROLE_SYSTEM_GROUPING,
        Role::SpinButton => ROLE_SYSTEM_SPINBUTTON,
        Role::RadioButton => ROLE_SYSTEM_RADIOBUTTON,
        Role::Link => ROLE_SYSTEM_LINK,
        Role::ToolBar => ROLE_SYSTEM_TOOLBAR,
        Role::StatusBar => ROLE_SYSTEM_STATUSBAR,
        Role::TabControl => ROLE_SYSTEM_PAGETABLIST,
        Role::Tab => ROLE_SYSTEM_PAGETAB,
        Role::Tree => ROLE_SYSTEM_OUTLINE,
        Role::TreeItem => ROLE_SYSTEM_OUTLINEITEM,
        Role::ProgressBar => ROLE_SYSTEM_PROGRESSBAR,
        Role::ToolTip => ROLE_SYSTEM_TOOLTIP,
        Role::HelpBalloon => ROLE_SYSTEM_HELPBALLOON,
        Role::Alert => ROLE_SYSTEM_ALERT,
        // These roles have no MSAA counterpart in the current
        // `verbatim_ia2` forward map.
        Role::Pane
        | Role::MenuBar
        | Role::ToggleButton
        | Role::SplitButton
        | Role::DropDownButton
        | Role::MenuButton
        | Role::Graphic
        | Role::ScrollBar
        | Role::Table
        | Role::Row
        | Role::Cell
        | Role::ColumnHeader
        | Role::RowHeader
        | Role::Header
        | Role::HeaderItem
        | Role::DataGrid
        | Role::DataItem
        | Role::Calendar
        | Role::TitleBar
        | Role::Separator
        | Role::Document
        | Role::Application
        | Role::HotkeyField
        | Role::Thumb
        | Role::Terminal
        | Role::IpAddress
        | Role::Animation
        | Role::Clock
        | Role::DropList
        | Role::Dial
        | Role::Grip
        | Role::Indicator
        | Role::Border
        | Role::Whitespace
        | Role::Math
        | Role::Chart
        | Role::Diagram
        | Role::Column
        | Role::Character
        | Role::Sound
        | Role::TreeViewButton
        | Role::DropDownButtonGrid
        | Role::Caret
        | Role::Cursor
        | Role::BusyIndicator
        | Role::Heading
        | Role::Paragraph
        | Role::BlockQuote
        | Role::Section
        | Role::Article
        | Role::Region
        | Role::Landmark
        | Role::Figure
        | Role::Caption
        | Role::Footnote
        | Role::Endnote
        | Role::Note
        | Role::Comment
        | Role::Suggestion
        | Role::Definition
        | Role::MarkedContent
        | Role::InsertedContent
        | Role::DeletedContent
        | Role::Page
        | Role::Footer
        | Role::Form
        | Role::Frame
        | Role::InternalFrame
        | Role::TextFrame
        | Role::EmbeddedObject
        | Role::Icon
        | Role::DesktopIcon
        | Role::ImageMap
        | Role::Canvas
        | Role::Shape
        | Role::ChartElement
        | Role::Video
        | Role::Audio
        | Role::Switch
        | Role::Label
        | Role::Box
        | Role::Panel
        | Role::Filler
        | Role::Line
        | Role::Ruler
        | Role::Viewport
        | Role::LayeredPane
        | Role::RootPane
        | Role::ScrollPane
        | Role::SplitPane
        | Role::GlassPane
        | Role::OptionPane
        | Role::DesktopPane
        | Role::DirectoryPane
        | Role::InputWindow
        | Role::EditBar
        | Role::RichEdit
        | Role::PasswordEdit
        | Role::DateEditor
        | Role::CheckMenuItem
        | Role::RadioMenuItem
        | Role::TearOffMenu
        | Role::ColorChooser
        | Role::FileChooser
        | Role::FontChooser
        | Role::TableBody
        | Role::TableFooter
        | Role::RedundantObject
        | Role::Unknown => 0,
    }
}

// MSAA `STATE_SYSTEM_*` bit values (winuser.h), mirroring the private
// constants in `verbatim_ia2::map`; redefined here since that module is not
// public and mockapp intentionally does not depend on `verbatim-ia2` from
// its shipped binary (only from its tests).
const STATE_SYSTEM_UNAVAILABLE: u32 = 0x0000_0001;
const STATE_SYSTEM_SELECTED: u32 = 0x0000_0002;
const STATE_SYSTEM_FOCUSED: u32 = 0x0000_0004;
const STATE_SYSTEM_PRESSED: u32 = 0x0000_0008;
const STATE_SYSTEM_CHECKED: u32 = 0x0000_0010;
const STATE_SYSTEM_MIXED: u32 = 0x0000_0020;
const STATE_SYSTEM_READONLY: u32 = 0x0000_0040;
const STATE_SYSTEM_EXPANDED: u32 = 0x0000_0200;
const STATE_SYSTEM_COLLAPSED: u32 = 0x0000_0400;
const STATE_SYSTEM_BUSY: u32 = 0x0000_0800;
const STATE_SYSTEM_INVISIBLE: u32 = 0x0000_8000;
const STATE_SYSTEM_OFFSCREEN: u32 = 0x0001_0000;
const STATE_SYSTEM_FOCUSABLE: u32 = 0x0010_0000;
const STATE_SYSTEM_SELECTABLE: u32 = 0x0020_0000;
const STATE_SYSTEM_PROTECTED: u32 = 0x2000_0000;
const STATE_SYSTEM_HASPOPUP: u32 = 0x4000_0000;

/// The inverse of `verbatim_ia2::map::states_from_msaa`: every [`State`]
/// that table maps has a bit here, so MSAA state fidelity round-trips for
/// every state MSAA can express (required, invalid entry, and checkable
/// have no MSAA bit).
fn states_to_msaa(states: StateSet) -> u32 {
    let mut bits = 0;
    let mut set = |state: State, bit: u32| {
        if states.contains(state) {
            bits |= bit;
        }
    };
    set(State::Focused, STATE_SYSTEM_FOCUSED);
    set(State::Focusable, STATE_SYSTEM_FOCUSABLE);
    set(State::Selected, STATE_SYSTEM_SELECTED);
    set(State::Selectable, STATE_SYSTEM_SELECTABLE);
    set(State::Checked, STATE_SYSTEM_CHECKED);
    set(State::Mixed, STATE_SYSTEM_MIXED);
    set(State::Disabled, STATE_SYSTEM_UNAVAILABLE);
    set(State::ReadOnly, STATE_SYSTEM_READONLY);
    set(State::Expanded, STATE_SYSTEM_EXPANDED);
    set(State::Collapsed, STATE_SYSTEM_COLLAPSED);
    set(State::Pressed, STATE_SYSTEM_PRESSED);
    set(State::HasPopup, STATE_SYSTEM_HASPOPUP);
    set(State::Protected, STATE_SYSTEM_PROTECTED);
    set(State::Offscreen, STATE_SYSTEM_OFFSCREEN);
    set(State::Invisible, STATE_SYSTEM_INVISIBLE);
    set(State::Busy, STATE_SYSTEM_BUSY);
    bits
}
