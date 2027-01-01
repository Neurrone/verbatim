//! The boundary between Rust and the C++ widget layer (`cpp/gui.cpp`),
//! through cxx.
//!
//! The boundary is coarse and message-shaped. Rust calls C++ to run the
//! event loop, wake it, pop the menu, open, raise, and focus a dialog, show
//! and hide the hidden frame, and shut down. C++ calls methods of the
//! opaque [`GuiCore`](crate::GuiCore) when the user acts on the menu, the
//! tray icon, the frame or a dialog: a setting change, a dialog button. Pages
//! are described by the shared structs below, which Rust fills and C++ only
//! reads.
//!
//! Every string crosses already resolved: Rust looks it up through the
//! typed message functions in `verbatim-i18n`, so C++ never sees a Fluent
//! message id. Text crosses as UTF-8 and C++ converts it explicitly.
//!
//! Reentrancy: menus and modal dialogs run nested event loops, inside
//! which C++ calls back into `GuiCore`. Every `GuiCore` method therefore
//! takes `&self`, and no borrow of its interior state is held across a
//! call into C++.
//!
//! The thread rule: wxWidgets and the C++ layer's state live on the GUI
//! thread, the thread [`MenuLoop::run`](crate::MenuLoop::run) runs the event loop on.
//! The C++ functions that drive them are declared `unsafe fn`, and Rust
//! calls them only through the methods of [`GuiThread`](crate::gui_thread::GuiThread), a token that is
//! neither `Send` nor `Sync`, made once by `MenuLoop::run` on the GUI thread and
//! kept by `GuiCore`. Only `wake_event_loop`, which any thread may call,
//! is called directly.
//!
//! A C++ exception that escapes ends Core as a Rust panic on a thread that
//! does not catch does: the GUI thread's terminate handler, which the C++
//! layer sets as its event loop starts, hands the exception's text to
//! [`gui_terminated`], whose panic the process's hook takes. Every function
//! declared here without `Result` is `noexcept` on the C++ side, so a
//! throw out of one reaches that handler, and `wxApp::OnExceptionInMainLoop`
//! calls it for a throw in an event handler, a modal dialog's loop or the
//! popup menu's (Claude, 2026-12-20). A Rust panic in a function C++ calls
//! never unwinds into C++: the hook runs the crash handshake and Core's
//! release on the GUI thread, which does not catch, and parks it.

use verbatim_log::{self as log, Category};

use crate::GuiCore;
use crate::description::FieldDescription;
use crate::gui_core::{next_category, route_settings_key};
use crate::lifecycle::BoxShown;

/// The GUI thread's terminate handler's way into Rust: `what` is the C++
/// exception's text. It panics, so the process's panic hook takes it as it
/// takes a panic on any thread that does not catch: in Core, the crash
/// handshake, Core's release and a park, so it never returns to C++, and
/// in a process with no hook the panic stops at cxx's boundary, which
/// aborts, as `std::terminate` would have.
#[expect(
    clippy::panic,
    reason = "the panic is the one path a failure on a thread that does not catch takes"
)]
fn gui_terminated(what: &str) {
    panic!("a C++ exception reached std::terminate on the GUI thread: {what}");
}

/// Applies the process's choice of error mode again
/// ([`verbatim_process::error_reporting`]).
fn hold_error_mode() {
    verbatim_process::error_reporting::hold();
}

/// See the bridge declaration.
fn dark_mode_refused() {
    log::warning!(Category::Gui, "Verbatim's windows cannot follow dark mode");
}

#[allow(
    clippy::multiple_unsafe_ops_per_block,
    reason = "cxx generates the shims' unsafe blocks; there is no hand-written unsafe code here"
)]
#[allow(
    clippy::unnecessary_box_returns,
    reason = "cxx hands an opaque Rust type, such as `BoxShown`, to C++ only boxed"
)]
#[cxx::bridge(namespace = "verbatim_gui")]
pub(crate) mod ffi {
    /// The strings the hidden frame, tray icon, and menu show.
    struct ShellText {
        /// The hidden frame's title: the single-instance rendezvous.
        title: String,
        /// The tray icon's tooltip.
        tooltip: String,
        /// The menu's rows, in order, each submenu's own after it.
        menu: Vec<MenuRow>,
    }

    /// A row of the menu.
    struct MenuRow {
        /// What it is.
        kind: MenuRowKind,
        /// The label of an item or a submenu, with its mnemonic, or empty.
        label: String,
    }

    /// What a row of the menu is.
    #[derive(Debug)]
    #[repr(u8)]
    enum MenuRowKind {
        /// An item.
        Item,
        /// A separator.
        Separator,
        /// A submenu, whose rows follow.
        Submenu,
        /// No row: where the rows of the submenu last begun end.
        SubmenuEnds,
    }

    /// Where the menu pops: NVDA's two ways.
    #[derive(Debug)]
    #[repr(u8)]
    enum PopAt {
        /// At the pointer, moved first to the desktop's centre.
        CentreOfDesktop,
        /// At the pointer where it is.
        Pointer,
    }

    /// Why an event's handler moves the focus.
    #[derive(Debug)]
    #[repr(u8)]
    enum FocusMove {
        /// Another category of the settings dialog is shown.
        Category,
        /// A control of a page that has the focus can no longer be used: its place is
        /// among all the pages' own.
        Disabled,
        /// As `Disabled`, but one of the synthesizer's own controls, whose places start again
        /// from 0.
        OwnDisabled,
    }

    /// Where the GUI thread's fault point throws a C++ exception
    /// (`crate::faults`).
    #[derive(Debug)]
    #[repr(u8)]
    enum GuiThrow {
        /// At once, in the C++ function Rust calls.
        Now,
        /// In an event handler the main loop runs.
        InHandler,
        /// In an event handler a modal dialog's loop runs.
        InModal,
        /// In the menu-open handler, which the popup menu's loop runs.
        InPopupMenu,
    }

    /// What a screen reader is told of a check box (`read_check_box`).
    #[derive(Debug, PartialEq, Eq)]
    struct BoxRead {
        /// wxWidgets draws it, not Windows.
        is_drawn_by_wxwidgets: bool,
        /// Its role is that of a check box.
        is_check_box: bool,
        /// Its state has it checked.
        is_checked: bool,
    }

    /// The words of a dialog of categories beside its pages.
    struct DialogFrame {
        /// The label above the category list, with its mnemonic.
        categories_label: String,
        /// The OK button's label.
        ok: String,
        /// The Cancel button's label.
        cancel: String,
        /// The Apply button's label.
        apply: String,
    }

    /// The settings dialog as its pages describe it.
    struct PagesDialog {
        /// Its words beside the pages.
        frame: DialogFrame,
        /// The pages, in the list's order.
        pages: Vec<DialogPage>,
        /// The page it opens at.
        first: usize,
        /// Whether the focus goes into that page, and not to the list.
        focus_page: bool,
    }

    /// A page of the settings dialog. A control goes by its place among all the
    /// pages' controls, one page's after another's.
    struct DialogPage {
        /// Its name in the category list.
        name: String,
        /// The dialog's title while it is shown.
        title: String,
        /// The paragraph that introduces it, or empty.
        about: String,
        /// Whether it has the control of the audio devices, which are asked for as it
        /// is built.
        lists_devices: bool,
        /// What it holds, in the order Tab reaches it.
        parts: Vec<DialogPart>,
    }

    /// What a part of a page is.
    #[derive(Debug)]
    #[repr(u8)]
    enum PartKind {
        /// Controls one after another.
        Controls,
        /// Controls in a box with a title.
        Group,
        /// Check boxes that are the items of one list, with a label above it.
        CheckList,
        /// The place of the synthesizer's own settings, whose controls
        /// `own_controls` gives.
        OfSynthesizer,
    }

    /// A part of a page.
    struct DialogPart {
        /// What it is.
        kind: PartKind,
        /// A group's title or a list's label with its mnemonic, or empty.
        title: String,
        /// What choosing in a list does, or empty.
        explains: String,
        /// Its controls.
        controls: Vec<DialogControl>,
    }

    /// A control of a page.
    struct DialogControl {
        /// Its kind.
        kind: ControlKind,
        /// Its label, with its mnemonic.
        label: String,
        /// Its accessible name, for one that has no separate label.
        name: String,
        /// What changing it does, or empty.
        explains: String,
        /// A combo box's options, or what a field that names one of them can name.
        options: Vec<String>,
        /// The label of the button beside such a field, with its mnemonic, or empty.
        button: String,
        /// A number's least value.
        least: i32,
        /// A number's greatest value.
        most: i32,
        /// A slider's arrow-key step.
        step: i32,
        /// A slider's Page Up and Page Down step.
        large_step: i32,
    }

    /// What the page of the audio devices shows of them.
    struct DevicesShown {
        /// Their names; none where Windows could not list them.
        names: Vec<String>,
        /// What the page's paragraph then says beside its own words, or empty.
        not_listed: String,
    }

    /// What a control of the settings dialog is to show.
    struct ControlView {
        /// Whether it has a value to show; it keeps the one it shows if not.
        has_position: bool,
        /// Its value: 1 or 0, an option's place or a slider's value.
        position: i32,
        /// Whether the user can change it, which they never can one that is not shown.
        available: bool,
        /// Whether it is on its page, with what explains it.
        shown: bool,
    }

    /// A button of the settings dialog that ends or keeps what was changed.
    #[derive(Debug)]
    enum DialogButton {
        /// OK.
        Ok,
        /// Cancel, which Escape and the close button stand for too.
        Cancel,
        /// Apply.
        Apply,
    }

    /// A box that tells of a failure, with OK alone.
    struct FailureBox {
        /// Its title.
        title: String,
        /// Its text.
        text: String,
        /// Whether it is a warning, and not an error.
        warning: bool,
    }

    /// Select Synthesizer.
    struct SelectDialog {
        /// Its title.
        title: String,
        /// The label of its list, with its mnemonic.
        label: String,
        /// The synthesizers in the list.
        options: Vec<String>,
        /// What it shows under the list while one is being switched to.
        switching: String,
        /// The OK button's label.
        ok: String,
        /// The Cancel button's label.
        cancel: String,
    }

    /// What Select Synthesizer is to show.
    struct SelectView {
        /// Whether `position` counts; otherwise the list keeps its own.
        has_position: bool,
        /// The place of the synthesizer chosen.
        position: i32,
        /// Whether one is being switched to.
        switching: bool,
    }

    /// The kind of a control of a page.
    #[derive(Debug)]
    enum ControlKind {
        /// A slider with a label above it.
        Slider,
        /// A combo box with a label above it.
        Choice,
        /// A combo box with a label above it, of the audio devices.
        AudioDevices,
        /// A check box.
        Toggle,
        /// A read-only field that names what is chosen, and a button beside it.
        Named,
        /// A field a number is typed in.
        Typed,
    }

    /// A key the settings dialog routes.
    #[derive(Debug)]
    enum SettingsKey {
        /// Enter on the main keyboard or the numeric keypad.
        Enter,
        /// Tab.
        Tab,
        /// The S key.
        S,
        /// Any other key.
        Other,
    }

    /// The settings dialog's control that has focus.
    #[derive(Debug)]
    enum SettingsFocus {
        /// The OK button.
        Ok,
        /// The Cancel button.
        Cancel,
        /// The Apply button.
        Apply,
        /// The synthesizer group's Change button.
        ChangeSynthesizer,
        /// The read-only field naming the synthesizer.
        SynthesizerName,
        /// Any other button.
        OtherButton,
        /// Any other control.
        Other,
    }

    /// What the settings dialog does with a key.
    #[derive(Debug)]
    enum SettingsKeyAction {
        /// Leave the key to the focused control.
        PassThrough,
        /// Show the next category.
        NextCategory,
        /// Show the previous category.
        PreviousCategory,
        /// Activate OK.
        Ok,
        /// Activate Cancel.
        Cancel,
        /// Activate Apply.
        Apply,
        /// Activate the Change button.
        ChangeSynthesizer,
        /// Activate the focused button.
        ActivateFocused,
    }

    extern "Rust" {
        /// The GUI's Rust half, which C++ calls when the user acts.
        type GuiCore;

        /// The frame, tray icon, and menu exist; `tray_icon` says whether
        /// the shell took the icon, and `refusal` is the thread's last
        /// error straight after it refused it, meaningless when it took it.
        fn ready(self: &GuiCore, tray_icon: bool, refusal: u32);
        /// Acts on every message waiting in the GUI's channels.
        fn drain(self: &GuiCore);
        /// The GUI thread's terminate handler: `what` is the exception's
        /// text. Never returns in Core.
        fn gui_terminated(what: &str);
        /// Applies the process's choice of error mode again, after
        /// wxWidgets' start has replaced it.
        fn hold_error_mode();
        /// wxWidgets cannot follow Windows' dark mode: the windows are light.
        fn dark_mode_refused();
        /// The tray icon was clicked with either button.
        fn tray_clicked(self: &GuiCore);
        /// The item at `place` among the menu's rows was chosen.
        fn menu_chosen(self: &GuiCore, place: usize);
        /// The settings dialog closed and was destroyed.
        fn settings_closed(self: &GuiCore);
        /// What each control of the settings dialog is to show; none once its
        /// state has ended.
        fn dialog_views(self: &GuiCore) -> Vec<ControlView>;
        /// The user moved the widget of the settings dialog's `control` to
        /// `position`.
        fn dialog_edited(self: &GuiCore, control: usize, position: i32);
        /// The page of the audio devices is being built: asks Windows for them.
        fn list_audio_devices(self: &GuiCore) -> DevicesShown;
        /// The user asks for the page the settings dialog's `control` opens.
        fn dialog_entered(self: &GuiCore, control: usize);
        /// The controls of the running synthesizer's own settings.
        fn own_controls(self: &GuiCore) -> Vec<DialogControl>;
        /// What each of them is to show; none once the dialog's state has ended.
        fn own_views(self: &GuiCore) -> Vec<ControlView>;
        /// The user moved the widget of the one at `place` to `position`.
        fn own_edited(self: &GuiCore, place: usize, position: i32);
        /// One of the settings dialog's buttons was activated: whether what was
        /// changed was sent to be kept, which it is not while a keep is under way.
        fn dialog_button(self: &GuiCore, button: DialogButton) -> bool;
        /// What Select Synthesizer is to show.
        fn select_view(self: &GuiCore) -> SelectView;
        /// The user moved Select Synthesizer's list to `position`.
        fn select_edited(self: &GuiCore, position: i32);
        /// OK or Cancel of Select Synthesizer was activated.
        fn select_button(self: &GuiCore, button: DialogButton);
        /// A modal box shown and not yet returned, which the C++ layer's
        /// `NativeModal` guard holds while its box is up.
        type BoxShown;

        /// A native modal box titled `title` (a message box, a task dialog
        /// or the system's file dialog), shown inside the C++ layer's
        /// `NativeModal` guard, is about to show: while what this returns
        /// lives, the settings dialog and Exit are refused, as NVDA
        /// refuses them.
        fn native_modal_shown(self: &GuiCore, title: &str) -> Box<BoxShown>;
        /// That box, `shown`, returned after `returned_after_us`
        /// microseconds.
        fn native_modal_returned(
            self: &GuiCore,
            shown: Box<BoxShown>,
            title: &str,
            returned_after_us: u64,
        );

        /// Runs `act`, which may move the focus for the reason `why`, to or from the
        /// category or the control at `place` among those the reason names, as a
        /// recorded call: a handler's own.
        fn move_focus(self: &GuiCore, why: FocusMove, place: usize, act: &FocusAct);

        /// The accessible description of a native text field.
        type FieldDescription;
        /// Gives the native text field `window` the description `text`, which it has
        /// while what this returns lives.
        fn describe_field(self: &GuiCore, window: usize, text: &str) -> Box<FieldDescription>;

        /// What a key does in the settings dialog.
        fn route_settings_key(
            key: SettingsKey,
            control: bool,
            shift: bool,
            focus: SettingsFocus,
        ) -> SettingsKeyAction;
        /// The category after `current` among `count`, wrapping, or the one
        /// before it when `forward` is false.
        fn next_category(current: usize, count: usize, forward: bool) -> usize;
    }

    // SAFETY: these declarations match `cpp/gui.h`. Every function here
    // except `wake_event_loop` reads the C++ side's unsynchronized shell
    // state and drives wxWidgets, so it may be called only on the GUI
    // thread; each is an `unsafe fn` for that reason, and Rust calls them
    // only through the safe methods of `GuiThread`, which exists only on
    // that thread.
    unsafe extern "C++" {
        include!("verbatim-gui/cpp/gui.h");

        /// What an event's handler does that may move the focus.
        type FocusAct;
        /// Does it.
        unsafe fn run(self: &FocusAct);

        /// Runs wxWidgets' event loop on this thread until it ends,
        /// calling back into `core` meanwhile. Returns the loop's exit
        /// code, or -1 when wxWidgets could not start.
        unsafe fn run_event_loop(core: &GuiCore, text: &ShellText) -> i32;
        /// Asks the event loop to call `GuiCore::drain`. Callable from any
        /// thread; does nothing when the loop is not running.
        fn wake_event_loop();

        /// The hidden frame's native window handle.
        unsafe fn frame_handle() -> usize;
        /// Shows and raises the hidden frame.
        unsafe fn show_frame();
        /// Hides the hidden frame.
        unsafe fn hide_frame();
        /// Pops the Verbatim menu at the pointer, which `CentreOfDesktop`
        /// first moves to the desktop's centre, running a nested loop until
        /// it closes. True when it was shown.
        unsafe fn pop_menu(at: PopAt) -> bool;

        /// Builds and shows the settings dialog, which calls the GUI's
        /// `dialog_views`, `dialog_edited` and `dialog_button`.
        unsafe fn open_pages_dialog(dialog: &PagesDialog);
        /// Builds and shows Select Synthesizer, which calls the GUI's
        /// `select_view`, `select_edited` and `select_button`, over the settings
        /// dialog, which cannot be used until it has closed.
        unsafe fn open_select_dialog(dialog: &SelectDialog);
        /// Has the widgets of the settings dialog show what `dialog_views` says,
        /// and those of Select Synthesizer what `select_view` does, touching only
        /// those that differ. Nothing happens for one that is not open.
        unsafe fn refresh_dialog();
        /// Has the settings dialog make the controls of the synthesizer's own
        /// settings anew from `own_controls`, with the focus on the first where it
        /// was on one of them. Nothing happens where their page is not built.
        unsafe fn rebuild_own_controls();
        /// Focuses the settings dialog's list of categories, if the focus is still
        /// where it was as Apply was pressed. Nothing happens when it is not open.
        unsafe fn focus_categories();
        /// Closes the settings dialog, which is told to `settings_closed`. Nothing
        /// happens when it is not open.
        unsafe fn close_settings();
        /// Closes Select Synthesizer, and the focus goes back to where it was in the
        /// settings dialog. Nothing happens when it is not open.
        unsafe fn close_select();
        /// Shows a box over the front dialog, or over the hidden frame where none is
        /// open, returning once it is closed.
        unsafe fn show_failure(failure: &FailureBox);
        /// Asks a question in a warning box with Yes, the default, and No,
        /// over the settings dialog, returning once it is answered: true for
        /// Yes. A shutdown answers No.
        unsafe fn ask_question(title: &str, text: &str) -> bool;
        /// The native window handle of the front dialog, which is Select Synthesizer
        /// if it is open and else the settings dialog, or 0 when none is.
        unsafe fn front_dialog_handle() -> usize;
        /// Raises the front dialog above other windows.
        unsafe fn raise_front_dialog();
        /// Gives the front dialog the keyboard focus.
        unsafe fn focus_front_dialog();

        /// Raises every native modal box up, each shown inside the
        /// `NativeModal` guard, oldest first, and returns the newest's
        /// native window handle, 0 when none is.
        unsafe fn raise_message_boxes() -> usize;

        /// Removes the tray icon, destroys the dialogs and the frame, and
        /// ends the event loop.
        unsafe fn shut_down();

        /// Throws a C++ exception at `at`, now or from a handler it sets
        /// up: the GUI thread's fault point's (`crate::faults`).
        unsafe fn throw_in_gui(at: GuiThrow);

        /// Reads a check box of the hidden frame's as a screen reader does: drawn by
        /// wxWidgets, as in dark mode, then checked, then drawn by Windows again. For a
        /// unit test.
        unsafe fn read_check_box() -> Vec<BoxRead>;
    }
}
