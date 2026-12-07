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

/// One of the GUI's modeless dialogs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dialog {
    /// The settings dialog.
    Settings,
    /// The system tray or taskbar item list.
    ShellList,
}

/// What a request to open the settings dialog should do.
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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ShellList {
    #[default]
    Closed,
    Enumerating,
    Open,
}

/// The GUI's menu and dialog lifecycle.
#[derive(Debug, Default)]
pub(crate) struct Lifecycle {
    menu_open: bool,
    settings_open: bool,
    shell_list: ShellList,
    /// The modal message boxes up, counted because one can be shown from
    /// inside another's modal loop.
    message_boxes: u32,
    shutting_down: bool,
}

impl Lifecycle {
    /// A lifecycle with nothing open.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Decides a request to pop the menu: true when it should be popped,
    /// which records it as up.
    pub(crate) fn request_menu(&mut self) -> bool {
        if self.menu_open || self.shutting_down {
            false
        } else {
            self.menu_open = true;
            true
        }
    }

    /// Records that the menu closed, and says what to do with the frame.
    pub(crate) fn menu_closed(&mut self) -> Frame {
        self.menu_open = false;
        self.frame_after_popup()
    }

    /// Decides a request to open the settings dialog. A `Create` answer
    /// records the dialog as open.
    pub(crate) fn request_settings(&mut self) -> OpenSettings {
        if self.shutting_down {
            OpenSettings::Ignore
        } else if self.message_boxes > 0 {
            OpenSettings::Blocked
        } else if self.settings_open {
            OpenSettings::FocusExisting
        } else {
            self.settings_open = true;
            OpenSettings::Create
        }
    }

    /// Decides the menu's Exit.
    pub(crate) fn request_exit(&self) -> Exit {
        if self.message_boxes > 0 {
            Exit::Blocked
        } else {
            Exit::Quit
        }
    }

    /// Records that a modal message box is about to be shown.
    pub(crate) fn message_box_shown(&mut self) {
        self.message_boxes = self.message_boxes.saturating_add(1);
    }

    /// Records that a modal message box shown through
    /// [`message_box_shown`](Self::message_box_shown) closed, and says what
    /// to do with the frame.
    pub(crate) fn message_box_closed(&mut self) -> Frame {
        // The native layer's guard pairs each return with its show; a
        // return with none counted is a defect, logged, and leaves the count
        // at zero.
        self.message_boxes = self.message_boxes.checked_sub(1).unwrap_or_else(|| {
            tracing::error!(
                target: verbatim_model::DEFECT_TARGET,
                "a native box returned that was not counted as shown"
            );
            0
        });
        self.frame_after_popup()
    }

    /// Decides a request for the shell item list. An `Enumerate` answer
    /// records the enumeration as in flight.
    pub(crate) fn request_shell_list(&mut self) -> OpenShellList {
        match self.shell_list {
            _ if self.shutting_down => OpenShellList::Ignore,
            ShellList::Open => OpenShellList::FocusExisting,
            ShellList::Enumerating => OpenShellList::Ignore,
            ShellList::Closed => {
                self.shell_list = ShellList::Enumerating;
                OpenShellList::Enumerate
            }
        }
    }

    /// Records that an enumeration finished, `found` saying whether it
    /// produced a list. Returns whether to present it; presenting records
    /// the list as open.
    pub(crate) fn shell_items_arrived(&mut self, found: bool) -> bool {
        if self.shell_list != ShellList::Enumerating {
            return false;
        }
        if found && !self.shutting_down {
            self.shell_list = ShellList::Open;
            true
        } else {
            self.shell_list = ShellList::Closed;
            false
        }
    }

    /// Records that `dialog` closed, and says what to do with the frame.
    pub(crate) fn closed(&mut self, dialog: Dialog) -> Frame {
        match dialog {
            Dialog::Settings => self.settings_open = false,
            Dialog::ShellList => self.shell_list = ShellList::Closed,
        }
        self.frame_after_popup()
    }

    /// What to do with the frame once a popup, the menu or a dialog, is
    /// gone.
    pub(crate) fn frame_after_popup(&self) -> Frame {
        if self.menu_open
            || self.settings_open
            || self.shell_list == ShellList::Open
            || self.message_boxes > 0
        {
            Frame::Keep
        } else {
            Frame::Hide
        }
    }

    /// Records that shutdown began: every later request is ignored. A
    /// message box still up is closed by the shutdown and records its own
    /// close.
    pub(crate) fn shut_down(&mut self) {
        self.shutting_down = true;
        self.menu_open = false;
        self.settings_open = false;
        self.shell_list = ShellList::Closed;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    /// cannot be captured (Dickson, 2026-11-20). While a modal message box
    /// is up NVDA refuses its settings dialogs and Exit with "Action
    /// unavailable while a dialog requires a response"
    /// (`nvda/source/gui/blockAction.py` 55-59; `gui/__init__.py` 264 and
    /// 330, decorated with `Context.MODAL_DIALOG_OPEN`), and opens its menu
    /// (`showGui`, `gui/__init__.py` 202, undecorated).
    #[test]
    fn a_message_box_blocks_settings_and_exit_but_not_the_menu() {
        let mut lifecycle = Lifecycle::new();
        lifecycle.message_box_shown();
        assert!(lifecycle.request_menu(), "the menu opens over the box");
        assert_eq!(lifecycle.request_settings(), OpenSettings::Blocked);
        assert_eq!(lifecycle.request_exit(), Exit::Blocked);
        assert_eq!(
            lifecycle.menu_closed(),
            Frame::Keep,
            "the menu closing must not hide the box's owner"
        );
        assert_eq!(lifecycle.message_box_closed(), Frame::Hide);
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
        lifecycle.message_box_shown();
        lifecycle.message_box_shown();
        assert_eq!(lifecycle.request_settings(), OpenSettings::Blocked);
        assert_eq!(lifecycle.message_box_closed(), Frame::Keep);
        assert_eq!(lifecycle.request_exit(), Exit::Blocked);
        assert_eq!(lifecycle.message_box_closed(), Frame::Keep);
        assert_eq!(lifecycle.request_settings(), OpenSettings::FocusExisting);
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
