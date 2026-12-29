//! The clipboard's text read from Windows, and what Windows does with a second read
//! while a program hangs the first.
//!
//! The clipboard is a window station's, so this process runs the test in one that is not
//! the user's, whose clipboard is neither read nor changed. Windows names it for the
//! logon session, so it may outlive the process, with what an earlier run copied.

#![allow(
    unsafe_code,
    clippy::expect_used,
    clippy::multiple_unsafe_ops_per_block,
    clippy::panic,
    reason = "a test, which calls Windows as the program whose text is read"
)]

use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use verbatim_win32::clipboard::text;
use windows::Win32::Foundation::{
    E_ACCESSDENIED, GENERIC_ALL, HANDLE, HWND, LPARAM, LRESULT, WPARAM,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::StationsAndDesktops::{
    CreateDesktopW, CreateWindowStationW, DESKTOP_CONTROL_FLAGS, HDESK, SetProcessWindowStation,
    SetThreadDesktop,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, HWND_MESSAGE, MSG,
    RegisterClassW, WINDOW_EX_STYLE, WINSTA_ALL_ACCESS, WM_RENDERFORMAT, WNDCLASSW, WS_OVERLAPPED,
};
use windows::core::{PCWSTR, w};

/// Bounds each wait; nothing waits this long.
const BOUND: Duration = Duration::from_secs(10);

/// What the program whose text is read is told to do as it is asked for the text.
struct Program {
    asked: Sender<()>,
    renders: Receiver<&'static str>,
}

thread_local! {
    /// The program's, on its window's thread.
    static PROGRAM: OnceLock<Program> = const { OnceLock::new() };
}

/// Gives the open clipboard `text`.
fn give(text: &str) {
    let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
    // SAFETY: a movable allocation of the units' size, locked while they are copied,
    // which the clipboard then owns.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, size_of_val(units.as_slice())).expect("memory");
        let to = GlobalLock(memory).cast::<u16>();
        assert!(!to.is_null(), "locked");
        to.copy_from_nonoverlapping(units.as_ptr(), units.len());
        let _ = GlobalUnlock(memory);
        SetClipboardData(u32::from(CF_UNICODETEXT.0), Some(HANDLE(memory.0))).expect("set");
    }
}

/// The program's window, which renders its text once the test says so.
unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_RENDERFORMAT {
        PROGRAM.with(|program| {
            let program = program.get().expect("the program's thread");
            program.asked.send(()).expect("the test waits");
            give(program.renders.recv_timeout(BOUND).expect("the test says"));
        });
        return LRESULT(0);
    }
    // SAFETY: the message as it came.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

/// Copies text to be rendered on demand, and says so by `copied`; then takes its
/// window's messages until the process ends.
fn copies_and_pumps(copied: &Sender<()>) {
    // SAFETY: a message-only window of this thread's, whose procedure is the one above;
    // the clipboard is opened for it, emptied, given a text to render later and closed.
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            lpszClassName: w!("verbatim clipboard test"),
            ..WNDCLASSW::default()
        };
        assert_ne!(RegisterClassW(&raw const class), 0, "a class");
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class.lpszClassName,
            None,
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            None,
            None,
        )
        .expect("a window");
        OpenClipboard(Some(window)).expect("open");
        EmptyClipboard().expect("empty");
        // A null handle is a text rendered on demand, which the call answers with null.
        let _ = SetClipboardData(u32::from(CF_UNICODETEXT.0), None);
        CloseClipboard().expect("close");
    }
    copied.send(()).expect("the test waits");
    let mut message = MSG::default();
    // SAFETY: this thread's own queue, and a message it gave.
    while unsafe { GetMessageW(&raw mut message, None, 0, 0) }.0 > 0 {
        // SAFETY: as above.
        unsafe { DispatchMessageW(&raw const message) };
    }
}

/// A desktop of the test's window station, for each of its threads.
#[derive(Clone, Copy)]
struct Own(HDESK);

// SAFETY: a desktop's handle is the process's, for any of its threads.
unsafe impl Send for Own {}

impl Own {
    /// Moves this process to a window station that is not the user's, with a desktop.
    fn enter() -> Self {
        let access = u32::try_from(WINSTA_ALL_ACCESS).expect("an access mask");
        // SAFETY: a station and a desktop with no name of a user's, kept until the
        // process ends.
        unsafe {
            let station = CreateWindowStationW(PCWSTR::null(), 0, access, None).expect("a station");
            SetProcessWindowStation(station).expect("moves to the station");
            let name = w!("verbatim-clipboard-test");
            let desktop = CreateDesktopW(
                name,
                PCWSTR::null(),
                None,
                DESKTOP_CONTROL_FLAGS(0),
                GENERIC_ALL.0,
                None,
            );
            Self(desktop.expect("a desktop"))
        }
    }

    /// Runs `work` on a thread on the desktop.
    fn runs(self, work: impl FnOnce() + Send + 'static) {
        std::thread::spawn(move || {
            let own: Self = self;
            // SAFETY: the desktop is open for as long as the process runs, and the
            // thread has no window yet.
            unsafe { SetThreadDesktop(own.0) }.expect("its desktop");
            work();
        });
    }

    /// A read of the text on a thread of its own.
    fn reads(self) -> Receiver<windows::core::Result<Option<String>>> {
        let (tells, told) = channel();
        self.runs(move || drop(tells.send(text())));
        told
    }
}

/// An empty clipboard has no text. A program that renders its text on demand holds the
/// read; another read is meanwhile refused at once, though both are of one process; and
/// the first gives the text once the program does, after which the clipboard is free.
#[test]
fn a_second_read_is_refused_at_once_while_a_program_hangs_the_first() {
    let own = Own::enter();
    let (empties, emptied) = channel();
    own.runs(move || {
        // SAFETY: opens the clipboard for this thread, empties it and closes it.
        unsafe {
            OpenClipboard(None).expect("open");
            EmptyClipboard().expect("empty");
            CloseClipboard().expect("close");
        }
        empties.send(()).expect("the test waits");
    });
    emptied.recv_timeout(BOUND).expect("it empties");
    let read = |told: Receiver<_>| told.recv_timeout(BOUND).expect("it returns");
    assert_eq!(read(own.reads()), Ok(None));

    let (asked, was_asked) = channel();
    let (renders, render) = channel();
    let (copied, has_copied) = channel();
    own.runs(move || {
        PROGRAM.with(|program| {
            let renders = render;
            assert!(program.set(Program { asked, renders }).is_ok(), "once");
        });
        copies_and_pumps(&copied);
    });
    has_copied.recv_timeout(BOUND).expect("it copies");

    let hung = own.reads();
    was_asked.recv_timeout(BOUND).expect("the program is asked");
    for _ in 0..2 {
        let refused = read(own.reads()).expect_err("the clipboard is in use");
        assert_eq!(refused.code(), E_ACCESSDENIED);
    }
    assert!(hung.try_recv().is_err(), "the first hangs still");

    let copy = "caf\u{e9} \u{1f600}\r\nline";
    renders.send(copy).expect("the program waits");
    assert_eq!(read(hung), Ok(Some(copy.to_owned())));
    assert_eq!(read(own.reads()), Ok(Some(copy.to_owned())));
}
