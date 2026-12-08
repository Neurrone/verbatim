//! GUI (decision D4).
//!
//! The Verbatim menu and settings UI, built on wxWidgets through a small C++
//! layer (`cpp/gui.cpp`) that this crate's build script compiles and links
//! against static wxWidgets. Rust keeps all the logic; the C++ layer only
//! builds and wires widgets (see the `bridge` module). It runs on the process main
//! thread inside Core: [`run_gui`] takes over that thread with wxWidgets'
//! event loop and hands the rest of the app a [`GuiHandle`] (through the
//! `on_ready` callback) for posting commands back in. wxWidgets
//! accessibility is proven in exactly this role — NVDA's own GUI is wxPython
//! — and the M1 prototype's defining test is Verbatim reading this GUI
//! through a real outpost over ordinary UIA, with no self-voicing side
//! channel.
//!
//! Threading model. wxWidgets objects are not thread-safe and live only on the
//! GUI thread. Any thread may call [`GuiHandle::send`]; it sends a
//! [`GuiCommand`] down the GUI's channel and wakes the GUI thread, which
//! drains the channel and acts on each message. What a request means for the
//! menu, the dialogs, and the hidden frame is decided by the pure `lifecycle`
//! state machine. Outbound, the Exit menu item does not tear down the process
//! itself — it sends [`GuiEvent::QuitRequested`] and lets the app orchestrate
//! shutdown, which comes back as [`GuiCommand::Shutdown`].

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
mod plan;
mod settings;
pub mod shell_items;
mod terminal_panel;
mod theme_panel;
mod tray_list;

use std::cell::RefCell;
use std::fmt;
use std::sync::Arc;

use crossbeam_channel::{Receiver, Sender, unbounded};
use verbatim_speech::{SettingId, SettingValue, SpeechSettingsHost};

pub use shell_items::{
    ShellAsk, ShellCandidate, ShellCandidates, ShellItem, ShellItemKind, ShellItemsHost,
};
pub use terminal_panel::{TerminalChange, TerminalHost};
pub use theme_panel::ThemeHost;

use bridge::{GuiThread, ffi};
use lifecycle::{BoxShown, Exit, Frame, Lifecycle, OpenSettings, OpenShellList};
use list_dialog::{ButtonVerdict, ListDialogButtons};
use settings::{ControlChange, SpeechControls};
use terminal_panel::TerminalPanel;
use theme_panel::ThemePanel;

/// A command posted to the GUI thread from anywhere in the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GuiCommand {
    /// Show an OK-only warning box with this title and text.
    ShowMessage {
        /// The box's title.
        title: String,
        /// Its text.
        text: String,
    },
    /// Pop the Verbatim menu at screen centre (the gesture-driven entry point).
    ShowMenu,
    /// Open the settings dialog, or focus it if it is already open.
    OpenSettings,
    /// Open the system tray or taskbar items list dialog (the systrayList
    /// replica): enumerate the shell items on a worker thread, then present
    /// the list. Focuses the existing dialog if one is already open.
    OpenShellItemList(ShellItemKind),
    /// Tear down the tray and exit the GUI event loop.
    Shutdown,
}

/// An event the GUI raises for the app to handle.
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

/// A message for the GUI thread: a command from the app, or the outcome of
/// work the GUI started on another thread.
enum GuiMessage {
    /// A command from the app.
    Command(GuiCommand),
    /// A shell item enumeration finished: `None` when it failed or ran out
    /// of time (already logged).
    ShellItems(ShellItemKind, Option<Vec<shell_items::ShellItem>>),
    /// The switch to the synthesizer with this display name, started from
    /// the Select Synthesizer dialog, has ended.
    SynthesizerSwitched(String, Result<(), verbatim_speech::SynthError>),
    /// The synth thread answered a setting change or a revert with the
    /// driver's values.
    SettingsAnswered(verbatim_speech::SettingsAnswer),
}

/// A thread-safe handle for posting [`GuiCommand`]s to the GUI thread.
///
/// Cloneable and `Send`/`Sync`: hand copies to whatever threads need to drive
/// the GUI. Every [`send`](GuiHandle::send) sends the command down the GUI's
/// channel and wakes the GUI thread.
#[derive(Clone)]
pub struct GuiHandle {
    sender: Sender<GuiMessage>,
}

impl GuiHandle {
    /// Posts a command to the GUI thread. Safe to call from any thread.
    pub fn send(&self, command: GuiCommand) {
        self.post(GuiMessage::Command(command));
    }

    /// Sends a message and wakes the GUI thread to drain it. Once the GUI
    /// has ended, the message is dropped and the wake does nothing.
    fn post(&self, message: GuiMessage) {
        if self.sender.send(message).is_ok() {
            ffi::wake_event_loop();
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

/// Runs the GUI on the calling thread, blocking until the event loop exits.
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
/// The GUI runs at most once per process: wxWidgets keeps one application
/// in process-wide state and does not support starting again after it
/// ends, so a second call fails.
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
    static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if STARTED.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return Err(GuiError(
            "the GUI has already run in this process".to_owned(),
        ));
    }
    // SAFETY: this thread runs the event loop below, so it is the GUI
    // thread, and the check above makes it the only one.
    let gui = unsafe { GuiThread::new() };
    let (sender, receiver) = unbounded();
    // The synth thread's answers come to this thread, which snaps a
    // control the driver refused or clamped back to the driver's value.
    let answers = GuiHandle {
        sender: sender.clone(),
    };
    settings_host.answer_to(Box::new(move |answer| {
        answers.post(GuiMessage::SettingsAnswered(answer));
    }));
    let core = GuiCore {
        gui,
        host: settings_host,
        theme_host,
        theme: RefCell::new(None),
        terminal_host,
        terminal: RefCell::new(None),
        shell_host,
        events,
        handle: GuiHandle { sender },
        receiver,
        on_ready: RefCell::new(Some(Box::new(on_ready))),
        lifecycle: RefCell::new(Lifecycle::new()),
        speech: RefCell::new(SpeechControls::default()),
        switching: std::cell::Cell::new(false),
        list_buttons: RefCell::new(None),
    };
    // The hidden main frame doubles as the dialog parent and the
    // single-instance rendezvous window, found by this title. It is never
    // shown except around popups and never appears in the taskbar.
    let text = ffi::ShellText {
        title: verbatim_model::HIDDEN_FRAME_TITLE.to_owned(),
        tooltip: verbatim_i18n::t!("tray-tooltip"),
        settings_item: verbatim_i18n::t!("menu-settings"),
        exit_item: verbatim_i18n::t!("menu-exit"),
    };
    match gui.run_event_loop(&core, &text) {
        -1 => Err(GuiError("wxWidgets could not start".to_owned())),
        _ => Ok(()),
    }
}

/// The callback `run_gui` hands the GUI handle to once the GUI is up.
type OnReady = Box<dyn FnOnce(GuiHandle) + Send>;

/// The GUI's Rust half: the state behind the widgets, and the methods the
/// C++ layer calls when the user acts.
///
/// It lives on `run_gui`'s stack for the whole event loop and is used only
/// on the GUI thread. Every method takes `&self`, because a call into C++
/// can run a nested event loop that calls back in; for the same reason no
/// `RefCell` borrow is ever held across a call into C++.
pub(crate) struct GuiCore {
    /// The GUI thread's token, through which every call into C++ goes; it
    /// also keeps `GuiCore` from leaving the GUI thread.
    gui: GuiThread,
    host: Arc<dyn SpeechSettingsHost>,
    /// What the Theme page reads and changes.
    theme_host: Arc<dyn ThemeHost>,
    /// The Theme page's state while the settings dialog is open and the
    /// page has been shown.
    theme: RefCell<Option<ThemePanel>>,
    /// What the Terminal page reads and changes.
    terminal_host: Arc<dyn TerminalHost>,
    /// The Terminal page's state while the settings dialog is open and the
    /// page has been shown.
    terminal: RefCell<Option<TerminalPanel>>,
    /// What enumerates the shell's items for the list dialogs.
    shell_host: Arc<dyn ShellItemsHost>,
    events: Sender<GuiEvent>,
    /// The GUI's own handle, for work it hands to other threads.
    handle: GuiHandle,
    /// The GUI's end of its channel.
    receiver: Receiver<GuiMessage>,
    on_ready: RefCell<Option<OnReady>>,
    lifecycle: RefCell<Lifecycle>,
    /// The Speech page's current controls.
    speech: RefCell<SpeechControls>,
    /// Whether a synthesizer switch is under way.
    switching: std::cell::Cell<bool>,
    /// The open list dialog's button callbacks.
    list_buttons: RefCell<Option<ListDialogButtons>>,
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
    /// The frame, tray icon, and menu exist: marks the frame and hands the
    /// app its handle.
    fn ready(&self) {
        // Mark the frame so every outpost can recognize and suppress
        // announcing it (decision D9); see `hidden_frame`'s module doc.
        if let Some(hwnd) = foreground::hwnd_of(self.gui.frame_handle()) {
            hidden_frame::mark(hwnd);
        }
        let on_ready = self.on_ready.borrow_mut().take();
        if let Some(on_ready) = on_ready {
            on_ready(self.handle.clone());
        }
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

    /// Acts on every message waiting in the channel.
    fn drain(&self) {
        while let Ok(message) = self.receiver.try_recv() {
            match message {
                GuiMessage::Command(command) => self.dispatch(command),
                GuiMessage::ShellItems(kind, items) => self.present_shell_items(kind, items),
                GuiMessage::SynthesizerSwitched(name, outcome) => {
                    self.synthesizer_switched(&name, &outcome);
                }
                GuiMessage::SettingsAnswered(answer) => self.settings_answered(&answer),
            }
        }
    }

    /// Acts on one command.
    fn dispatch(&self, command: GuiCommand) {
        match command {
            GuiCommand::ShowMenu => self.show_menu(),
            GuiCommand::OpenSettings => self.open_settings(),
            GuiCommand::OpenShellItemList(kind) => self.open_shell_item_list(kind),
            GuiCommand::Shutdown => self.shut_down(),
            GuiCommand::ShowMessage { title, text } => {
                self.pre_popup();
                // The box counts itself as it shows, and its return hides
                // the frame when nothing needs it (`native_modal_returned`).
                self.gui.show_message(&title, &text);
            }
        }
    }

    fn tray_clicked(&self) {
        self.show_menu();
    }

    fn menu_chosen(&self, choice: ffi::MenuChoice) {
        match choice {
            ffi::MenuChoice::Settings => self.open_settings(),
            ffi::MenuChoice::Exit => {
                let exit = self.lifecycle.borrow().request_exit();
                exit_chosen(exit, self);
            }
            _ => {}
        }
    }

    /// Prepares for a popup, NVDA's `prePopup`: make the frame visible and
    /// take the foreground.
    ///
    /// A menu or dialog popped from a hidden, background window gets neither
    /// the foreground nor keyboard focus — Windows raises no foreground
    /// event, so Verbatim's own supervisor never targets our process and
    /// never reads the popup. Showing the (1x1) frame and forcing it
    /// foreground fixes both.
    fn pre_popup(&self) {
        self.gui.show_frame();
        if let Some(hwnd) = foreground::hwnd_of(self.gui.frame_handle()) {
            foreground::force_foreground(self.gui, hwnd);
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

    /// Pops the Verbatim menu at screen centre.
    fn show_menu(&self) {
        let pop = self.lifecycle.borrow_mut().request_menu();
        if !pop {
            return;
        }
        let at = self.gui.centre_frame();
        let (x, y) = (at.x, at.y);
        self.pre_popup();
        // The menu's nested loop dispatches the chosen item (which may open
        // settings) before this returns. Its start is logged, and how long
        // it was held, so a menu that reaches the outposts late can be told
        // from one the GUI showed late.
        tracing::debug!(x, y, "popping the Verbatim menu");
        let popped = std::time::Instant::now();
        let shown = self.gui.popup_menu();
        // Info, not debug: whether the popup actually showed is the first
        // fact needed when diagnosing a menu that opened silently or not at
        // all, and it fires only on an explicit user gesture, so it cannot
        // flood the log.
        tracing::info!(
            shown,
            x,
            y,
            held_ms = popped.elapsed().as_secs_f64() * 1_000.0,
            "popped the Verbatim menu"
        );
        let after = self.lifecycle.borrow_mut().menu_closed();
        self.post_popup(after);
    }

    /// Opens the settings dialog, or focuses the existing one.
    fn open_settings(&self) {
        let action = self.lifecycle.borrow_mut().request_settings();
        match action {
            OpenSettings::Ignore => {}
            OpenSettings::Blocked => refuse(self),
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
    /// whose outcome comes back through the GUI's channel. The GUI thread
    /// never blocks on the shell (see [`shell_items`]' module
    /// documentation).
    fn open_shell_item_list(&self, kind: ShellItemKind) {
        let action = self.lifecycle.borrow_mut().request_shell_list();
        match action {
            OpenShellList::Ignore => {
                tracing::debug!("a shell item enumeration is already in flight; request dropped");
            }
            OpenShellList::FocusExisting => self.focus_foreground(ffi::DialogKind::ShellList),
            OpenShellList::Enumerate => {
                let handle = self.handle.clone();
                self.shell_host.request(
                    kind,
                    ShellAsk::Items(verbatim_model::protocol::Responder::new(move |items| {
                        handle.post(GuiMessage::ShellItems(kind, items));
                    })),
                );
            }
        }
    }

    /// Presents an enumeration outcome when the lifecycle says to. A failed
    /// or timed-out enumeration (already logged by the worker) presents
    /// nothing.
    fn present_shell_items(&self, kind: ShellItemKind, items: Option<Vec<shell_items::ShellItem>>) {
        let present = self
            .lifecycle
            .borrow_mut()
            .shell_items_arrived(items.is_some());
        let (true, Some(items)) = (present, items) else {
            return;
        };
        let events = self.events.clone();
        let missed: tray_list::OnMissed = Arc::new(move |name, why| {
            let _ = events.send(match why {
                tray_list::Missed::Gone => GuiEvent::ShellItemGone(name),
                tray_list::Missed::Failed => GuiEvent::ShellItemClickFailed(name),
                tray_list::Missed::Unclickable => GuiEvent::ShellItemUnclickable(name),
            });
        });
        let (model, buttons) =
            tray_list::shell_list_dialog(kind, items, &self.shell_host, &missed).split();
        *self.list_buttons.borrow_mut() = Some(buttons);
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
        self.list_buttons.borrow_mut().take();
        if let Some(hwnd) = foreground::hwnd_of(self.gui.frame_handle()) {
            hidden_frame::unmark(hwnd);
        }
        self.gui.shut_down();
    }

    fn dialog_closed(&self, dialog: ffi::DialogKind) {
        let which = match dialog {
            ffi::DialogKind::Settings => {
                self.theme.borrow_mut().take();
                self.terminal.borrow_mut().take();
                lifecycle::Dialog::Settings
            }
            ffi::DialogKind::ShellList => {
                self.list_buttons.borrow_mut().take();
                lifecycle::Dialog::ShellList
            }
            _ => return,
        };
        let after = self.lifecycle.borrow_mut().closed(which);
        self.post_popup(after);
    }

    fn speech_page(&self) -> ffi::SpeechPage {
        self.speech.borrow_mut().rebuild(self.host.as_ref())
    }

    /// Applies a change to one of the Speech page's controls live.
    fn apply_change(&self, generation: u32, control: usize, change: ControlChange) {
        let setting = self
            .speech
            .borrow()
            .setting_for(generation, control, change);
        if let Some((id, value)) = setting {
            self.set_setting(&id, value);
        }
    }

    /// Sends a change, numbered, and keeps it as outstanding until the
    /// synth thread answers it.
    fn set_setting(&self, id: &SettingId, value: SettingValue) {
        let change = self.speech.borrow_mut().sent(id, &value);
        if let Err(error) = self.host.set_setting(id, value, change) {
            self.speech.borrow_mut().unsent(change);
            tracing::warn!(%error, setting = %id, "could not apply a setting");
        }
    }

    /// The synth thread answered: each control whose change it answered
    /// and whose value the driver refused or clamped snaps back to the
    /// driver's value (`books/dev/src/explanation/design/ownership.md`).
    fn settings_answered(&self, answer: &verbatim_speech::SettingsAnswer) {
        let snaps = self.speech.borrow_mut().answered(answer);
        for snap in snaps {
            self.gui
                .set_speech_control(snap.generation, snap.control, snap.value);
        }
    }

    fn slider_changed(&self, generation: u32, control: usize, value: i32) {
        self.apply_change(generation, control, ControlChange::Number(value));
    }

    fn choice_changed(&self, generation: u32, control: usize, option: usize) {
        self.apply_change(generation, control, ControlChange::Option(option));
    }

    fn toggle_changed(&self, generation: u32, control: usize, checked: bool) {
        self.apply_change(generation, control, ControlChange::Toggle(checked));
    }

    /// OK or Apply. A theme that could not be saved is reported in a
    /// message box over the dialog, which stays open with its changes.
    fn commit_settings(&self) -> ffi::SettingsCommit {
        if let Err(error) = self.host.commit() {
            tracing::warn!(%error, "could not save the settings");
        }
        let mut commit = ffi::SettingsCommit {
            error: String::new(),
            error_title: String::new(),
        };
        if let Some(theme) = self.theme.borrow_mut().as_mut()
            && let Err(failures) = theme.apply()
        {
            tracing::warn!(failures, "could not save the theme settings");
            commit = ffi::SettingsCommit {
                error: failures,
                error_title: theme.error_title(),
            };
        }
        if let Some(terminal) = self.terminal.borrow().as_ref() {
            terminal.apply();
        }
        commit
    }

    fn revert_settings(&self) {
        self.host.revert();
        if let Some(theme) = self.theme.borrow_mut().as_mut() {
            theme.cancel();
        }
    }

    /// Runs `act` on the Theme page's state, opening it from the
    /// configuration the first time the page is used.
    fn with_theme<R>(&self, act: impl FnOnce(&mut ThemePanel) -> R) -> R {
        let mut theme = self.theme.borrow_mut();
        let panel = theme.get_or_insert_with(|| ThemePanel::open(Arc::clone(&self.theme_host)));
        act(panel)
    }

    fn theme_page(&self) -> ffi::ThemePage {
        self.with_theme(|theme| theme.page())
    }

    fn theme_tree(&self) -> Vec<ffi::ThemeTreeCategory> {
        self.with_theme(|theme| theme.tree())
    }

    fn indication_controls(&self) -> ffi::IndicationControls {
        self.with_theme(ThemePanel::controls)
    }

    fn theme_chosen(&self, index: usize) {
        self.with_theme(|theme| theme.choose(index));
    }

    fn theme_filter_changed(&self, text: &str) {
        self.with_theme(|theme| theme.set_filter(text));
    }

    fn indication_selected(&self, indication: i64) {
        let index = usize::try_from(indication).ok();
        self.with_theme(|theme| theme.select(index));
    }

    fn report_changed(&self, option: usize) -> ffi::ThemeEdit {
        self.with_theme(|theme| theme.set_report(option))
    }

    fn sound_changed(&self, option: usize) -> ffi::ThemeEdit {
        self.with_theme(|theme| theme.set_sound(option))
    }

    fn sound_browsed(&self, path: &str) -> ffi::ThemeEdit {
        self.with_theme(|theme| theme.add_sound(std::path::Path::new(path)))
    }

    fn words_changed(&self, text: &str) -> ffi::ThemeEdit {
        self.with_theme(|theme| theme.set_words(text))
    }

    fn voice_changed(&self, option: usize) -> ffi::ThemeEdit {
        self.with_theme(|theme| theme.set_voice(option))
    }

    fn reset_indication(&self) -> ffi::ThemeEdit {
        self.with_theme(ThemePanel::reset)
    }

    fn theme_named(&self, name: &str, accepted: bool) -> ffi::ThemeEdit {
        self.with_theme(|theme| theme.named(name, accepted))
    }

    fn preview_indication(&self) {
        self.with_theme(|theme| theme.preview());
    }

    fn play_indication_sound(&self) {
        self.with_theme(|theme| theme.play_sound());
    }

    fn volume_changed(&self, volume: i32) {
        self.with_theme(|theme| theme.set_volume(volume));
    }

    fn say_all_changed(&self, checked: bool) {
        self.with_theme(|theme| theme.set_say_all(checked));
    }

    fn speak_sounded_changed(&self, checked: bool) {
        self.with_theme(|theme| theme.set_speak_sounded(checked));
    }

    fn new_theme(&self, name: &str) -> String {
        self.with_theme(|theme| theme.new_theme(name))
    }

    fn rename_theme(&self, name: &str) -> String {
        self.with_theme(|theme| theme.rename(name))
    }

    fn import_theme(&self, path: &str) -> String {
        self.with_theme(|theme| theme.import(std::path::Path::new(path)))
    }

    fn export_theme(&self, path: &str) -> String {
        self.with_theme(|theme| theme.export(std::path::Path::new(path)))
    }

    fn remove_theme(&self) -> String {
        self.with_theme(ThemePanel::remove)
    }

    /// Runs `act` on the Terminal page's state, opening it from the reader
    /// settings as they are now the first time the page is used.
    fn with_terminal<R>(&self, act: impl FnOnce(&mut TerminalPanel) -> R) -> R {
        let mut terminal = self.terminal.borrow_mut();
        let panel =
            terminal.get_or_insert_with(|| TerminalPanel::open(Arc::clone(&self.terminal_host)));
        act(panel)
    }

    fn terminal_page(&self) -> ffi::TerminalPage {
        self.with_terminal(|terminal| terminal.page())
    }

    fn terminal_report_output_changed(&self, checked: bool) {
        self.with_terminal(|terminal| terminal.set_report_output(checked));
    }

    fn terminal_full_lines_changed(&self, value: i32) {
        self.with_terminal(|terminal| terminal.set_full_lines(value));
    }

    fn terminal_last_lines_changed(&self, value: i32) {
        self.with_terminal(|terminal| terminal.set_last_lines(value));
    }

    fn terminal_speak_passwords_changed(&self, checked: bool) {
        self.with_terminal(|terminal| terminal.set_speak_passwords(checked));
    }

    fn synthesizer_picker(&self) -> ffi::SynthesizerPicker {
        settings::synthesizer_picker(self.host.as_ref())
    }

    /// Starts the switch to the synthesizer at `index`, without waiting
    /// for it: the GUI thread never waits on a synthesizer. Its outcome
    /// comes back through the channel ([`GuiMessage::SynthesizerSwitched`]).
    fn choose_synthesizer(&self, index: usize) -> ffi::SynthesizerChoice {
        if self.switching.get() {
            return ffi::SynthesizerChoice::Busy;
        }
        let synthesizers = self.host.synthesizers();
        let active = self.host.active_synthesizer().id;
        let Some(chosen) = settings::synthesizer_to_switch_to(&synthesizers, &active, index) else {
            return ffi::SynthesizerChoice::Unchanged;
        };
        let name = synthesizers
            .iter()
            .find(|synthesizer| synthesizer.id == chosen)
            .map_or_else(
                || chosen.0.clone(),
                |synthesizer| synthesizer.display_name.clone(),
            );
        self.switching.set(true);
        let handle = self.handle.clone();
        self.host.switch_synthesizer(
            &chosen,
            verbatim_speech::switch_done(move |outcome| {
                handle.post(GuiMessage::SynthesizerSwitched(name, outcome));
            }),
        );
        ffi::SynthesizerChoice::Switching
    }

    /// A synthesizer switch has ended: the C++ layer rebuilds the Speech
    /// page and closes the Select Synthesizer dialog, or shows why it
    /// failed.
    fn synthesizer_switched(&self, name: &str, outcome: &Result<(), verbatim_speech::SynthError>) {
        self.switching.set(false);
        if let Err(error) = outcome {
            tracing::warn!(%error, synthesizer = name, "failed to switch synthesizer; keeping the current one");
        }
        let outcome = settings::switch_outcome(name, outcome);
        self.gui.synthesizer_switched(&outcome);
    }

    fn list_button(&self, button: usize, item: usize) -> bool {
        // The callback is taken out of the borrow before it runs.
        let callback = self
            .list_buttons
            .borrow()
            .as_ref()
            .and_then(|buttons| buttons.callback(button));
        callback.is_some_and(|callback| callback(item) == ButtonVerdict::Close)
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

/// What the GUI does when it acts on a refusal or the menu's Exit; the
/// GUI's own core, or a test's recorder of the order.
trait Act {
    /// Raises every message box up and focuses the newest.
    fn focus_message_boxes(&self);
    /// Raises `event` for the app.
    fn raise(&self, event: GuiEvent);
}

impl Act for GuiCore {
    fn focus_message_boxes(&self) {
        if let Some(newest) = foreground::hwnd_of(self.gui.raise_message_boxes()) {
            foreground::force_foreground(self.gui, newest);
        }
    }

    fn raise(&self, event: GuiEvent) {
        let _ = self.events.send(event);
    }
}

/// Refuses an action while a message box is up, as NVDA does: every box
/// is raised and the newest focused, then Verbatim says why
/// (`docs/parity/system.md`, "A settings file that fails to load").
fn refuse(gui: &impl Act) {
    gui.focus_message_boxes();
    gui.raise(GuiEvent::BlockedByMessageBox);
}

/// Carries out the menu's Exit as the lifecycle decided it.
fn exit_chosen(exit: Exit, gui: &impl Act) {
    match exit {
        Exit::Quit => gui.raise(GuiEvent::QuitRequested),
        Exit::Blocked => refuse(gui),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::fmt::Write as _;

    /// Keeps each event logged while it is the thread's subscriber, as its
    /// message and fields, `name=value`, in order.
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
}
