//! A failure on the GUI thread ends Core as a panic on a thread that does
//! not catch does (`crate::bridge`): the panic hook's
//! direct line, then Core's release, with nothing unwound into C++. Each
//! case runs this executable again as a child, since wxWidgets runs once
//! per process, which installs Core's policy with a release of the test's
//! own, arms the GUI thread's fault point, and pops the menu.

use std::io::Read as _;
use std::os::windows::io::AsRawHandle as _;
use std::process::{Command, Stdio};

use verbatim_faults::{Fault, arm};
use verbatim_process_record::panics::{Policy, install};
use verbatim_settings::gui::{MenuAt, ToGui};

use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::WaitForSingleObject;

use super::GuiFault;
use crate::{GuiOutside, menu};

/// Set in a child to the case it runs.
const CHILD: &str = "VERBATIM_GUI_TERMINATE_TEST_CHILD";

/// The exit code of the test's release, apart from every other end's.
const RELEASED: u32 = 0x5245;

/// How long a child may take before it is taken as hung.
const HUNG_MS: u32 = 10_000;

/// The test's stand-in for Core's release, which the hook calls after the
/// crash handshake: told on standard error, then the process ends.
fn release() -> ! {
    eprintln!("released");
    std::process::exit(RELEASED.cast_signed());
}

/// In a child: Core's policy installed, `fault` armed at the GUI thread's
/// fault point, and the menu popped, on this thread as the GUI thread.
fn run_child(fault: GuiFault) -> ! {
    install(Policy::Core { release });
    let _armed = arm(Fault::GuiFails, move |at: &GuiFault| *at == fault, 1);
    let (handle, menu_loop) = menu();
    let _ = handle.tell(ToGui::Menu(MenuAt::Pointer));
    let outside = GuiOutside {
        tell: Box::new(|told| panic!("nothing asks Core for anything: {told:?}")),
        list_outputs: Box::new(|| Ok(verbatim_audio::ListedOutputs::default())),
    };
    let ended = menu_loop.run(outside, verbatim_recording::recorder::unrecorded());
    panic!("the GUI's loop returned: {ended:?}");
}

/// Runs `fault`'s case in a child, giving its exit code and standard error.
fn child(fault: GuiFault) -> (u32, String) {
    run_again(
        "faults::tests::child_runs_its_case",
        CHILD,
        &format!("{fault:?}"),
    )
}

/// Runs `test` alone in this executable again, with the environment variable `name`
/// set to `value`, giving its exit code and standard error.
pub(crate) fn run_again(test: &str, name: &str, value: &str) -> (u32, String) {
    let mut child = Command::new(std::env::current_exe().expect("this test's executable"))
        .args(["--exact", test, "--nocapture"])
        .env(name, value)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the child runs");
    let mut stderr = child.stderr.take().expect("the child's standard error");
    let read = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        text
    });
    // SAFETY: the handle is the child's, open while `child` lives.
    let waited = unsafe { WaitForSingleObject(HANDLE(child.as_raw_handle()), HUNG_MS) };
    if waited != WAIT_OBJECT_0 {
        let _ = child.kill();
    }
    let status = child.wait().expect("the child's exit");
    let error = read.join().expect("the child's standard error is read");
    assert_eq!(waited, WAIT_OBJECT_0, "the child hung: {error}");
    let code = status.code().expect("an exit code").cast_unsigned();
    (code, error)
}

/// The child's side of every case, which does nothing in the test run.
#[test]
fn child_runs_its_case() {
    let Some(case) = std::env::var_os(CHILD) else {
        return;
    };
    let fault = [
        GuiFault::Panics,
        GuiFault::ThrowsNow,
        GuiFault::ThrowsInHandler,
        GuiFault::ThrowsInModal,
        GuiFault::ThrowsInPopupMenu,
    ]
    .into_iter()
    .find(|fault| format!("{fault:?}") == case.to_string_lossy())
    .expect("a known case");
    run_child(fault);
}

/// `fault` ends the child through the hook: its direct line holding
/// `told`, then the release, and nothing else ends it.
fn ends_through_the_hook(fault: GuiFault, told: &str) {
    let (code, error) = child(fault);
    assert_eq!(code, RELEASED, "{error}");
    let panicked = error
        .find(told)
        .unwrap_or_else(|| panic!("{told:?} in {error}"));
    let released = error.find("released").expect("the release");
    assert!(panicked < released, "{error}");
}

/// A Rust panic in a function C++ calls is taken by the hook, which
/// releases, and never unwinds into C++, where cxx would abort.
#[test]
fn a_panic_in_a_rust_function_cpp_calls_releases() {
    ends_through_the_hook(GuiFault::Panics, "the GUI thread panics at its fault point");
}

/// A C++ exception thrown in a C++ function Rust calls reaches the GUI
/// thread's terminate handler, which hands it to the hook.
#[test]
fn a_throw_in_a_cpp_function_rust_calls_releases() {
    ends_through_the_hook(
        GuiFault::ThrowsNow,
        "std::terminate on the GUI thread: thrown on purpose in a C++ function Rust calls",
    );
}

/// A C++ exception thrown in an event handler of the main loop reaches the
/// terminate handler through `OnExceptionInMainLoop`.
#[test]
fn a_throw_in_an_event_handler_releases() {
    ends_through_the_hook(
        GuiFault::ThrowsInHandler,
        "std::terminate on the GUI thread: thrown on purpose in an event handler",
    );
}

/// A C++ exception thrown inside a modal dialog's loop does too.
#[test]
fn a_throw_in_a_modal_dialogs_loop_releases() {
    ends_through_the_hook(
        GuiFault::ThrowsInModal,
        "std::terminate on the GUI thread: thrown on purpose in a modal dialog's loop",
    );
}

/// A C++ exception thrown inside the popup menu's loop does too.
#[test]
fn a_throw_in_the_popup_menus_loop_releases() {
    ends_through_the_hook(
        GuiFault::ThrowsInPopupMenu,
        "std::terminate on the GUI thread: thrown on purpose in the popup menu's loop",
    );
}
