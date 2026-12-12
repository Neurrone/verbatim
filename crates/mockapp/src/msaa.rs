//! The scripted MSAA provider (the scripted provider of the real-API matrix and of recordings, `docs/design/rewrite/design.md`, "Three kinds of test").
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
//! Roles and states are the inverse of the tables in `verbatim_ia2::map`.

use verbatim_model::{Role, State, StateSet};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Accessibility::{IAccessible, NotifyWinEvent};
use windows::Win32::UI::WindowsAndMessaging::EVENT_OBJECT_NAMECHANGE;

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
    /// oleacc wraps every object it delivers in a wrapper of its own
    /// (`books/dev/src/reference/crates/verbatim-ia2.md`). Objects live on the window thread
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
                NodeAccessible {
                    tree: tree.clone(),
                    hwnd,
                    index,
                }
                .into()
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
        TreeCommand::ClientIdentity => give_client_identity(tree, hwnd),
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
        TreeCommand::Disconnect(id) => tree
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .disconnect(&id)?,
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

/// The `#[implement]`-generated COM object lives in its own module so the
/// module-level allow covers the macro's generated glue, matching the
/// pattern `verbatim-uia`'s `focus` and `events` modules use.
mod handler {
    #![allow(
        clippy::inline_always,
        clippy::ref_as_ptr,
        clippy::used_underscore_binding,
        clippy::too_many_arguments
    )]

    use std::mem::ManuallyDrop;
    use windows::Win32::Foundation::{E_POINTER, HWND, S_FALSE};

    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::System::Com::{
        DISPATCH_FLAGS, DISPPARAMS, EXCEPINFO, IDispatch, ITypeInfo,
    };
    use windows::Win32::System::Ole::IOleWindow;
    use windows::Win32::System::Variant::{
        VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_DISPATCH, VT_I4,
    };
    use windows::Win32::UI::Accessibility::{
        CLSID_AccPropServices, CreateStdAccessibleObject, IAccIdentity, IAccIdentity_Impl,
        IAccPropServices, IAccessible, IAccessible_Impl,
    };
    use windows::Win32::UI::WindowsAndMessaging::{OBJID_CLIENT, OBJID_WINDOW};
    use windows::core::Interface;
    use windows::core::{BSTR, Result as WinResult};
    use windows_core::{Error, implement};

    use super::{ROLE_ANSWER, role_to_msaa, states_to_msaa};
    use crate::hits;
    use crate::tree::SharedTree;

    /// The accessible object for one node. Every node in the tree is its own
    /// full `IAccessible`/`IDispatch` object — never a numbered "simple
    /// child" of a parent — which keeps navigation, event addressing, and
    /// property queries uniform regardless of tree depth.
    #[implement(IAccessible, Agile = false)]
    pub(crate) struct NodeAccessible {
        pub(crate) tree: SharedTree,
        pub(crate) hwnd: HWND,
        pub(crate) index: usize,
    }

    /// Resolves an MSAA `varChild` argument against `self.index`: either
    /// `CHILDID_SELF` (this node) or the 1-based position of one of this
    /// node's direct children (the "ask the parent about child N" shortcut
    /// MSAA allows without a separate `get_accChild` round trip).
    fn resolve_child(tree: &SharedTree, index: usize, child: &VARIANT) -> Option<usize> {
        // Only a VT_I4 names a child, or the object itself; anything else
        // is an invalid argument, as Windows' own objects answer.
        if child.vt() != VT_I4 {
            return None;
        }
        let child_id = i32::try_from(child).ok()?;
        if child_id == 0 {
            return Some(index);
        }
        let guard = tree
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let position = usize::try_from(child_id).ok()?.checked_sub(1)?;
        guard.nodes[index].children.get(position).copied()
    }

    /// Fails as a call on an object whose server has disconnected it
    /// (`RPC_E_DISCONNECTED`) when node `index` has died (`disconnect`).
    fn alive(tree: &SharedTree, index: usize) -> WinResult<()> {
        let dead = tree
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .nodes[index]
            .dead;
        if dead {
            return Err(Error::from_hresult(
                windows::Win32::Foundation::RPC_E_DISCONNECTED,
            ));
        }
        Ok(())
    }

    fn dispatch_variant(disp: IDispatch) -> VARIANT {
        VARIANT {
            Anonymous: VARIANT_0 {
                Anonymous: ManuallyDrop::new(VARIANT_0_0 {
                    vt: VT_DISPATCH,
                    wReserved1: 0,
                    wReserved2: 0,
                    wReserved3: 0,
                    Anonymous: VARIANT_0_0_0 {
                        pdispVal: ManuallyDrop::new(Some(disp)),
                    },
                }),
            },
        }
    }

    fn self_variant() -> VARIANT {
        VARIANT {
            Anonymous: VARIANT_0 {
                Anonymous: ManuallyDrop::new(VARIANT_0_0 {
                    vt: VT_I4,
                    wReserved1: 0,
                    wReserved2: 0,
                    wReserved3: 0,
                    Anonymous: VARIANT_0_0_0 { lVal: 0 },
                }),
            },
        }
    }

    impl IAccessible_Impl for NodeAccessible_Impl {
        fn accParent(&self) -> WinResult<IDispatch> {
            hits::hit(hits::Method::AccParent);
            alive(&self.tree, self.index)?;
            let parent = self
                .tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .nodes[self.index]
                .parent;
            match parent {
                Some(parent_index) => {
                    let accessible: IAccessible =
                        super::node_accessible(&self.tree, self.hwnd, parent_index);
                    Ok(accessible.into())
                }
                None => Err(Error::from_hresult(S_FALSE)),
            }
        }

        fn accChildCount(&self) -> WinResult<i32> {
            hits::hit(hits::Method::AccChildCount);
            alive(&self.tree, self.index)?;
            let guard = self
                .tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            i32::try_from(guard.nodes[self.index].children.len())
                .map_err(|_| Error::from_hresult(windows::Win32::Foundation::E_FAIL))
        }

        fn get_accChild(&self, varchild: &VARIANT) -> WinResult<IDispatch> {
            hits::hit(hits::Method::AccChild);
            alive(&self.tree, self.index)?;
            // Only a VT_I4 names a child.
            if varchild.vt() != VT_I4 {
                return Err(Error::from_hresult(
                    windows::Win32::Foundation::E_INVALIDARG,
                ));
            }
            let child_id = i32::try_from(varchild)?;
            if child_id == 0 {
                return Err(Error::from_hresult(
                    windows::Win32::Foundation::E_INVALIDARG,
                ));
            }
            let target = resolve_child(&self.tree, self.index, varchild)
                .ok_or_else(|| Error::from_hresult(windows::Win32::Foundation::E_INVALIDARG))?;
            let accessible: IAccessible = super::node_accessible(&self.tree, self.hwnd, target);
            Ok(accessible.into())
        }

        fn get_accName(&self, varchild: &VARIANT) -> WinResult<BSTR> {
            hits::hit(hits::Method::AccName);
            alive(&self.tree, self.index)?;
            let target = resolve_child(&self.tree, self.index, varchild)
                .ok_or_else(|| Error::from_hresult(S_FALSE))?;
            let guard = self
                .tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            match guard.nodes[target].name.as_deref() {
                Some(name) => Ok(name.into()),
                // S_FALSE, as for the description: a real provider answers
                // it for an object with no name, distinct from an empty one.
                None => Err(Error::from_hresult(S_FALSE)),
            }
        }

        fn get_accValue(&self, varchild: &VARIANT) -> WinResult<BSTR> {
            hits::hit(hits::Method::AccValue);
            alive(&self.tree, self.index)?;
            let target = resolve_child(&self.tree, self.index, varchild)
                .ok_or_else(|| Error::from_hresult(S_FALSE))?;
            let guard = self
                .tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            match guard.nodes[target].value.as_deref() {
                Some(value) => Ok(value.into()),
                // S_FALSE, as for the description: a real provider answers
                // it for an object with no value, distinct from an empty one.
                None => Err(Error::from_hresult(S_FALSE)),
            }
        }

        fn get_accDescription(&self, varchild: &VARIANT) -> WinResult<BSTR> {
            hits::hit(hits::Method::AccDescription);
            alive(&self.tree, self.index)?;
            let target = resolve_child(&self.tree, self.index, varchild)
                .ok_or_else(|| Error::from_hresult(S_FALSE))?;
            let guard = self
                .tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            match guard.nodes[target].description.as_deref() {
                Some(description) => Ok(description.into()),
                // S_FALSE is MSAA's "this object has no description",
                // distinct from an empty string.
                None => Err(Error::from_hresult(S_FALSE)),
            }
        }

        fn get_accRole(&self, varchild: &VARIANT) -> WinResult<VARIANT> {
            hits::hit(hits::Method::AccRole);
            alive(&self.tree, self.index)?;
            let target = resolve_child(&self.tree, self.index, varchild)
                .ok_or_else(|| Error::from_hresult(S_FALSE))?;
            match *ROLE_ANSWER
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
            {
                crate::stdin::PropertyAnswer::Fail => {
                    return Err(windows::Win32::Foundation::E_FAIL.into());
                }
                crate::stdin::PropertyAnswer::Empty => return Ok(VARIANT::default()),
                crate::stdin::PropertyAnswer::Usual => {}
            }
            let guard = self
                .tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let node = &guard.nodes[target];
            let role = if node.client_role {
                windows::Win32::UI::Accessibility::ROLE_SYSTEM_CLIENT
            } else {
                role_to_msaa(node.role)
            };
            Ok(VARIANT {
                Anonymous: VARIANT_0 {
                    Anonymous: ManuallyDrop::new(VARIANT_0_0 {
                        vt: VT_I4,
                        wReserved1: 0,
                        wReserved2: 0,
                        wReserved3: 0,
                        Anonymous: VARIANT_0_0_0 {
                            lVal: role.cast_signed(),
                        },
                    }),
                },
            })
        }

        fn get_accState(&self, varchild: &VARIANT) -> WinResult<VARIANT> {
            hits::hit(hits::Method::AccState);
            alive(&self.tree, self.index)?;
            let target = resolve_child(&self.tree, self.index, varchild)
                .ok_or_else(|| Error::from_hresult(S_FALSE))?;
            let guard = self
                .tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let states = states_to_msaa(guard.nodes[target].states);
            Ok(VARIANT {
                Anonymous: VARIANT_0 {
                    Anonymous: ManuallyDrop::new(VARIANT_0_0 {
                        vt: VT_I4,
                        wReserved1: 0,
                        wReserved2: 0,
                        wReserved3: 0,
                        Anonymous: VARIANT_0_0_0 {
                            lVal: states.cast_signed(),
                        },
                    }),
                },
            })
        }

        fn get_accHelp(&self, _varchild: &VARIANT) -> WinResult<BSTR> {
            hits::hit(hits::Method::AccHelp);
            alive(&self.tree, self.index)?;
            Err(Error::from_hresult(S_FALSE))
        }

        fn get_accHelpTopic(&self, _pszhelpfile: *mut BSTR, _varchild: &VARIANT) -> WinResult<i32> {
            hits::hit(hits::Method::AccHelpTopic);
            alive(&self.tree, self.index)?;
            Err(Error::from_hresult(S_FALSE))
        }

        fn get_accKeyboardShortcut(&self, varchild: &VARIANT) -> WinResult<BSTR> {
            hits::hit(hits::Method::AccKeyboardShortcut);
            alive(&self.tree, self.index)?;
            let target = resolve_child(&self.tree, self.index, varchild)
                .ok_or_else(|| Error::from_hresult(S_FALSE))?;
            let guard = self
                .tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            match guard.nodes[target].keyboard_shortcut.as_deref() {
                Some(shortcut) => Ok(shortcut.into()),
                // S_FALSE is MSAA's "this object has no shortcut".
                None => Err(Error::from_hresult(S_FALSE)),
            }
        }

        fn accFocus(&self) -> WinResult<VARIANT> {
            hits::hit(hits::Method::AccFocus);
            alive(&self.tree, self.index)?;
            let focused = self
                .tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .focused;
            // No node focused yet defaults to the root, matching MSAA
            // convention: a container with no focused descendant reports
            // itself.
            let target = focused.unwrap_or(0);
            if target == self.index {
                return Ok(self_variant());
            }
            let accessible: IAccessible = super::node_accessible(&self.tree, self.hwnd, target);
            Ok(dispatch_variant(accessible.into()))
        }

        fn accSelection(&self) -> WinResult<VARIANT> {
            hits::hit(hits::Method::AccSelection);
            alive(&self.tree, self.index)?;
            // The selected child, as its own object, as a real container
            // reports it; an empty variant when none of the children is
            // selected.
            let selected = {
                let guard = self
                    .tree
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                guard.nodes[self.index]
                    .children
                    .iter()
                    .copied()
                    .find(|&child| {
                        guard.nodes[child]
                            .states
                            .contains(verbatim_model::State::Selected)
                    })
            };
            let Some(index) = selected else {
                return Ok(VARIANT::default());
            };
            let accessible: IAccessible = super::node_accessible(&self.tree, self.hwnd, index);
            Ok(dispatch_variant(accessible.into()))
        }

        fn get_accDefaultAction(&self, varchild: &VARIANT) -> WinResult<BSTR> {
            hits::hit(hits::Method::AccDefaultAction);
            alive(&self.tree, self.index)?;
            let target = resolve_child(&self.tree, self.index, varchild)
                .ok_or_else(|| Error::from_hresult(S_FALSE))?;
            let guard = self
                .tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            match guard.nodes[target].default_action.as_deref() {
                Some(action) => Ok(action.into()),
                // S_FALSE is MSAA's "this object has no default action".
                None => Err(Error::from_hresult(S_FALSE)),
            }
        }

        fn accSelect(&self, _flagsselect: i32, _varchild: &VARIANT) -> WinResult<()> {
            hits::hit(hits::Method::AccSelect);
            alive(&self.tree, self.index)?;
            Ok(())
        }

        fn accLocation(
            &self,
            pxleft: *mut i32,
            pytop: *mut i32,
            pcxwidth: *mut i32,
            pcyheight: *mut i32,
            _varchild: &VARIANT,
        ) -> WinResult<()> {
            hits::hit(hits::Method::AccLocation);
            alive(&self.tree, self.index)?;
            let outputs = [pxleft, pytop, pcxwidth, pcyheight];
            if outputs.iter().any(|output| output.is_null()) {
                return Err(E_POINTER.into());
            }
            // The fixture's location, all 0 unless it gives one.
            let location = self
                .tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .nodes[self.index]
                .location;
            for (output, value) in outputs.into_iter().zip(location) {
                // SAFETY: a non-null out-parameter (checked above), which an
                // `accLocation` caller owns and points at an `i32`.
                unsafe { output.write(value) };
            }
            Ok(())
        }

        fn accNavigate(&self, navdir: i32, varstart: &VARIANT) -> WinResult<VARIANT> {
            use windows::Win32::UI::Accessibility::{
                NAVDIR_FIRSTCHILD, NAVDIR_LASTCHILD, NAVDIR_NEXT, NAVDIR_PREVIOUS,
            };
            hits::hit(hits::Method::AccNavigate);
            alive(&self.tree, self.index)?;
            let Some(start) = resolve_child(&self.tree, self.index, varstart) else {
                return Err(Error::from_hresult(S_FALSE));
            };
            let target = {
                let guard = self
                    .tree
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let navdir = navdir.cast_unsigned();
                if navdir == NAVDIR_FIRSTCHILD {
                    guard.nodes[start].children.first().copied()
                } else if navdir == NAVDIR_LASTCHILD {
                    guard.nodes[start].children.last().copied()
                } else if navdir == NAVDIR_NEXT {
                    guard.sibling(start, 1)
                } else if navdir == NAVDIR_PREVIOUS {
                    guard.sibling(start, -1)
                } else {
                    None
                }
            };
            match target {
                Some(index) => {
                    let accessible: IAccessible =
                        super::node_accessible(&self.tree, self.hwnd, index);
                    Ok(dispatch_variant(accessible.into()))
                }
                None => Err(Error::from_hresult(S_FALSE)),
            }
        }

        fn accHitTest(&self, _xleft: i32, _ytop: i32) -> WinResult<VARIANT> {
            hits::hit(hits::Method::AccHitTest);
            alive(&self.tree, self.index)?;
            Err(Error::from_hresult(S_FALSE))
        }

        fn accDoDefaultAction(&self, varchild: &VARIANT) -> WinResult<()> {
            hits::hit(hits::Method::AccDoDefaultAction);
            alive(&self.tree, self.index)?;
            let target = resolve_child(&self.tree, self.index, varchild)
                .ok_or_else(|| Error::from_hresult(S_FALSE))?;
            let guard = self
                .tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if guard.nodes[target].default_action.is_some() {
                Ok(())
            } else {
                Err(Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL))
            }
        }

        fn put_accName(&self, _varchild: &VARIANT, _szname: &BSTR) -> WinResult<()> {
            hits::hit(hits::Method::PutAccName);
            alive(&self.tree, self.index)?;
            Err(Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL))
        }

        fn put_accValue(&self, _varchild: &VARIANT, _szvalue: &BSTR) -> WinResult<()> {
            hits::hit(hits::Method::PutAccValue);
            alive(&self.tree, self.index)?;
            Err(Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL))
        }
    }

    /// The root node's object once `client-identity` is given: the root's
    /// own object, `inner`, answering everything but its parent, which is
    /// the window's own window object, as a client area's is, and
    /// `IAccIdentity` besides, with the address of `hwnd`'s client area.
    #[implement(IAccessible, IAccIdentity, IOleWindow, Agile = false)]
    pub(crate) struct IdentifiedRoot {
        pub(crate) inner: IAccessible,
        pub(crate) hwnd: HWND,
    }

    /// A Windows Forms object names its control's window itself
    /// (`IOleWindow`); an identified root leaves it to Windows, failing.
    impl windows::Win32::System::Ole::IOleWindow_Impl for IdentifiedRoot_Impl {
        fn GetWindow(&self) -> WinResult<HWND> {
            Err(windows::Win32::Foundation::E_NOTIMPL.into())
        }
        fn ContextSensitiveHelp(&self, _fentermode: windows_core::BOOL) -> WinResult<()> {
            Err(windows::Win32::Foundation::E_NOTIMPL.into())
        }
    }

    impl IAccIdentity_Impl for IdentifiedRoot_Impl {
        fn GetIdentityString(
            &self,
            dwidchild: u32,
            ppidstring: *mut *mut u8,
            pdwidstringlen: *mut u32,
        ) -> WinResult<()> {
            // SAFETY: creates an in-process COM object on the window
            // thread, which initialized COM.
            let services: IAccPropServices =
                unsafe { CoCreateInstance(&CLSID_AccPropServices, None, CLSCTX_INPROC_SERVER) }?;
            // SAFETY: the out-parameters are the caller's, passed on as
            // `IAccIdentity` hands them over; the string is allocated with
            // `CoTaskMemAlloc`, which the caller frees.
            unsafe {
                services.ComposeHwndIdentityString(
                    self.hwnd,
                    OBJID_CLIENT.0.cast_unsigned(),
                    dwidchild,
                    ppidstring,
                    pdwidstringlen,
                )
            }
        }
    }

    impl IAccessible_Impl for IdentifiedRoot_Impl {
        fn accParent(&self) -> WinResult<IDispatch> {
            hits::hit(hits::Method::AccParent);
            // The window's own window object, which Windows provides, as
            // the parent of a window's client area is.
            let mut parent: *mut core::ffi::c_void = std::ptr::null_mut();
            // SAFETY: `hwnd` is this window's own live handle, and `parent`
            // a local that receives an `IDispatch` on success.
            unsafe {
                CreateStdAccessibleObject(
                    self.hwnd,
                    OBJID_WINDOW.0,
                    &IDispatch::IID,
                    &raw mut parent,
                )
            }?;
            // SAFETY: on success `parent` holds an owned `IDispatch`.
            Ok(unsafe { IDispatch::from_raw(parent) })
        }
        fn accChildCount(&self) -> WinResult<i32> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.accChildCount() }
        }
        fn get_accChild(&self, varchild: &VARIANT) -> WinResult<IDispatch> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.get_accChild(varchild) }
        }
        fn get_accName(&self, varchild: &VARIANT) -> WinResult<BSTR> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.get_accName(varchild) }
        }
        fn get_accValue(&self, varchild: &VARIANT) -> WinResult<BSTR> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.get_accValue(varchild) }
        }
        fn get_accDescription(&self, varchild: &VARIANT) -> WinResult<BSTR> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.get_accDescription(varchild) }
        }
        fn get_accRole(&self, varchild: &VARIANT) -> WinResult<VARIANT> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.get_accRole(varchild) }
        }
        fn get_accState(&self, varchild: &VARIANT) -> WinResult<VARIANT> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.get_accState(varchild) }
        }
        fn get_accHelp(&self, varchild: &VARIANT) -> WinResult<BSTR> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.get_accHelp(varchild) }
        }
        fn get_accHelpTopic(&self, pszhelpfile: *mut BSTR, varchild: &VARIANT) -> WinResult<i32> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.get_accHelpTopic(pszhelpfile, varchild) }
        }
        fn get_accKeyboardShortcut(&self, varchild: &VARIANT) -> WinResult<BSTR> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.get_accKeyboardShortcut(varchild) }
        }
        fn accFocus(&self) -> WinResult<VARIANT> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.accFocus() }
        }
        fn accSelection(&self) -> WinResult<VARIANT> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.accSelection() }
        }
        fn get_accDefaultAction(&self, varchild: &VARIANT) -> WinResult<BSTR> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.get_accDefaultAction(varchild) }
        }
        fn accSelect(&self, flagsselect: i32, varchild: &VARIANT) -> WinResult<()> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.accSelect(flagsselect, varchild) }
        }
        fn accLocation(
            &self,
            pxleft: *mut i32,
            pytop: *mut i32,
            pcxwidth: *mut i32,
            pcyheight: *mut i32,
            varchild: &VARIANT,
        ) -> WinResult<()> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe {
                self.inner
                    .accLocation(pxleft, pytop, pcxwidth, pcyheight, varchild)
            }
        }
        fn accNavigate(&self, navdir: i32, varstart: &VARIANT) -> WinResult<VARIANT> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.accNavigate(navdir, varstart) }
        }
        fn accHitTest(&self, xleft: i32, ytop: i32) -> WinResult<VARIANT> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.accHitTest(xleft, ytop) }
        }
        fn accDoDefaultAction(&self, varchild: &VARIANT) -> WinResult<()> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.accDoDefaultAction(varchild) }
        }
        fn put_accName(&self, varchild: &VARIANT, szname: &BSTR) -> WinResult<()> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.put_accName(varchild, szname) }
        }
        fn put_accValue(&self, varchild: &VARIANT, szvalue: &BSTR) -> WinResult<()> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.put_accValue(varchild, szvalue) }
        }
    }

    impl windows::Win32::System::Com::IDispatch_Impl for IdentifiedRoot_Impl {
        fn GetTypeInfoCount(&self) -> WinResult<u32> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.GetTypeInfoCount() }
        }
        fn GetTypeInfo(&self, itinfo: u32, lcid: u32) -> WinResult<ITypeInfo> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.GetTypeInfo(itinfo, lcid) }
        }
        fn GetIDsOfNames(
            &self,
            riid: *const windows_core::GUID,
            rgsznames: *const windows_core::PCWSTR,
            cnames: u32,
            lcid: u32,
            rgdispid: *mut i32,
        ) -> WinResult<()> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe {
                self.inner
                    .GetIDsOfNames(riid, rgsznames, cnames, lcid, rgdispid)
            }
        }
        fn Invoke(
            &self,
            dispidmember: i32,
            riid: *const windows_core::GUID,
            lcid: u32,
            wflags: DISPATCH_FLAGS,
            pdispparams: *const DISPPARAMS,
            pvarresult: *mut VARIANT,
            pexcepinfo: *mut EXCEPINFO,
            puargerr: *mut u32,
        ) -> WinResult<()> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe {
                self.inner.Invoke(
                    dispidmember,
                    riid,
                    lcid,
                    wflags,
                    pdispparams,
                    Some(pvarresult),
                    Some(pexcepinfo),
                    Some(puargerr),
                )
            }
        }
    }

    impl windows::Win32::System::Com::IDispatch_Impl for NodeAccessible_Impl {
        fn GetTypeInfoCount(&self) -> WinResult<u32> {
            hits::hit(hits::Method::GetTypeInfoCount);
            Ok(0)
        }

        fn GetTypeInfo(&self, _itinfo: u32, _lcid: u32) -> WinResult<ITypeInfo> {
            hits::hit(hits::Method::GetTypeInfo);
            Err(Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL))
        }

        fn GetIDsOfNames(
            &self,
            _riid: *const windows_core::GUID,
            _rgsznames: *const windows_core::PCWSTR,
            _cnames: u32,
            _lcid: u32,
            _rgdispid: *mut i32,
        ) -> WinResult<()> {
            hits::hit(hits::Method::GetIdsOfNames);
            Err(Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL))
        }

        fn Invoke(
            &self,
            _dispidmember: i32,
            _riid: *const windows_core::GUID,
            _lcid: u32,
            _wflags: DISPATCH_FLAGS,
            _pdispparams: *const DISPPARAMS,
            _pvarresult: *mut VARIANT,
            _pexcepinfo: *mut EXCEPINFO,
            _puargerr: *mut u32,
        ) -> WinResult<()> {
            hits::hit(hits::Method::DispatchInvoke);
            Err(Error::from_hresult(
                windows::Win32::Foundation::DISP_E_MEMBERNOTFOUND,
            ))
        }
    }
}
