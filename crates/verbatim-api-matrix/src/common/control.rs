//! A real control of `fixtures/controls.json` changed by the messages Windows
//! documents for it, which any process may send, or by a key's own messages,
//! which reach the control as a pressed key's do once its thread has them,
//! with no key pressed on the desktop.

use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Rect, State, WindowHandle};
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::batch::StepPlace;
use verbatim_protocol::peer::walk::StepMove;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Controls::{TVGN_CARET, TVM_MAPACCIDTOHTREEITEM, TVM_SELECTITEM};
use windows::Win32::UI::WindowsAndMessaging::{
    PostMessageW, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_CHAR, WM_KEYDOWN, WM_KEYUP, WM_SETTEXT,
};

use super::{Api, CLIENT, Listener, MockApp, Reached, WAIT, msaa_child, path, property_after};

/// The virtual key code of Space.
pub const SPACE: u16 = 0x20;
/// The virtual key code of Escape.
pub const ESCAPE: u16 = 0x1B;
/// The virtual key code of Right Arrow.
pub const RIGHT: u16 = 0x27;
/// The virtual key code of Down Arrow.
pub const DOWN: u16 = 0x28;

/// The controls of a running `fixtures/controls.json`.
pub struct Controls {
    /// The check box "Play sounds".
    pub check_box: WindowHandle,
    /// The radio button "Same window".
    pub same: WindowHandle,
    /// The radio button "Own window".
    pub own: WindowHandle,
    /// The push button "&Save".
    pub save: WindowHandle,
    /// The check box "&Keep history" of three states, half checked.
    pub history: WindowHandle,
    /// The check box "Updates", checked and disabled.
    pub updates: WindowHandle,
    /// The progress bar "Copied", at 43.
    pub progress: WindowHandle,
    /// The combo box "Open to".
    pub combo_box: WindowHandle,
    /// The slider "Volume".
    pub slider: WindowHandle,
    /// The tree view whose first item holds two.
    pub tree: WindowHandle,
    /// The tree view with check boxes of its own.
    pub checks: WindowHandle,
    /// The list view of four files, several of which can be selected.
    pub files: WindowHandle,
    /// The list box of three days, several of which can be selected.
    pub days: WindowHandle,
}

impl Controls {
    /// Finds them.
    ///
    /// # Panics
    ///
    /// When mockapp made other ones.
    pub fn of(app: &MockApp) -> Self {
        let [check_box, same, own, push, history, updates] = app.natives("Button")[..] else {
            panic!("the fixture has six buttons");
        };
        let [tree, checks] = app.natives("SysTreeView32")[..] else {
            panic!("the fixture has two tree views");
        };
        Self {
            check_box,
            same,
            own,
            save: push,
            history,
            updates,
            progress: app.native("msctls_progress32"),
            combo_box: app.native("ComboBox"),
            slider: app.native("msctls_trackbar32"),
            tree,
            checks,
            files: app.native("SysListView32"),
            days: app.native("ListBox"),
        }
    }

    /// The next `count` changes of a state, a value or a name that `listener`
    /// hears of these controls, as [`Self::heard`] gives them.
    pub fn changes(
        &self,
        listener: &Listener,
        count: usize,
    ) -> Vec<(EventKind, WindowHandle, i32)> {
        let kinds = [
            EventKind::StateChange,
            EventKind::ValueChange,
            EventKind::NameChange,
        ];
        self.heard(listener, &kinds, count)
    }

    /// The next `count` events of `kinds` that `listener` hears of these
    /// controls: the kind, the control and the child id of each, whose object is
    /// the client area; and after them any more that Windows was told of by then,
    /// so that one a test does not expect differs from what it expects.
    pub fn heard(
        &self,
        listener: &Listener,
        kinds: &[EventKind],
        count: usize,
    ) -> Vec<(EventKind, WindowHandle, i32)> {
        let windows = [
            self.check_box,
            self.same,
            self.own,
            self.save,
            self.history,
            self.updates,
            self.progress,
            self.combo_box,
            self.slider,
            self.tree,
            self.checks,
            self.files,
            self.days,
        ];
        let mut heard = listener.win_events(&windows, kinds, count);
        heard.extend(listener.win_events_left(&windows, kinds));
        let changes = heard.iter().map(|tell| {
            assert_eq!(tell.ids.object, CLIENT, "{tell:?}");
            (tell.event.kind(), tell.ids.window, tell.ids.child)
        });
        changes.collect()
    }
}

/// The value read through `api` of the property `id` of `control`'s own object.
pub fn own(api: Api, control: WindowHandle, id: PropertyId) -> Option<PropertyValue> {
    property_after(Vec::new(), api.window(control), id)
}

/// The value read through `api` of the property `id` of the item `item` of
/// `control`, counted from 1, one of its first level with none open above it.
pub fn of_item(api: Api, control: WindowHandle, item: u8, id: PropertyId) -> Option<PropertyValue> {
    match api {
        Api::Msaa => property_after(Vec::new(), msaa_child(control, item.into()), id),
        Api::Uia => {
            let mut moves = vec![StepMove::FirstChild];
            moves.extend((1..item).map(|_| StepMove::Next));
            let to_item = path(api.window(control), &moves, &[]);
            property_after(vec![to_item], Reached::Answered(StepPlace(0)), id)
        }
    }
}

/// Where Windows says `control` is on the screen.
///
/// # Panics
///
/// When it is gone.
#[expect(
    clippy::unnecessary_wraps,
    reason = "compared with a read's answer, which may be none"
)]
pub fn place(control: WindowHandle) -> Option<PropertyValue> {
    let at = verbatim_win32::window::rect(isize::from(control)).expect("the control is there");
    Some(PropertyValue::Rect(Rect {
        left: at.left,
        top: at.top,
        width: at.right - at.left,
        height: at.bottom - at.top,
    }))
}

/// The handle of the item of the child id `child` of the tree view `tree`.
///
/// # Panics
///
/// When it has none.
pub fn tree_item(tree: WindowHandle, child: usize) -> isize {
    let item = send(tree, TVM_MAPACCIDTOHTREEITEM, child, 0);
    assert_ne!(item, 0, "the tree view has no item {child}");
    item
}

/// Selects that item, as an arrow key does.
pub fn select(tree: WindowHandle, child: usize) {
    send(
        tree,
        TVM_SELECTITEM,
        TVGN_CARET as usize,
        tree_item(tree, child),
    );
}

/// Sends `message` to `control` and gives its answer.
///
/// # Panics
///
/// When the control does not answer within [`WAIT`].
pub fn send(control: WindowHandle, message: u32, wparam: usize, lparam: isize) -> isize {
    let mut answer = 0;
    #[expect(unsafe_code, reason = "a message to a control of another process")]
    // SAFETY: the message carries plain numbers, or a live text that Windows
    // copies to the other process; the answer is a local's.
    let sent = unsafe {
        SendMessageTimeoutW(
            HWND(isize::from(control) as *mut _),
            message,
            WPARAM(wparam),
            LPARAM(lparam),
            SMTO_ABORTIFHUNG,
            u32::try_from(WAIT.as_millis()).expect("a wait in milliseconds"),
            Some(&raw mut answer),
        )
    };
    assert_ne!(sent.0, 0, "message {message:#x} had no answer");
    answer.cast_signed()
}

/// Whether the item `child` of `control` is now read selected.
///
/// # Panics
///
/// When it has no states.
pub fn selected(control: WindowHandle, child: i32) -> bool {
    match property_after(Vec::new(), msaa_child(control, child), PropertyId::States) {
        Some(PropertyValue::States(states)) => states.contains(State::Selected),
        other => panic!("no states: {other:?}"),
    }
}

/// Gives `control` the text `text` (`WM_SETTEXT`), as its application does.
///
/// # Panics
///
/// When the control does not take it within [`WAIT`].
pub fn set_text(control: WindowHandle, text: &str) {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    // Windows copies the text of this message to the control's process.
    let taken = send(control, WM_SETTEXT, 0, wide.as_ptr() as isize);
    assert_eq!(taken, 1, "the control did not take the text");
}

/// Posts the key `key` pressed to `window`, for its thread's open menu, whose
/// loop takes its keys from the thread's queue, as a pressed key comes.
///
/// # Panics
///
/// When Windows refuses it.
pub fn post_key(window: WindowHandle, key: u16) {
    #[expect(unsafe_code, reason = "a message to a window of another process")]
    // SAFETY: the message carries plain numbers alone.
    let posted = unsafe {
        PostMessageW(
            Some(HWND(isize::from(window) as *mut _)),
            WM_KEYDOWN,
            WPARAM(key.into()),
            LPARAM(1),
        )
    };
    posted.expect("the key is posted");
}

/// The messages of the key `key` pressed and let go, with the character it
/// types when it types one.
pub fn key(control: WindowHandle, key: u16, types: Option<char>) {
    send(control, WM_KEYDOWN, key.into(), 1);
    if let Some(character) = types {
        send(control, WM_CHAR, u32::from(character) as usize, 1);
    }
    send(control, WM_KEYUP, key.into(), 0xC000_0001);
}
