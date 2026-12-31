use crate::{CallbackCalls, Lease};
use verbatim_model::objects::MsaaIds;
use verbatim_model::{Pid, WindowHandle};
use verbatim_protocol::peer::{AppFailure, FailureCode, NAMED};
use verbatim_reader_rules::answers::{Api, failure, new_value};
use verbatim_reader_rules::platform::{
    Ancestor, CallError, GoneBy, ReadsBy, Runs, Value, WindowReads, Windows,
};
use verbatim_win32::threads::{Mta, Sta};
use verbatim_windows_calls::api::Recorded;

use super::{WinPlatform, end, worker};

/// The client object of the desktop's window, which every session has.
fn desktop_client() -> MsaaIds {
    use verbatim_model::objects::objid::CLIENT as OBJID_CLIENT;
    MsaaIds {
        window: verbatim_win32::window::desktop_window()
            .and_then(WindowHandle::new)
            .expect("the desktop"),
        object: OBJID_CLIENT,
        child: 0,
    }
}

/// Runs `test` with a platform, on a thread of its own in the apartment.
fn on_a_platform(test: impl FnOnce(&mut WinPlatform) + Send + 'static) {
    std::thread::spawn(move || {
        let sta = Sta::join().expect("the apartment");
        let (lease, leased) = Lease::new();
        let mut platform = worker(
            sta,
            Runs::Outpost(ReadsBy::Programs),
            leased,
            verbatim_recording::recorder::unrecorded(),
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

/// What Windows gives for a handle that names no window, and for a process
/// no one has, is the trait's `None`.
#[test]
fn a_miss_of_windows_is_none() {
    on_a_platform(|platform| {
        let none = WindowHandle::of::<0x7FFF_FFF1>();
        assert!(matches!(platform.window(none), Ok(None)));
        for which in [Ancestor::Parent, Ancestor::Root, Ancestor::RootOwner] {
            assert_eq!(platform.ancestor(none, which), Ok(None));
        }
        // Process ids are multiples of four.
        assert_eq!(platform.program(Pid::of::<3>()), Ok(None));
        assert_eq!(platform.hung(none), Ok(false));
    });
}

/// This process runs, by the name of the test binary.
#[test]
fn a_running_process_is_told_by_its_executable() {
    on_a_platform(|platform| {
        let pid = Pid::known(std::process::id()).expect("this process");
        let program = platform.program(pid).expect("a live read misses nothing");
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

/// Once the root lets go of a worker's lease, each counted call the worker
/// would make is refused, not made, and the platform says so, never that
/// the object is gone or failed.
#[test]
fn a_call_of_an_abandoned_worker_is_refused() {
    std::thread::spawn(|| {
        let sta = Sta::join().expect("the apartment");
        let (lease, leased) = Lease::new();
        let mut platform = worker(
            sta,
            Runs::Outpost(ReadsBy::Calls),
            leased,
            verbatim_recording::recorder::unrecorded(),
        )
        .expect("a client");
        drop(lease);
        let platform = &mut platform;
        assert_eq!(
            platform.object(desktop_client()).map(drop),
            Err(CallError::Refused)
        );
        assert_eq!(
            platform
                .connecting()
                .expect("an outpost\'s")
                .focused(&[])
                .map(drop),
            Err(CallError::Refused)
        );
        let desktop = verbatim_win32::window::desktop_window()
            .and_then(WindowHandle::new)
            .expect("the desktop");
        assert_eq!(
            platform
                .connecting()
                .expect("an outpost\'s")
                .window_element(desktop, &[])
                .map(drop),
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
    let told = FailureCode::try_from(gone).expect("a failure");
    assert_eq!(failure(UIA, gone), CallError::Gone(GoneBy::Answer(told)));
    assert_eq!(failure(UIA, E_ACCESSDENIED.0), code(E_ACCESSDENIED));
    let timeout = UIA_E_TIMEOUT.cast_signed();
    assert_eq!(
        failure(UIA, timeout),
        CallError::Failed(AppFailure::TimedOut)
    );
}

/// The mean time of `work` over 20,000 runs after 1,000 to warm up.
fn mean(mut work: impl FnMut()) -> std::time::Duration {
    for _ in 0..1_000 {
        work();
    }
    #[expect(clippy::disallowed_methods, reason = "it measures the calls' own cost")]
    let started = std::time::Instant::now();
    for _ in 0..20_000 {
        work();
    }
    started.elapsed() / 20_000
}

/// Measures the local calls a UI Automation callback makes for an event of
/// a followed element, on an application's window: the foreground thread's
/// focus window, or else the foreground window. They are making the
/// callback's API, the follow's window's acceptance facts, the
/// sender's own window's hang check and its process's read.
/// It needs the
/// desktop, with another process's window in front, so it is ignored; run
/// it in a release build with `cargo test --release -p
/// verbatim-reader-windows --lib -- --ignored --nocapture
/// measure_a_followed_events_local_calls`.
#[test]
#[ignore = "needs the desktop, with another process's window in front"]
fn measure_a_followed_events_local_calls() {
    use std::hint::black_box;
    use verbatim_reader_rules::event::acceptance;

    std::thread::spawn(|| {
        let mta = Mta::join().expect("the apartment");
        let made = |mta| {
            let recorder = verbatim_recording::recorder::unrecorded();
            Recorded::new(CallbackCalls::new(mta), recorder)
        };
        let mut api = made(mta);
        let mut reads = WindowReads::new(&mut api);
        let front = verbatim_win32::window::gui_thread(verbatim_win32::window::GuiOf::Foreground)
            .and_then(|thread| thread.focus)
            .or_else(verbatim_win32::window::foreground_window_handle)
            .expect("a window in front");
        let window = WindowHandle::new(front).expect("a window in front");
        let facts = match reads.window(window) {
            Ok(facts) => facts.expect("a window in front"),
            Err(never) => match never {},
        };
        let verbatim_model::window::ServingProcess::Process(process) = facts.process else {
            panic!("its process is read: {:?}", facts.process);
        };
        assert_ne!(
            process,
            Pid::known(std::process::id()).expect("this process"),
            "the window in front is the test's"
        );
        let made = mean(|| {
            let made = made(Mta::join().expect("the apartment"));
            black_box(&made);
            made.into_api().end().leave();
        });
        let accepted = mean(|| drop(black_box(acceptance(&mut reads, window))));
        let hung = mean(|| {
            black_box(reads.hung(window));
        });
        let running = mean(|| drop(black_box(reads.program(process))));
        println!(
            "a window of class {:?}: API made {made:?}, acceptance {accepted:?}, \
             hang check {hung:?}, process read {running:?}",
            facts.raw.class.name()
        );
        api.into_api().end().leave();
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
    use verbatim_model::objects::objid::WINDOW as OBJID_WINDOW;
    on_a_platform(|platform| {
        let desktop = platform.object(desktop_client()).expect("the desktop");
        let children = platform.object_children(&desktop).expect("its children");
        let child = children.first().expect("a top-level window");
        let address = platform
            .object_address(child)
            .expect("a live read misses nothing")
            .expect("a window object's identity");
        assert_eq!(address.object, OBJID_WINDOW);
        assert_eq!(
            platform.object_ids(child).map(|ids| ids.event),
            Ok(Some(address))
        );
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
        // the application, then its string, then the ask for its
        // `IAccessible2`, as NVDA's `normalizeIAccessible` asks of an object
        // at child 0: one call each. The query for `IAccessible` on the
        // parent `accParent` answered is local.
        assert_eq!(
            platform.take_counts().msaa,
            4,
            "the parent read with its identity"
        );
        assert!(
            platform
                .object_identity(&parent)
                .is_ok_and(|identity| identity.is_some()),
            "an identity"
        );
        assert!(
            platform
                .object_ids(&parent)
                .is_ok_and(|ids| ids.event.is_some())
        );
        assert_eq!(
            platform.take_counts().msaa,
            0,
            "its key and its ids, from that read"
        );
    });
}

/// Each worker's gate is its own: once the root lets go of one worker's
/// lease, another's calls on the same thread are still made, before the
/// refused worker is dropped and after.
#[test]
fn an_abandoned_worker_refuses_no_other_workers_call() {
    std::thread::spawn(|| {
        let new = || {
            let (lease, leased) = Lease::new();
            let platform = worker(
                Sta::join().expect("the apartment"),
                Runs::Outpost(ReadsBy::Calls),
                leased,
                verbatim_recording::recorder::unrecorded(),
            )
            .expect("a client");
            (lease, platform)
        };
        let (let_go, mut abandoned) = new();
        let (_held, mut other) = new();
        drop(let_go);
        assert_eq!(
            abandoned.object(desktop_client()).map(drop),
            Err(CallError::Refused)
        );
        assert_eq!(other.object(desktop_client()).map(drop), Ok(()));
        drop(abandoned);
        assert_eq!(other.object(desktop_client()).map(drop), Ok(()));
        assert!(!other.take_counts().is_empty());
    })
    .join()
    .expect("the platforms' thread");
}
