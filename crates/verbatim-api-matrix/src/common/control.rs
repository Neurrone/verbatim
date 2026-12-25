//! A real control of `fixtures/controls.json` changed by the messages Windows
//! documents for it, which any process may send, or by a key's own messages,
//! which reach the control as a pressed key's do once its thread has them,
//! with no key pressed on the desktop.

use verbatim_model::WindowHandle;
use verbatim_protocol::peer::EventKind;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Controls::{TVGN_CARET, TVM_MAPACCIDTOHTREEITEM, TVM_SELECTITEM};
use windows::Win32::UI::WindowsAndMessaging::{
    SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_CHAR, WM_KEYDOWN, WM_KEYUP,
};

use super::{CLIENT, Listener, MockApp, WAIT};

/// The virtual key code of Space.
pub const SPACE: u16 = 0x20;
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
    /// The combo box "Open to".
    pub combo_box: WindowHandle,
    /// The slider "Volume".
    pub slider: WindowHandle,
    /// The tree view whose first item holds two.
    pub tree: WindowHandle,
    /// The tree view with check boxes of its own.
    pub checks: WindowHandle,
}

impl Controls {
    /// Finds them.
    ///
    /// # Panics
    ///
    /// When mockapp made other ones.
    pub fn of(app: &MockApp) -> Self {
        let [check_box, same, own] = app.natives("Button")[..] else {
            panic!("the fixture has three buttons");
        };
        let [tree, checks] = app.natives("SysTreeView32")[..] else {
            panic!("the fixture has two tree views");
        };
        Self {
            check_box,
            same,
            own,
            combo_box: app.native("ComboBox"),
            slider: app.native("msctls_trackbar32"),
            tree,
            checks,
        }
    }

    /// The next `count` changes of a state, a value or a name that `listener`
    /// hears of these controls: the kind, the control and the child id of each,
    /// whose object is the client area. One more than a test expects comes in
    /// the place of the next it waits for, which then differs.
    pub fn changes(
        &self,
        listener: &Listener,
        count: usize,
    ) -> Vec<(EventKind, WindowHandle, i32)> {
        let windows = [
            self.check_box,
            self.same,
            self.own,
            self.combo_box,
            self.slider,
            self.tree,
            self.checks,
        ];
        let kinds = [
            EventKind::StateChange,
            EventKind::ValueChange,
            EventKind::NameChange,
        ];
        let heard = listener.win_events(&windows, &kinds, count);
        let changes = heard.iter().map(|tell| {
            assert_eq!(tell.ids.object, CLIENT, "{tell:?}");
            (tell.event.kind(), tell.ids.window, tell.ids.child)
        });
        changes.collect()
    }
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
    // SAFETY: the message carries plain numbers alone; the answer is a local's.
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

/// The messages of the key `key` pressed and let go, with the character it
/// types when it types one.
pub fn key(control: WindowHandle, key: u16, types: Option<char>) {
    send(control, WM_KEYDOWN, key.into(), 1);
    if let Some(character) = types {
        send(control, WM_CHAR, u32::from(character) as usize, 1);
    }
    send(control, WM_KEYUP, key.into(), 0xC000_0001);
}
