use std::sync::Arc;

use verbatim_model::peer::MsaaIds;
use verbatim_model::peer::{AppFailure, FailureCode, NAMED};
use verbatim_model::{DEFECT_TARGET, Pid, WindowHandle};
use verbatim_reader_rules_rewrite::platform::{Ancestor, CallError, Platform, Value, Windows};
use verbatim_uia::Variant;
use verbatim_win32::calls;
use verbatim_win32::threads::Mta;

use super::{CallsOnly, UIA, WinPlatform, failure, value_of, window_facts_raw};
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
        let mut platform = WinPlatform::new(mta, CallsOnly).expect("a client");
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
    let unreadable = Err(AppFailure::Unreadable);
    assert_eq!(value_of(Variant::Other(7)), unreadable);
}

/// Windows' 0 for no window, and a process no one has, are the trait's
/// `None` (`docs/roadmap/skeleton.md`, the `verbatim-win32` entry).
#[test]
fn a_miss_of_windows_is_none() {
    on_a_platform(|platform| {
        let none = WindowHandle(0);
        assert!(platform.window(none).is_none());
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

/// A message that is not one of integers is never sent: asking for one is
/// the reader's defect.
#[test]
fn a_message_that_is_not_of_integers_is_not_sent() {
    const WM_GETTEXT: u32 = 0x000d;
    on_a_platform(|platform| {
        let desktop = WindowHandle::from(verbatim_win32::window::desktop_window());
        assert_eq!(
            platform.message(desktop, WM_GETTEXT, 0, 0),
            Err(CallError::Defect)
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

/// Each code the logs name is the number of Windows' own constant of that
/// name, so a typed number cannot drift from the headers.
#[test]
fn each_named_code_is_windows_own() {
    use windows::Win32::Foundation as F;
    use windows::Win32::UI::Accessibility as A;
    let hresults = [
        ("E_ABORT", F::E_ABORT),
        ("E_ACCESSDENIED", F::E_ACCESSDENIED),
        ("E_FAIL", F::E_FAIL),
        ("E_INVALIDARG", F::E_INVALIDARG),
        ("E_NOINTERFACE", F::E_NOINTERFACE),
        ("E_NOTIMPL", F::E_NOTIMPL),
        ("CO_E_OBJNOTCONNECTED", F::CO_E_OBJNOTCONNECTED),
        ("RPC_E_CALL_CANCELED", F::RPC_E_CALL_CANCELED),
        ("RPC_E_CALL_REJECTED", F::RPC_E_CALL_REJECTED),
        ("RPC_E_DISCONNECTED", F::RPC_E_DISCONNECTED),
        ("RPC_E_SERVER_DIED", F::RPC_E_SERVER_DIED),
        ("RPC_E_SERVER_DIED_DNE", F::RPC_E_SERVER_DIED_DNE),
        // The RPC status constants are in a module the workspace's
        // `windows` features leave out: their Win32 numbers are typed, and
        // only their `HRESULT` form is checked.
        ("RPC_S_CALL_FAILED", F::WIN32_ERROR(1726).to_hresult()),
        ("RPC_S_CALL_FAILED_DNE", F::WIN32_ERROR(1727).to_hresult()),
        (
            "RPC_S_SERVER_UNAVAILABLE",
            F::WIN32_ERROR(1722).to_hresult(),
        ),
        ("ERROR_TIMEOUT", F::ERROR_TIMEOUT.to_hresult()),
    ];
    let uia = [
        ("UIA_E_TIMEOUT", A::UIA_E_TIMEOUT),
        ("UIA_E_ELEMENTNOTAVAILABLE", A::UIA_E_ELEMENTNOTAVAILABLE),
    ];
    let windows: Vec<(i32, &str)> = hresults
        .into_iter()
        .map(|(name, code)| (code.0, name))
        .chain(uia.map(|(name, code)| (code.cast_signed(), name)))
        .collect();
    for (code, name) in NAMED {
        let own = windows.iter().find(|(_, own)| own == name);
        assert_eq!(own, Some(&(*code, *name)), "{name}");
    }
    assert_eq!(NAMED.len(), windows.len(), "a constant is not in the list");
}

/// The gate's `E_ABORT` is a refusal only once this thread's gate is dead,
/// since an application may answer `E_ABORT` itself; an element gone is
/// gone; any other failure is the application's, by its code.
#[test]
fn an_abort_is_a_refusal_only_from_a_dead_gate() {
    use windows::Win32::Foundation::{E_ABORT, E_ACCESSDENIED};
    use windows::Win32::UI::Accessibility::{UIA_E_ELEMENTNOTAVAILABLE, UIA_E_TIMEOUT};
    let error = |code: i32| windows::core::Error::from_hresult(windows::core::HRESULT(code));
    let code = |code: windows::core::HRESULT| {
        let code = FailureCode::try_from(code.0).expect("a failure");
        CallError::Failed(AppFailure::Code(code))
    };
    std::thread::spawn(move || {
        let abort = error(E_ABORT.0);
        // No gate, as a callback thread has none.
        assert_eq!(failure(UIA, &abort), code(E_ABORT));
        let (lease, leased) = Lease::new();
        calls::install(Arc::new(leased));
        assert_eq!(failure(UIA, &abort), code(E_ABORT), "a live gate");
        drop(lease);
        assert_eq!(failure(UIA, &abort), CallError::Refused);
        // A dead gate's thread may still meet another failure.
        let gone = error(UIA_E_ELEMENTNOTAVAILABLE.cast_signed());
        assert_eq!(failure(UIA, &gone), CallError::Gone);
        let denied = error(E_ACCESSDENIED.0);
        assert_eq!(failure(UIA, &denied), code(E_ACCESSDENIED));
        let timeout = error(UIA_E_TIMEOUT.cast_signed());
        assert_eq!(
            failure(UIA, &timeout),
            CallError::Failed(AppFailure::TimedOut)
        );
        calls::uninstall();
    })
    .join()
    .expect("the gated thread");
}

/// Counts the lines logged on the defect target and elsewhere.
#[derive(Default)]
struct Counted {
    defects: std::sync::atomic::AtomicUsize,
    others: std::sync::atomic::AtomicUsize,
}

impl Counted {
    fn counts(&self) -> (usize, usize) {
        use std::sync::atomic::Ordering::Relaxed;
        (self.defects.load(Relaxed), self.others.load(Relaxed))
    }
}

impl tracing::Subscriber for Counted {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        use std::sync::atomic::Ordering::Relaxed;
        let count = if event.metadata().target() == DEFECT_TARGET {
            &self.defects
        } else {
            &self.others
        };
        count.fetch_add(1, Relaxed);
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

/// Asking the refusing gate of a thread that must stay responsive whether
/// it is dead, as the decode does, writes no line; a call it refuses
/// writes one defect line.
#[test]
fn the_refusing_gate_logs_a_refusal_once() {
    std::thread::spawn(|| {
        calls::install(Arc::new(crate::events::Refusing));
        let lines = Arc::new(Counted::default());
        tracing::subscriber::with_default(Arc::clone(&lines), || {
            assert!(calls::abandoned());
            assert_eq!(lines.counts(), (0, 0), "asking logs nothing");
            assert!(calls::check().is_err());
            assert_eq!(lines.counts(), (1, 0), "a refusal logs one defect");
        });
        calls::uninstall();
    })
    .join()
    .expect("the gated thread");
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
        let hearing = Hearing::<()>::new(&mta, Arc::new(|()| {})).expect("a shared client");
        let mut platform = WinPlatform::shared(mta, &hearing, CallsOnly);
        let front = verbatim_win32::window::gui_thread(verbatim_win32::window::GuiOf::Foreground)
            .and_then(|thread| thread.focus)
            .or_else(verbatim_win32::window::foreground_window_handle)
            .expect("a window in front");
        let window = WindowHandle::from(front);
        let facts = platform.window(window).expect("a window in front");
        let verbatim_model::peer::window::ServingProcess::Process(process) = facts.process else {
            panic!("its process is read: {:?}", facts.process);
        };
        assert_ne!(
            process,
            Pid(std::process::id()),
            "the window in front is the test's"
        );
        let made = mean(|| {
            let mta = Mta::join().expect("the apartment");
            let made = WinPlatform::shared(mta, &hearing, CallsOnly);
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

/// An object reached from another, with no event, is named by the address
/// its identity string gives, as NVDA's object built with no event takes
/// its ids from `IAccIdentity` (`NVDAObjects/IAccessible/__init__.py` 799
/// to 808), so that a later event at that address is its duplicate: the
/// desktop's children, the window objects of the top-level windows, each
/// named at its window's object.
#[test]
fn a_reached_object_is_named_by_its_identitys_address() {
    const OBJID_WINDOW: i32 = 0;
    on_a_platform(|platform| {
        let desktop = platform.object(desktop_client()).expect("the desktop");
        let children = platform.object_children(&desktop).expect("its children");
        let child = children.first().expect("a top-level window");
        let address = platform
            .object_address(child)
            .expect("a window object's identity");
        assert_eq!(address.object, OBJID_WINDOW);
        assert_eq!(platform.object_ids(child).event, Some(address));
    });
}

/// A reached object's identity string is read once, as it is reached:
/// the `accFocus` chain's key and its event ids both take that read.
#[test]
fn a_reached_objects_identity_is_read_once_for_its_key_and_its_ids() {
    on_a_platform(|platform| {
        let desktop = platform.object(desktop_client()).expect("the desktop");
        let children = platform.object_children(&desktop).expect("its children");
        let child = children.first().expect("a top-level window");
        let _ = calls::take();
        let parent = platform.object_parent(child).expect("its parent");
        let parent = parent.expect("a top-level window has a parent");
        // `accParent` and its `QueryInterface`, then `QueryInterface` for
        // `IAccIdentity` and `GetIdentityString`.
        assert_eq!(calls::take().msaa, 4, "the parent read with its identity");
        assert!(platform.object_identity(&parent).is_some(), "an identity");
        assert!(platform.object_ids(&parent).event.is_some());
        assert_eq!(calls::take().msaa, 0, "its key and its ids, from that read");
    });
}

/// A window's facts are written with its serving process and its thread
/// as numbers, the process null for a console host that could not be
/// read, never as text.
#[test]
fn window_facts_are_written_as_numbers() {
    use verbatim_model::peer::ThreadId;
    use verbatim_model::peer::window::ServingProcess;
    use verbatim_reader_rules_rewrite::platform::WindowFacts;
    use verbatim_recording::raw::Raw;
    let facts = |process| WindowFacts {
        class: "Edit".to_owned(),
        process,
        program: Pid(12),
        thread: ThreadId::new(34).expect("a thread"),
        visible: true,
        topmost: false,
        style: verbatim_reader_rules_rewrite::platform::Style(0x0008_0000),
    };
    let parts = |facts: &WindowFacts| {
        let raw = window_facts_raw(facts);
        let Raw::List(parts) = raw else {
            panic!("the facts are a list: {raw:?}");
        };
        parts
    };
    let served = parts(&facts(ServingProcess::Process(Pid(56))));
    assert_eq!(served[1..4], [Raw::Uint(56), Raw::Uint(12), Raw::Uint(34)]);
    let console = parts(&facts(ServingProcess::UnreadConsole));
    assert_eq!(console[1], Raw::Null);
}
