//! GUI (decision D4).
//!
//! Verbatim's menu and its settings dialog, built on
//! wxWidgets through a small C++ layer (`cpp/gui.cpp`) that this crate's
//! build script compiles and links against static wxWidgets. Rust keeps all
//! the logic; the C++ layer only builds and wires widgets (see the `bridge`
//! module). It runs on the process's main thread.
//!
//! Its entry is [`menu`], whose [`MenuHandle`] is made before the GUI runs and can
//! only show the menu, tell the settings dialog what Core says or end the GUI, and
//! whose [`MenuLoop::run`] runs the loop, telling Core through the closure it is
//! given what the user asks for ([`FromGui`]; ADR 0007, "The rewrite"). The
//! settings dialog and Select Synthesizer are built from
//! `verbatim_settings::pages`; the `dialog` module holds their state
//! (`books/dev/src/explanation/design/settings.md`).
//!
//! wxWidgets accessibility is proven in exactly this role — NVDA's own GUI
//! is wxPython — and Verbatim reads this GUI through a real outpost over
//! ordinary UIA, with no self-voicing side channel.
//!
//! Threading model. wxWidgets objects are not thread-safe and live only on the
//! GUI thread. Any thread may post to the GUI through its handle, which
//! sends down the GUI's channel and wakes the GUI thread, which drains the
//! channel and acts on each message. What a request means for the menu, the
//! dialogs, and the hidden frame is decided by the pure `lifecycle` state
//! machine. Outbound, the Exit menu item does not tear down the process
//! itself: Core is told [`FromGui::Quit`] and orchestrates the shutdown, which
//! comes back as [`MenuHandle::end`].
//!
//! Tier: Windows-specific. The GUI runs on the process's main thread: wxWidgets objects live only there, and any thread posts to it through a handle. Start reading at `lib.rs`'s module list, then `lifecycle`, whose pure state machine decides what a request means for the menu, the dialogs and the hidden frame.
//!
//! - The Exit menu item does not tear the process down itself; Core orchestrates the shutdown, which comes back as `MenuHandle::end`.
//! - Verbatim reads this GUI through a real outpost over ordinary UIA, with no self-voicing side channel.
//! - The GUI thread catches nothing: a Rust panic on it, or a C++ exception, which its terminate handler turns into one, ends Core through the process's panic hook, as on any thread that does not catch (`bridge`). Its fault point, `faults`, is built only into the unit tests.
//!
//! # The GUI thread's rules
//!
//! The GUI is a thread of Core's process (Dickson), and the system's file
//! dialog will be in it, so Core loads what Windows brings with them: a file
//! dialog's shell extensions, text fields' input methods and other programs'
//! global hook DLLs (`docs/design/security-model.md`, "Verbatim's own GUI").
//! These rules bind everything built on it. Two are not wholly built, as each
//! says.
//!
//! - wxWidgets is touched only on its own thread, because it is not
//!   thread-safe: the `gui_thread` module's token holds every call
//!   to it.
//! - No synchronous wait across threads, in either direction, because a
//!   thread waiting on the GUI waits on the user. Hand-offs are posted, and
//!   are bounded or coalesced. Not built: the GUI's channels have no bound
//!   and coalesce only what Core tells the settings dialog, of which the newest
//!   is drawn.
//! - A real message loop, never a hand-rolled yield, because input methods
//!   need one and a re-entered loop runs callbacks inside callbacks.
//! - No network or file work on the GUI thread, since either can freeze it:
//!   NVDA froze on a poor connection until it moved its check for add-on
//!   updates off (NVDA's `changes.md`, #17036). One call may wait here: the settings dialog asks Windows for the
//!   audio devices, once in a window's life, as its Audio page is first shown
//!   ([`ListOutputs`]), as NVDA does (Dickson, 2026-12-28). While Windows is slow to
//!   answer, Verbatim's windows are frozen, and nothing else of it waits for them.
//! - A modal returns its result, and its action runs afterwards, never from
//!   inside the modal, as NVDA's message dialogs return a callback to run on
//!   their result (NVDA's `changes.md`, #17582). Select Synthesizer is modal over the
//!   settings dialog with no loop at all: that dialog is disabled until it closes, so
//!   what Core says goes on being taken, and it closes at Core's word whatever loop
//!   runs then but the menu's.
//! - Nothing opens, closes or takes the focus while the menu is up, because Windows
//!   ends a menu whose window loses the activation, and the user's next keys would go
//!   to the window that took it. What Core says waits until the menu has closed; a
//!   shutdown does not.
//! - No new modal opens once shutdown starts. Core's shutdown ends the open
//!   dialogs, then waits for the GUI thread only within a bound
//!   ([`Ending::wait`]), so an open dialog cannot hold Verbatim's exit.
//! - Rebuilds of a panel are debounced, because a rebuild's own value-change
//!   events flood the outpost reading Verbatim's GUI. Not built: the Speech
//!   page makes its synthesizer's controls anew at once as another runs.
//! - A failure on this thread ends Core, as a panic on any thread that does
//!   not catch does, and never unwinds into C++ (the `bridge` module).

// Unit tests may panic, index, cast and compute freely.
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]
// Its Windows calls are made here until the shared safe wrappers take them, which is
// open work in the resilience phase.
#![allow(unsafe_code)]

mod bridge;
mod dialog;
#[cfg(test)]
mod faults;
mod foreground;
mod gui_core;
mod gui_thread;
mod hidden_frame;
mod keys;
mod lifecycle;
mod menu_loop;
mod of_core;
mod plan;
mod tray;

use std::fmt;

use bridge::ffi;
use gui_thread::GuiThread;

pub(crate) use gui_core::GuiCore;
pub use menu_loop::{Ended, Ending, LoopEnd, MenuHandle, MenuLoop, Posted, menu};
pub use of_core::{FromGui, ListOutputs, TellCore};

/// Where Verbatim's menu pops: NVDA's two ways (`gui/__init__.py` 202 to
/// 207 and 763 to 775).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// At the desktop's centre: the pointer is moved there first, and the
    /// menu pops at it, as NVDA's `showGui` does for NVDA+N.
    CentreOfDesktop,
    /// At the pointer, as a click on the tray icon pops it.
    Pointer,
}

impl Placement {
    /// The bridge's form.
    const fn pop_at(self) -> ffi::PopAt {
        match self {
            Self::CentreOfDesktop => ffi::PopAt::CentreOfDesktop,
            Self::Pointer => ffi::PopAt::Pointer,
        }
    }
}

/// An error from starting or running the GUI.
#[derive(Debug)]
pub struct GuiError(String);

impl fmt::Display for GuiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "GUI error: {}", self.0)
    }
}

impl std::error::Error for GuiError {}

/// The token of the GUI thread, made once per process: wxWidgets keeps one
/// application in process-wide state and does not support starting again
/// after it ends, so a second start fails.
fn gui_thread() -> Result<GuiThread, GuiError> {
    static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if STARTED.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return Err(GuiError(
            "the GUI has already run in this process".to_owned(),
        ));
    }
    // SAFETY: the caller runs the event loop on this thread, so it is the
    // GUI thread, and the check above makes it the only one.
    Ok(unsafe { GuiThread::new() })
}

/// The strings of the hidden frame, the tray icon and the menu.
/// The hidden main frame is the dialogs' parent. It is never
/// shown except around popups and never appears in the taskbar.
fn shell_text() -> ffi::ShellText {
    ffi::ShellText {
        title: verbatim_model::HIDDEN_FRAME_TITLE.to_owned(),
        tooltip: verbatim_i18n::t!("tray-tooltip"),
        items: menu_items(),
    }
}

/// The menu's items: Settings, then Exit, which the C++ layer
/// puts a separator before.
fn menu_items() -> Vec<ffi::MenuItem> {
    let settings = ffi::MenuItem {
        choice: ffi::MenuChoice::Settings,
        label: verbatim_i18n::t!("menu-settings"),
    };
    let exit = ffi::MenuItem {
        choice: ffi::MenuChoice::Exit,
        label: verbatim_i18n::t!("menu-exit"),
    };
    vec![settings, exit]
}

/// Runs the event loop over `core`, blocking until it ends.
fn run_loop(core: &GuiCore, text: &ffi::ShellText) -> Result<(), GuiError> {
    match core.gui.run_event_loop(core, text) {
        -1 => Err(GuiError("wxWidgets could not start".to_owned())),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests;
