//! GUI (decision D4).
//!
//! Verbatim's menu and, for the old app, its settings UI, built on
//! wxWidgets through a small C++ layer (`cpp/gui.cpp`) that this crate's
//! build script compiles and links against static wxWidgets. Rust keeps all
//! the logic; the C++ layer only builds and wires widgets (see the `bridge`
//! module). It runs on the process's main thread, with two entries:
//!
//! - [`menu`], the rewrite's: the exit-only menu, whose [`MenuHandle`] is
//!   made before the GUI runs and can only show the menu or end the GUI, and
//!   whose [`MenuLoop::run`] runs the loop, calling the quit closure it is
//!   given when Exit is chosen (`docs/design/shell-tray-and-sounds.md`).
//! - [`run_gui`], the old app's: the full menu, Settings and Exit, with the
//!   settings pages and list dialogs, handing the app a [`GuiHandle`]
//!   (through the `on_ready` callback) for posting commands back in.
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
//! itself: the exit-only menu calls its quit closure, and the full menu
//! sends [`GuiEvent::QuitRequested`]; the app orchestrates shutdown, which
//! comes back as [`MenuHandle::end`] or [`GuiCommand::Shutdown`].

// Unit tests may panic, index, cast and compute freely
// (`docs/design/lints-and-unsafe.md`, section 1).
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
        clippy::unwrap_used
    )
)]
// Its Windows calls are made here until the shared safe wrappers take them
// (`docs/design/lints-and-unsafe.md`, section 5, "Safe wrappers"), which is
// open work in the skeleton phase.
#![allow(unsafe_code)]

mod bridge;
mod foreground;
mod hidden_frame;
mod keys;
#[doc(hidden)]
pub mod lifecycle;
mod list_dialog;
mod pages;
mod plan;
mod settings;
pub mod shell_items;
mod terminal_panel;
mod theme_panel;
mod tray;
mod tray_list;

use std::cell::RefCell;
use std::convert::Infallible;
use std::fmt;
use std::sync::Arc;
use std::time::Instant;

use crossbeam_channel::{
    Receiver, RecvTimeoutError, SendError, Sender, TryRecvError, bounded, unbounded,
};
use verbatim_model::DEFECT_TARGET;
use verbatim_speech::SpeechSettingsHost;

pub use shell_items::{
    ShellAsk, ShellCandidate, ShellCandidates, ShellItem, ShellItemKind, ShellItemsHost,
};
pub use terminal_panel::{TerminalChange, TerminalHost};
pub use theme_panel::ThemeHost;

use bridge::{GuiThread, ffi};
use lifecycle::{BoxShown, Exit, Frame, Lifecycle, OpenSettings, OpenShellList};
use pages::{Hosts, PageCommand, PageMessage, Pages};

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

/// A message on the GUI's own channel, which both menus have.
#[derive(Debug)]
enum GuiMessage {
    /// Pop the menu, as this says.
    ShowMenu(Placement),
    /// Shut the GUI down; the token is dropped once the shutdown has
    /// removed the tray icon and ended the nested loops.
    Shutdown(EndToken),
}

/// Held by a shutdown message until the GUI has carried it out, then
/// dropped, which ends its [`Ending`]'s wait.
#[derive(Debug)]
struct EndToken(#[expect(dead_code, reason = "held for its drop")] Sender<Infallible>);

/// Sends `message` down `sender` and wakes the GUI thread to drain it: the
/// one way anything is posted to the GUI. Once the GUI's loop has returned
/// and dropped its receiver, the message is dropped and nothing is woken.
fn post<M>(sender: &Sender<M>, message: M) -> Posted {
    match sender.send(message) {
        Ok(()) => {
            ffi::wake_event_loop();
            Posted::Taken
        }
        Err(SendError(_)) => Posted::Ended,
    }
}

/// What became of a post to the GUI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum Posted {
    /// The GUI's channel took it.
    Taken,
    /// The GUI's loop has returned and dropped its channel.
    Ended,
}

/// How the wait for the GUI's end ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum Ended {
    /// The GUI has removed its tray icon and ended its nested loops, or its
    /// loop had already returned.
    Gone,
    /// The deadline came first.
    TimedOut,
}

/// The answer to [`MenuHandle::end`]: once the GUI is gone, every wait
/// on it answers at once.
#[derive(Debug)]
#[must_use]
pub struct Ending(Receiver<Infallible>);

impl Ending {
    /// Waits until the GUI has carried out the shutdown, or `deadline`.
    pub fn wait(&self, deadline: Instant) -> Ended {
        match self.0.recv_deadline(deadline) {
            Ok(never) => match never {},
            Err(RecvTimeoutError::Disconnected) => Ended::Gone,
            Err(RecvTimeoutError::Timeout) => Ended::TimedOut,
        }
    }
}

/// How the exit-only GUI's loop ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum LoopEnd {
    /// By [`MenuHandle::end`]'s shutdown.
    Asked,
    /// Any other way, such as a `WM_QUIT` another program posted.
    Unasked,
}

/// The rewrite's handle on the exit-only GUI, made before the GUI runs: it
/// can only pop the menu or end the GUI. Cloneable and `Send`.
#[derive(Clone, Debug)]
pub struct MenuHandle {
    sender: Sender<GuiMessage>,
}

impl MenuHandle {
    /// Asks the GUI to pop the menu, as `at` says.
    pub fn show(&self, at: Placement) -> Posted {
        post(&self.sender, GuiMessage::ShowMenu(at))
    }

    /// Asks the GUI to shut down: its tray icon removed, its nested loops
    /// ended and its loop ended. A GUI whose loop has returned is gone at
    /// once.
    pub fn end(&self) -> Ending {
        let (token, ending) = bounded(0);
        // A refused post drops the token with the message.
        let _ = post(&self.sender, GuiMessage::Shutdown(EndToken(token)));
        Ending(ending)
    }
}

/// The exit-only GUI, to run on the process's main thread.
#[derive(Debug)]
pub struct MenuLoop {
    receiver: Receiver<GuiMessage>,
}

/// What the exit-only menu's Exit calls, on the GUI thread.
pub type Quit = Box<dyn Fn() + Send>;

/// The rewrite's GUI: its handle and its loop, both ends of its channel made
/// before it runs, so a command posted before the loop runs is taken as it
/// starts.
#[must_use]
pub fn menu() -> (MenuHandle, MenuLoop) {
    let (sender, receiver) = unbounded();
    (MenuHandle { sender }, MenuLoop { receiver })
}

impl MenuLoop {
    /// Runs the exit-only GUI on the calling thread until its loop ends,
    /// calling `quit` on this thread when Exit is chosen and allowed.
    ///
    /// # Errors
    ///
    /// Returns [`GuiError`] if wxWidgets fails to initialize, or if the GUI
    /// has already run in this process.
    pub fn run(self, quit: Quit) -> Result<LoopEnd, GuiError> {
        let gui = gui_thread()?;
        let core = GuiCore {
            gui,
            receiver: self.receiver,
            menu: Menu::ExitOnly(quit),
            lifecycle: RefCell::new(Lifecycle::new()),
        };
        let text = shell_text(exit_only_items());
        run_loop(&core, &text)?;
        Ok(if core.lifecycle.borrow().shutting_down() {
            LoopEnd::Asked
        } else {
            LoopEnd::Unasked
        })
    }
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

/// The strings of the hidden frame, the tray icon and a menu of `items`.
/// The hidden main frame doubles as the dialog parent and the old app's
/// single-instance rendezvous window, found by this title. It is never
/// shown except around popups and never appears in the taskbar.
fn shell_text(items: Vec<ffi::MenuItem>) -> ffi::ShellText {
    ffi::ShellText {
        title: verbatim_model::HIDDEN_FRAME_TITLE.to_owned(),
        tooltip: verbatim_i18n::t!("tray-tooltip"),
        items,
    }
}

/// The exit-only menu's items: Exit alone (Dickson, 2026-12-10).
fn exit_only_items() -> Vec<ffi::MenuItem> {
    vec![exit_item()]
}

/// The old app's menu's items: Settings, then Exit, which the C++ layer
/// puts a separator before.
fn full_items() -> Vec<ffi::MenuItem> {
    let settings = ffi::MenuItem {
        choice: ffi::MenuChoice::Settings,
        label: verbatim_i18n::t!("menu-settings"),
    };
    vec![settings, exit_item()]
}

/// The menu's Exit item.
fn exit_item() -> ffi::MenuItem {
    ffi::MenuItem {
        choice: ffi::MenuChoice::Exit,
        label: verbatim_i18n::t!("menu-exit"),
    }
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
    // The synth thread's answers come to this thread, which snaps a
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
    run_loop(&core, &shell_text(full_items()))
}

/// Which menu the GUI shows, set once at its start.
enum Menu {
    /// The old app's: Settings and Exit, with the settings pages.
    Full(Box<Pages>),
    /// The rewrite's: Exit alone, which calls this.
    ExitOnly(Quit),
}

/// The GUI's Rust half: the state behind the widgets, and the methods the
/// C++ layer calls when the user acts on the menu, the tray icon or the
/// frame.
///
/// It lives on the stack of the call that runs the loop for the whole event
/// loop and is used only on the GUI thread. Every method takes `&self`,
/// because a call into C++ can run a nested event loop that calls back in;
/// for the same reason no `RefCell` borrow is ever held across a call into
/// C++.
pub(crate) struct GuiCore {
    /// The GUI thread's token, through which every call into C++ goes; it
    /// also keeps `GuiCore` from leaving the GUI thread.
    gui: GuiThread,
    /// The GUI's end of the channel both menus have.
    receiver: Receiver<GuiMessage>,
    /// Which menu, with what only it holds.
    menu: Menu,
    lifecycle: RefCell<Lifecycle>,
}

/// Where a native modal box is in its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ModalPhase {
    /// About to show.
    Shown,
    /// Returned after so many milliseconds.
    Returned { after_ms: u64 },
}

/// Logs a native modal box titled `title` about to show or returned, with
/// the milliseconds it took: into Verbatim's log, whose clock the
/// listener's log shares, so that a stall of the GUI thread can be timed
/// against the box. The box's own modal loop runs inside Windows, out of
/// wxWidgets' sight.
fn log_native_modal(title: &str, phase: ModalPhase) {
    match phase {
        // The end-to-end harness reads these lines (`verbatim-e2e`'s
        // `artifacts.rs`); a file dialog is logged in the same words.
        ModalPhase::Shown => tracing::info!(title, "a native message box is about to show"),
        ModalPhase::Returned { after_ms } => tracing::info!(
            title,
            returned_after_ms = after_ms,
            "a native message box returned"
        ),
    }
}

/// A native modal box is about to show: logged, and counted in the
/// lifecycle while the [`BoxShown`] returned lives. Every box the C++
/// layer shows, a message box, a task dialog or the system's file dialog,
/// goes through its `NativeModal` guard and so through here, and blocks
/// what NVDA's counted boxes block.
fn native_modal_shown(lifecycle: &Lifecycle, title: &str) -> BoxShown {
    log_native_modal(title, ModalPhase::Shown);
    lifecycle.message_box_shown()
}

/// That box, `shown`, returned: logged, its count released, and what to
/// do with the frame now that it is gone, which the box's return decides
/// whoever showed the frame for it, since a box shown inside another's
/// loop returns first.
fn native_modal_returned(
    lifecycle: &Lifecycle,
    shown: BoxShown,
    title: &str,
    after_ms: u64,
) -> Frame {
    log_native_modal(title, ModalPhase::Returned { after_ms });
    lifecycle.message_box_closed(shown)
}

impl GuiCore {
    /// The frame, tray icon, and menu exist: marks the frame, hands the old
    /// app its handle, and wakes the loop, so that its first drain, of
    /// whatever was posted before the GUI ran, runs from the main loop
    /// once it runs, never inside wxWidgets' start, where a shutdown would
    /// find no main loop to end.
    fn ready(&self, tray_icon: bool, refusal: u32) {
        // Mark the frame so every outpost can recognize and suppress
        // announcing it (decision D9); see `hidden_frame`'s module doc.
        if let Some(hwnd) = foreground::hwnd_of(self.gui.frame_handle()) {
            hidden_frame::mark(hwnd);
        }
        // Logged whether or not the shell took the icon.
        tracing::info!(tray_icon, "Verbatim's frame and menu are up");
        if let tray::TrayAdd::Refused(error) = tray::TrayAdd::from_native(tray_icon, refusal) {
            tray::log_refusal(error);
        }
        if let Menu::Full(pages) = &self.menu {
            pages.ready();
        }
        ffi::wake_event_loop();
    }

    /// A native modal box titled `title` is about to show
    /// ([`native_modal_shown`]): the native layer's guard holds what this
    /// returns until the box returns.
    #[expect(
        clippy::unnecessary_box_returns,
        reason = "cxx hands an opaque Rust type to C++ only boxed"
    )]
    fn native_modal_shown(&self, title: &str) -> Box<BoxShown> {
        Box::new(native_modal_shown(&self.lifecycle.borrow(), title))
    }

    /// That box, `shown`, returned after `returned_after_ms` milliseconds
    /// ([`native_modal_returned`]); the frame is hidden when nothing needs
    /// it any more.
    #[expect(
        clippy::boxed_local,
        reason = "cxx hands an opaque Rust type back from C++ only boxed"
    )]
    fn native_modal_returned(&self, shown: Box<BoxShown>, title: &str, returned_after_ms: u64) {
        let after =
            native_modal_returned(&self.lifecycle.borrow(), *shown, title, returned_after_ms);
        self.post_popup(after);
    }

    /// Acts on every message waiting in the GUI's channels: the one both
    /// menus have first, so that a shutdown is carried out before any page
    /// command posted beside it, which the shut-down GUI then ignores; then
    /// the old app's pages'. The two keep no order between them otherwise.
    fn drain(&self) {
        loop {
            match self.receiver.try_recv() {
                Ok(GuiMessage::ShowMenu(at)) => {
                    self.show_menu(at);
                    continue;
                }
                Ok(GuiMessage::Shutdown(token)) => {
                    self.shut_down();
                    drop(token);
                    continue;
                }
                // Nothing waits, or every handle has gone: the pages'
                // channel is next.
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => {}
            }
            match &self.menu {
                Menu::Full(pages) => match pages.next() {
                    Some(message) => self.page_message(pages, message),
                    None => break,
                },
                Menu::ExitOnly(_) => break,
            }
        }
    }

    /// The old app's pages, which only the dialogs `Menu::Full` opens call
    /// back into, so the exit-only GUI reaching here is a logic bug that
    /// must not leave Verbatim running, as cxx aborts on a panic.
    fn pages(&self) -> &Pages {
        match &self.menu {
            Menu::Full(pages) => pages,
            Menu::ExitOnly(_) => {
                tracing::error!(target: DEFECT_TARGET, "a page was called in the exit-only GUI, which opens none");
                std::process::abort()
            }
        }
    }

    /// Acts on one message of the old app's pages' channel.
    fn page_message(&self, pages: &Pages, message: PageMessage) {
        match message {
            PageMessage::Command(PageCommand::OpenSettings) => self.open_settings(pages),
            PageMessage::Command(PageCommand::OpenShellItemList(kind)) => {
                self.open_shell_item_list(pages, kind);
            }
            PageMessage::Command(PageCommand::ShowMessage { title, text }) => {
                self.pre_popup();
                // The box counts itself as it shows, and its return hides
                // the frame when nothing needs it (`native_modal_returned`).
                self.gui.show_message(&title, &text);
            }
            PageMessage::ShellItems(kind, items) => self.present_shell_items(pages, kind, items),
            PageMessage::SynthesizerSwitched(name, outcome) => {
                pages.synthesizer_switched(&name, &outcome);
            }
            PageMessage::SettingsAnswered(answer) => pages.settings_answered(&answer),
        }
    }

    /// Either button on the tray icon pops the menu at the pointer, as
    /// NVDA binds both to `onActivate` (`gui/__init__.py` 752 to 753).
    fn tray_clicked(&self) {
        self.show_menu(Placement::Pointer);
    }

    fn menu_chosen(&self, choice: ffi::MenuChoice) {
        match (choice, &self.menu) {
            (ffi::MenuChoice::Exit, Menu::Full(pages)) => {
                let exit = self.lifecycle.borrow().request_exit();
                exit_chosen(exit, &FullMenu { core: self, pages });
            }
            (ffi::MenuChoice::Exit, Menu::ExitOnly(quit)) => {
                let exit = self.lifecycle.borrow().request_exit();
                exit_only_chosen(exit, quit);
            }
            (ffi::MenuChoice::Settings, Menu::Full(pages)) => self.open_settings(pages),
            // The exit-only menu has no Settings item, and the C++ layer
            // makes no other choice; `cxx` requires the arm.
            (choice, _) => {
                tracing::error!(target: DEFECT_TARGET, ?choice, "a choice the menu does not hold");
            }
        }
    }

    /// Prepares for a popup, NVDA's `prePopup`: take the foreground for the
    /// frame, still hidden, when another process holds it. A menu or dialog
    /// popped from a background window gets neither the foreground nor the
    /// keyboard, so its owner, the frame, takes the foreground first.
    fn pre_popup(&self) {
        // NVDA raises its frame only when another process is in front, and
        // never shows it (`gui/__init__.py` 186 to 188): a focus on it is
        // then an invisible object of unknown role, which Verbatim, like
        // NVDA's app module, does not say.
        if !foreground::foreground_is_another_process() {
            return;
        }
        if let Some(hwnd) = foreground::hwnd_of(self.gui.frame_handle()) {
            foreground::raise(self.gui, hwnd);
        }
    }

    /// Cleans up after a popup, NVDA's `postPopup`: hide the frame again so
    /// we keep no visible window and the foreground falls back to the
    /// previous application — unless the lifecycle says a dialog still
    /// needs the frame as its visible owner, when nothing is done.
    ///
    /// When the foreground is then a window that is not visible, or none,
    /// the frame is shown and hidden once more, as NVDA does: a closing
    /// dialog can make its owner, the frame, the foreground just before
    /// the frame hides, and the previous application can then become
    /// foreground with no foreground event, so its focus is never read;
    /// showing and hiding the frame hands the foreground back with one.
    fn post_popup(&self, after: Frame) {
        if after != Frame::Hide {
            return;
        }
        self.gui.hide_frame();
        if !foreground::foreground_visible() {
            tracing::info!(
                "the foreground is not visible after a popup; showing and hiding the frame to return it"
            );
            self.gui.show_frame();
            self.gui.hide_frame();
        }
    }

    /// Pops the Verbatim menu as `at` says, NVDA's `onActivate` between
    /// `prePopup` and `postPopup` (`gui/__init__.py` 763 to 775).
    fn show_menu(&self, at: Placement) {
        let pop = self.lifecycle.borrow_mut().request_menu();
        if !pop {
            return;
        }
        self.pre_popup();
        // The menu's nested loop dispatches the chosen item (which may open
        // settings) before this returns. Its start is logged, and how long
        // it was held, so a menu that reaches the outposts late can be told
        // from one the GUI showed late.
        tracing::debug!(?at, "popping the Verbatim menu");
        let popped = Instant::now();
        let shown = self.gui.pop_menu(at.pop_at());
        // Info, not debug: whether the popup actually showed is the first
        // fact needed when diagnosing a menu that opened silently or not at
        // all, and it fires only on an explicit user gesture, so it cannot
        // flood the log.
        tracing::info!(
            shown,
            ?at,
            held_ms = popped.elapsed().as_secs_f64() * 1_000.0,
            "popped the Verbatim menu"
        );
        let after = self.lifecycle.borrow_mut().menu_closed();
        self.post_popup(after);
    }

    /// Opens the settings dialog, or focuses the existing one.
    fn open_settings(&self, pages: &Pages) {
        let action = self.lifecycle.borrow_mut().request_settings();
        match action {
            OpenSettings::Ignore => {}
            OpenSettings::Blocked => refuse(&FullMenu { core: self, pages }),
            OpenSettings::FocusExisting => self.focus_foreground(ffi::DialogKind::Settings),
            OpenSettings::Create => {
                // Take the foreground before the dialog exists, so the
                // process already owns it when the dialog asks for it.
                self.pre_popup();
                self.gui.open_settings_dialog(&settings::dialog());
                self.focus_foreground(ffi::DialogKind::Settings);
            }
        }
    }

    /// Opens the shell item list dialog for `kind`: focuses the existing
    /// one when open, otherwise asks the [`ShellItemsHost`] for the items,
    /// whose outcome comes back through the pages' channel. The GUI thread
    /// never blocks on the shell (see [`shell_items`]' module
    /// documentation).
    fn open_shell_item_list(&self, pages: &Pages, kind: ShellItemKind) {
        let action = self.lifecycle.borrow_mut().request_shell_list();
        match action {
            OpenShellList::Ignore => {
                tracing::debug!("a shell item enumeration is already in flight; request dropped");
            }
            OpenShellList::FocusExisting => self.focus_foreground(ffi::DialogKind::ShellList),
            OpenShellList::Enumerate => {
                let handle = pages.handle.clone();
                pages.shell_host.request(
                    kind,
                    ShellAsk::Items(verbatim_model::responder::Responder::new(move |items| {
                        handle.post_page(PageMessage::ShellItems(kind, items));
                    })),
                );
            }
        }
    }

    /// Presents an enumeration outcome when the lifecycle says to. A failed
    /// or timed-out enumeration (already logged by the worker) presents
    /// nothing.
    fn present_shell_items(
        &self,
        pages: &Pages,
        kind: ShellItemKind,
        items: Option<Vec<shell_items::ShellItem>>,
    ) {
        let present = self
            .lifecycle
            .borrow_mut()
            .shell_items_arrived(items.is_some());
        let (true, Some(items)) = (present, items) else {
            return;
        };
        let events = pages.events.clone();
        let missed: tray_list::OnMissed = Arc::new(move |name, why| {
            let _ = events.send(match why {
                tray_list::Missed::Gone => GuiEvent::ShellItemGone(name),
                tray_list::Missed::Failed => GuiEvent::ShellItemClickFailed(name),
                tray_list::Missed::Unclickable => GuiEvent::ShellItemUnclickable(name),
            });
        });
        let (model, buttons) =
            tray_list::shell_list_dialog(kind, items, &pages.shell_host, &missed).split();
        *pages.list_buttons.borrow_mut() = Some(buttons);
        // Same discipline as settings: take the foreground before the
        // dialog exists, so the process already owns it when the dialog
        // asks.
        self.pre_popup();
        self.gui.open_list_dialog(&model);
        self.focus_foreground(ffi::DialogKind::ShellList);
    }

    /// Raises a dialog, takes the foreground for it, and focuses it, so its
    /// controls are read as they gain focus.
    fn focus_foreground(&self, dialog: ffi::DialogKind) {
        self.gui.raise_dialog(dialog);
        if let Some(hwnd) = foreground::hwnd_of(self.gui.dialog_handle(dialog)) {
            foreground::force_foreground(self.gui, hwnd);
        }
        self.gui.focus_dialog(dialog);
    }

    /// Tears down the tray, the dialogs, and the frame, and ends the event
    /// loop.
    fn shut_down(&self) {
        self.lifecycle.borrow_mut().shut_down();
        if let Menu::Full(pages) = &self.menu {
            pages.list_buttons.borrow_mut().take();
        }
        if let Some(hwnd) = foreground::hwnd_of(self.gui.frame_handle()) {
            hidden_frame::unmark(hwnd);
        }
        self.gui.shut_down();
    }

    /// A dialog closed: only the old app's GUI opens one.
    fn dialog_closed(&self, dialog: ffi::DialogKind) {
        let which = match dialog {
            ffi::DialogKind::Settings => {
                if let Menu::Full(pages) = &self.menu {
                    pages.theme.borrow_mut().take();
                    pages.terminal.borrow_mut().take();
                }
                lifecycle::Dialog::Settings
            }
            ffi::DialogKind::ShellList => {
                if let Menu::Full(pages) = &self.menu {
                    pages.list_buttons.borrow_mut().take();
                }
                lifecycle::Dialog::ShellList
            }
            _ => return,
        };
        let after = self.lifecycle.borrow_mut().closed(which);
        self.post_popup(after);
    }
}

/// What a key does in the settings dialog: the bridge's form of
/// [`keys::route_key`].
fn route_settings_key(
    key: ffi::SettingsKey,
    control: bool,
    shift: bool,
    focus: ffi::SettingsFocus,
) -> ffi::SettingsKeyAction {
    use keys::{DialogButton, FocusedControl, Key, KeyAction, KeyPress};

    let key = match key {
        ffi::SettingsKey::Enter => Key::Enter,
        ffi::SettingsKey::Tab => Key::Tab,
        ffi::SettingsKey::S => Key::S,
        ffi::SettingsKey::Space => Key::Space,
        _ => Key::Other,
    };
    let focused = match focus {
        ffi::SettingsFocus::Ok => FocusedControl::Button(DialogButton::Ok),
        ffi::SettingsFocus::Cancel => FocusedControl::Button(DialogButton::Cancel),
        ffi::SettingsFocus::Apply => FocusedControl::Button(DialogButton::Apply),
        ffi::SettingsFocus::ChangeSynthesizer => {
            FocusedControl::Button(DialogButton::ChangeSynthesizer)
        }
        ffi::SettingsFocus::SynthesizerName => FocusedControl::SynthesizerName,
        ffi::SettingsFocus::SoundChoice => FocusedControl::SoundChoice,
        ffi::SettingsFocus::OtherButton => FocusedControl::OtherButton,
        _ => FocusedControl::Other,
    };
    match keys::route_key(
        KeyPress {
            key,
            control,
            shift,
        },
        focused,
    ) {
        KeyAction::PassThrough => ffi::SettingsKeyAction::PassThrough,
        KeyAction::CycleCategory { forward: true } => ffi::SettingsKeyAction::NextCategory,
        KeyAction::CycleCategory { forward: false } => ffi::SettingsKeyAction::PreviousCategory,
        KeyAction::Activate(DialogButton::Ok) => ffi::SettingsKeyAction::Ok,
        KeyAction::Activate(DialogButton::Cancel) => ffi::SettingsKeyAction::Cancel,
        KeyAction::Activate(DialogButton::Apply) => ffi::SettingsKeyAction::Apply,
        KeyAction::Activate(DialogButton::ChangeSynthesizer) => {
            ffi::SettingsKeyAction::ChangeSynthesizer
        }
        KeyAction::ActivateFocused => ffi::SettingsKeyAction::ActivateFocused,
        KeyAction::PlaySound => ffi::SettingsKeyAction::PlaySound,
    }
}

/// The category after `current` among `count`, wrapping: the bridge's form
/// of [`plan::cycle_index`].
fn next_category(current: usize, count: usize, forward: bool) -> usize {
    plan::cycle_index(current, count, forward)
}

/// What the old app's GUI does when it acts on a refusal or the menu's
/// Exit; the GUI's own core with its pages, or a test's recorder of the
/// order.
trait Act {
    /// Raises every message box up and focuses the newest.
    fn focus_message_boxes(&self);
    /// Raises `event` for the app.
    fn raise(&self, event: GuiEvent);
}

/// The old app's GUI: its core and its pages.
struct FullMenu<'a> {
    core: &'a GuiCore,
    pages: &'a Pages,
}

impl Act for FullMenu<'_> {
    fn focus_message_boxes(&self) {
        let gui = self.core.gui;
        if let Some(newest) = foreground::hwnd_of(gui.raise_message_boxes()) {
            foreground::force_foreground(gui, newest);
        }
    }

    fn raise(&self, event: GuiEvent) {
        self.pages.raise(event);
    }
}

/// Refuses an action while a message box is up, as NVDA does: every box
/// is raised and the newest focused, then Verbatim says why
/// (`docs/parity/system.md`, "A settings file that fails to load").
fn refuse(gui: &impl Act) {
    gui.focus_message_boxes();
    gui.raise(GuiEvent::BlockedByMessageBox);
}

/// Carries out the full menu's Exit as the lifecycle decided it.
fn exit_chosen(exit: Exit, gui: &impl Act) {
    match exit {
        Exit::Quit => gui.raise(GuiEvent::QuitRequested),
        Exit::Blocked => refuse(gui),
    }
}

/// Carries out the exit-only menu's Exit as the lifecycle decided it: the
/// quit is posted. That GUI shows no modal box, so a refusal is a defect.
fn exit_only_chosen(exit: Exit, quit: &dyn Fn()) {
    match exit {
        Exit::Quit => quit(),
        Exit::Blocked => {
            tracing::error!(target: DEFECT_TARGET, "Exit was refused under a modal box in a GUI that shows none");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::fmt::Write as _;

    /// Keeps each event logged while it is the thread's subscriber, as its
    /// message and fields, `name=value`, in order, a defect's after
    /// `defect: `.
    #[derive(Default)]
    struct Lines(std::sync::Mutex<Vec<String>>);

    /// One event's message and fields.
    struct Line(String);

    impl tracing::field::Visit for Line {
        fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
            if field.name() == "message" {
                self.0.insert_str(0, &format!("{value:?}"));
            } else {
                let _ = write!(self.0, " {}={value:?}", field.name());
            }
        }
    }

    impl tracing::Subscriber for Lines {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            let mut line = Line(String::new());
            event.record(&mut line);
            if event.metadata().target() == DEFECT_TARGET {
                line.0.insert_str(0, "defect: ");
            }
            self.0.lock().expect("the lines").push(line.0);
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    /// The box about to show is logged with its title, and its return with
    /// the time it took, into Verbatim's log.
    #[test]
    fn native_modal_logs_the_title_and_the_time() {
        let lines = std::sync::Arc::new(Lines::default());
        tracing::subscriber::with_default(std::sync::Arc::clone(&lines), || {
            log_native_modal("Remove Theme", ModalPhase::Shown);
            log_native_modal("Remove Theme", ModalPhase::Returned { after_ms: 5_168 });
        });
        assert_eq!(
            *lines.0.lock().expect("the lines"),
            [
                "a native message box is about to show title=\"Remove Theme\"",
                "a native message box returned title=\"Remove Theme\" returned_after_ms=5168",
            ]
        );
    }

    /// Records what the GUI did, in order.
    #[derive(Default)]
    struct Acts(RefCell<Vec<String>>);

    impl Act for Acts {
        fn focus_message_boxes(&self) {
            self.0
                .borrow_mut()
                .push("focus the message boxes".to_owned());
        }

        fn raise(&self, event: GuiEvent) {
            self.0.borrow_mut().push(format!("{event:?}"));
        }
    }

    /// Derived from NVDA's source, not a capture (Dickson, 2026-11-20):
    /// on a refusal NVDA raises every blocking message box and focuses
    /// the last opened (`nvda/source/gui/blockAction.py` 25-31, 100-104;
    /// `gui/message.py` 819-827, the boxes in the order they were shown,
    /// 771), and only then says why, delayed so that the focus does not
    /// cut it.
    #[test]
    fn exit_refused_under_a_message_box_focuses_the_box_before_saying_why() {
        let lifecycle = Lifecycle::new();
        let shown = lifecycle.message_box_shown();
        let acts = Acts::default();
        exit_chosen(lifecycle.request_exit(), &acts);
        assert_eq!(
            *acts.0.borrow(),
            ["focus the message boxes", "BlockedByMessageBox"]
        );
        assert_eq!(lifecycle.message_box_closed(shown), Frame::Hide);
        let acts = Acts::default();
        exit_chosen(lifecycle.request_exit(), &acts);
        assert_eq!(*acts.0.borrow(), ["QuitRequested"]);
    }

    /// Every native message box blocks Exit and the settings dialog while
    /// it is up, not only the boxes Rust asks for: here the Synthesizer
    /// Error box the C++ layer shows over the settings dialog. Source as
    /// the test above: NVDA counts every `gui.messageBox`
    /// (`gui/message.py` 55-77).
    #[test]
    fn a_native_message_box_blocks_exit_and_settings_while_it_is_up() {
        let mut lifecycle = Lifecycle::new();
        assert_eq!(lifecycle.request_settings(), OpenSettings::Create);
        let shown = native_modal_shown(&lifecycle, "Synthesizer Error");
        assert_eq!(lifecycle.request_exit(), Exit::Blocked);
        assert_eq!(lifecycle.request_settings(), OpenSettings::Blocked);
        assert_eq!(
            native_modal_returned(&lifecycle, shown, "Synthesizer Error", 1_200),
            Frame::Keep,
            "the settings dialog still needs the frame"
        );
        assert_eq!(lifecycle.request_exit(), Exit::Quit);
        assert_eq!(lifecycle.request_settings(), OpenSettings::FocusExisting);
    }

    /// The system's file dialog blocks as a message box does: NVDA shows
    /// its one file dialog (`gui/addonStoreGui/controls/storeDialog.py`
    /// 446-455) through `displayDialogAsModal`, which it counts as a
    /// message box (`gui/message.py` 77-78).
    #[test]
    fn exit_is_refused_behind_the_import_file_dialog() {
        let mut lifecycle = Lifecycle::new();
        assert_eq!(lifecycle.request_settings(), OpenSettings::Create);
        let shown = native_modal_shown(&lifecycle, "Import a Theme");
        assert_eq!(lifecycle.request_exit(), Exit::Blocked);
        native_modal_returned(&lifecycle, shown, "Import a Theme", 3_000);
        assert_eq!(lifecycle.request_exit(), Exit::Quit);
    }

    /// A box shown over the bare frame with another shown inside its loop,
    /// as a `ShowMessage` box can be over a Synthesizer Error box once the
    /// settings dialog has closed: the inner box's return keeps the frame,
    /// which the outer box still needs, and the outer box's return hides
    /// it.
    #[test]
    fn the_last_box_to_return_over_the_bare_frame_hides_it() {
        let lifecycle = Lifecycle::new();
        let outer = native_modal_shown(&lifecycle, "Synthesizer Error");
        let inner = native_modal_shown(&lifecycle, "Configuration File Error");
        assert_eq!(
            native_modal_returned(&lifecycle, inner, "Configuration File Error", 800),
            Frame::Keep
        );
        assert_eq!(
            native_modal_returned(&lifecycle, outer, "Synthesizer Error", 2_000),
            Frame::Hide
        );
    }

    /// Exit under the exit-only menu, allowed, calls the quit once, and
    /// raises no event, since that GUI has no channel for one.
    #[test]
    fn exit_under_the_exit_only_menu_posts_the_quit() {
        let quits = std::cell::Cell::new(0);
        exit_only_chosen(Lifecycle::new().request_exit(), &|| {
            quits.set(quits.get() + 1);
        });
        assert_eq!(quits.get(), 1);
    }

    /// A refused Exit under the exit-only menu, which shows no box, posts
    /// no quit and is logged as a defect.
    #[test]
    fn a_blocked_exit_under_the_exit_only_menu_is_a_defect() {
        let lifecycle = Lifecycle::new();
        let _shown = lifecycle.message_box_shown();
        let quits = std::cell::Cell::new(0);
        let lines = std::sync::Arc::new(Lines::default());
        tracing::subscriber::with_default(std::sync::Arc::clone(&lines), || {
            exit_only_chosen(lifecycle.request_exit(), &|| quits.set(quits.get() + 1));
        });
        assert_eq!(quits.get(), 0);
        assert_eq!(
            *lines.0.lock().expect("the lines"),
            ["defect: Exit was refused under a modal box in a GUI that shows none"]
        );
    }

    /// The full menu's allowed Exit raises `QuitRequested`, as the old app
    /// takes it.
    #[test]
    fn exit_under_the_full_menu_raises_quit_requested() {
        let acts = Acts::default();
        exit_chosen(Lifecycle::new().request_exit(), &acts);
        assert_eq!(*acts.0.borrow(), ["QuitRequested"]);
    }

    /// The exit-only menu holds Exit alone; the full menu Settings, then
    /// Exit.
    #[test]
    fn the_exit_only_menu_holds_exit_alone() {
        let choices = |items: Vec<ffi::MenuItem>| -> Vec<ffi::MenuChoice> {
            items.into_iter().map(|item| item.choice).collect()
        };
        assert_eq!(choices(exit_only_items()), [ffi::MenuChoice::Exit]);
        assert_eq!(
            choices(full_items()),
            [ffi::MenuChoice::Settings, ffi::MenuChoice::Exit]
        );
    }

    /// Once the loop has returned and dropped its channel, a show is
    /// `Ended` and an end is `Gone` at once; while it holds its channel and
    /// has not run, an end waits to its deadline.
    #[test]
    fn a_menu_handle_after_its_loop_has_gone_is_answered_at_once() {
        let (handle, menu_loop) = menu();
        let ending = handle.end();
        assert_eq!(ending.wait(Instant::now()), Ended::TimedOut);
        drop(menu_loop);
        assert_eq!(handle.show(Placement::Pointer), Posted::Ended);
        // A deadline already passed: only an end already known is `Gone`.
        assert_eq!(handle.end().wait(Instant::now()), Ended::Gone);
    }
}
