//! What the listener's `WinEvent` hooks rest on: that Windows gives a window's class
//! exactly while the window is there, so that one read answers both, and that the hook
//! thread judges what Windows calls it with by the refusals it took last.

use std::cell::RefCell;

use verbatim_model::WindowHandle;
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::fixtures::rules;
use verbatim_reader_process::win_event::HookRefusals;
use verbatim_rule_types::ListenerRules;
use verbatim_win32::window::{handle_value, window_class_name};
use verbatim_windows_calls::api::WindowsApi;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Accessibility::NotifyWinEvent;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, EVENT_OBJECT_FOCUS, HWND_MESSAGE,
    RegisterClassW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_DESTROY, WM_NCDESTROY, WNDCLASSW,
};
use windows::core::w;

use crate::common::{CLIENT, Listener, OwnWindow};

thread_local! {
    /// What Windows said of this thread's window as it was destroyed.
    static DESTROYED: RefCell<Vec<(u32, bool, bool)>> = const { RefCell::new(Vec::new()) };
}

/// Whether Windows gives the window's class, and whether it says the window is there.
fn classed_and_there(window: WindowHandle) -> (bool, bool) {
    let mut system = verbatim_win32::system::system(verbatim_recording::recorder::unrecorded());
    let Ok(class) = system.class_name(&window);
    let Ok(there) = system.is_window(&window);
    (class.is_ok(), there)
}

fn of(window: HWND) -> WindowHandle {
    WindowHandle::new(handle_value(window)).expect("a window")
}

#[expect(
    unsafe_code,
    reason = "a window procedure is one of Windows' own calls"
)]
unsafe extern "system" fn proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if matches!(message, WM_DESTROY | WM_NCDESTROY) {
        let (classed, there) = classed_and_there(of(window));
        DESTROYED.with_borrow_mut(|said| said.push((message, classed, there)));
    }
    // SAFETY: the arguments Windows gave this procedure.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

/// Windows gives a window's class exactly while it says the window is there: alive, as
/// it is destroyed, and not once it is gone.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp` and `cargo build -p verbatim-e2e`"]
#[expect(unsafe_code, reason = "a window whose destruction the test watches")]
fn a_window_has_a_class_exactly_while_it_is_there() {
    let class = w!("VerbatimMatrixEndingWindow");
    let wanted = WNDCLASSW {
        lpfnWndProc: Some(proc),
        lpszClassName: class,
        ..WNDCLASSW::default()
    };
    // SAFETY: a class with a procedure of this process's.
    assert_ne!(unsafe { RegisterClassW(&raw const wanted) }, 0);
    // SAFETY: a message-only window of that class, with no parameter that points anywhere
    // else, made and destroyed on this thread.
    let window = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class,
            w!(""),
            WINDOW_STYLE::default(),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            None,
            None,
        )
    }
    .expect("a window");
    assert_eq!(classed_and_there(of(window)), (true, true), "alive");
    // SAFETY: made above, destroyed once.
    unsafe { DestroyWindow(window) }.expect("destroyed");
    let said = DESTROYED.take();
    assert_eq!(said, [(WM_DESTROY, true, true), (WM_NCDESTROY, true, true)]);
    assert_eq!(classed_and_there(of(window)), (false, false), "gone");
}

/// An event told before the hook thread took refusals of it is refused after, by the
/// very hooks Windows calls: a thread that answered and judged on by the old would tell
/// it again.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp` and `cargo build -p verbatim-e2e`"]
#[expect(unsafe_code, reason = "events raised of the test's own window")]
fn the_hook_thread_judges_by_the_refusals_it_took_last() {
    /// A child no control has.
    const OURS: i32 = 0x7EAC;
    let own = OwnWindow::show();
    let window = own.window();
    let listener = Listener::hooks();
    let class = window_class_name(isize::from(window));
    let is_told = || {
        // SAFETY: the call takes no pointer.
        unsafe {
            NotifyWinEvent(
                EVENT_OBJECT_FOCUS,
                verbatim_win32::window::hwnd(isize::from(window)),
                CLIENT,
                OURS,
            );
        }
        let told = listener.win_events_left(&[window], &[EventKind::MsaaFocus]);
        told.iter().any(|tell| tell.ids.child == OURS)
    };
    assert!(is_told());
    let refusals = serde_json::json!([{"programs": "Any", "rule": {
        "module": "Test", "id": "a", "rule": {"ByMsaa": {"kinds": ["Focus"], "when":
            {"Fact": {"Class": {"Is": ["Raw", [{"Is": [class]}]]}}}}},
    }}]);
    listener.refuses(HookRefusals::of(&ListenerRules {
        refusals: serde_json::from_value(refusals).expect("refusals"),
        ..rules()
    }));
    assert!(!is_told());
}
