//! The end-to-end suite's text box form, a real Windows Forms text box: a
//! multi-line edit control of Common Controls version 6, shown, started,
//! told its text, and closed.

use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::MutexGuard;
use std::time::Instant;

use verbatim_model::WindowHandle;
use windows::Win32::UI::WindowsAndMessaging::{GW_CHILD, GW_HWNDNEXT};

use super::{WAIT, turn};

/// The form's title, which no other window has.
const TITLE: &str = "Verbatim Matrix Text Box";

/// A running text box form, its window shown: ended when dropped, so a
/// failed test leaves no window behind.
pub struct TextBox {
    child: Child,
    edit: WindowHandle,
    folder: PathBuf,
    _turn: MutexGuard<'static, ()>,
}

impl TextBox {
    /// Starts the form holding `text`, and waits until it is shown. It
    /// holds the matrix's turn until dropped.
    ///
    /// # Panics
    ///
    /// When `text_box_form.exe` is not built beside this test, or does not
    /// start and show its window.
    pub fn start(text: &str) -> Self {
        let turn = turn();
        let exe = beside_the_test("text_box_form.exe", "cargo build -p verbatim-e2e");
        let folder = std::env::temp_dir().join(format!("verbatim-matrix-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("a folder for the form's files");
        let (ready, text_file) = (folder.join("shown"), folder.join("text.txt"));
        let _ = std::fs::remove_file(&ready);
        std::fs::write(&text_file, text).expect("the form's text is written");
        let child = Command::new(&exe)
            .arg(TITLE)
            .arg(&ready)
            .arg("Matrix text")
            .arg(&text_file)
            .spawn()
            .unwrap_or_else(|error| panic!("{} did not start: {error}", exe.display()));
        shown(&ready);
        let forms: Vec<isize> = verbatim_win32::window::top_level_windows(child.id())
            .into_iter()
            .filter(|window| verbatim_win32::window::window_text(*window).as_deref() == Some(TITLE))
            .collect();
        let [form] = forms.as_slice() else {
            panic!("the text box form has the windows {forms:?} titled {TITLE:?}, not one");
        };
        let edit = descendant(*form, ".EDIT.").expect("the form holds its text box");
        Self {
            child,
            edit: WindowHandle::new(edit).expect("a window"),
            folder,
            _turn: turn,
        }
    }

    /// Its text box's window.
    pub const fn edit(&self) -> WindowHandle {
        self.edit
    }
}

impl Drop for TextBox {
    /// Ends the form's process, as [`super::MockApp`]'s is ended.
    fn drop(&mut self) {
        let killed = self.child.kill();
        let ended = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.folder);
        if !std::thread::panicking() {
            killed.unwrap_or_else(|error| panic!("the text box form could not be ended: {error}"));
            ended.unwrap_or_else(|error| panic!("the text box form could not be reaped: {error}"));
        }
    }
}

/// Waits until the form has written `ready`, its sign that it is shown.
#[expect(
    clippy::disallowed_methods,
    reason = "the form says it is shown only by writing a file, which gives no event to wait on"
)]
fn shown(ready: &std::path::Path) {
    let started = Instant::now();
    while !ready.is_file() {
        assert!(
            started.elapsed() < WAIT,
            "the text box form was not shown within {WAIT:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// The first window below `window`, depth first, whose class holds
/// `class`.
fn descendant(window: isize, class: &str) -> Option<isize> {
    use verbatim_win32::window::{related, window_class_name};
    let mut child = related(window, GW_CHILD);
    while let Some(found) = child {
        if window_class_name(found).contains(class) {
            return Some(found);
        }
        if let Some(below) = descendant(found, class) {
            return Some(below);
        }
        child = related(found, GW_HWNDNEXT);
    }
    None
}

/// The program `name` in the nearest folder above this test's own that
/// holds it, the profile's folder, where `build` builds it.
pub fn beside_the_test(name: &str, build: &str) -> PathBuf {
    let test = std::env::current_exe().expect("the test's own path");
    test.ancestors()
        .map(|folder| folder.join(name))
        .find(|exe| exe.is_file())
        .unwrap_or_else(|| panic!("no {name} above {}: run `{build}` first", test.display()))
}
