//! The GUI thread's token, through which every call into the C++ layer goes.

use std::marker::PhantomData;

use verbatim_recording::recorder::Recorder;
use verbatim_windows_calls::api::passed::GuiApi;
use verbatim_windows_calls::api::{Live, Misses, Recorded, Told};
use windows::Win32::Foundation::HWND;

use crate::GuiCore;
use crate::bridge::ffi;
use crate::description;
use crate::foreground;
use crate::tray::{self, ShellState};

/// Proof that the code holding it runs on the GUI thread, and so may call
/// into the C++ layer: each method calls the C++ function of the same name, or what
/// [`description`], [`foreground`] and [`tray`] ask of Windows, as a line of the process's recorder.
///
/// It is neither `Send` nor `Sync`, so it never leaves the thread it was
/// made on. [`MenuLoop::run`](crate::MenuLoop::run) makes it once, on the thread that
/// then runs the event loop, and `GuiCore`, which only that thread uses,
/// keeps a copy for its methods.
#[derive(Clone, Copy)]
pub(crate) struct GuiThread {
    recorder: &'static Recorder,
    /// A raw pointer is neither `Send` nor `Sync`, and so neither is the
    /// token.
    _not_send: PhantomData<*const ()>,
}

impl GuiThread {
    /// The token for the calling thread, whose calls `recorder` writes.
    ///
    /// # Safety
    ///
    /// The calling thread must be the GUI thread: the one thread that runs
    /// wxWidgets' event loop in this process, about to run it or running
    /// it.
    pub(crate) const unsafe fn new(recorder: &'static Recorder) -> Self {
        Self {
            recorder,
            _not_send: PhantomData,
        }
    }

    /// The recorded calls, on what is borrowed for `'a`.
    const fn calls<'a>(self) -> Recorded<Raw<'a>> {
        let raw = Raw {
            _gui: self,
            given: PhantomData,
        };
        Recorded::new(raw, self.recorder)
    }

    /// Runs wxWidgets' event loop on this thread until it ends, calling
    /// back into `core` meanwhile. Returns the loop's exit code, or -1 when
    /// wxWidgets could not start.
    pub(crate) fn run_event_loop(self, core: &GuiCore, text: &ffi::ShellText) -> i32 {
        self.calls().run_event_loop(Shell(core, text))
    }

    /// The hidden frame's native window handle.
    pub(crate) fn frame_handle(self) -> usize {
        self.calls().frame_handle().0
    }

    /// Shows and raises the hidden frame.
    pub(crate) fn show_frame(self) {
        self.calls().show_frame();
    }

    /// Hides the hidden frame.
    pub(crate) fn hide_frame(self) {
        self.calls().hide_frame();
    }

    /// Pops the Verbatim menu at the pointer, first moving the pointer to
    /// the desktop's centre when `at` says so, running a nested loop until
    /// it closes. True when it was shown.
    pub(crate) fn pop_menu(self, at: ffi::PopAt) -> bool {
        self.calls().pop_menu(at)
    }

    /// Builds and shows the settings dialog, over the state `GuiCore` holds.
    pub(crate) fn open_pages_dialog(self, dialog: &ffi::PagesDialog) {
        self.calls().open_pages_dialog(dialog);
    }

    /// Builds and shows Select Synthesizer over the settings dialog, over the state
    /// `GuiCore` holds.
    pub(crate) fn open_select_dialog(self, dialog: &ffi::SelectDialog) {
        self.calls().open_select_dialog(dialog);
    }

    /// Has the widgets of Core's windows show what their state says.
    pub(crate) fn refresh_dialog(self) {
        self.calls().refresh_dialog();
    }

    /// Has the Speech page, if it is built, make the controls of the synthesizer's
    /// own settings anew.
    pub(crate) fn rebuild_own_controls(self) {
        self.calls().rebuild_own_controls();
    }

    /// Focuses the settings dialog's list of categories, if the focus is still
    /// where it was as Apply was pressed.
    pub(crate) fn focus_categories(self) {
        self.calls().focus_categories();
    }

    /// Runs `act`, which may move the focus for the reason `why`, to or from the
    /// category or the control at `place`.
    pub(crate) fn move_focus(self, why: ffi::FocusMove, place: usize, act: &ffi::FocusAct) {
        self.calls().move_focus(FocusMove { why, place, act });
    }

    /// Gives the native text field `window` the accessible description `text`.
    pub(crate) fn describe_field(self, window: usize, text: &str) {
        self.calls().describe_field(Window(window), text.to_owned());
    }

    /// Takes the description of the native text field `window` away.
    pub(crate) fn clear_field_description(self, window: usize) {
        self.calls().clear_field_description(Window(window));
    }

    /// Closes the settings dialog, if it is open.
    pub(crate) fn close_settings(self) {
        self.calls().close_settings();
    }

    /// Closes Select Synthesizer, if it is open.
    pub(crate) fn close_select(self) {
        self.calls().close_select();
    }

    /// Shows a box over the front dialog, or over the hidden frame where none is
    /// open, returning once it is closed.
    pub(crate) fn show_failure(self, failure: &ffi::FailureBox) {
        self.calls().show_failure(failure);
    }

    /// Asks a question with Yes and No over the settings dialog, returning whether
    /// Yes was pressed.
    pub(crate) fn ask_question(self, title: &str, text: &str) -> bool {
        self.calls().ask_question(title.to_owned(), text.to_owned())
    }

    /// The native window handle of the front dialog, which is Select Synthesizer if
    /// it is open and else the settings dialog, or 0 when none is.
    pub(crate) fn front_dialog_handle(self) -> usize {
        self.calls().front_dialog_handle().0
    }

    /// Raises the front dialog above other windows.
    pub(crate) fn raise_front_dialog(self) {
        self.calls().raise_front_dialog();
    }

    /// Gives the front dialog the keyboard focus.
    pub(crate) fn focus_front_dialog(self) {
        self.calls().focus_front_dialog();
    }

    /// Raises every native modal box up, each shown inside the C++ layer's
    /// `NativeModal` guard, oldest first, and returns the newest's native
    /// window handle, 0 when none is up.
    pub(crate) fn raise_message_boxes(self) -> usize {
        self.calls().raise_message_boxes().0
    }

    /// Removes the tray icon, destroys the dialogs and the frame, and ends
    /// the event loop.
    pub(crate) fn shut_down(self) {
        self.calls().shut_down();
    }

    /// Brings `window` to the foreground, shown first if `show`
    /// ([`foreground::raise_now`]).
    pub(crate) fn raise(self, window: HWND, show: bool) {
        self.calls().raise(Window::of(window), show);
    }

    /// [`foreground::visible_now`].
    pub(crate) fn foreground_visible(self) -> bool {
        self.calls().foreground_visible()
    }

    /// [`foreground::is_another_process_now`].
    pub(crate) fn foreground_is_another_process(self) -> bool {
        self.calls().foreground_is_another_process()
    }

    /// [`tray::state_now`].
    pub(crate) fn tray_refused(self) -> ShellState {
        self.calls().tray_refused()
    }

    /// Throws a C++ exception at `at` (`crate::faults`), which only
    /// the unit tests build.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "called only by the fault point")
    )]
    #[expect(
        clippy::unused_self,
        reason = "taking the token is what shows the call is on the GUI thread"
    )]
    pub(crate) fn throw_in_gui(self, at: ffi::GuiThrow) {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::throw_in_gui(at) }
    }

    /// Reads a check box as a screen reader does, drawn by wxWidgets and by Windows.
    #[cfg_attr(not(test), expect(dead_code, reason = "called only by a unit test"))]
    #[expect(
        clippy::unused_self,
        reason = "taking the token is what shows the call is on the GUI thread"
    )]
    pub(crate) fn read_check_box(self) -> Vec<ffi::BoxRead> {
        // SAFETY: `self` shows this is the GUI thread.
        unsafe { ffi::read_check_box() }
    }
}

/// The live calls, which the GUI thread's token alone makes, on what is borrowed for
/// `'a`.
struct Raw<'a> {
    _gui: GuiThread,
    given: PhantomData<&'a ()>,
}

impl Misses for Raw<'_> {
    type Miss = std::convert::Infallible;
}

impl Live for Raw<'_> {}

/// What the event loop calls back into, and the words of its windows.
struct Shell<'a>(&'a GuiCore, &'a ffi::ShellText);

impl Told for Shell<'_> {
    fn told(&self) -> serde_json::Value {
        self.1.title.told()
    }
}

/// A native window handle, 0 for none.
struct Window(usize);

impl Window {
    fn of(window: HWND) -> Self {
        Self(window.0.expose_provenance())
    }
}

impl Told for Window {
    fn told(&self) -> serde_json::Value {
        serde_json::json!(self.0)
    }
}

impl Told for ffi::PopAt {
    fn told(&self) -> serde_json::Value {
        format!("{self:?}").told()
    }
}

/// What an event's handler does that may move the focus.
struct FocusMove<'a> {
    why: ffi::FocusMove,
    place: usize,
    act: &'a ffi::FocusAct,
}

impl Told for FocusMove<'_> {
    fn told(&self) -> serde_json::Value {
        serde_json::json!({ "why": format!("{:?}", self.why), "place": self.place })
    }
}

/// Where it opens: its content is the settings that Core sent, whose line holds them.
impl Told for &ffi::PagesDialog {
    fn told(&self) -> serde_json::Value {
        serde_json::json!({ "first": self.first, "focus_page": self.focus_page })
    }
}

impl Told for &ffi::SelectDialog {
    fn told(&self) -> serde_json::Value {
        serde_json::json!({ "title": self.title, "options": self.options })
    }
}

impl Told for &ffi::FailureBox {
    fn told(&self) -> serde_json::Value {
        serde_json::json!({ "title": self.title, "text": self.text, "warning": self.warning })
    }
}

impl<'a> GuiApi for Raw<'a> {
    type Shell = Shell<'a>;
    type Window = Window;
    type PopAt = ffi::PopAt;
    type FocusMove = FocusMove<'a>;
    type PagesDialog = &'a ffi::PagesDialog;
    type SelectDialog = &'a ffi::SelectDialog;
    type FailureBox = &'a ffi::FailureBox;
    type ShellState = ShellState;

    fn run_event_loop(&mut self, Shell(core, text): Shell<'a>) -> i32 {
        // SAFETY: a token made it, so this is the GUI thread.
        unsafe { ffi::run_event_loop(core, text) }
    }

    fn frame_handle(&mut self) -> Window {
        // SAFETY: a token made it, so this is the GUI thread.
        Window(unsafe { ffi::frame_handle() })
    }

    fn show_frame(&mut self) {
        // SAFETY: a token made it, so this is the GUI thread.
        unsafe { ffi::show_frame() }
    }

    fn hide_frame(&mut self) {
        // SAFETY: a token made it, so this is the GUI thread.
        unsafe { ffi::hide_frame() }
    }

    fn pop_menu(&mut self, at: ffi::PopAt) -> bool {
        // SAFETY: a token made it, so this is the GUI thread.
        unsafe { ffi::pop_menu(at) }
    }

    fn open_pages_dialog(&mut self, dialog: &'a ffi::PagesDialog) {
        // SAFETY: a token made it, so this is the GUI thread.
        unsafe { ffi::open_pages_dialog(dialog) }
    }

    fn open_select_dialog(&mut self, dialog: &'a ffi::SelectDialog) {
        // SAFETY: a token made it, so this is the GUI thread.
        unsafe { ffi::open_select_dialog(dialog) }
    }

    fn refresh_dialog(&mut self) {
        // SAFETY: a token made it, so this is the GUI thread.
        unsafe { ffi::refresh_dialog() }
    }

    fn rebuild_own_controls(&mut self) {
        // SAFETY: a token made it, so this is the GUI thread.
        unsafe { ffi::rebuild_own_controls() }
    }

    fn focus_categories(&mut self) {
        // SAFETY: a token made it, so this is the GUI thread.
        unsafe { ffi::focus_categories() }
    }

    fn move_focus(&mut self, FocusMove { act, .. }: FocusMove<'a>) {
        // SAFETY: a token made it, so this is the GUI thread.
        unsafe { act.run() }
    }

    fn close_settings(&mut self) {
        // SAFETY: a token made it, so this is the GUI thread.
        unsafe { ffi::close_settings() }
    }

    fn close_select(&mut self) {
        // SAFETY: a token made it, so this is the GUI thread.
        unsafe { ffi::close_select() }
    }

    fn show_failure(&mut self, failure: &'a ffi::FailureBox) {
        // SAFETY: a token made it, so this is the GUI thread.
        unsafe { ffi::show_failure(failure) }
    }

    fn ask_question(&mut self, title: String, text: String) -> bool {
        // SAFETY: a token made it, so this is the GUI thread.
        unsafe { ffi::ask_question(&title, &text) }
    }

    fn front_dialog_handle(&mut self) -> Window {
        // SAFETY: a token made it, so this is the GUI thread.
        Window(unsafe { ffi::front_dialog_handle() })
    }

    fn raise_front_dialog(&mut self) {
        // SAFETY: a token made it, so this is the GUI thread.
        unsafe { ffi::raise_front_dialog() }
    }

    fn focus_front_dialog(&mut self) {
        // SAFETY: a token made it, so this is the GUI thread.
        unsafe { ffi::focus_front_dialog() }
    }

    fn raise_message_boxes(&mut self) -> Window {
        // SAFETY: a token made it, so this is the GUI thread.
        Window(unsafe { ffi::raise_message_boxes() })
    }

    fn shut_down(&mut self) {
        // SAFETY: a token made it, so this is the GUI thread.
        unsafe { ffi::shut_down() }
    }

    fn raise(&mut self, window: Window, show: bool) -> bool {
        foreground::raise_now(window.0, show)
    }

    fn foreground_visible(&mut self) -> bool {
        foreground::visible_now()
    }

    fn foreground_is_another_process(&mut self) -> bool {
        foreground::is_another_process_now()
    }

    fn describe_field(&mut self, window: Window, text: String) {
        description::describe_now(window.0, &text);
    }

    fn clear_field_description(&mut self, window: Window) {
        description::clear_now(window.0);
    }

    fn tray_refused(&mut self) -> ShellState {
        tray::state_now()
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use verbatim_recording::ids::LogId;
    use verbatim_recording::load::Log;
    use verbatim_recording::memory::Memory;
    use verbatim_recording::recorder::route::Route;
    use verbatim_recording::recorder::{Carrier, HandOff, Hands as _, carrier};
    use verbatim_windows_calls::api::passed::SchedulerApi;

    use super::*;

    fn recorded() -> Memory {
        Memory::start(LogId::Core {
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
        })
        .unwrap()
    }

    /// The token over a memory's recorder.
    fn token(memory: &Memory) -> GuiThread {
        // SAFETY: no window exists in this process's tests, and each call these make
        // into the C++ layer returns at once where there is none.
        unsafe { GuiThread::new(memory.recorder) }
    }

    /// What the user does in a window, which Core's inbox is handed.
    #[derive(Debug, serde::Serialize)]
    struct Chosen;

    impl HandOff for Chosen {
        fn route(&self) -> Route {
            Route::CoreInbox
        }
    }

    /// A menu whose loop does what the user chooses in it, as a call that ends when it
    /// closes: no test can open the real one.
    struct Menu(GuiThread);

    impl Misses for Menu {
        type Miss = std::convert::Infallible;
    }

    impl Live for Menu {}

    impl SchedulerApi for Menu {
        fn join(&mut self, _: String) -> std::io::Result<()> {
            self.0.refresh_dialog();
            Carrier::<carrier::Inbox>::of(self.0.recorder).send(Chosen);
            self.0.show_failure(&ffi::FailureBox {
                title: "Synthesizer Error".to_owned(),
                text: String::new(),
                warning: false,
            });
            self.0.hide_frame();
            Ok(())
        }
    }

    /// Each line, as its kind and the call it is.
    fn lines(log: &Log) -> Vec<String> {
        use verbatim_recording::line::Kind;
        let said = log.lines.iter().map(|line| match &line.line.kind {
            Kind::Typed(typed) => {
                let typed = serde_json::to_value(typed).unwrap();
                typed[0].as_str().unwrap().to_owned()
            }
            kind => kind.name().to_owned(),
        });
        // Past its process's and its thread's.
        said.skip(2).collect()
    }

    /// A call open for as long as a menu is holds those made meanwhile and what Core is
    /// handed, and the log loads, whether or not the menu had closed as it ended.
    #[test]
    fn a_menu_holds_the_calls_made_while_it_is_open() {
        let memory = recorded();
        let gui = token(&memory);
        let mut menu = Recorded::new(Menu(gui), memory.recorder);
        menu.join("menu".to_owned()).unwrap();
        gui.hide_frame();
        let inside = [
            "outside scheduler join",
            "outside gui refresh_dialog",
            "returned",
            "send",
            "outside gui show_failure",
            "returned",
            "outside gui hide_frame",
            "returned",
        ];
        let after = ["returned", "outside gui hide_frame", "returned"];
        assert_eq!(
            lines(&memory.log().unwrap()),
            [&inside[..], &after].concat()
        );

        let text = String::from_utf8(memory.bytes()).unwrap();
        for held in 1..=inside.len() {
            // The header, and the process's and the thread's lines, come first.
            let cut: Vec<&str> = text.lines().take(3 + held).collect();
            let cut = memory.load_text(&(cut.join("\n") + "\n")).unwrap();
            assert_eq!(lines(&cut), inside[..held]);
        }
    }

    /// A read of the foreground is a line, with its answer.
    #[test]
    fn what_the_foreground_is_read_as_is_a_line() {
        let memory = recorded();
        let anothers = token(&memory).foreground_is_another_process();
        let written = memory.written().unwrap();
        let [.., (_, typed), (_, returned)] = written.as_slice() else {
            panic!("{written:?}");
        };
        assert_eq!(typed, r#"["outside gui foreground_is_another_process"]"#);
        assert!(returned.contains(&anothers.to_string()), "{returned}");
    }
}
