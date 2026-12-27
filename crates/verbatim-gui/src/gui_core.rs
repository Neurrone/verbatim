//! The GUI thread's state: the menu, the dialogs and the message boxes it has
//! up, and how Exit is refused while one is.

use std::cell::RefCell;
use std::sync::Arc;
use std::time::Instant;

use crossbeam_channel::{Receiver, TryRecvError};
use verbatim_log::{self as log, Category};
use verbatim_model::Tenths;

use crate::bridge::ffi;
use crate::gui_thread::GuiThread;
use crate::lifecycle::{self, BoxShown, Exit, Frame, Lifecycle, OpenSettings, OpenShellList};
use crate::menu_loop::GuiMessage;
use crate::of_core::{Acting, OfCore};
use crate::pages::{PageCommand, PageMessage, Pages};
use crate::shell_items::{self, ShellAsk, ShellItemKind};
use crate::{GuiEvent, Placement, foreground, hidden_frame, keys, plan, settings, tray, tray_list};

/// Whom the GUI runs for, set once at its start. Both have the same menu,
/// Settings and Exit.
pub(super) enum Menu {
    /// The old app, with its settings pages.
    Full(Box<Pages>),
    /// Core, with the settings dialog that asks it.
    OfCore(Box<OfCore>),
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
    pub(super) gui: GuiThread,
    /// The GUI's end of the channel both menus have.
    pub(super) receiver: Receiver<GuiMessage>,
    /// Which menu, with what only it holds.
    pub(super) menu: Menu,
    pub(super) lifecycle: RefCell<Lifecycle>,
}

/// Where a native modal box is in its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ModalPhase {
    /// About to show.
    Shown,
    /// Returned after so many microseconds.
    Returned { after_us: u64 },
}

/// Logs a native modal box titled `title` about to show or returned, with
/// the time it took, in milliseconds to a tenth: into Verbatim's log, whose clock the
/// listener's log shares, so that a stall of the GUI thread can be timed
/// against the box. The box's own modal loop runs inside Windows, out of
/// wxWidgets' sight.
pub(super) fn log_native_modal(title: &str, phase: ModalPhase) {
    match phase {
        // The end-to-end harness reads these lines (`verbatim-e2e`'s
        // `artifacts.rs`); a file dialog is logged in the same words.
        ModalPhase::Shown => log::io!(
            Category::Gui,
            title,
            "a native message box is about to show"
        ),
        ModalPhase::Returned { after_us } => log::io!(
            Category::Gui,
            title,
            returned_after_ms = %Tenths(after_us),
            "a native message box returned"
        ),
    }
}

/// A native modal box is about to show: logged, and counted in the
/// lifecycle while the [`BoxShown`] returned lives. Every box the C++
/// layer shows, a message box, a task dialog or the system's file dialog,
/// goes through its `NativeModal` guard and so through here, and blocks
/// what NVDA's counted boxes block. NVDA counts the add-on store's file
/// dialog (`gui/addonStoreGui/controls/storeDialog.py` 446-455) as a message
/// box: it shows it through `displayDialogAsModal` (`gui/message.py` 77-78).
/// Its log viewer's Save As (`gui/logViewer.py` 93-100) is not counted.
pub(super) fn native_modal_shown(lifecycle: &Lifecycle, title: &str) -> BoxShown {
    log_native_modal(title, ModalPhase::Shown);
    lifecycle.message_box_shown()
}

/// That box, `shown`, returned: logged, its count released, and what to
/// do with the frame now that it is gone, which the box's return decides
/// whoever showed the frame for it, since a box shown inside another's
/// loop returns first.
pub(super) fn native_modal_returned(
    lifecycle: &Lifecycle,
    shown: BoxShown,
    title: &str,
    after_us: u64,
) -> Frame {
    log_native_modal(title, ModalPhase::Returned { after_us });
    lifecycle.message_box_closed(shown)
}

impl GuiCore {
    /// The frame, tray icon, and menu exist: marks the frame, hands the old
    /// app its handle, and wakes the loop, so that its first drain, of
    /// whatever was posted before the GUI ran, runs from the main loop
    /// once it runs, never inside wxWidgets' start, where a shutdown would
    /// find no main loop to end.
    pub(super) fn ready(&self, tray_icon: bool, refusal: u32) {
        // Nothing reads the mark; see `hidden_frame`'s module doc.
        if let Some(hwnd) = foreground::hwnd_of(self.gui.frame_handle()) {
            hidden_frame::mark(hwnd);
        }
        // Logged whether or not the shell took the icon.
        log::info!(Category::Gui, tray_icon, "Verbatim's frame and menu are up");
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
    pub(super) fn native_modal_shown(&self, title: &str) -> Box<BoxShown> {
        Box::new(native_modal_shown(&self.lifecycle.borrow(), title))
    }

    /// That box, `shown`, returned after `returned_after_us` microseconds
    /// ([`native_modal_returned`]); the frame is hidden when nothing needs
    /// it any more.
    #[expect(
        clippy::boxed_local,
        reason = "cxx hands an opaque Rust type back from C++ only boxed"
    )]
    pub(super) fn native_modal_returned(
        &self,
        shown: Box<BoxShown>,
        title: &str,
        returned_after_us: u64,
    ) {
        let after =
            native_modal_returned(&self.lifecycle.borrow(), *shown, title, returned_after_us);
        self.post_popup(after);
    }

    /// Acts on every message waiting in the GUI's channels: the one both
    /// menus have first, so that a shutdown is carried out before any page
    /// command posted beside it, which the shut-down GUI then ignores; then
    /// the old app's pages'. The two keep no order between them otherwise.
    ///
    /// All that Core has told the settings dialog is taken together, so that
    /// its window draws only the newest. What shows a box is done last, since
    /// its loop would keep whatever was read and not yet acted on, a
    /// shutdown above all.
    pub(super) fn drain(&self) {
        let mut told = match &self.menu {
            Menu::OfCore(of_core) => of_core.behind_a_box(),
            Menu::Full(_) => Vec::new(),
        };
        let mut later = Vec::new();
        loop {
            match self.receiver.try_recv() {
                Ok(GuiMessage::ShowMenu(at)) => {
                    later.extend(self.dialog_told(&std::mem::take(&mut told)));
                    self.show_menu(at);
                    continue;
                }
                Ok(GuiMessage::Dialog(one)) => {
                    told.push(*one);
                    continue;
                }
                Ok(GuiMessage::Shutdown(token)) => {
                    told.clear();
                    later.clear();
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
                Menu::OfCore(_) => break,
            }
        }
        later.extend(self.dialog_told(&told));
        for one in &later {
            self.do_later(one);
        }
    }

    /// The old app's pages, which only the dialogs `Menu::Full` opens call
    /// back into, so the GUI that runs for Core reaching here is a logic bug
    /// that must not leave Verbatim running, as cxx aborts on a panic.
    pub(super) fn pages(&self) -> &Pages {
        match &self.menu {
            Menu::Full(pages) => pages,
            Menu::OfCore(_) => {
                log::defect!(
                    Category::Gui,
                    "a page of the old app was called in the GUI that runs for Core"
                );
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
    pub(super) fn tray_clicked(&self) {
        self.show_menu(Placement::Pointer);
    }

    pub(super) fn menu_chosen(&self, choice: ffi::MenuChoice) {
        match (choice, &self.menu) {
            (ffi::MenuChoice::Exit, Menu::Full(pages)) => {
                let exit = self.lifecycle.borrow().request_exit();
                exit_chosen(exit, &FullMenu { core: self, pages });
            }
            (ffi::MenuChoice::Exit, Menu::OfCore(of_core)) => {
                let exit = self.lifecycle.borrow().request_exit();
                exit_chosen(
                    exit,
                    &Acting {
                        core: self,
                        of_core,
                    },
                );
            }
            (ffi::MenuChoice::Settings, Menu::Full(pages)) => self.open_settings(pages),
            (ffi::MenuChoice::Settings, Menu::OfCore(of_core)) => {
                self.lifecycle.borrow_mut().settings_asked();
                of_core.ask_for_settings();
            }
            // The C++ layer makes no other choice; `cxx` requires the arm.
            (choice, _) => {
                log::defect!(Category::Gui, ?choice, "a choice the menu does not hold");
            }
        }
    }

    /// Prepares for a popup, NVDA's `prePopup`: take the foreground for the
    /// frame, still hidden, when another process holds it. A menu or dialog
    /// popped from a background window gets neither the foreground nor the
    /// keyboard, so its owner, the frame, takes the foreground first.
    pub(super) fn pre_popup(&self) {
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
            log::handled!(
                Category::Gui,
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
        log::debug!(Category::Gui, ?at, "popping the Verbatim menu");
        let popped = Instant::now();
        #[cfg(test)]
        if crate::faults::fail_before_the_menu(self.gui) {
            return;
        }
        let shown = self.gui.pop_menu(at.pop_at());
        // Info, not debug: whether the popup actually showed is the first
        // fact needed when diagnosing a menu that opened silently or not at
        // all, and it fires only on an explicit user gesture, so it cannot
        // flood the log.
        log::io!(
            Category::Gui,
            shown,
            ?at,
            held_ms = %Tenths::of(popped.elapsed()),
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
    /// one when open, otherwise asks the [`ShellItemsHost`](crate::shell_items::ShellItemsHost) for the items,
    /// whose outcome comes back through the pages' channel. The GUI thread
    /// never blocks on the shell (see [`shell_items`]' module
    /// documentation).
    fn open_shell_item_list(&self, pages: &Pages, kind: ShellItemKind) {
        let action = self.lifecycle.borrow_mut().request_shell_list();
        match action {
            OpenShellList::Ignore => {
                log::debug!(
                    Category::Gui,
                    "a shell item enumeration is already in flight; request dropped"
                );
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
    pub(super) fn focus_foreground(&self, dialog: ffi::DialogKind) {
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
        match &self.menu {
            Menu::Full(pages) => drop(pages.list_buttons.borrow_mut().take()),
            Menu::OfCore(of_core) => of_core.shut_down(),
        }
        if let Some(hwnd) = foreground::hwnd_of(self.gui.frame_handle()) {
            hidden_frame::unmark(hwnd);
        }
        self.gui.shut_down();
    }

    /// A dialog closed.
    pub(super) fn dialog_closed(&self, dialog: ffi::DialogKind) {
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
            ffi::DialogKind::Select => lifecycle::Dialog::Select,
            _ => return,
        };
        let after = self.lifecycle.borrow_mut().closed(which);
        self.post_popup(after);
    }
}

/// What a key does in the settings dialog: the bridge's form of
/// [`keys::route_key`].
pub(super) fn route_settings_key(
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
pub(super) fn next_category(current: usize, count: usize, forward: bool) -> usize {
    plan::cycle_index(current, count, forward)
}

/// What a GUI does when it acts on a refusal or the menu's Exit; the GUI's own
/// core with whom it runs for, or a test's recorder of the order.
pub(super) trait Act {
    /// Raises every message box up and focuses the newest.
    fn focus_message_boxes(&self);
    /// Asks for Verbatim's exit.
    fn quit(&self);
    /// Has Verbatim say that a message box is in the way.
    fn blocked(&self);
}

/// The old app's GUI: its core and its pages.
struct FullMenu<'a> {
    core: &'a GuiCore,
    pages: &'a Pages,
}

impl Act for FullMenu<'_> {
    fn focus_message_boxes(&self) {
        self.core.focus_message_boxes();
    }

    fn quit(&self) {
        self.pages.raise(GuiEvent::QuitRequested);
    }

    fn blocked(&self) {
        self.pages.raise(GuiEvent::BlockedByMessageBox);
    }
}

/// Refuses an action while a message box is up, as NVDA does: every box
/// is raised and the newest focused, then Verbatim says why
/// (`docs/parity/system.md`, "A settings file that fails to load").
pub(super) fn refuse(gui: &impl Act) {
    gui.focus_message_boxes();
    gui.blocked();
}

/// Carries out the menu's Exit as the lifecycle decided it.
pub(super) fn exit_chosen(exit: Exit, gui: &impl Act) {
    match exit {
        Exit::Quit => gui.quit(),
        Exit::Blocked => refuse(gui),
    }
}
