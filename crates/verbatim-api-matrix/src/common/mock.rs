//! A running mockapp: started, told what to show, and closed.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{ChildStdin, Command, Stdio};
use std::sync::{MutexGuard, mpsc};

use verbatim_model::WindowHandle;

use super::reader::Api;
use super::{Child, HOST_CLASS, OwnWindow, WAIT, bring_to_front, turn, until_active};

/// A mockapp over the matrix's fixture (`fixtures/focus.json`), its window
/// hidden: ended when dropped, so a failed test leaves no window behind.
pub struct MockApp {
    child: Running,
    stdin: ChildStdin,
    lines: mpsc::Receiver<String>,
    window: WindowHandle,
    pub(super) api: Api,
    /// The matrix's turn; none for one started beside the test's first.
    _turn: Option<MutexGuard<'static, ()>>,
}

impl MockApp {
    /// Starts mockapp's provider for `api`, and waits until it answers.
    /// It holds the matrix's turn until dropped.
    ///
    /// # Panics
    ///
    /// When mockapp is not built beside this test, or does not start.
    pub fn start(api: Api) -> Self {
        Self::start_over(api, "focus.json")
    }

    /// The same over the fixture of real Win32 controls
    /// (`fixtures/native.json`): a list view of three items, whose control id is 1001, a tree
    /// view whose first item is expanded, and a second tree view, which draws
    /// its own check boxes: not checked, checked and partly checked; read by MSAA through comctl32's
    /// own implementation and the controls' messages.
    pub fn start_native() -> Self {
        Self::start_over(Api::Msaa, "native.json")
    }

    /// The same over the controls of a dialog that a user changes
    /// (`fixtures/controls.json`), its window shown as a dialog's is: a check
    /// box, a push button and a half checked and a disabled check box, a group of
    /// two radio buttons with the first chosen, a combo box at the
    /// first of its three choices, a slider at 40, a tree view whose first item
    /// holds two and is collapsed, a tree view with check boxes of its own, a
    /// progress bar at 43, and a
    /// list view and a list box of which several items can be selected and none is.
    /// Each is changed by its own messages ([`super::control`]).
    pub fn start_controls() -> Self {
        Self::start_as(Api::Msaa, "controls.json", &["--show"])
    }

    /// The same over lists with children selected (`fixtures/chosen.json`):
    /// mockapp's own, whose second child is; a Win32 list view, whose second
    /// and third of three are and whose second has its focus; and a tree view,
    /// whose second item is; then two combo boxes with no value of their own, whose
    /// second choice is and none of whose are, and two more lists of mockapp's own,
    /// whose second child is, and both of whose are.
    pub fn start_chosen(api: Api) -> Self {
        Self::start_over(api, "chosen.json")
    }

    /// The same over controls with what the matrix's fixture leaves out
    /// (`fixtures/details.json`): in `Notes`'s place a list with a shortcut, a
    /// class, an automation id and a framework, in `Level`'s a tree item with a
    /// shortcut, a place among its siblings, a level, a
    /// place in a grid and a read-only text, and in `Bare`'s a node of no control type
    /// that is no content.
    pub fn start_details(api: Api) -> Self {
        Self::start_over(api, "details.json")
    }

    /// The same over texts (`fixtures/text_selection.json`): one that can be
    /// selected, one that cannot, one whose text pattern fails when asked, an edit
    /// field whose pattern would, and one with no pattern.
    pub fn start_text_selection() -> Self {
        Self::start_over(Api::Uia, "text_selection.json")
    }

    /// The same over a text that cannot compare a place in its first word with one
    /// after it (`fixtures/apart.json`).
    pub fn start_apart() -> Self {
        Self::start_over(Api::Uia, "apart.json")
    }

    /// The same over a host whose client area answers MSAA's client role and
    /// has no children (`fixtures/client.json`), as a generic client such as a
    /// hidden frame does.
    pub fn start_client() -> Self {
        Self::start_over(Api::Msaa, "client.json")
    }

    /// The same over a tree two levels deep below its first child
    /// (`fixtures/tree.json`): the group "Fruit" holds the text "Apples"
    /// and the group "Box", and the box the text "Pears" and the text
    /// "Hidden", which UI Automation's control view leaves out.
    pub fn start_tree(api: Api) -> Self {
        Self::start_over(api, "tree.json")
    }

    /// The same with the text "Plums" after the box (`fixtures/tree_after.json`).
    pub fn start_tree_after(api: Api) -> Self {
        Self::start_over(api, "tree_after.json")
    }

    /// The same over a document of two paragraphs with links and a picture and
    /// a nested list between them (`fixtures/page.json`), its elements in the
    /// order and with the spans seen in Microsoft Edge
    /// (`crates/mockapp/src/uia/text.rs`), each found by its id as its
    /// automation id.
    pub fn start_page() -> Self {
        Self::start_over(Api::Uia, "page.json")
    }

    /// The same over a document whose first line is in 20 groups, one in
    /// another, the innermost with a link whose middle is bold
    /// (`fixtures/nested.json`).
    pub fn start_nested() -> Self {
        Self::start_over(Api::Uia, "nested.json")
    }

    /// The same over a document of four lines (`fixtures/links.json`): one link,
    /// 30 links and 130 links, each a word with a space between, and 60 more in
    /// a group.
    pub fn start_links() -> Self {
        Self::start_over(Api::Uia, "links.json")
    }

    /// The same over a document whose lines each have a place where two runs
    /// that join could lose something (`fixtures/joins.json`): mixed text before
    /// a link and inside one, text after a group, a group in a group, and a
    /// navigation region round a list of the same span.
    pub fn start_joins() -> Self {
        Self::start_over(Api::Uia, "joins.json")
    }

    /// The same over a document of 13 lines whose controls are listed and placed as
    /// a faulty provider may (`fixtures/faulty.json`): links out of the text's
    /// order, one that runs over two lines, controls with no range, and ones that
    /// are their own children.
    pub fn start_faulty() -> Self {
        Self::start_over(Api::Uia, "faulty.json")
    }

    /// The same over a form (`fixtures/form.json`): a field that must be filled in and
    /// is filled in wrong, and one filled in wrong that says it is a dialog.
    pub fn start_form() -> Self {
        Self::start_over(Api::Uia, "form.json")
    }

    /// The same over a document of one line (`fixtures/lacking.json`), whose
    /// controls lack what the others have: a checked box, a slider, a link, a
    /// cell, and one of no control type that does not say whether it is enabled.
    pub fn start_lacking() -> Self {
        Self::start_over(Api::Uia, "lacking.json")
    }

    /// The same over a document of two lines (`fixtures/cells.json`), whose
    /// controls say something by others: a cell by its headers, a combo box with
    /// no value by the item selected in it, one with none selected, and a cell
    /// with five headers in one direction, one of them named twice.
    pub fn start_cells() -> Self {
        Self::start_over(Api::Uia, "cells.json")
    }

    /// The same over eight documents of one line (`fixtures/headers.json`): one with
    /// no table; a cell with one header each way; one with six in one direction;
    /// ten cells that share their headers; one with 40, more than one program
    /// reads; one that names itself among them; one with four each way, each with
    /// a text; and one with four that have none, which holds a link.
    pub fn start_headers() -> Self {
        Self::start_over(Api::Uia, "headers.json")
    }

    /// The same over a document (`fixtures/annotated.json`) whose first line,
    /// asked whole, answers the misspelling of one of its words as its own, and whose
    /// characters each have their own colour.
    pub fn start_annotated() -> Self {
        Self::start_over(Api::Uia, "annotated.json")
    }

    /// The same over a text field alone, whose text is that of `fixture` and
    /// moves a point from its last unit to its end, answering that it moved.
    pub fn start_ending(fixture: &str) -> Self {
        Self::start_over(Api::Uia, fixture)
    }

    /// The same over a group whose text "Pears" lies as deep below it as a
    /// walk down goes (`fixtures/deep.json`), or a level `deeper`
    /// (`fixtures/deeper.json`).
    pub fn start_deep(api: Api, deeper: bool) -> Self {
        Self::start_over(api, if deeper { "deeper.json" } else { "deep.json" })
    }

    /// The same over a real group box, "Colour", with two push buttons made
    /// after it in the same window (`fixtures/group_box.json`): "Red" inside
    /// its place, and "Close" below it. The window is shown, since a search
    /// for a group box passes over one that is not visible.
    pub fn start_group_box() -> Self {
        Self::start_as(Api::Msaa, "group_box.json", &["--show"])
    }

    /// The same over an edit control of Common Controls version 6
    /// (`fixtures/edit_version_6.json`), as a Windows Forms text box is,
    /// holding the matrix's fixture's text.
    pub fn start_edit_version_6() -> Self {
        Self::start_over(Api::Msaa, "edit_version_6.json")
    }

    /// The matrix's fixture, its window shown, for what only the window in
    /// front tells.
    pub fn start_shown(api: Api) -> Self {
        Self::start_as(api, "focus.json", &["--show"])
    }

    /// An item that is dragged and a progress bar at 43 (`fixtures/events.json`),
    /// its window shown, for the events the listener hears.
    pub fn start_events() -> Self {
        Self::start_as(Api::Uia, "events.json", &["--show"])
    }

    /// The same over controls with each property a follow hears change
    /// (`fixtures/changes.json`): in `Notes`'s place a text field with a value, a
    /// description, an item status and a list it controls, in `Level`'s a slider
    /// with a range value and no other, and in `Bare`'s a checked box. Its window
    /// is shown, since a follow is of the focus.
    pub fn start_changes() -> Self {
        Self::start_as(Api::Uia, "changes.json", &["--show"])
    }

    /// The matrix's fixture through MSAA, its window shown, in a process that
    /// has asked Windows for no ghost window while it is hung.
    pub fn start_without_ghosting() -> Self {
        Self::start_as(Api::Msaa, "focus.json", &["--show", "--no-ghosting"])
    }

    /// A second application over the matrix's fixture, beside `first`,
    /// which holds the matrix's turn: the test drops this one before it.
    pub fn start_beside(first: &Self) -> Self {
        Self::launch(first.api, "focus.json", &[], None)
    }

    /// The same over a heading, an edit field and a list item that have
    /// `IAccessible2` (`fixtures/ia2.json`).
    pub fn start_ia2() -> Self {
        Self::start_over(Api::Msaa, "ia2.json")
    }

    /// A shown window that UI Automation's control view leaves out
    /// (`fixtures/raw_window.json`).
    pub fn start_raw_window() -> Self {
        Self::start_as(Api::Uia, "raw_window.json", &["--show"])
    }

    /// [`Self::start_beside`], its window shown.
    pub fn start_shown_beside(first: &Self) -> Self {
        Self::launch(first.api, "focus.json", &["--show"], None)
    }

    fn start_over(api: Api, fixture: &str) -> Self {
        Self::start_as(api, fixture, &[])
    }

    fn start_as(api: Api, fixture: &str, flags: &[&str]) -> Self {
        let turn = turn();
        Self::launch(api, fixture, flags, Some(turn))
    }

    fn launch(
        api: Api,
        fixture: &str,
        flags: &[&str],
        turn: Option<MutexGuard<'static, ()>>,
    ) -> Self {
        let exe = mockapp_exe();
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join(fixture);
        let mut child = Command::new(&exe)
            .arg("--fixture")
            .arg(fixture)
            .arg("--backend")
            .arg(match api {
                Api::Uia => "uia",
                Api::Msaa => "msaa",
            })
            .arg("--title")
            .arg("Matrix Window")
            .args(flags)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap_or_else(|error| panic!("mockapp ({}) did not start: {error}", exe.display()));
        let stdin = child.stdin.take().expect("mockapp's stdin is piped");
        let stdout = child.stdout.take().expect("mockapp's stdout is piped");
        let (lines, read) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { return };
                if lines.send(line.trim().to_owned()).is_err() {
                    return;
                }
            }
        });
        let child = Running(child);
        assert_eq!(next_line(&read), "ready", "mockapp's line");
        let windows = verbatim_win32::window::top_level_windows(child.0.id());
        let hosts: Vec<isize> = windows
            .iter()
            .copied()
            .filter(|window| verbatim_win32::window::window_class_name(*window) == HOST_CLASS)
            .collect();
        let [window] = hosts.as_slice() else {
            panic!("mockapp has the host windows {hosts:?} among {windows:?}, not one");
        };
        let mut app = Self {
            child,
            stdin,
            lines: read,
            window: WindowHandle::new(*window).expect("a window"),
            api,
            _turn: turn,
        };
        if api == Api::Msaa {
            // The client area answers as Windows' own does, with the
            // window object as its parent, as every real one does.
            app.apply("client-identity");
        }
        app
    }

    /// Its window.
    pub const fn window(&self) -> WindowHandle {
        self.window
    }

    /// Its process.
    pub fn process(&self) -> u32 {
        self.child.0.id()
    }

    /// The child window of the class `class` in its window, among its
    /// children from the top of their order.
    pub fn native(&self, class: &str) -> WindowHandle {
        self.natives(class)[0]
    }

    /// Every child window of the class `class` in its window, from the top
    /// of their order.
    pub fn natives(&self, class: &str) -> Vec<WindowHandle> {
        use verbatim_win32::window::{related, window_class_name};
        use windows::Win32::UI::WindowsAndMessaging::{GW_CHILD, GW_HWNDNEXT};
        let mut child = related(isize::from(self.window), GW_CHILD);
        let mut found = Vec::new();
        while let Some(window) = child {
            if window_class_name(window) == class {
                found.push(WindowHandle::new(window).expect("a window"));
            }
            child = related(window, GW_HWNDNEXT);
        }
        assert!(!found.is_empty(), "mockapp made no {class} window");
        found
    }

    /// Applies a stdin command, which mockapp must acknowledge as applied.
    pub fn apply(&mut self, command: &str) {
        self.write(command);
        self.expect("applied");
    }

    /// Gives `control`, one of its window's or the window itself, the keyboard
    /// focus, as its user does.
    pub fn focus(&mut self, control: WindowHandle) {
        self.apply(&format!("focus-control {}", isize::from(control)));
    }

    /// Brings its window, one shown, to the front, where UI Automation finds
    /// the focused element, by a window of the test's own, which the test
    /// keeps.
    pub fn in_front(&self) -> OwnWindow {
        let own = OwnWindow::show_in_front();
        bring_to_front(self.window);
        until_active(self.window);
        own
    }

    /// Moves its focus to `child`.
    pub fn focus_child(&mut self, child: Child) {
        self.apply(&format!("focus {}", child.id()));
    }

    /// Has its window's thread handle no message until [`Self::release`].
    pub fn hang(&mut self) {
        self.apply("hang");
    }

    /// Has the hung window's thread apply `command` and go on handling no
    /// message, as an application busy on that thread raises events.
    pub fn while_hung(&mut self, command: &str) {
        self.apply(&format!("while-hung {command}"));
    }

    /// Holds the next provider call made to mockapp until [`Self::release`].
    pub fn hold(&mut self) {
        self.apply("hold");
    }

    /// Lets the held call go on, `command` waiting for the window's thread
    /// since before it did.
    pub fn release_then(&mut self, command: &str) {
        self.write(command);
        self.release();
        self.expect("applied");
    }

    /// Waits for the call [`Self::hold`] holds to begin: the evidence that
    /// a client is in it. Returns the provider method held.
    pub fn held(&self) -> String {
        let line = self.line();
        line.strip_prefix("held ").map_or_else(
            || panic!("mockapp said {line:?}, not a held call"),
            str::to_owned,
        )
    }

    /// Lets the held call go on.
    pub fn release(&mut self) {
        self.apply("release");
    }

    /// Has mockapp make a hidden top-level window of the system's `STATIC`
    /// class on a thread of its own, which UI Automation reads through its
    /// own proxy for the class, not through mockapp's provider, and gives
    /// its handle.
    pub fn thread_window(&mut self) -> isize {
        self.write("thread-window");
        let line = self.line();
        line.strip_prefix("thread-window ")
            .and_then(|handle| handle.parse().ok())
            .unwrap_or_else(|| panic!("mockapp said {line:?}, not its thread's window"))
    }

    /// Destroys `window`, one [`Self::thread_window`] made, as its close
    /// button does, once mockapp says it is gone.
    pub fn close(&mut self, window: isize) {
        self.apply(&format!("close-thread-window {window}"));
    }

    /// Has mockapp close its window and leave, as an application does whose
    /// user closes it, and waits until its process has ended. Dropping one
    /// ends its process instead, as a crash or Task Manager does.
    ///
    /// # Panics
    ///
    /// When it does not leave, or leaves with a failure.
    pub fn quit(mut self) {
        self.write("quit");
        // Its output ends with its process.
        let last = self.lines.recv_timeout(WAIT);
        assert_eq!(last, Err(mpsc::RecvTimeoutError::Disconnected));
        let status = self.child.0.wait().expect("mockapp's exit is read");
        assert!(status.success(), "mockapp left with {status}");
    }

    fn write(&mut self, line: &str) {
        writeln!(self.stdin, "{line}")
            .and_then(|()| self.stdin.flush())
            .unwrap_or_else(|error| panic!("mockapp did not take {line:?}: {error}"));
    }

    fn line(&self) -> String {
        next_line(&self.lines)
    }

    fn expect(&self, expected: &str) {
        let line = self.line();
        assert_eq!(line, expected, "mockapp's line");
    }
}

/// The next of mockapp's `lines`.
fn next_line(lines: &mpsc::Receiver<String>) -> String {
    lines
        .recv_timeout(WAIT)
        .unwrap_or_else(|error| panic!("mockapp said nothing within {WAIT:?}: {error}"))
}

/// mockapp's process, ended when dropped.
struct Running(std::process::Child);

impl Drop for Running {
    fn drop(&mut self) {
        let killed = self.0.kill();
        let ended = self.0.wait();
        if !std::thread::panicking() {
            killed.unwrap_or_else(|error| panic!("mockapp could not be ended: {error}"));
            ended.unwrap_or_else(|error| panic!("mockapp could not be reaped: {error}"));
        }
    }
}

/// mockapp's executable, in the nearest folder above this test's own that
/// holds one: the profile's folder, where `cargo build -p mockapp` builds
/// it.
fn mockapp_exe() -> PathBuf {
    super::text_box::beside_the_test("mockapp.exe", "cargo build -p mockapp")
}
