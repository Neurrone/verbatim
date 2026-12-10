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
use windows::Win32::UI::WindowsAndMessaging::{
    CONSOLE_CARET_VISIBLE, CreateWindowExW, EVENT_CONSOLE_CARET, EVENT_OBJECT_DESCRIPTIONCHANGE,
    EVENT_OBJECT_FOCUS, EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_NAMECHANGE,
    EVENT_OBJECT_SELECTION, EVENT_OBJECT_SHOW, EVENT_OBJECT_STATECHANGE,
    EVENT_OBJECT_TEXTSELECTIONCHANGED, EVENT_OBJECT_VALUECHANGE, OBJID_CARET, OBJID_CLIENT,
    WINDOW_EX_STYLE, WINDOW_STYLE,
};

use crate::stdin::Command;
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
                    generation: tree
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .nodes[index]
                        .generation,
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
        identified: true,
        window_parent: true,
    };
    OBJECTS.with(|objects| {
        objects
            .borrow_mut()
            .insert((hwnd.0 as isize, 0), root.into());
    });
}

/// `form-client`: the root's object from now on answers as a Windows
/// Forms form's client area does, with no identity string, and with the
/// window's own window object as its parent, which offers none either.
fn give_form_client(tree: &SharedTree, hwnd: HWND) {
    let root = handler::IdentifiedRoot {
        inner: node_accessible(tree, hwnd, 0),
        hwnd,
        identified: false,
        window_parent: true,
    };
    OBJECTS.with(|objects| {
        objects
            .borrow_mut()
            .insert((hwnd.0 as isize, 0), root.into());
    });
}

/// The child window `child-window` made in `hwnd`, of its class, if any.
fn child_window_of(hwnd: HWND) -> Option<HWND> {
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetClassNameW};
    let mut class = [0u16; 256];
    // SAFETY: `hwnd` is this thread's live window; the buffer outlives the
    // call, which writes at most its length.
    let length = unsafe { GetClassNameW(hwnd, &mut class) };
    if length == 0 {
        return None;
    }
    // SAFETY: a local search of `hwnd`'s children by the class name the
    // call above wrote, NUL-ended.
    unsafe {
        FindWindowExW(
            Some(hwnd),
            None,
            windows::core::PCWSTR(class.as_ptr()),
            windows::core::PCWSTR::null(),
        )
    }
    .ok()
}

/// `disable-client`: the root gains the unavailable state, and a state
/// change is raised on `hwnd`'s client area, as disabling a window raises.
fn disable_client(tree: &SharedTree, hwnd: HWND) {
    tree.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .nodes[0]
        .states
        .insert(State::Disabled);
    // SAFETY: `hwnd` is the mockapp window's own live handle, whose client
    // area its `WM_GETOBJECT` handler answers.
    unsafe {
        NotifyWinEvent(EVENT_OBJECT_STATECHANGE, hwnd, OBJID_CLIENT.0, CHILDID_SELF);
    }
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

/// Raises a text selection change on the edit control the window hosts,
/// with its caret where it is (the `caret-event` command).
fn raise_caret_event(hwnd: HWND) -> Result<(), String> {
    let edit = crate::edit::find(hwnd).ok_or("the window hosts no edit control")?;
    // SAFETY: `edit` is the edit control's live handle, a child of this
    // thread's window, which answers for its client object.
    unsafe {
        NotifyWinEvent(
            EVENT_OBJECT_TEXTSELECTIONCHANGED,
            edit,
            OBJID_CLIENT.0,
            CHILDID_SELF,
        );
    }
    Ok(())
}

/// Raises `EVENT_OBJECT_LOCATIONCHANGE`, or with `show`
/// `EVENT_OBJECT_SHOW`, on the system caret from window `hwnd`, as Windows
/// raises it when the application moves its caret or shows it again (the
/// `system-caret` command).
pub(crate) fn raise_system_caret(hwnd: HWND, show: bool) {
    let event = if show {
        EVENT_OBJECT_SHOW
    } else {
        EVENT_OBJECT_LOCATIONCHANGE
    };
    // SAFETY: `hwnd` is this thread's live window; the caret object is the
    // system's, answered for by the window's default proxy.
    unsafe {
        NotifyWinEvent(event, hwnd, OBJID_CARET.0, CHILDID_SELF);
    }
}

/// Raises `EVENT_CONSOLE_CARET` from window `hwnd`, its cursor visible at
/// `column` and `row`, as the console host raises it for its window (the
/// `console-caret` command).
pub(crate) fn raise_console_caret(hwnd: HWND, column: u16, row: u16) {
    let cell = i32::from(column) | (i32::from(row) << 16);
    let flags = i32::try_from(CONSOLE_CARET_VISIBLE).unwrap_or(i32::MAX);
    // SAFETY: `hwnd` is this thread's live window; the event carries no
    // object for anyone to ask for.
    unsafe {
        NotifyWinEvent(EVENT_CONSOLE_CARET, hwnd, flags, cell);
    }
}

/// Applies a parsed stdin [`Command`] against `tree` and raises the matching
/// `WinEvent`. Runs on the window thread.
#[expect(clippy::too_many_lines, reason = "one arm per stdin command")]
pub(crate) fn apply_command(tree: &SharedTree, hwnd: HWND, command: Command) -> Result<(), String> {
    let unknown = |id: &str| format!("no node has the id {id}");
    match command {
        Command::Focus(id) => {
            let index = focus_node(tree, &id).ok_or_else(|| unknown(&id))?;
            notify(hwnd, EVENT_OBJECT_FOCUS, index);
        }
        Command::SetFocus(id) => {
            focus_node(tree, &id).ok_or_else(|| unknown(&id))?;
        }
        Command::SetName(id, text) => {
            let index = set_name(tree, &id, text).ok_or_else(|| unknown(&id))?;
            notify(hwnd, EVENT_OBJECT_NAMECHANGE, index);
        }
        Command::SetValue(id, text) => {
            let index = set_value(tree, &id, text).ok_or_else(|| unknown(&id))?;
            notify(hwnd, EVENT_OBJECT_VALUECHANGE, index);
        }
        Command::SetRange(..) => return Err("set-range is the UIA backend's".to_owned()),
        Command::ClientName(text) => {
            tree.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .nodes[0]
                .name = (!text.is_empty()).then_some(text);
            // SAFETY: `hwnd` is the mockapp window's own live handle, whose
            // client area its `WM_GETOBJECT` handler answers.
            unsafe {
                NotifyWinEvent(EVENT_OBJECT_NAMECHANGE, hwnd, OBJID_CLIENT.0, CHILDID_SELF);
            }
        }
        Command::ClientIdentity => give_client_identity(tree, hwnd),
        Command::FormClient => give_form_client(tree, hwnd),
        Command::ChildClientIdentity => {
            give_client_identity(
                tree,
                child_window_of(hwnd).ok_or("there is no child window")?,
            );
        }
        Command::ChildWindow
        | Command::DestroyChildWindow
        | Command::ThreadWindow
        | Command::CloseThreadWindow(_)
        | Command::WindowFocus
        | Command::Minimize => {
            return Err("applied by the window".into());
        }
        Command::FailWindowElement => {
            return Err("fail-window-element is not supported on the msaa backend".into());
        }
        Command::AccFocusWindow(window) => {
            tree.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .acc_focus_window = Some(window);
        }
        Command::AccFocusStepwise => {
            tree.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .acc_focus_stepwise = true;
        }
        Command::DisableClient => disable_client(tree, hwnd),
        Command::FocusChild(container, child) => {
            let parent = tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .index_of(&container)
                .ok_or_else(|| unknown(&container))?;
            let index = focus_node(tree, &child).ok_or_else(|| unknown(&child))?;
            let child_id = {
                let mut guard = tree
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                guard.simple_children = Some(parent);
                guard.nodes[parent]
                    .children
                    .iter()
                    .position(|&node| node == index)
                    .ok_or_else(|| format!("{child} is not a child of {container}"))?
                    + 1
            };
            notify(hwnd, EVENT_OBJECT_FOCUS, parent);
            // SAFETY: `hwnd` is the mockapp window's own live handle, and
            // the container's object answers the child id as a simple child.
            unsafe {
                NotifyWinEvent(
                    EVENT_OBJECT_FOCUS,
                    hwnd,
                    objid_for(parent),
                    i32::try_from(child_id).unwrap_or(i32::MAX),
                );
            }
        }
        Command::Select(id) => {
            let index = select_node(tree, &id).ok_or_else(|| unknown(&id))?;
            notify(hwnd, EVENT_OBJECT_SELECTION, index);
        }
        Command::SetDescription(id, text) => {
            let index = with_node(tree, &id, |node| {
                node.description = (!text.is_empty()).then_some(text);
            })
            .ok_or_else(|| unknown(&id))?;
            notify(hwnd, EVENT_OBJECT_DESCRIPTIONCHANGE, index);
        }
        Command::SetStates(id, states) => {
            let index =
                with_node(tree, &id, |node| node.states = states).ok_or_else(|| unknown(&id))?;
            notify(hwnd, EVENT_OBJECT_STATECHANGE, index);
        }
        // MSAA has no notification event; `notify` is a UIA-backend command
        // (see crate::stdin::Command::Notify).
        Command::Notify(_) => return Err("notify is not supported on the msaa backend".into()),
        Command::SetControllerFor(..) => {
            return Err("set-controller-for is not supported on the msaa backend".into());
        }
        Command::CaretEvent(_) => raise_caret_event(hwnd)?,
        Command::ConsoleCaret(column, row) => raise_console_caret(hwnd, column, row),
        Command::SystemCaret(show) => {
            // The edit control owns the caret.
            let edit = crate::edit::find(hwnd).ok_or("the window hosts no edit control")?;
            raise_system_caret(edit, show);
        }
        Command::Caret(_, _, _, true) => {
            return Err("a caret at the selection's end is UIA's TextPattern2 only".into());
        }
        Command::Caret(_, start, end, false) => {
            // The text is the edit control's, in its own offsets.
            let edit = crate::edit::find(hwnd).ok_or("the window hosts no edit control")?;
            crate::edit::select(edit, start, end);
        }
        Command::SetText(_, text) => {
            // The text is the edit control's.
            let edit = crate::edit::find(hwnd).ok_or("the window hosts no edit control")?;
            crate::edit::set_text(edit, &text);
        }
        Command::StaleFocusOnLeft => {
            let edit = crate::edit::find(hwnd).ok_or("the window hosts no edit control")?;
            let tree = crate::tree_view::find(hwnd).ok_or("the window hosts no tree view")?;
            crate::edit::stale_focus_on_left(edit, (tree, crate::tree_view::selected_child(tree)));
            // SAFETY: `edit` is this thread's own live control; the window
            // it had the focus from is not needed.
            let _ = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(edit)) };
        }
        Command::EditFocus => {
            let edit = crate::edit::find(hwnd).ok_or("the window hosts no edit control")?;
            crate::edit::focus(edit);
        }
        Command::ListViewFocus(row) => {
            let list = crate::list_view::find(hwnd).ok_or("the window hosts no list view")?;
            // SAFETY: `list` is this thread's own live control.
            let _ = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(list)) };
            crate::list_view::focus_row(list, row);
        }
        Command::ListViewDelete(row) => {
            let list = crate::list_view::find(hwnd).ok_or("the window hosts no list view")?;
            crate::list_view::delete_row(list, row);
        }
        Command::Screen(..) => {
            return Err("screen is not supported on the msaa backend".into());
        }
        Command::Wrap(..) => {
            return Err("wrap is not supported on the msaa backend".into());
        }
        Command::TextChanged(_) => {
            let edit = crate::edit::find(hwnd).ok_or("the window hosts no edit control")?;
            // SAFETY: `edit` is the edit control's live handle, a child of
            // this thread's window, which answers for its client object.
            unsafe {
                NotifyWinEvent(EVENT_OBJECT_VALUECHANGE, edit, OBJID_CLIENT.0, CHILDID_SELF);
            }
        }
        Command::ActiveTextPosition(..) => {
            return Err("active-text-position is not supported on the msaa backend".into());
        }
        // Handled by the window thread before dispatch.
        Command::TakeRuntimeId(..) => {
            return Err("take-runtime-id is not supported on the msaa backend".into());
        }
        Command::ShareRuntimeId(..) => {
            return Err("share-runtime-id is not supported on the msaa backend".into());
        }
        Command::ReplaceItems(_) => {
            return Err("replace-items is not supported on the msaa backend".into());
        }
        Command::Disconnect(id) => tree
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .disconnect(&id)?,
        Command::DisconnectAtFirstChild(_) => {
            return Err("disconnect-at-first-child is not supported on the msaa backend".into());
        }
        Command::AnswerParent(..) => {
            return Err("answer-parent is not supported on the msaa backend".into());
        }
        Command::SlowParent(..) => {
            return Err("slow-parent is not supported on the msaa backend".into());
        }
        Command::SlowAccParent(id, ms) => {
            let mut guard = tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let index = guard.index_of(&id).ok_or_else(|| unknown(&id))?;
            guard.nodes[index].parent_delay = (ms, 0);
        }
        Command::FailAccParent(id) => {
            let mut guard = tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let index = guard.index_of(&id).ok_or_else(|| unknown(&id))?;
            guard.nodes[index].acc_parent_fails = true;
        }
        Command::Move(id, rect) => {
            with_node(tree, &id, |node| node.location = rect).ok_or_else(|| unknown(&id))?;
        }
        Command::FailAccLocation(id) => {
            with_node(tree, &id, |node| node.location_fails = true).ok_or_else(|| unknown(&id))?;
        }
        Command::Recreate(id) => {
            let index =
                with_node(tree, &id, |node| node.generation += 1).ok_or_else(|| unknown(&id))?;
            OBJECTS.with(|objects| objects.borrow_mut().remove(&(hwnd.0 as isize, index)));
        }
        Command::ReportWindow(_) => {
            return Err("report-window is not supported on the msaa backend".into());
        }
        Command::Flood(count, interval, kind) => flood(tree, hwnd, count, interval, kind)?,
        Command::Stall(..)
        | Command::OnActivate(_)
        | Command::SetTitle(_)
        | Command::Island(_)
        | Command::Slow(_)
        | Command::SlowPatterns(_)
        | Command::RefuseText(_)
        | Command::AnswerProperty(..)
        | Command::AnswerAccRole(_)
        | Command::Hold
        | Command::HoldMessage(_)
        | Command::Release
        | Command::AwaitAdvised(..)
        | Command::AwaitAdvisedAtLeast(..)
        | Command::Quit
        | Command::Unrecognized(_) => {}
    }
    Ok(())
}

fn focus_node(tree: &SharedTree, id: &str) -> Option<usize> {
    let mut guard = tree
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let index = guard.index_of(id)?;
    if let Some(previous) = guard.focused.replace(index) {
        guard.nodes[previous].states.remove(State::Focused);
    }
    guard.nodes[index].states.insert(State::Focused);
    Some(index)
}

/// Marks the node selected, moving the `Selected` state off any previously
/// selected node — the single-selection model `select` scripts.
fn select_node(tree: &SharedTree, id: &str) -> Option<usize> {
    let mut guard = tree
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let index = guard.index_of(id)?;
    if let Some(previous) = guard.selected.replace(index) {
        guard.nodes[previous].states.remove(State::Selected);
    }
    guard.nodes[index].states.insert(State::Selected);
    Some(index)
}

/// Changes the node `id` with `change`, returning its index.
fn with_node(
    tree: &SharedTree,
    id: &str,
    change: impl FnOnce(&mut crate::tree::NodeData),
) -> Option<usize> {
    let mut guard = tree
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let index = guard.index_of(id)?;
    change(&mut guard.nodes[index]);
    Some(index)
}

fn set_name(tree: &SharedTree, id: &str, text: String) -> Option<usize> {
    let mut guard = tree
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let index = guard.index_of(id)?;
    guard.nodes[index].name = (!text.is_empty()).then_some(text);
    Some(index)
}

fn set_value(tree: &SharedTree, id: &str, text: String) -> Option<usize> {
    let mut guard = tree
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let index = guard.index_of(id)?;
    guard.nodes[index].value = (!text.is_empty()).then_some(text);
    Some(index)
}

/// The object id the `n`th event of a flood on new objects names, none of
/// which the window answers for.
fn new_object(n: u32) -> i32 {
    i32::try_from(n.saturating_add(1000)).unwrap_or(i32::MAX)
}

/// `flood`: raises `count` events of `kind`, paced as UIA's `flood` is.
fn flood(
    tree: &SharedTree,
    hwnd: HWND,
    count: u32,
    interval: std::time::Duration,
    kind: crate::stdin::FloodKind,
) -> Result<(), String> {
    use crate::stdin::FloodKind;
    /// The floods this backend raises.
    #[derive(PartialEq, Eq)]
    enum Flood {
        NewValues,
        RepeatedValues,
        NewShows,
    }
    let flood = match kind {
        FloodKind::NewValues => Flood::NewValues,
        FloodKind::RepeatedValues => Flood::RepeatedValues,
        FloodKind::NewShows => Flood::NewShows,
        FloodKind::Name | FloodKind::Text => {
            return Err(format!(
                "flood {kind:?} is not supported on the msaa backend"
            ));
        }
    };
    let nodes = tree
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .nodes
        .len();
    // A show event is taken only from a tooltip window's objects, so the
    // flood's come from one of its own, hidden.
    let target = if flood == Flood::NewShows {
        hidden_tooltip()?
    } else {
        hwnd
    };
    let started = std::time::Instant::now();
    for raised in 0..count {
        if !interval.is_zero() {
            crate::window::wait_pumping(started + interval * raised)
                .map_err(|error| format!("the wait between two events failed: {error}"))?;
        }
        let (event, object) = match flood {
            Flood::NewValues => (EVENT_OBJECT_VALUECHANGE, new_object(raised)),
            Flood::RepeatedValues => (
                EVENT_OBJECT_VALUECHANGE,
                objid_for(usize::try_from(raised).unwrap_or(usize::MAX) % nodes.max(1)),
            ),
            Flood::NewShows => (EVENT_OBJECT_SHOW, new_object(raised)),
        };
        // SAFETY: `hwnd` is the mockapp window's own live handle.
        unsafe {
            NotifyWinEvent(event, target, object, CHILDID_SELF);
        }
    }
    Ok(())
}

thread_local! {
    /// The hidden tooltip window [`hidden_tooltip`] made, kept for the
    /// process, so a show event's class is still there when the hook
    /// reads it.
    static TOOLTIP: std::cell::Cell<Option<HWND>> = const { std::cell::Cell::new(None) };
}

/// The hidden window of the standard tooltip class, the one class whose
/// show events the hook takes, made once.
fn hidden_tooltip() -> Result<HWND, String> {
    use windows::Win32::UI::Controls::{
        ICC_WIN95_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx,
    };
    if let Some(window) = TOOLTIP.with(std::cell::Cell::get) {
        return Ok(window);
    }
    let controls = INITCOMMONCONTROLSEX {
        dwSize: u32::try_from(std::mem::size_of::<INITCOMMONCONTROLSEX>()).unwrap_or(0),
        dwICC: ICC_WIN95_CLASSES,
    };
    // SAFETY: `controls` is a live, correctly sized structure.
    let _ = unsafe { InitCommonControlsEx(&raw const controls) };
    // SAFETY: a plain window of a registered system class, kept until the
    // process ends.
    let window = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            windows::core::w!("tooltips_class32"),
            None,
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            None,
            None,
        )
    }
    .map_err(|error| format!("the tooltip window could not be created: {error}"))?;
    TOOLTIP.with(|tooltip| tooltip.set(Some(window)));
    Ok(window)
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
        /// The node's generation when the object was made (`recreate`).
        pub(crate) generation: u32,
    }

    /// Resolves an MSAA `varChild` argument against `self.index`: either
    /// `CHILDID_SELF` (this node) or the 1-based position of one of this
    /// node's direct children (the "ask the parent about child N" shortcut
    /// MSAA allows without a separate `get_accChild` round trip).
    fn resolve_child(tree: &SharedTree, index: usize, child: &VARIANT) -> Option<usize> {
        // Only a VT_I4 names a child.
        let child_id = if child.vt() == VT_I4 {
            i32::try_from(child).unwrap_or(0)
        } else {
            0
        };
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
    /// (`RPC_E_DISCONNECTED`) when node `index` has died (`disconnect`), or
    /// was made again since `generation` (`recreate`).
    fn alive(tree: &SharedTree, (index, generation): (usize, u32)) -> WinResult<()> {
        let dead = {
            let guard = tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let node = &guard.nodes[index];
            node.dead || node.generation != generation
        };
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
            alive(&self.tree, (self.index, self.generation))?;
            let (delay, fails, parent) = {
                let mut guard = self
                    .tree
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let delay = guard.parent_delay(self.index);
                let node = &mut guard.nodes[self.index];
                (delay, node.acc_parent_fails, node.parent)
            };
            if delay > 0 {
                crate::window::announce_call("slow-acc-parent", delay);
            }
            if fails {
                crate::window::announce_call("fail-acc-parent", 0);
                return Err(windows::Win32::Foundation::E_FAIL.into());
            }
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
            alive(&self.tree, (self.index, self.generation))?;
            let guard = self
                .tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            i32::try_from(guard.nodes[self.index].children.len())
                .map_err(|_| Error::from_hresult(windows::Win32::Foundation::E_FAIL))
        }

        fn get_accChild(&self, varchild: &VARIANT) -> WinResult<IDispatch> {
            hits::hit(hits::Method::AccChild);
            alive(&self.tree, (self.index, self.generation))?;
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
            if self
                .tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .simple_children
                == Some(self.index)
            {
                // A simple child has no object of its own (`focus-child`).
                return Err(Error::from_hresult(S_FALSE));
            }
            let accessible: IAccessible = super::node_accessible(&self.tree, self.hwnd, target);
            Ok(accessible.into())
        }

        fn get_accName(&self, varchild: &VARIANT) -> WinResult<BSTR> {
            hits::hit(hits::Method::AccName);
            alive(&self.tree, (self.index, self.generation))?;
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
            alive(&self.tree, (self.index, self.generation))?;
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
            alive(&self.tree, (self.index, self.generation))?;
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
            alive(&self.tree, (self.index, self.generation))?;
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
            alive(&self.tree, (self.index, self.generation))?;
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
            alive(&self.tree, (self.index, self.generation))?;
            Err(Error::from_hresult(S_FALSE))
        }

        fn get_accHelpTopic(&self, _pszhelpfile: *mut BSTR, _varchild: &VARIANT) -> WinResult<i32> {
            hits::hit(hits::Method::AccHelpTopic);
            alive(&self.tree, (self.index, self.generation))?;
            Err(Error::from_hresult(S_FALSE))
        }

        fn get_accKeyboardShortcut(&self, varchild: &VARIANT) -> WinResult<BSTR> {
            hits::hit(hits::Method::AccKeyboardShortcut);
            alive(&self.tree, (self.index, self.generation))?;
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
            alive(&self.tree, (self.index, self.generation))?;
            let (focused, simple_child, elsewhere) = {
                let guard = self
                    .tree
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                // Only the child on the way to the focus, by its child id
                // (`acc-focus-stepwise`).
                if guard.acc_focus_stepwise {
                    let Some(focused) = guard.focused else {
                        return Ok(VARIANT::default());
                    };
                    if focused == self.index {
                        return Ok(self_variant());
                    }
                    let mut node = focused;
                    while let Some(parent) = guard.nodes[node].parent {
                        if parent == self.index {
                            let position = guard.nodes[parent]
                                .children
                                .iter()
                                .position(|&child| child == node)
                                .expect("a node is among its parent's children");
                            return Ok(VARIANT::from(
                                i32::try_from(position + 1).unwrap_or(i32::MAX),
                            ));
                        }
                        node = parent;
                    }
                    return Ok(VARIANT::default());
                }
                let simple_child = (guard.simple_children == Some(self.index))
                    .then(|| {
                        let focused = guard.focused?;
                        guard.nodes[self.index]
                            .children
                            .iter()
                            .position(|&node| node == focused)
                    })
                    .flatten();
                (guard.focused, simple_child, guard.acc_focus_window)
            };
            // Another window's client object (`acc-focus-window`).
            if let Some(window) = elsewhere {
                let mut object: *mut core::ffi::c_void = std::ptr::null_mut();
                // SAFETY: `object` is a local that receives an `IDispatch`
                // on success; the handle may name any window, which the
                // call answers an error for when it is gone.
                unsafe {
                    windows::Win32::UI::Accessibility::AccessibleObjectFromWindow(
                        HWND(window as *mut _),
                        OBJID_CLIENT.0.cast_unsigned(),
                        &IDispatch::IID,
                        &raw mut object,
                    )
                }?;
                // SAFETY: on success `object` holds an owned `IDispatch`.
                return Ok(dispatch_variant(unsafe { IDispatch::from_raw(object) }));
            }
            // A simple child is named by its child id (`focus-child`).
            if let Some(position) = simple_child {
                return Ok(VARIANT::from(
                    i32::try_from(position + 1).unwrap_or(i32::MAX),
                ));
            }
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
            alive(&self.tree, (self.index, self.generation))?;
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
            alive(&self.tree, (self.index, self.generation))?;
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
            alive(&self.tree, (self.index, self.generation))?;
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
            alive(&self.tree, (self.index, self.generation))?;
            let outputs = [pxleft, pytop, pcxwidth, pcyheight];
            if outputs.iter().any(|output| output.is_null()) {
                return Err(E_POINTER.into());
            }
            // The scripted location (`move`), all 0 unless the fixture or a
            // command gives one; `fail-acc-location` fails it.
            let (location, fails) = {
                let guard = self
                    .tree
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let node = &guard.nodes[self.index];
                (node.location, node.location_fails)
            };
            if fails {
                return Err(Error::from_hresult(windows::Win32::Foundation::E_FAIL));
            }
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
            alive(&self.tree, (self.index, self.generation))?;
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
            alive(&self.tree, (self.index, self.generation))?;
            Err(Error::from_hresult(S_FALSE))
        }

        fn accDoDefaultAction(&self, varchild: &VARIANT) -> WinResult<()> {
            hits::hit(hits::Method::AccDoDefaultAction);
            alive(&self.tree, (self.index, self.generation))?;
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
            alive(&self.tree, (self.index, self.generation))?;
            Err(Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL))
        }

        fn put_accValue(&self, _varchild: &VARIANT, _szvalue: &BSTR) -> WinResult<()> {
            hits::hit(hits::Method::PutAccValue);
            alive(&self.tree, (self.index, self.generation))?;
            Err(Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL))
        }
    }

    /// The root node's object once `client-identity` or `form-client` is
    /// given: the root's own object, `inner`, answering everything but its
    /// parent, which with `window_parent` is the window's own window
    /// object, as a client area's is, and `IAccIdentity` besides, with the
    /// address of `hwnd`'s client area when `identified`, and failing
    /// otherwise, as a Windows Forms object answers none. Without
    /// `window_parent` it forwards `accParent` too: the window object
    /// wrapped so that it offers no identity string.
    #[implement(IAccessible, IAccIdentity, IOleWindow, Agile = false)]
    pub(crate) struct IdentifiedRoot {
        pub(crate) inner: IAccessible,
        pub(crate) hwnd: HWND,
        pub(crate) identified: bool,
        pub(crate) window_parent: bool,
    }

    /// A Windows Forms object names its control's window itself
    /// (`IOleWindow`); an identified root leaves it to Windows, failing.
    impl windows::Win32::System::Ole::IOleWindow_Impl for IdentifiedRoot_Impl {
        fn GetWindow(&self) -> WinResult<HWND> {
            if self.identified {
                return Err(windows::Win32::Foundation::E_NOTIMPL.into());
            }
            Ok(self.hwnd)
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
            if !self.identified {
                return Err(windows::Win32::Foundation::E_FAIL.into());
            }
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
            if !self.window_parent {
                // SAFETY: a live interface.
                return unsafe { self.inner.accParent() };
            }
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
            let parent = unsafe { IDispatch::from_raw(parent) };
            if self.identified {
                return Ok(parent);
            }
            // A Windows Forms form's window object offers no identity
            // string either.
            let window: IAccessible = parent.cast()?;
            let wrapped: IAccessible = IdentifiedRoot {
                inner: window,
                hwnd: self.hwnd,
                identified: false,
                window_parent: false,
            }
            .into();
            Ok(wrapped.into())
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
