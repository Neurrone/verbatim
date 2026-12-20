//! The GUI thread's fault point (`verbatim_faults::Fault::GuiFails`), as
//! it is about to pop the menu: a Rust panic in a function C++ calls, or a
//! C++ exception in each place one can escape on the GUI thread.

use verbatim_faults::{Fault, hit};

use crate::bridge::{GuiThread, ffi};

/// How the GUI thread fails, the fault point's subject.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuiFault {
    /// A Rust panic in `GuiCore::drain`, which C++ calls.
    Panics,
    /// A C++ exception thrown in a C++ function Rust calls.
    ThrowsNow,
    /// A C++ exception thrown in an event handler the main loop runs.
    ThrowsInHandler,
    /// A C++ exception thrown in an event handler a modal dialog's loop
    /// runs.
    ThrowsInModal,
    /// A C++ exception thrown in the menu-open handler, which the popup
    /// menu's loop runs as the menu pops as usual.
    ThrowsInPopupMenu,
}

/// Fails as an armed [`GuiFault`] says, on the GUI thread `gui`, before the
/// menu pops: true when the menu is then not popped.
#[expect(
    clippy::panic,
    reason = "the fault point stands for a panic on the GUI thread"
)]
pub(crate) fn fail_before_the_menu(gui: GuiThread) -> bool {
    let faults = [
        GuiFault::Panics,
        GuiFault::ThrowsNow,
        GuiFault::ThrowsInHandler,
        GuiFault::ThrowsInModal,
        GuiFault::ThrowsInPopupMenu,
    ];
    let Some(fault) = faults.into_iter().find(|fault| hit(Fault::GuiFails, fault)) else {
        return false;
    };
    let at = match fault {
        GuiFault::Panics => panic!("the GUI thread panics at its fault point"),
        GuiFault::ThrowsNow => ffi::GuiThrow::Now,
        GuiFault::ThrowsInHandler => ffi::GuiThrow::InHandler,
        GuiFault::ThrowsInModal => ffi::GuiThrow::InModal,
        GuiFault::ThrowsInPopupMenu => ffi::GuiThrow::InPopupMenu,
    };
    gui.throw_in_gui(at);
    fault != GuiFault::ThrowsInPopupMenu
}
