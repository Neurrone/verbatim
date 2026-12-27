//! GUI (decision D4).
//!
//! Verbatim's menu and its settings dialog, built on
//! wxWidgets through a small C++ layer (`cpp/gui.cpp`) that this crate's
//! build script compiles and links against static wxWidgets. Rust keeps all
//! the logic; the C++ layer only builds and wires widgets (see the `bridge`
//! module). It runs on the process's main thread, with two entries:
//!
//! - [`menu`], Core's, whose [`MenuHandle`] is made before the GUI runs and can only
//!   show the menu, tell the settings dialog what Core says or end the GUI, and
//!   whose [`MenuLoop::run`] runs the loop, telling Core through the closure it is
//!   given what the user asks for ([`FromGui`]; ADR 0007, "The rewrite"). The
//!   settings dialog and Select Synthesizer are built from
//!   `verbatim_settings::pages`; the `dialog` module holds their state.
//! - [`run_gui`], the old app's: the same menu over its own settings dialog, whose
//!   Speech, Theme and Terminal pages wait here for the steps that rebuild them
//!   (docs/roadmap/gui.md, docs/roadmap/own-windows.md), with the settings pages and list dialogs, handing the app a [`GuiHandle`]
//!   (through the `on_ready` callback) for posting commands back in. No
//!   product code calls it.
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
//! itself: Core is told [`FromGui::Quit`], and the old app is sent [`GuiEvent::QuitRequested`]; the app orchestrates shutdown, which
//! comes back as [`MenuHandle::end`] or [`GuiCommand::Shutdown`].
//!
//! Tier: Windows-specific. The GUI runs on the process's main thread: wxWidgets objects live only there, and any thread posts to it through a handle. Start reading at `lib.rs`'s module list, then `lifecycle`, whose pure state machine decides what a request means for the menu, the dialogs and the hidden frame.
//!
//! - The Exit menu item does not tear the process down itself; the app orchestrates shutdown, which comes back as `MenuHandle::end` or `GuiCommand::Shutdown`.
//! - Verbatim reads this GUI through a real outpost over ordinary UIA, with no self-voicing side channel.
//! - The GUI thread catches nothing: a Rust panic on it, or a C++ exception, which its terminate handler turns into one, ends Core through the process's panic hook, as on any thread that does not catch (`bridge`). Its fault point, `faults`, is built only into the unit tests.
//!
//! # The GUI thread's rules
//!
//! The GUI is a thread of Core's process (Dickson), with the system's file
//! dialog in it, so Core loads what Windows brings with them: a file dialog's
//! shell extensions, text fields' input methods and other programs' global
//! hook DLLs (`docs/design/security-model.md`, "Verbatim's own GUI"). These
//! rules bind everything built on it. Four are not wholly built, as each
//! says; the pages of the old app's that three of them name are opened by
//! nothing in the product.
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
//!   updates off (NVDA's `changes.md`, #17036). Not built for the Theme page,
//!   which reads, saves, imports and exports themes and lists sound files on
//!   this thread.
//! - A modal returns its result, and its action runs afterwards, never from
//!   inside the modal, as NVDA's message dialogs return a callback to run on
//!   their result (NVDA's `changes.md`, #17582). Not built for the Select
//!   Synthesizer dialog, whose OK starts the switch from inside it.
//! - No new modal opens once shutdown starts. Core's shutdown ends the open
//!   dialogs, then waits for the GUI thread only within a bound
//!   ([`Ending::wait`]), so an open dialog cannot hold Verbatim's exit.
//! - Rebuilds of a panel are debounced, because a rebuild's own value-change
//!   events flood the outpost reading Verbatim's GUI. Not built: the Speech
//!   page rebuilds its controls at once when the synthesizer changes.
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
mod list_dialog;
mod menu_loop;
mod of_core;
mod pages;
mod plan;
mod settings;
pub mod shell_items;
mod speech_host;
mod terminal_panel;
mod theme_panel;
mod tray;
mod tray_list;

use std::cell::RefCell;
use std::fmt;
use std::sync::Arc;

use crossbeam_channel::{Sender, bounded, unbounded};

pub use shell_items::{
    ShellAsk, ShellCandidate, ShellCandidates, ShellItem, ShellItemKind, ShellItemsHost,
};
pub use speech_host::{
    Setting, SettingLabel, SettingsAnswer, SettingsAnswered, SpeechSettingsHost, SwitchDone,
    switch_done,
};
pub use terminal_panel::{TerminalChange, TerminalHost};
pub use theme_panel::{PageSettings, ThemeHost};

use bridge::ffi;
use gui_thread::GuiThread;
use lifecycle::Lifecycle;
use pages::{Hosts, PageCommand, PageMessage, Pages};

pub(crate) use gui_core::GuiCore;
use gui_core::Menu;
use menu_loop::{EndToken, GuiMessage, post};
pub use menu_loop::{Ended, Ending, LoopEnd, MenuHandle, MenuLoop, Posted, menu};
pub use of_core::{FromGui, TellCore};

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

/// A command posted to the old app's GUI thread from anywhere in the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GuiCommand {
    /// Show an OK-only warning box with this title and text.
    ShowMessage {
        /// The box's title.
        title: String,
        /// Its text.
        text: String,
    },
    /// Pop the Verbatim menu, as this says.
    ShowMenu(Placement),
    /// Open the settings dialog, or focus it if it is already open.
    OpenSettings,
    /// Open the system tray or taskbar items list dialog (the systrayList
    /// replica): enumerate the shell items on a worker thread, then present
    /// the list. Focuses the existing dialog if one is already open.
    OpenShellItemList(ShellItemKind),
    /// Tear down the tray and exit the GUI event loop.
    Shutdown,
}

/// An event the old app's GUI raises for the app to handle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GuiEvent {
    /// The user chose Exit. The GUI does not exit the process; the app decides
    /// how to shut down and then sends [`GuiCommand::Shutdown`] back.
    QuitRequested,
    /// The tray icon or taskbar button with this name, chosen in the list
    /// dialog, was not there to click when the click was made, or had
    /// gone off the screen since the list was made, so nothing was
    /// clicked; the app says so.
    ShellItemGone(String),
    /// The tray icon or taskbar button with this name, chosen in the list
    /// dialog, was there when the click was made but with no rectangle or
    /// an empty one, which the list cannot leave out since it reads no
    /// rectangles, so nothing was clicked; the app says so.
    ShellItemUnclickable(String),
    /// The tray icon or taskbar button with this name, chosen in the list
    /// dialog, was not clicked because the request for where it is failed
    /// (File Explorer's outpost timed out, ended or dropped it); the app
    /// says so, and that it can be tried again.
    ShellItemClickFailed(String),
    /// The settings dialog or Exit was asked for while a modal message box
    /// is up, and refused; the app says so.
    BlockedByMessageBox,
}

/// A thread-safe handle for posting [`GuiCommand`]s to the old app's GUI
/// thread.
///
/// Cloneable and `Send`/`Sync`: hand copies to whatever threads need to drive
/// the GUI. Every [`send`](GuiHandle::send) sends the command down one of the
/// GUI's channels and wakes the GUI thread.
#[derive(Clone)]
pub struct GuiHandle {
    /// The channel both menus have.
    sender: Sender<GuiMessage>,
    /// The channel of the old app's own commands and its pages' answers.
    pages: Sender<PageMessage>,
}

impl GuiHandle {
    /// Posts a command to the GUI thread. Safe to call from any thread.
    pub fn send(&self, command: GuiCommand) {
        let _ = match command {
            GuiCommand::ShowMenu(at) => post(&self.sender, GuiMessage::ShowMenu(at)),
            // The old app waits for no shutdown's end.
            GuiCommand::Shutdown => {
                let (token, _ending) = bounded(0);
                post(&self.sender, GuiMessage::Shutdown(EndToken(token)))
            }
            GuiCommand::ShowMessage { title, text } => post(
                &self.pages,
                PageMessage::Command(PageCommand::ShowMessage { title, text }),
            ),
            GuiCommand::OpenSettings => {
                post(&self.pages, PageMessage::Command(PageCommand::OpenSettings))
            }
            GuiCommand::OpenShellItemList(kind) => post(
                &self.pages,
                PageMessage::Command(PageCommand::OpenShellItemList(kind)),
            ),
        };
    }

    /// Posts a page's message.
    fn post_page(&self, message: PageMessage) {
        let _ = post(&self.pages, message);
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
/// The hidden main frame doubles as the dialog parent and the old app's
/// single-instance rendezvous window, found by this title. It is never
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

/// Runs the old app's GUI on the calling thread, blocking until the event
/// loop exits.
///
/// The app calls this from the process main thread. Once the hidden main frame
/// and tray icon exist, `on_ready` is invoked with a [`GuiHandle`] so the app
/// can begin posting commands; `on_ready` runs on the GUI thread during
/// initialization, so it should hand the handle off rather than block.
///
/// `settings_host` backs the settings dialog's Speech page,
/// `theme_host` its Theme page, and `terminal_host` its Terminal page;
/// `shell_host` enumerates the shell's items for the tray and taskbar list
/// dialogs; `events` carries [`GuiEvent`]s out to the app.
///
/// # Errors
///
/// Returns [`GuiError`] if wxWidgets fails to initialize, or if the GUI has
/// already run in this process.
pub fn run_gui(
    settings_host: Arc<dyn SpeechSettingsHost>,
    theme_host: Arc<dyn ThemeHost>,
    terminal_host: Arc<dyn TerminalHost>,
    shell_host: Arc<dyn ShellItemsHost>,
    events: Sender<GuiEvent>,
    on_ready: impl FnOnce(GuiHandle) + Send + 'static,
) -> Result<(), GuiError> {
    let gui = gui_thread()?;
    let (sender, receiver) = unbounded();
    let (pages_sender, pages_receiver) = unbounded();
    let handle = GuiHandle {
        sender,
        pages: pages_sender,
    };
    // Speech's answers come to this thread, which snaps a
    // control the driver refused or clamped back to the driver's value.
    let answers = handle.clone();
    settings_host.answer_to(Box::new(move |answer| {
        answers.post_page(PageMessage::SettingsAnswered(answer));
    }));
    let hosts = Hosts {
        settings: settings_host,
        theme: theme_host,
        terminal: terminal_host,
        shell: shell_host,
    };
    let pages = Pages::new(
        gui,
        hosts,
        events,
        (handle, pages_receiver),
        Box::new(on_ready),
    );
    let core = GuiCore {
        gui,
        receiver,
        menu: Menu::Full(Box::new(pages)),
        lifecycle: RefCell::new(Lifecycle::new()),
    };
    run_loop(&core, &shell_text())
}

#[cfg(test)]
mod tests;
