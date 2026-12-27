//! The lifecycle of the GUI's menu and dialogs as one state machine, with
//! no widget code: whether the menu is up, which dialogs are open, whether
//! a shell item enumeration is in flight, how many modal message boxes are
//! up, whether shutdown has begun, and what each request or close means for
//! the hidden frame.
//!
//! The rules:
//!
//! - The menu is popped once at a time: a request while it is up (which
//!   can arrive in the menu's own nested event loop) is ignored.
//! - The settings dialog and the shell item list are singletons. A request
//!   to open one that is already open focuses it instead, as NVDA does.
//! - The menu's Settings item asks Core, whose answer opens the dialog. The
//!   frame is kept until then; an answer that comes while a message box is up
//!   opens nothing and ends the wait.
//! - A shell item list request while an enumeration is in flight is
//!   dropped rather than queued; one that arrives after shutdown began is
//!   ignored, as are enumeration results that arrive after it.
//! - While a modal message box is up (the Configuration File Error box, a
//!   Synthesizer Error, a theme error, the Remove Theme confirmation, a
//!   file dialog, or any other: each is counted as the C++ layer's
//!   `NativeModal` guard shows and returns it), opening the settings
//!   dialog and the menu's Exit are refused, and
//!   Verbatim says "Action unavailable while a dialog requires a response";
//!   the menu itself still opens. This is NVDA's rule for its modal message
//!   boxes (`docs/parity/system.md`, "A settings file that fails to load").
//! - The hidden frame is shown around every popup (NVDA's `prePopup`) and
//!   hidden again (`postPopup`) once the menu has closed and no dialog
//!   still needs it as its visible owner: hiding an owner can take its
//!   owned windows with it.
//!
//! The widget layer asks this machine what to do and carries the answer
//! out; it never keeps its own copy of these facts.

use std::rc::Rc;

/// One of the GUI's modeless dialogs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dialog {
    /// The settings dialog.
    Settings,
    /// The system tray or taskbar item list.
    ShellList,
    /// Select Synthesizer.
    Select,
}

/// What a request to open the settings dialog or Select Synthesizer should do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OpenSettings {
    /// No dialog exists: build and show one.
    Create,
    /// The dialog is open: raise and focus it.
    FocusExisting,
    /// A modal message box is up: open nothing, and say why.
    Blocked,
    /// Shutdown has begun: do nothing.
    Ignore,
}

/// What the menu's Exit should do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Exit {
    /// Ask the app to exit.
    Quit,
    /// A modal message box is up: stay, and say why.
    Blocked,
}

/// What a request for the shell item list should do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OpenShellList {
    /// Start an enumeration; the list is presented when it finishes.
    Enumerate,
    /// The list is open: raise and focus it.
    FocusExisting,
    /// An enumeration is already in flight, or shutdown has begun: do
    /// nothing.
    Ignore,
}

/// Whether the hidden frame should be hidden now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Frame {
    /// Hide it: nothing needs it as a visible owner any more.
    Hide,
    /// Keep it shown: a dialog it owns is still open.
    Keep,
}

/// The state of the shell item list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ShellList {
    Closed,
    Enumerating,
    Open,
}

/// The state of the settings dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Settings {
    Closed,
    /// The menu's item asked Core for it, whose answer opens it. The frame keeps
    /// the foreground meanwhile, so that the program before it is not read again
    /// between the menu and the dialog.
    Asked,
    Open,
}

/// Whether the GUI is running or shutting down, with what is open while it
/// runs: shutdown closes everything, and nothing opens after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Running {
        menu_open: bool,
        settings: Settings,
        shell_list: ShellList,
        select_open: bool,
    },
    ShuttingDown,
}

/// The GUI's menu and dialog lifecycle.
#[derive(Debug)]
pub(crate) struct Lifecycle {
    stage: Stage,
    /// Held once here and once by each [`BoxShown`]: the modal message
    /// boxes up are the holders beyond this one, counted because one can
    /// be shown from inside another's modal loop.
    boxes: Rc<()>,
}

/// A modal message box shown and not yet returned: the C++ layer's
/// `NativeModal` guard holds it while its box is up and hands it back at
/// its return, which consumes it, so a box returns once and only after it
/// was shown. Only [`Lifecycle::message_box_shown`] makes one, and a box
/// returns once.
#[derive(Debug)]
pub(crate) struct BoxShown {
    /// Released as the box returns.
    _held: Rc<()>,
}

impl Lifecycle {
    /// A lifecycle with nothing open.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self {
            stage: Stage::Running {
                menu_open: false,
                settings: Settings::Closed,
                shell_list: ShellList::Closed,
                select_open: false,
            },
            boxes: Rc::new(()),
        }
    }

    /// Whether a modal message box is up.
    fn box_up(&self) -> bool {
        Rc::strong_count(&self.boxes) > 1
    }

    /// Decides a request to pop the menu: true when it should be popped,
    /// which records it as up.
    pub(crate) fn request_menu(&mut self) -> bool {
        match &mut self.stage {
            Stage::Running { menu_open, .. } if !*menu_open => {
                *menu_open = true;
                true
            }
            Stage::Running { .. } | Stage::ShuttingDown => false,
        }
    }

    /// Records that the menu closed, and says what to do with the frame.
    pub(crate) fn menu_closed(&mut self) -> Frame {
        if let Stage::Running { menu_open, .. } = &mut self.stage {
            *menu_open = false;
        }
        self.frame_after_popup()
    }

    /// Decides a request to open the settings dialog. A `Create` answer
    /// records the dialog as open.
    pub(crate) fn request_settings(&mut self) -> OpenSettings {
        let box_up = self.box_up();
        match &mut self.stage {
            Stage::ShuttingDown => OpenSettings::Ignore,
            Stage::Running { settings, .. } if box_up => {
                if *settings == Settings::Asked {
                    *settings = Settings::Closed;
                }
                OpenSettings::Blocked
            }
            Stage::Running { settings, .. } => match settings {
                Settings::Open => OpenSettings::FocusExisting,
                Settings::Closed | Settings::Asked => {
                    *settings = Settings::Open;
                    OpenSettings::Create
                }
            },
        }
    }

    /// Decides a request to open Select Synthesizer. A `Create` answer records it as
    /// open.
    pub(crate) fn request_select(&mut self) -> OpenSettings {
        let box_up = self.box_up();
        match &mut self.stage {
            Stage::ShuttingDown => OpenSettings::Ignore,
            Stage::Running { .. } if box_up => OpenSettings::Blocked,
            Stage::Running { select_open, .. } => {
                if std::mem::replace(select_open, true) {
                    OpenSettings::FocusExisting
                } else {
                    OpenSettings::Create
                }
            }
        }
    }

    /// Records that Core was asked for the settings dialog, which its answer
    /// requests.
    pub(crate) fn settings_asked(&mut self) {
        if let Stage::Running { settings, .. } = &mut self.stage
            && *settings == Settings::Closed
        {
            *settings = Settings::Asked;
        }
    }

    /// Decides the menu's Exit.
    pub(crate) fn request_exit(&self) -> Exit {
        if self.box_up() {
            Exit::Blocked
        } else {
            Exit::Quit
        }
    }

    /// Records that a modal message box is about to be shown: it is up
    /// until the [`BoxShown`] returned is handed to
    /// [`message_box_closed`](Self::message_box_closed), or dropped.
    #[must_use]
    pub(crate) fn message_box_shown(&self) -> BoxShown {
        BoxShown {
            _held: Rc::clone(&self.boxes),
        }
    }

    /// Records that the modal message box `shown` closed, and says what to
    /// do with the frame.
    #[must_use]
    pub(crate) fn message_box_closed(&self, shown: BoxShown) -> Frame {
        drop(shown);
        self.frame_after_popup()
    }

    /// Decides a request for the shell item list. An `Enumerate` answer
    /// records the enumeration as in flight.
    pub(crate) fn request_shell_list(&mut self) -> OpenShellList {
        match &mut self.stage {
            Stage::ShuttingDown => OpenShellList::Ignore,
            Stage::Running { shell_list, .. } => match shell_list {
                ShellList::Open => OpenShellList::FocusExisting,
                ShellList::Enumerating => OpenShellList::Ignore,
                ShellList::Closed => {
                    *shell_list = ShellList::Enumerating;
                    OpenShellList::Enumerate
                }
            },
        }
    }

    /// Records that an enumeration finished, `found` saying whether it
    /// produced a list. Returns whether to present it; presenting records
    /// the list as open.
    pub(crate) fn shell_items_arrived(&mut self, found: bool) -> bool {
        match &mut self.stage {
            Stage::Running { shell_list, .. } if *shell_list == ShellList::Enumerating => {
                *shell_list = if found {
                    ShellList::Open
                } else {
                    ShellList::Closed
                };
                found
            }
            Stage::Running { .. } | Stage::ShuttingDown => false,
        }
    }

    /// Records that `dialog` closed, and says what to do with the frame.
    pub(crate) fn closed(&mut self, dialog: Dialog) -> Frame {
        if let Stage::Running {
            settings,
            shell_list,
            select_open,
            ..
        } = &mut self.stage
        {
            match dialog {
                Dialog::Settings => *settings = Settings::Closed,
                Dialog::ShellList => *shell_list = ShellList::Closed,
                Dialog::Select => *select_open = false,
            }
        }
        self.frame_after_popup()
    }

    /// What to do with the frame once a popup, the menu or a dialog, is
    /// gone.
    pub(crate) fn frame_after_popup(&self) -> Frame {
        let open = match self.stage {
            Stage::Running {
                menu_open,
                settings,
                shell_list,
                select_open,
            } => {
                menu_open
                    || settings != Settings::Closed
                    || shell_list == ShellList::Open
                    || select_open
            }
            Stage::ShuttingDown => false,
        };
        if open || self.box_up() {
            Frame::Keep
        } else {
            Frame::Hide
        }
    }

    /// Records that shutdown began: every later request is ignored, and
    /// the menu and dialogs are no longer open. A message box still up is
    /// closed by the shutdown and records its own close.
    pub(crate) fn shut_down(&mut self) {
        self.stage = Stage::ShuttingDown;
    }

    /// Whether shutdown began, by which the end of the GUI's loop is told
    /// to have been asked.
    pub(crate) const fn shutting_down(&self) -> bool {
        matches!(self.stage, Stage::ShuttingDown)
    }
}

impl Default for Lifecycle {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Select Synthesizer opens beside the settings dialog, not twice nor under a
    /// message box, and the frame stays while either is open.
    #[test]
    fn select_synthesizer_opens_beside_the_settings_dialog() {
        let mut lifecycle = Lifecycle::new();
        assert_eq!(lifecycle.request_settings(), OpenSettings::Create);
        let shown = lifecycle.message_box_shown();
        assert_eq!(lifecycle.request_select(), OpenSettings::Blocked);
        assert_eq!(lifecycle.message_box_closed(shown), Frame::Keep);
        assert_eq!(lifecycle.request_select(), OpenSettings::Create);
        assert_eq!(lifecycle.request_select(), OpenSettings::FocusExisting);
        assert_eq!(lifecycle.closed(Dialog::Settings), Frame::Keep);
        assert_eq!(lifecycle.closed(Dialog::Select), Frame::Hide);
        assert_eq!(lifecycle.request_select(), OpenSettings::Create);
        lifecycle.shut_down();
        assert_eq!(lifecycle.request_select(), OpenSettings::Ignore);
    }

    #[test]
    fn the_menu_is_popped_once_at_a_time() {
        let mut lifecycle = Lifecycle::new();
        assert!(lifecycle.request_menu());
        assert!(
            !lifecycle.request_menu(),
            "a request from inside the menu's own loop is ignored"
        );
        assert_eq!(lifecycle.menu_closed(), Frame::Hide);
        assert!(lifecycle.request_menu());
    }

    #[test]
    fn a_dialog_opened_from_the_menu_keeps_the_frame() {
        let mut lifecycle = Lifecycle::new();
        assert!(lifecycle.request_menu());
        assert_eq!(lifecycle.request_settings(), OpenSettings::Create);
        assert_eq!(
            lifecycle.menu_closed(),
            Frame::Keep,
            "the menu closing must not hide the settings dialog's owner"
        );
    }

    /// Core answers after the menu has closed, and opens the dialog unless a box is
    /// up by then.
    #[test]
    fn a_dialog_the_menu_asked_core_for_keeps_the_frame_until_the_answer() {
        let mut lifecycle = Lifecycle::new();
        assert!(lifecycle.request_menu());
        lifecycle.settings_asked();
        assert_eq!(lifecycle.menu_closed(), Frame::Keep);
        assert_eq!(lifecycle.request_settings(), OpenSettings::Create);
        lifecycle.settings_asked();
        assert_eq!(lifecycle.request_settings(), OpenSettings::FocusExisting);
        assert_eq!(lifecycle.closed(Dialog::Settings), Frame::Hide);
        lifecycle.settings_asked();
        let shown = lifecycle.message_box_shown();
        assert_eq!(lifecycle.request_settings(), OpenSettings::Blocked);
        assert_eq!(lifecycle.message_box_closed(shown), Frame::Hide);
    }

    #[test]
    fn closing_a_dialog_while_the_menu_is_up_keeps_the_frame() {
        let mut lifecycle = Lifecycle::new();
        lifecycle.request_settings();
        assert!(lifecycle.request_menu());
        assert_eq!(lifecycle.closed(Dialog::Settings), Frame::Keep);
        assert_eq!(lifecycle.menu_closed(), Frame::Hide);
    }

    #[test]
    fn settings_is_a_singleton() {
        let mut lifecycle = Lifecycle::new();
        assert_eq!(lifecycle.request_settings(), OpenSettings::Create);
        assert_eq!(
            lifecycle.request_settings(),
            OpenSettings::FocusExisting,
            "a second request while open focuses the existing dialog"
        );
        assert_eq!(lifecycle.closed(Dialog::Settings), Frame::Hide);
        assert_eq!(
            lifecycle.request_settings(),
            OpenSettings::Create,
            "after closing, the next request builds a fresh dialog"
        );
    }

    #[test]
    fn a_shell_list_request_during_enumeration_is_dropped() {
        let mut lifecycle = Lifecycle::new();
        assert_eq!(lifecycle.request_shell_list(), OpenShellList::Enumerate);
        assert_eq!(lifecycle.request_shell_list(), OpenShellList::Ignore);
        assert!(lifecycle.shell_items_arrived(true));
        assert_eq!(lifecycle.request_shell_list(), OpenShellList::FocusExisting);
    }

    #[test]
    fn a_failed_enumeration_presents_nothing_and_allows_a_retry() {
        let mut lifecycle = Lifecycle::new();
        assert_eq!(lifecycle.request_shell_list(), OpenShellList::Enumerate);
        assert!(!lifecycle.shell_items_arrived(false));
        assert_eq!(lifecycle.request_shell_list(), OpenShellList::Enumerate);
    }

    #[test]
    fn unrequested_results_are_not_presented() {
        let mut lifecycle = Lifecycle::new();
        assert!(!lifecycle.shell_items_arrived(true));
    }

    #[test]
    fn the_frame_stays_while_any_dialog_needs_it() {
        let mut lifecycle = Lifecycle::new();
        lifecycle.request_settings();
        lifecycle.request_shell_list();
        assert!(lifecycle.shell_items_arrived(true));
        assert_eq!(
            lifecycle.closed(Dialog::Settings),
            Frame::Keep,
            "the shell list still needs the frame"
        );
        assert_eq!(lifecycle.closed(Dialog::ShellList), Frame::Hide);
    }

    #[test]
    fn an_enumeration_in_flight_does_not_keep_the_frame() {
        let mut lifecycle = Lifecycle::new();
        lifecycle.request_shell_list();
        assert!(lifecycle.request_menu());
        assert_eq!(lifecycle.menu_closed(), Frame::Hide);
    }

    /// Derived from NVDA's source, not a capture: NVDA's own start-up
    /// Configuration File Error box takes no input at all, so the rule
    /// cannot be captured. While a modal message box
    /// is up NVDA refuses its settings dialogs and Exit with "Action
    /// unavailable while a dialog requires a response"
    /// (`nvda/source/gui/blockAction.py` 55-59; `gui/__init__.py` 264 and
    /// 330, decorated with `Context.MODAL_DIALOG_OPEN`), and opens its menu
    /// (`showGui`, `gui/__init__.py` 202, undecorated).
    #[test]
    fn a_message_box_blocks_settings_and_exit_but_not_the_menu() {
        let mut lifecycle = Lifecycle::new();
        let shown = lifecycle.message_box_shown();
        assert!(lifecycle.request_menu(), "the menu opens over the box");
        assert_eq!(lifecycle.request_settings(), OpenSettings::Blocked);
        assert_eq!(lifecycle.request_exit(), Exit::Blocked);
        assert_eq!(
            lifecycle.menu_closed(),
            Frame::Keep,
            "the menu closing must not hide the box's owner"
        );
        assert_eq!(lifecycle.message_box_closed(shown), Frame::Hide);
        assert_eq!(lifecycle.request_settings(), OpenSettings::Create);
        assert_eq!(lifecycle.request_exit(), Exit::Quit);
    }

    /// Source-derived as the test above: NVDA's settings dialog is not
    /// even focused while a box is up, the block coming before the dialog
    /// is looked for (`gui/__init__.py` 264-268), and a box shown from
    /// inside another's loop leaves the block on until both have closed.
    #[test]
    fn a_message_box_blocks_focusing_an_open_settings_dialog_until_every_box_closes() {
        let mut lifecycle = Lifecycle::new();
        assert_eq!(lifecycle.request_settings(), OpenSettings::Create);
        let outer = lifecycle.message_box_shown();
        let inner = lifecycle.message_box_shown();
        assert_eq!(lifecycle.request_settings(), OpenSettings::Blocked);
        assert_eq!(lifecycle.message_box_closed(inner), Frame::Keep);
        assert_eq!(lifecycle.request_exit(), Exit::Blocked);
        assert_eq!(lifecycle.message_box_closed(outer), Frame::Keep);
        assert_eq!(lifecycle.request_settings(), OpenSettings::FocusExisting);
    }

    /// A box the native layer lets go of without handing it back, as its
    /// guard does when the GUI has gone, is no longer counted as up.
    #[test]
    fn a_box_dropped_unreturned_is_no_longer_up() {
        let lifecycle = Lifecycle::new();
        let shown = lifecycle.message_box_shown();
        assert_eq!(lifecycle.request_exit(), Exit::Blocked);
        drop(shown);
        assert_eq!(lifecycle.request_exit(), Exit::Quit);
    }

    /// A box still up when shutdown begins keeps the frame shown until it
    /// returns, as it did while running.
    #[test]
    fn a_box_up_at_shutdown_keeps_the_frame_until_it_returns() {
        let mut lifecycle = Lifecycle::new();
        assert!(lifecycle.request_menu());
        let shown = lifecycle.message_box_shown();
        lifecycle.shut_down();
        assert_eq!(lifecycle.menu_closed(), Frame::Keep);
        assert_eq!(lifecycle.request_exit(), Exit::Blocked);
        assert_eq!(lifecycle.message_box_closed(shown), Frame::Hide);
    }

    #[test]
    fn shutdown_ignores_later_requests_and_results() {
        let mut lifecycle = Lifecycle::new();
        lifecycle.request_shell_list();
        lifecycle.shut_down();
        assert!(!lifecycle.shell_items_arrived(true));
        assert_eq!(lifecycle.request_settings(), OpenSettings::Ignore);
        assert_eq!(lifecycle.request_shell_list(), OpenShellList::Ignore);
        assert!(!lifecycle.request_menu());
    }
}
