//! The focus of a test's own window, for a test of what runs a reader in a process
//! whose desktop may have no focus: given to the focus handler inside the call that
//! registers it, where UI Automation gave none there. It is here because nothing but this
//! crate runs while that call is open.

// Only a test's build has it.
#![allow(clippy::expect_used)]

use std::cell::Cell;
use std::sync::OnceLock;

/// The window of this child, none in any other process.
static OWN: OnceLock<isize> = OnceLock::new();

/// Set as Core has the listener's word that its registration is made.
static REGISTERED: OnceLock<()> = OnceLock::new();

thread_local! {
    /// Whether a focus came on this thread, as one inside its registration does.
    static CAME: Cell<bool> = const { Cell::new(false) };
}

/// Makes `window` this process's own, whose focus the handler is given.
///
/// # Panics
///
/// The process has one already.
pub fn own(window: isize) {
    let made = OWN.set(window);
    assert!(made.is_ok(), "a child has one window");
}

/// Core has the listener's word that its registration is made: the window's focus
/// comes again now.
///
/// # Panics
///
/// It was told before.
pub fn registered() {
    let set = REGISTERED.set(());
    assert!(set.is_ok(), "Core asks for it once");
}

/// The focus handler was called on this thread.
pub(crate) fn came() {
    CAME.set(true);
}

/// In a child, gives the focus handler `focus`, just registered on `uia`, the
/// focus of the child's window: on this thread, inside the recorded call that
/// registers it, where UI Automation gave it none there; then once
/// [`registered`], on a thread the recorder does not know, as
/// UI Automation gives each later one.
pub(crate) fn focus_own_window(
    uia: &verbatim_uia::Uia,
    request: &verbatim_uia::IdRequest,
    focus: &verbatim_uia::FocusHandle,
) {
    let Some(window) = OWN.get() else {
        return;
    };
    let element = uia
        .window_element_by(*window, request)
        .expect("the child's window has an element");
    if !CAME.get() {
        focus.call(&element).expect("the handler answers");
    }
    let call = focus.call_elsewhere(&element);
    let call = call.expect("another thread has them");
    std::thread::spawn(move || {
        let () = REGISTERED.wait();
        call().expect("the handler answers");
    });
}
