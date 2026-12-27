//! The boundary between Rust and the C++ widget layer (`cpp/gui.cpp`),
//! through cxx.
//!
//! The boundary is coarse and message-shaped. Rust calls C++ to run the
//! event loop, wake it, pop the menu, open, raise, and focus a dialog, show
//! and hide the hidden frame, and shut down. C++ calls methods of the
//! opaque [`GuiCore`](crate::GuiCore) when the user acts on the menu, the
//! tray icon or the frame, and of the opaque [`Pages`](crate::pages::Pages),
//! which only the old app's GUI holds, when the user acts in the settings or
//! list dialog: a setting change, a dialog button. Pages are described by
//! the shared structs below, which Rust fills and C++ only reads.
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
//! thread, the thread [`run_gui`](crate::run_gui) runs the event loop on.
//! The C++ functions that drive them are declared `unsafe fn`, and Rust
//! calls them only through the methods of [`GuiThread`], a token that is
//! neither `Send` nor `Sync`, made once by `run_gui` on the GUI thread and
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

use std::marker::PhantomData;

use crate::GuiCore;
use crate::gui_core::{next_category, route_settings_key};
use crate::lifecycle::BoxShown;
use crate::pages::Pages;

/// Proof that the code holding it runs on the GUI thread, and so may call
/// into the C++ layer: each method calls the C++ function of the same name.
///
/// It is neither `Send` nor `Sync`, so it never leaves the thread it was
/// made on. [`run_gui`](crate::run_gui) makes it once, on the thread that
/// then runs the event loop, and `GuiCore`, which only that thread uses,
/// keeps a copy for its methods.
#[derive(Clone, Copy)]
pub(crate) struct GuiThread {
    /// A raw pointer is neither `Send` nor `Sync`, and so neither is the
    /// token.
    _not_send: PhantomData<*const ()>,
}

#[expect(
    clippy::unused_self,
    reason = "the token carries no data; taking it is what shows the call is on the GUI thread"
)]
impl GuiThread {
    /// The token for the calling thread.
    ///
    /// # Safety
    ///
    /// The calling thread must be the GUI thread: the one thread that runs
    /// wxWidgets' event loop in this process, about to run it or running
    /// it.
    pub(crate) unsafe fn new() -> Self {
        Self {
            _not_send: PhantomData,
        }
    }

    /// Runs wxWidgets' event loop on this thread until it ends, calling
    /// back into `core` meanwhile. Returns the loop's exit code, or -1 when
    /// wxWidgets could not start.
    pub(crate) fn run_event_loop(self, core: &GuiCore, text: &ffi::ShellText) -> i32 {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::run_event_loop(core, text) }
    }

    /// The hidden frame's native window handle.
    pub(crate) fn frame_handle(self) -> usize {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::frame_handle() }
    }

    /// Shows and raises the hidden frame.
    pub(crate) fn show_frame(self) {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::show_frame() }
    }

    /// Hides the hidden frame.
    pub(crate) fn hide_frame(self) {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::hide_frame() }
    }

    /// Pops the Verbatim menu at the pointer, first moving the pointer to
    /// the desktop's centre when `at` says so, running a nested loop until
    /// it closes. True when it was shown.
    pub(crate) fn pop_menu(self, at: ffi::PopAt) -> bool {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::pop_menu(at) }
    }

    /// Builds and shows the settings dialog, over the state `GuiCore` holds.
    pub(crate) fn open_pages_dialog(self, dialog: &ffi::PagesDialog) {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::open_pages_dialog(dialog) }
    }

    /// Has the settings dialog's widgets show what its state says.
    pub(crate) fn refresh_dialog(self) {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::refresh_dialog() }
    }

    /// Closes a dialog, if it is open.
    pub(crate) fn close_dialog(self, dialog: ffi::DialogKind) {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::close_dialog(dialog) }
    }

    /// Shows an OK-only error box over a window, returning once it is closed.
    pub(crate) fn show_failure(self, title: &str, text: &str, over: ffi::BoxOver) {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::show_failure(title, text, over) }
    }

    /// Builds and shows the old app's settings dialog, whose pages call
    /// [`GuiCore::pages`].
    pub(crate) fn open_settings_dialog(self, dialog: &ffi::SettingsDialog) {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::open_settings_dialog(dialog) }
    }

    /// Builds and shows a list dialog, whose buttons call
    /// [`GuiCore::pages`].
    pub(crate) fn open_list_dialog(self, dialog: &ffi::ListDialog) {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::open_list_dialog(dialog) }
    }

    /// A dialog's native window handle, or 0 when it is not open.
    pub(crate) fn dialog_handle(self, dialog: ffi::DialogKind) -> usize {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::dialog_handle(dialog) }
    }

    /// Raises a dialog above other windows.
    pub(crate) fn raise_dialog(self, dialog: ffi::DialogKind) {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::raise_dialog(dialog) }
    }

    /// Gives a dialog the keyboard focus.
    pub(crate) fn focus_dialog(self, dialog: ffi::DialogKind) {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::focus_dialog(dialog) }
    }

    /// A synthesizer switch the Select Synthesizer dialog started has
    /// finished.
    pub(crate) fn synthesizer_switched(self, outcome: &ffi::SynthesizerSwitch) {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::synthesizer_switched(outcome) }
    }

    /// Sets control `control` of the Speech page built as `generation` to
    /// `value`: a slider's value, a choice's selection, or a check box's
    /// state as 1 or 0. Nothing happens when that page is gone.
    pub(crate) fn set_speech_control(self, generation: u32, control: usize, value: i32) {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::set_speech_control(generation, control, value) }
    }

    /// Shows an OK-only warning box, returning once it is closed.
    pub(crate) fn show_message(self, title: &str, text: &str) {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::show_message(title, text) }
    }

    /// Raises every native modal box up, each shown inside the C++ layer's
    /// `NativeModal` guard, oldest first, and returns the newest's native
    /// window handle, 0 when none is up.
    pub(crate) fn raise_message_boxes(self) -> usize {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::raise_message_boxes() }
    }

    /// Removes the tray icon, destroys the dialogs and the frame, and ends
    /// the event loop.
    pub(crate) fn shut_down(self) {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::shut_down() }
    }

    /// Throws a C++ exception at `at` (`crate::faults`), which only
    /// the unit tests build.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "called only by the fault point")
    )]
    pub(crate) fn throw_in_gui(self, at: ffi::GuiThrow) {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::throw_in_gui(at) }
    }
}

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
        /// The menu's items, in order.
        items: Vec<MenuItem>,
    }

    /// An item of the menu, and its label with its mnemonic.
    struct MenuItem {
        /// What it does.
        choice: MenuChoice,
        /// Its label.
        label: String,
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

    /// An item of the Verbatim menu.
    #[derive(Debug)]
    enum MenuChoice {
        /// Settings: open the settings dialog.
        Settings,
        /// Exit: ask the app to shut down.
        Exit,
    }

    /// One of the GUI's modeless dialogs.
    #[derive(Debug)]
    #[repr(u8)]
    enum DialogKind {
        /// The settings dialog.
        Settings,
        /// The system tray or taskbar item list.
        ShellList,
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
        /// Its controls, in the order Tab reaches them.
        controls: Vec<DialogControl>,
    }

    /// A control of a page.
    struct DialogControl {
        /// Its kind.
        kind: ControlKind,
        /// Its label, with its mnemonic.
        label: String,
        /// Its accessible name, for a check box, which has no separate label.
        name: String,
        /// What changing it does, or empty.
        explains: String,
        /// A combo box's options.
        options: Vec<String>,
        /// A slider's least value.
        least: i32,
        /// A slider's greatest value.
        most: i32,
    }

    /// What a control of the settings dialog is to show.
    struct ControlView {
        /// Whether it has a value to show; it keeps the one it shows if not.
        has_position: bool,
        /// Its value: 1 or 0, an option's place or a slider's value.
        position: i32,
        /// Whether the user can change it.
        available: bool,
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

    /// The window a box is shown over.
    #[derive(Debug)]
    #[repr(u8)]
    enum BoxOver {
        /// The hidden frame.
        Frame,
        /// The settings dialog.
        Settings,
    }

    /// The old app's settings dialog: its categories and buttons.
    struct SettingsDialog {
        /// The categories, in list order; the first is shown on opening.
        categories: Vec<Category>,
        /// Its words beside the pages.
        frame: DialogFrame,
    }

    /// One settings category.
    struct Category {
        /// The name shown in the category list.
        name: String,
        /// The dialog's title while this category is shown.
        title: String,
        /// Which page the category shows.
        kind: CategoryKind,
    }

    /// The pages a settings category can show.
    #[derive(Debug)]
    enum CategoryKind {
        /// The Speech page: the synthesizer and its settings.
        Speech,
        /// The Theme page: the theme in use and its indications.
        Theme,
        /// The Terminal page: new output and its limits, and passwords.
        Terminal,
    }

    /// The Terminal page: its labels and the settings as they are now.
    struct TerminalPage {
        /// The "Report new output" check box's label, with its mnemonic.
        report_output_label: String,
        /// Its accessible name, the label without its mnemonic.
        report_output_name: String,
        /// Whether it is checked.
        report_output: bool,
        /// The "Lines spoken in full" slider's label.
        full_lines_label: String,
        /// Its value.
        full_lines: i32,
        /// The "Last lines to speak" slider's label.
        last_lines_label: String,
        /// Its value.
        last_lines: i32,
        /// Both sliders' minimum.
        min_lines: i32,
        /// Both sliders' maximum.
        max_lines: i32,
        /// The check box for speaking passwords typed in terminals.
        speak_passwords_label: String,
        /// Its accessible name.
        speak_passwords_name: String,
        /// Whether it is checked.
        speak_passwords: bool,
    }

    /// The Theme page: its labels, the themes, the selected theme's
    /// description, and the settings that go with it. Rebuilt after every
    /// change; C++ updates only the widgets whose contents differ.
    struct ThemePage {
        /// The theme list's label, with its mnemonic.
        theme_label: String,
        /// The installed themes' names, the built-in default first.
        themes: Vec<String>,
        /// The selected theme's index.
        selected: i32,
        /// The description field's label.
        description_label: String,
        /// The selected theme's description, author, and problems.
        description: String,
        /// The sound volume slider's label.
        volume_label: String,
        /// The sound volume, 0 to 100.
        volume: i32,
        /// The "play sounds during say all" check box's label.
        say_all_label: String,
        /// Its accessible name, the label without its mnemonic.
        say_all_name: String,
        /// Whether it is checked.
        say_all: bool,
        /// The "also speak indications that play a sound" check box's label.
        speak_sounded_label: String,
        /// Its accessible name.
        speak_sounded_name: String,
        /// Whether it is checked.
        speak_sounded: bool,
        /// The find field's label.
        find_label: String,
        /// The indications tree's label.
        indications_label: String,
        /// The labels of the selected indication's controls: report as,
        /// sound, words, voice.
        report_label: String,
        /// The sound choice's label.
        sound_label: String,
        /// The words field's label.
        words_label: String,
        /// The voice choice's label.
        voice_label: String,
        /// The Preview button.
        preview: String,
        /// The Reset button.
        reset: String,
        /// The New Theme button.
        new_theme: String,
        /// The Rename button.
        rename: String,
        /// The Import button.
        import_label: String,
        /// The Export button.
        export_label: String,
        /// The Remove button.
        remove: String,
        /// Whether the selected theme can be renamed and exported: not the
        /// built-in one.
        can_rename: bool,
        /// Whether the selected theme can be removed: not the built-in
        /// one, and not the one the configuration uses.
        can_remove: bool,
        /// The prompts and file dialogs the page's buttons open.
        prompts: ThemePrompts,
    }

    /// The titles, prompts, and filters of the dialogs the Theme page
    /// opens, resolved for the selected theme.
    struct ThemePrompts {
        /// The New Theme prompt's title.
        new_title: String,
        /// The New Theme prompt.
        new_prompt: String,
        /// The name it suggests.
        new_name: String,
        /// The Rename prompt's title.
        rename_title: String,
        /// The Rename prompt.
        rename_prompt: String,
        /// The selected theme's name, which the Rename prompt starts with.
        name: String,
        /// The Import file dialog's title.
        import_title: String,
        /// The Export file dialog's title.
        export_title: String,
        /// The file name the Export file dialog suggests.
        export_file: String,
        /// The wildcard for theme packages.
        package_filter: String,
        /// The Browse sound file dialog's title.
        sound_title: String,
        /// The wildcard for sound files.
        sound_filter: String,
        /// The Remove confirmation's title.
        remove_title: String,
        /// The Remove confirmation's question.
        remove_question: String,
        /// The title of a message reporting a failed operation.
        error_title: String,
    }

    /// One category of the indications tree.
    struct ThemeTreeCategory {
        /// The category's name.
        label: String,
        /// Its indications that match the find field, in catalogue order.
        items: Vec<ThemeTreeItem>,
    }

    /// One indication in the tree.
    struct ThemeTreeItem {
        /// Its name and setting: "link: speech and sound", and ", changed"
        /// when it differs from the default theme.
        label: String,
        /// Its index in the catalogue, which identifies it to Rust.
        indication: usize,
    }

    /// The selected indication's controls.
    struct IndicationControls {
        /// The "report as" options: off, speech, sound, speech and sound.
        report_options: Vec<String>,
        /// The selected option, or -1 with no indication selected.
        report: i32,
        /// Whether the choice is enabled.
        report_enabled: bool,
        /// The sound options: none, a tone, each sound file, Browse.
        sound_options: Vec<String>,
        /// The selected sound, or -1.
        sound: i32,
        /// The index of "Browse...", which asks for a file instead of
        /// choosing one.
        sound_browse: i32,
        /// Whether the sound choice is enabled.
        sound_enabled: bool,
        /// The replacement words, empty for the default.
        words: String,
        /// Whether the words field is enabled.
        words_enabled: bool,
        /// The voice options: default, then each voice style.
        voice_options: Vec<String>,
        /// The selected voice, or -1.
        voice: i32,
        /// Whether the voice choice is enabled.
        voice_enabled: bool,
        /// Whether Preview is enabled.
        preview_enabled: bool,
        /// Whether Reset is enabled.
        reset_enabled: bool,
    }

    /// What became of a change to an indication.
    struct ThemeEdit {
        /// The selected theme is built in, so the change waits for a name
        /// for a new theme to make it in: C++ asks for one and answers with
        /// `theme_named`.
        needs_name: bool,
        /// The name prompt's title.
        prompt_title: String,
        /// The name prompt.
        prompt: String,
        /// The name it suggests.
        suggested_name: String,
        /// Why the change failed, or empty.
        error: String,
    }

    /// The Speech page: the synthesizer group and the controls generated
    /// from the settings host's descriptors.
    struct SpeechPage {
        /// Identifies this set of controls in the changes C++ reports, so a
        /// change from a replaced set is ignored.
        generation: u32,
        /// The synthesizer group's label.
        synthesizer_group: String,
        /// The current synthesizer's name, shown in a read-only field.
        synthesizer_name: String,
        /// The read-only field's accessible name: it has no label of its
        /// own, the group names it.
        synthesizer_field_name: String,
        /// The Change button's label, with its mnemonic.
        change: String,
        /// The generated controls, in order.
        controls: Vec<SettingControl>,
    }

    /// The kind of a generated setting control.
    #[derive(Debug)]
    enum ControlKind {
        /// A slider with a label above it.
        Slider,
        /// A combo box with a label above it.
        Choice,
        /// A check box.
        Toggle,
    }

    /// One generated setting control. Which fields apply depends on
    /// `kind`; the others are zero or empty.
    struct SettingControl {
        /// The kind of control.
        kind: ControlKind,
        /// The label, with its mnemonic.
        label: String,
        /// The accessible name, for a check box, which has no separate
        /// label to be named by.
        name: String,
        /// A slider's minimum.
        min: i32,
        /// A slider's maximum.
        max: i32,
        /// A slider's value.
        value: i32,
        /// A slider's arrow-key step.
        line_size: i32,
        /// A slider's Page Up and Page Down step.
        page_size: i32,
        /// A combo box's options, as shown.
        options: Vec<String>,
        /// A combo box's selected option, or -1 for none.
        selection: i32,
        /// A check box's state.
        checked: bool,
    }

    /// The Select Synthesizer dialog.
    struct SynthesizerPicker {
        /// The dialog's title.
        title: String,
        /// The label above the synthesizer list, with its mnemonic.
        label: String,
        /// The OK button's label.
        ok: String,
        /// The Cancel button's label.
        cancel: String,
        /// The synthesizers' names, in order.
        names: Vec<String>,
        /// The index of the active synthesizer.
        active: usize,
        /// What the dialog says while the chosen synthesizer starts.
        switching: String,
    }

    /// What choosing a synthesizer in the Select Synthesizer dialog did.
    enum SynthesizerChoice {
        /// Nothing: the synthesizer chosen is the active one. The dialog
        /// closes.
        Unchanged,
        /// The switch has started; the dialog says so and stays open until
        /// [`synthesizer_switched`] says how it ended.
        Switching,
        /// Nothing: a switch is already under way.
        Busy,
    }

    /// How a synthesizer switch ended.
    struct SynthesizerSwitch {
        /// The new synthesizer is active: the Speech page is rebuilt for it
        /// and the Select Synthesizer dialog, if still open, closes.
        switched: bool,
        /// When it failed, NVDA's message saying so, and the title of the
        /// message box that shows it; the previous synthesizer is still
        /// active and the dialog stays open, as NVDA's does.
        error: String,
        error_title: String,
    }

    /// How OK or Apply ended.
    struct SettingsCommit {
        /// Empty when everything was saved, and OK closes the dialog. When
        /// a theme could not be saved, the message saying so, and the title
        /// of the message box that shows it; the dialog stays open with the
        /// changes that were not saved, as it does for a synthesizer that
        /// could not start.
        error: String,
        error_title: String,
    }

    /// A list dialog: a label over a single-selection list, a row of
    /// buttons, and Cancel.
    struct ListDialog {
        /// The dialog's title.
        title: String,
        /// The label above the list, with its mnemonic.
        label: String,
        /// The list's accessible name: the label without its mnemonic.
        list_name: String,
        /// The list's items, in order.
        items: Vec<String>,
        /// The buttons' labels, in row order; Cancel follows them.
        buttons: Vec<String>,
        /// The Cancel button's label.
        cancel: String,
        /// The button Enter or a double click on an item activates.
        default_button: usize,
        /// The item selected on opening, or -1 for none.
        selection: i32,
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
        /// The space bar.
        Space,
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
        /// The Theme page's sound choice.
        SoundChoice,
        /// Any other button, such as the Theme page's.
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
        /// Play the sound the Theme page's sound choice shows.
        PlaySound,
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
        /// The tray icon was clicked with either button.
        fn tray_clicked(self: &GuiCore);
        /// A menu item was chosen.
        fn menu_chosen(self: &GuiCore, choice: MenuChoice);
        /// A dialog closed and was destroyed.
        fn dialog_closed(self: &GuiCore, dialog: DialogKind);
        /// The old app's pages, which only its settings and list dialogs
        /// call; the GUI that runs for Core, which opens neither, aborts.
        fn pages(self: &GuiCore) -> &Pages;
        /// What each control of the settings dialog is to show; none once its
        /// state has ended.
        fn dialog_views(self: &GuiCore) -> Vec<ControlView>;
        /// The user moved the widget of the settings dialog's `control` to
        /// `position`.
        fn dialog_edited(self: &GuiCore, control: usize, position: i32);
        /// One of the settings dialog's buttons was activated.
        fn dialog_button(self: &GuiCore, button: DialogButton);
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

        /// The settings pages' and list dialog's state, which only the old
        /// app's GUI holds, and which their dialogs call.
        type Pages;

        /// The Speech page, built afresh from the settings host.
        fn speech_page(self: &Pages) -> SpeechPage;
        /// A slider moved.
        fn slider_changed(self: &Pages, generation: u32, control: usize, value: i32);
        /// A combo box selection changed.
        fn choice_changed(self: &Pages, generation: u32, control: usize, option: usize);
        /// A check box was toggled.
        fn toggle_changed(self: &Pages, generation: u32, control: usize, checked: bool);
        /// OK or Apply: keep the live changes, and say whether a theme
        /// could not be saved.
        fn commit_settings(self: &Pages) -> SettingsCommit;
        /// Cancel: undo the live changes.
        fn revert_settings(self: &Pages);
        /// The Select Synthesizer dialog's contents.
        fn synthesizer_picker(self: &Pages) -> SynthesizerPicker;
        /// The user chose a synthesizer: switches to it without waiting
        /// for it to start.
        fn choose_synthesizer(self: &Pages, index: usize) -> SynthesizerChoice;

        /// The Theme page, built afresh from the theme panel's state.
        fn theme_page(self: &Pages) -> ThemePage;
        /// The indications tree, filtered by the find field.
        fn theme_tree(self: &Pages) -> Vec<ThemeTreeCategory>;
        /// The selected indication's controls.
        fn indication_controls(self: &Pages) -> IndicationControls;
        /// A theme was chosen in the list: it applies at once.
        fn theme_chosen(self: &Pages, index: usize);
        /// The find field changed.
        fn theme_filter_changed(self: &Pages, text: &str);
        /// An indication was selected in the tree, by its catalogue index,
        /// or a category or nothing (-1).
        fn indication_selected(self: &Pages, indication: i64);
        /// "Report as" changed.
        fn report_changed(self: &Pages, option: usize) -> ThemeEdit;
        /// The sound choice changed to an option other than Browse.
        fn sound_changed(self: &Pages, option: usize) -> ThemeEdit;
        /// A sound file was chosen through Browse.
        fn sound_browsed(self: &Pages, path: &str) -> ThemeEdit;
        /// The words field changed.
        fn words_changed(self: &Pages, text: &str) -> ThemeEdit;
        /// The voice choice changed.
        fn voice_changed(self: &Pages, option: usize) -> ThemeEdit;
        /// Reset: the indication goes back to the default theme's setting.
        fn reset_indication(self: &Pages) -> ThemeEdit;
        /// The answer to a `ThemeEdit`'s name prompt: the change waiting
        /// for it is made in a new theme of that name, or dropped when the
        /// prompt was cancelled.
        fn theme_named(self: &Pages, name: &str, accepted: bool) -> ThemeEdit;
        /// Preview: a sample of the indication, through the theme.
        fn preview_indication(self: &Pages);
        /// Space on the sound choice: plays the sound it shows.
        fn play_indication_sound(self: &Pages);
        /// The sound volume slider moved.
        fn volume_changed(self: &Pages, volume: i32);
        /// The "play sounds during say all" check box was toggled.
        fn say_all_changed(self: &Pages, checked: bool);
        /// The "also speak indications that play a sound" check box was
        /// toggled.
        fn speak_sounded_changed(self: &Pages, checked: bool);
        /// New theme based on the selected one, named `name`. Returns why
        /// it failed, or an empty string.
        fn new_theme(self: &Pages, name: &str) -> String;
        /// Renames the selected theme. Returns why it failed, or empty.
        fn rename_theme(self: &Pages, name: &str) -> String;
        /// Installs the theme package at `path`. Returns why it failed, or
        /// empty.
        fn import_theme(self: &Pages, path: &str) -> String;
        /// Writes the selected theme as a package at `path`. Returns why it
        /// failed, or empty.
        fn export_theme(self: &Pages, path: &str) -> String;
        /// Removes the selected theme. Returns why it failed, or empty.
        fn remove_theme(self: &Pages) -> String;

        /// The Terminal page, as its state has it.
        fn terminal_page(self: &Pages) -> TerminalPage;
        /// "Report new output" was toggled.
        fn terminal_report_output_changed(self: &Pages, checked: bool);
        /// "Lines spoken in full" moved.
        fn terminal_full_lines_changed(self: &Pages, value: i32);
        /// "Last lines to speak" moved.
        fn terminal_last_lines_changed(self: &Pages, value: i32);
        /// The check box for speaking passwords typed in terminals was
        /// toggled.
        fn terminal_speak_passwords_changed(self: &Pages, checked: bool);

        /// A list dialog button was activated with an item selected; true
        /// when the dialog should close.
        fn list_button(self: &Pages, button: usize, item: usize) -> bool;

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
        /// Has the settings dialog's widgets show what `dialog_views` says,
        /// touching only those that differ. Nothing happens when it is not
        /// open.
        unsafe fn refresh_dialog();
        /// Closes a dialog, which is told to `dialog_closed`. Nothing happens
        /// when it is not open.
        unsafe fn close_dialog(dialog: DialogKind);
        /// Shows an OK-only error box over a window, returning once it is
        /// closed.
        unsafe fn show_failure(title: &str, text: &str, over: BoxOver);
        /// Builds and shows the old app's settings dialog, whose pages call
        /// the GUI's `pages` while it is open.
        unsafe fn open_settings_dialog(dialog: &SettingsDialog);
        /// Builds and shows a list dialog, whose buttons call the GUI's
        /// `pages` while it is open.
        unsafe fn open_list_dialog(dialog: &ListDialog);
        /// A dialog's native window handle, or 0 when it is not open.
        unsafe fn dialog_handle(dialog: DialogKind) -> usize;
        /// Raises a dialog above other windows.
        unsafe fn raise_dialog(dialog: DialogKind);
        /// Gives a dialog the keyboard focus.
        unsafe fn focus_dialog(dialog: DialogKind);

        /// A synthesizer switch has finished: on success the Speech page is
        /// rebuilt and the Select Synthesizer dialog closes; on failure the
        /// message box says so.
        unsafe fn synthesizer_switched(outcome: &SynthesizerSwitch);

        /// Shows an OK-only warning box over the frame, returning once it
        /// is closed.
        unsafe fn show_message(title: &str, text: &str);

        /// Raises every native modal box up, each shown inside the
        /// `NativeModal` guard, oldest first, and returns the newest's
        /// native window handle, 0 when none is.
        unsafe fn raise_message_boxes() -> usize;

        /// Sets a Speech page control to the driver's value: a slider's
        /// value, a choice's selection, or a check box's state as 1 or 0,
        /// without reporting it as a change. Nothing happens when the page
        /// built as `generation` is gone.
        unsafe fn set_speech_control(generation: u32, control: usize, value: i32);

        /// Removes the tray icon, destroys the dialogs and the frame, and
        /// ends the event loop.
        unsafe fn shut_down();

        /// Throws a C++ exception at `at`, now or from a handler it sets
        /// up: the GUI thread's fault point's (`crate::faults`).
        unsafe fn throw_in_gui(at: GuiThrow);
    }
}
