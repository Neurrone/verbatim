//! The GUI thread's token, through which every call into the C++ layer goes.

use std::marker::PhantomData;

use crate::GuiCore;
use crate::bridge::ffi;

/// Proof that the code holding it runs on the GUI thread, and so may call
/// into the C++ layer: each method calls the C++ function of the same name.
///
/// It is neither `Send` nor `Sync`, so it never leaves the thread it was
/// made on. [`MenuLoop::run`](crate::MenuLoop::run) makes it once, on the thread that
/// then runs the event loop, and `GuiCore`, which only that thread uses,
/// keeps a copy for its methods.
#[derive(Clone, Copy)]
pub(crate) struct GuiThread {
    /// A raw pointer is neither `Send` nor `Sync`, and so neither is the
    /// token.
    _not_send: PhantomData<*const ()>,
}

#[expect(
    clippy::unused_self,
    reason = "the token carries no data; taking it is what shows the call is on the GUI thread"
)]
impl GuiThread {
    /// The token for the calling thread.
    ///
    /// # Safety
    ///
    /// The calling thread must be the GUI thread: the one thread that runs
    /// wxWidgets' event loop in this process, about to run it or running
    /// it.
    pub(crate) unsafe fn new() -> Self {
        Self {
            _not_send: PhantomData,
        }
    }

    /// Runs wxWidgets' event loop on this thread until it ends, calling
    /// back into `core` meanwhile. Returns the loop's exit code, or -1 when
    /// wxWidgets could not start.
    pub(crate) fn run_event_loop(self, core: &GuiCore, text: &ffi::ShellText) -> i32 {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::run_event_loop(core, text) }
    }

    /// The hidden frame's native window handle.
    pub(crate) fn frame_handle(self) -> usize {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::frame_handle() }
    }

    /// Shows and raises the hidden frame.
    pub(crate) fn show_frame(self) {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::show_frame() }
    }

    /// Hides the hidden frame.
    pub(crate) fn hide_frame(self) {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::hide_frame() }
    }

    /// Pops the Verbatim menu at the pointer, first moving the pointer to
    /// the desktop's centre when `at` says so, running a nested loop until
    /// it closes. True when it was shown.
    pub(crate) fn pop_menu(self, at: ffi::PopAt) -> bool {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::pop_menu(at) }
    }

    /// Builds and shows the settings dialog, over the state `GuiCore` holds.
    pub(crate) fn open_pages_dialog(self, dialog: &ffi::PagesDialog) {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::open_pages_dialog(dialog) }
    }

    /// Builds and shows Select Synthesizer over the settings dialog, over the state
    /// `GuiCore` holds.
    pub(crate) fn open_select_dialog(self, dialog: &ffi::SelectDialog) {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::open_select_dialog(dialog) }
    }

    /// Has the widgets of Core's windows show what their state says.
    pub(crate) fn refresh_dialog(self) {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::refresh_dialog() }
    }

    /// Has the Speech page, if it is built, make the controls of the synthesizer's
    /// own settings anew.
    pub(crate) fn rebuild_own_controls(self) {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::rebuild_own_controls() }
    }

    /// Focuses the settings dialog's list of categories, if the focus is still
    /// where it was as Apply was pressed.
    pub(crate) fn focus_categories(self) {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::focus_categories() }
    }

    /// Closes the settings dialog, if it is open.
    pub(crate) fn close_settings(self) {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::close_settings() }
    }

    /// Closes Select Synthesizer, if it is open.
    pub(crate) fn close_select(self) {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::close_select() }
    }

    /// Shows a box over the front dialog, or over the hidden frame where none is
    /// open, returning once it is closed.
    pub(crate) fn show_failure(self, failure: &ffi::FailureBox) {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::show_failure(failure) }
    }

    /// Asks a question with Yes and No over the settings dialog, returning whether
    /// Yes was pressed.
    pub(crate) fn ask_question(self, title: &str, text: &str) -> bool {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::ask_question(title, text) }
    }

    /// The native window handle of the front dialog, which is Select Synthesizer if
    /// it is open and else the settings dialog, or 0 when none is.
    pub(crate) fn front_dialog_handle(self) -> usize {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::front_dialog_handle() }
    }

    /// Raises the front dialog above other windows.
    pub(crate) fn raise_front_dialog(self) {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::raise_front_dialog() }
    }

    /// Gives the front dialog the keyboard focus.
    pub(crate) fn focus_front_dialog(self) {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::focus_front_dialog() }
    }

    /// Raises every native modal box up, each shown inside the C++ layer's
    /// `NativeModal` guard, oldest first, and returns the newest's native
    /// window handle, 0 when none is up.
    pub(crate) fn raise_message_boxes(self) -> usize {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::raise_message_boxes() }
    }

    /// Removes the tray icon, destroys the dialogs and the frame, and ends
    /// the event loop.
    pub(crate) fn shut_down(self) {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::shut_down() }
    }

    /// Throws a C++ exception at `at` (`crate::faults`), which only
    /// the unit tests build.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "called only by the fault point")
    )]
    pub(crate) fn throw_in_gui(self, at: ffi::GuiThrow) {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::throw_in_gui(at) }
    }
}
