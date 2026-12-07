use std::sync::Arc;

use verbatim_model::request::MsaaIds;
use verbatim_model::{Pid, WindowHandle};
use verbatim_reader_rules_rewrite::platform::{Ancestor, CallError, Platform, Value};
use verbatim_uia::{Mta, Variant};
use verbatim_win32::calls;

use super::{CallsOnly, WinPlatform, value_of};
use crate::events::Hearing;
use crate::worker::Lease;

/// The client object of the desktop's window, which every session has.
fn desktop_client() -> MsaaIds {
    const OBJID_CLIENT: i32 = -4;
    MsaaIds {
        window: WindowHandle::from(verbatim_win32::window::desktop_window()),
        object: OBJID_CLIENT,
        child: 0,
    }
}

/// Runs `test` with a platform, on a thread of its own in the apartment.
fn on_a_platform(test: impl FnOnce(&mut WinPlatform<CallsOnly>) + Send + 'static) {
    std::thread::spawn(move || {
        let mta = Mta::join().expect("the apartment");
        let hearing = Hearing::new(&mta, Arc::new(|_| {})).expect("a shared client");
        let mut platform = WinPlatform::new(mta, CallsOnly, hearing).expect("a client");
        test(&mut platform);
        platform.end().leave();
    })
    .join()
    .expect("the platform's thread");
}

/// Each `VARIANT` the readers read is the trait's value; the "not
/// supported" sentinel is no value, and an object or another type fails the
/// read rather than standing for one.
#[test]
fn a_variant_is_the_traits_value_or_a_failed_read() {
    assert_eq!(value_of(Variant::Empty), Ok(Value::Absent));
    assert_eq!(value_of(Variant::NotSupported), Ok(Value::Absent));
    assert_eq!(value_of(Variant::Mixed), Ok(Value::Mixed));
    assert_eq!(value_of(Variant::Bool(true)), Ok(Value::Bool(true)));
    assert_eq!(value_of(Variant::I4(-4)), Ok(Value::I4(-4)));
    assert_eq!(value_of(Variant::R8(0.5)), Ok(Value::R8(0.5)));
    assert_eq!(
        value_of(Variant::Text(String::new())),
        Ok(Value::Text(String::new()))
    );
    assert_eq!(
        value_of(Variant::I4s(vec![42, 7])),
        Ok(Value::I4s(vec![42, 7]))
    );
    assert_eq!(value_of(Variant::R8s(vec![1.5])), Ok(Value::R8s(vec![1.5])));
    // VT_DATE.
    assert_eq!(value_of(Variant::Other(7)), Err(CallError::Failed));
}

/// Windows' 0 for no window, and a process no one has, are the trait's
/// `None` (`docs/roadmap/skeleton.md`, the `verbatim-win32` entry).
#[test]
fn a_miss_of_windows_is_none() {
    on_a_platform(|platform| {
        let none = WindowHandle(0);
        assert_eq!(platform.window(none), None);
        for which in [Ancestor::Parent, Ancestor::Root, Ancestor::RootOwner] {
            assert_eq!(platform.ancestor(none, which), None);
        }
        // Process ids are multiples of four.
        assert_eq!(platform.program(Pid(3)), None);
        assert!(!platform.hung(none));
    });
}

/// This process runs, by the name of the test binary.
#[test]
fn a_running_process_is_told_by_its_executable() {
    on_a_platform(|platform| {
        let pid = Pid(std::process::id());
        let program = platform.program(pid);
        let path = std::env::current_exe().expect("this executable");
        let name = path
            .file_stem()
            .expect("a name")
            .to_string_lossy()
            .to_lowercase();
        let Some(verbatim_model::peer::Program {
            key: verbatim_model::peer::ProcessKey::Run(run),
            name: verbatim_model::peer::AppName::Read(read),
        }) = program
        else {
            panic!("{program:?}");
        };
        assert_eq!((run.pid, read.as_str()), (pid, name.as_str()));
    });
}

/// A message that is not one of integers is never sent.
#[test]
fn a_message_that_is_not_of_integers_is_not_sent() {
    const WM_GETTEXT: u32 = 0x000d;
    on_a_platform(|platform| {
        let desktop = WindowHandle::from(verbatim_win32::window::desktop_window());
        assert_eq!(
            platform.message(desktop, WM_GETTEXT, 0, 0),
            Err(CallError::Failed)
        );
    });
}

/// Once the root lets go of a worker's lease, each call the worker would
/// make is refused, not made, and the trait says so, never that the object
/// is gone or failed.
#[test]
fn a_call_of_an_abandoned_worker_is_refused() {
    on_a_platform(|platform| {
        let (lease, leased) = Lease::new();
        calls::install(Arc::new(leased));
        drop(lease);
        let _ = calls::take();
        assert_eq!(
            platform.object(desktop_client()).map(drop),
            Err(CallError::Refused)
        );
        assert_eq!(platform.focused(&[]).map(drop), Err(CallError::Refused));
        let desktop = WindowHandle::from(verbatim_win32::window::desktop_window());
        assert_eq!(
            platform.window_element(desktop, &[]).map(drop),
            Err(CallError::Refused)
        );
        // None was counted: none was made.
        assert!(calls::take().is_empty());
        calls::uninstall();
    });
}

/// The mean time of `work` over 20,000 runs after 1,000 to warm up.
fn mean(mut work: impl FnMut()) -> std::time::Duration {
    for _ in 0..1_000 {
        work();
    }
    let started = std::time::Instant::now();
    for _ in 0..20_000 {
        work();
    }
    started.elapsed() / 20_000
}

/// Measures the local calls a UI Automation callback makes for an event of
/// a followed element, on an application's window: the foreground thread's
/// focus window, or else the foreground window. They are making the
/// callback's platform, the follow's window's acceptance facts, the
/// sender's own window's hang check and its process's read.
/// `books/dev/src/reference/performance.md` holds the figures. It needs the
/// desktop, with another process's window in front, so it is ignored; run
/// it in a release build with `cargo test --release -p
/// verbatim-reader-windows --lib -- --ignored --nocapture
/// measure_a_followed_events_local_calls`.
#[test]
#[ignore = "needs the desktop, with another process's window in front"]
fn measure_a_followed_events_local_calls() {
    use std::hint::black_box;
    use verbatim_reader_rules_rewrite::event::acceptance;

    std::thread::spawn(|| {
        let mta = Mta::join().expect("the apartment");
        let hearing = Hearing::new(&mta, Arc::new(|_| {})).expect("a shared client");
        let mut platform = WinPlatform::shared(mta, hearing.clone(), CallsOnly);
        let front = verbatim_win32::window::gui_thread(0)
            .and_then(|thread| thread.focus)
            .unwrap_or_else(verbatim_win32::window::foreground_window_handle);
        let window = WindowHandle::from(front);
        let facts = platform.window(window).expect("a window in front");
        let process = facts.process.expect("its process");
        assert_ne!(
            process,
            Pid(std::process::id()),
            "the window in front is the test's"
        );
        let made = mean(|| {
            let mta = Mta::join().expect("the apartment");
            let made = WinPlatform::shared(mta, hearing.clone(), CallsOnly);
            black_box(&made);
            made.end().leave();
        });
        let accepted = mean(|| drop(black_box(acceptance(&mut platform, window))));
        let hung = mean(|| {
            black_box(platform.hung(window));
        });
        let running = mean(|| drop(black_box(platform.program(process))));
        println!(
            "a window of class {}: platform made {made:?}, acceptance {accepted:?}, \
             hang check {hung:?}, process read {running:?}",
            facts.class
        );
        platform.end().leave();
    })
    .join()
    .expect("the measuring thread");
}
