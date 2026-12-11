use std::sync::Arc;

use crate::{Charge, Lease};
use verbatim_model::objects::MsaaIds;
use verbatim_model::{DEFECT_TARGET, Pid, WindowHandle};
use verbatim_protocol::peer::{AppFailure, FailureCode, NAMED};
use verbatim_reader_rules_rewrite::answers::{Api, failure, new_value};
use verbatim_reader_rules_rewrite::platform::{Ancestor, CallError, ReadsBy, Runs, Value, Windows};
use verbatim_win32::threads::Mta;

use super::{WinPlatform, end, shared, worker};
use crate::reader::events::Hearing;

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
fn on_a_platform(test: impl FnOnce(&mut WinPlatform) + Send + 'static) {
    std::thread::spawn(move || {
        let mta = Mta::join().expect("the apartment");
        let (lease, leased) = Lease::new();
        let mut platform = worker(
            mta,
            Runs::Outpost(ReadsBy::Programs),
            leased,
            &verbatim_protocol::api::UNRECORDED,
        )
        .expect("a client");
        test(&mut platform);
        end(platform).leave();
        drop(lease);
    })
    .join()
    .expect("the platform's thread");
}

/// Each `VARIANT` the readers read is the platform's value, by the raw
/// form `Live` answers and the shared parse, and another type fails the
/// read rather than standing for one; the sentinels and arrays are
/// `verbatim-uia`'s raw form's tests.
#[test]
fn a_variant_is_the_platforms_value_or_a_failed_read() {
    use windows::Win32::System::Variant::VARIANT;
    let value = |variant: &VARIANT| new_value(&verbatim_uia::raw_variant(variant));
    let unreadable = Err(AppFailure::Unreadable);
    assert_eq!(value(&VARIANT::default()), Ok(Value::Absent));
    assert_eq!(value(&VARIANT::from(true)), Ok(Value::Bool(true)));
    assert_eq!(value(&VARIANT::from(-4i32)), Ok(Value::I4(-4)));
    assert_eq!(value(&VARIANT::from(0.5f64)), Ok(Value::R8(0.5)));
    assert_eq!(
        value(&VARIANT::from(windows::core::BSTR::new())),
        Ok(Value::Text(String::new()))
    );
    // An unsigned integer, a type no reader reads.
    assert_eq!(value(&VARIANT::from(7u32)), unreadable);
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
        let Some(verbatim_protocol::peer::Program {
            key: verbatim_protocol::peer::ProcessKey::Run(run),
            name: verbatim_protocol::peer::AppName::Read(read),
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

/// Once the root lets go of a worker's lease, each counted call the worker
/// would make is refused, not made, and the platform says so, never that
/// the object is gone or failed.
#[test]
fn a_call_of_an_abandoned_worker_is_refused() {
    std::thread::spawn(|| {
        let mta = Mta::join().expect("the apartment");
        let (lease, leased) = Lease::new();
        let mut platform = worker(
            mta,
            Runs::Outpost(ReadsBy::Calls),
            leased,
            &verbatim_protocol::api::UNRECORDED,
        )
        .expect("a client");
        drop(lease);
        let platform = &mut platform;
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
        assert!(platform.take_counts().is_empty());
    })
    .join()
    .expect("the platform's thread");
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

/// A failed call's code decodes by Windows' own constants: an element
/// gone is gone, and any other failure is the application's, by its code,
/// an `E_ABORT` included, since the gate refuses before a call and never by
/// its answer.
#[test]
fn a_failure_decodes_by_windows_own_codes() {
    use windows::Win32::Foundation::{E_ABORT, E_ACCESSDENIED};
    use windows::Win32::UI::Accessibility::{UIA_E_ELEMENTNOTAVAILABLE, UIA_E_TIMEOUT};
    const UIA: Api = Api::Uia;
    let code = |code: windows::core::HRESULT| {
        let code = FailureCode::try_from(code.0).expect("a failure");
        CallError::Failed(AppFailure::Code(code))
    };
    assert_eq!(failure(UIA, E_ABORT.0), code(E_ABORT));
    let gone = UIA_E_ELEMENTNOTAVAILABLE.cast_signed();
    assert_eq!(failure(UIA, gone), CallError::Gone);
    assert_eq!(failure(UIA, E_ACCESSDENIED.0), code(E_ACCESSDENIED));
    let timeout = UIA_E_TIMEOUT.cast_signed();
    assert_eq!(
        failure(UIA, timeout),
        CallError::Failed(AppFailure::TimedOut)
    );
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

/// The hook thread's gate refuses its first counted call, writing one
/// defect line, and every later one without asking again; a call made in
/// this process passes, uncounted, and writes nothing.
#[test]
fn the_refusing_gate_logs_a_refusal_once() {
    std::thread::spawn(|| {
        let mta = Mta::join().expect("the apartment");
        let uia = verbatim_uia::Uia::new().expect("a client");
        let mut platform = shared(
            mta,
            uia,
            Charge::Refusing,
            &verbatim_protocol::api::UNRECORDED,
        );
        let lines = Arc::new(Counted::default());
        tracing::subscriber::with_default(Arc::clone(&lines), || {
            let desktop = WindowHandle::from(verbatim_win32::window::desktop_window());
            assert_eq!(platform.window(desktop).map(|_| ()), Some(()));
            assert_eq!(lines.counts(), (0, 0), "a window's read asks no gate");
            assert_eq!(
                platform.object(desktop_client()).map(drop),
                Err(CallError::Refused)
            );
            assert_eq!(lines.counts(), (1, 0), "a refusal logs one defect");
            assert_eq!(platform.focused(&[]).map(drop), Err(CallError::Refused));
            assert_eq!(lines.counts(), (1, 0), "the gate is asked once");
        });
        assert!(platform.take_counts().is_empty());
        end(platform).leave();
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
        let hearing = Hearing::<()>::new(
            &mta,
            Arc::new(|()| {}),
            (
                verbatim_recording::recorder::unrecorded(),
                &verbatim_protocol::api::UNRECORDED,
            ),
        )
        .expect("a shared client");
        let uia = hearing.client(&mta);
        let mut platform = shared(
            mta,
            uia,
            Charge::Unleased,
            &verbatim_protocol::api::UNRECORDED,
        );
        let front = verbatim_win32::window::gui_thread(verbatim_win32::window::GuiOf::Foreground)
            .and_then(|thread| thread.focus)
            .or_else(verbatim_win32::window::foreground_window_handle)
            .expect("a window in front");
        let window = WindowHandle::from(front);
        let facts = platform.window(window).expect("a window in front");
        let verbatim_protocol::peer::window::ServingProcess::Process(process) = facts.process
        else {
            panic!("its process is read: {:?}", facts.process);
        };
        assert_ne!(
            process,
            Pid(std::process::id()),
            "the window in front is the test's"
        );
        let made = mean(|| {
            let mta = Mta::join().expect("the apartment");
            let uia = hearing.client(&mta);
            let made = shared(
                mta,
                uia,
                Charge::Unleased,
                &verbatim_protocol::api::UNRECORDED,
            );
            black_box(&made);
            end(made).leave();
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
        end(platform).leave();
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
        let _ = platform.take_counts();
        let parent = platform.object_parent(child).expect("its parent");
        let parent = parent.expect("a top-level window has a parent");
        // `accParent`, then the query for `IAccIdentity`, which crosses into
        // the application, then its string: one call each. The query for
        // `IAccessible` on the parent `accParent` answered is local
        // (`books/dev/src/reference/performance.md`, "What counts as a
        // call").
        assert_eq!(
            platform.take_counts().msaa,
            3,
            "the parent read with its identity"
        );
        assert!(platform.object_identity(&parent).is_some(), "an identity");
        assert!(platform.object_ids(&parent).event.is_some());
        assert_eq!(
            platform.take_counts().msaa,
            0,
            "its key and its ids, from that read"
        );
    });
}
