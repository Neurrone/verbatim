//! The watch over real processes, its capture given as a value: one that never
//! returns, one that outlasts its child, and children that ask in every order
//! and write any page.

use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use verbatim_protocol::peer::end::TERMINATED_BOUND;

use super::*;
use crate::ExitRead;
use crate::crash::CrashReason;
use crate::launch::{JobEnd, create_job, spawn_listed};

/// How long a test waits for what must come.
const BOUND: Duration = Duration::from_secs(30);

/// A process in a job as a reader's is, with two more handles of it.
fn target() -> ((ProcessHandle, OwnedHandle, Pid), ProcessHandle) {
    let job = create_job(JobEnd::Kept).expect("a job");
    let system = std::env::var("SystemRoot").expect("SystemRoot");
    let line = format!(r"{system}\System32\PING.EXE -n 120 127.0.0.1");
    let flags = windows::Win32::System::Threading::CREATE_NO_WINDOW;
    // Windows refuses an empty list of handles to inherit.
    let inherited = crate::signal::Signal::new().expect("an event");
    let inherited = [crate::raw(inherited.handle())];
    let spawned =
        spawn_listed(line.as_ref(), Some(&job), &inherited, None, flags).expect("started");
    let pid = Pid::known(spawned.pid).expect("a process id");
    // SAFETY: the handle just made, owned by nothing else.
    let process = unsafe {
        <OwnedHandle as std::os::windows::io::FromRawHandle>::from_raw_handle(spawned.process.0)
    };
    let process = verbatim_win32::process::QueryHandle::from(process);
    let watched = process.try_clone().expect("a second handle");
    ((process.into(), job, pid), watched.into())
}

/// A held capture, what tells that it was reached and what lets it go.
type Held = (
    Box<dyn Fn(&ProcessHandle, u32) -> Result<Snapshot, u32> + Send + Sync>,
    Receiver<()>,
    Sender<()>,
);

/// A capture that says it was reached, then waits for `go`'s drop.
fn held(snapshots: bool) -> Held {
    let (reach, reached) = channel();
    let (go, gone) = channel::<()>();
    let gone = Mutex::new(gone);
    let capture = Box::new(move |process: &ProcessHandle, pid: u32| {
        let snapshot = if snapshots {
            Snapshot::capture(process, pid)
        } else {
            Err(0)
        };
        let _ = reach.send(());
        let _ = gone.lock().expect("one callback").recv();
        snapshot
    });
    (capture, reached, go)
}

/// The watch of a hung child whose capture does not return until the sender
/// is dropped.
pub(in crate::crash) fn stuck() -> (CrashWatch, Sender<()>) {
    let (child, _process) = target();
    let (capture, reached, go) = held(false);
    let watch = CrashWatch::start(CrashLink::new().expect("a link"), child, capture);
    let watch = watch.expect("a watch");
    watch.end_hung().expect("the end begins");
    reached.recv_timeout(BOUND).expect("the capture begins");
    (watch, go)
}

/// Waits for `process` to end, and gives its exit code.
fn code(process: &ProcessHandle) -> u32 {
    assert!(process.wait_exit(BOUND).expect("the wait"), "it ends");
    let exit = process.exit();
    let ExitRead::Exited(code) = exit else {
        panic!("{exit:?}");
    };
    code
}

/// A capture that never returns holds up neither the hung child's end, which
/// comes within its limit, nor whoever takes the snapshot.
#[test]
fn a_stuck_capture_holds_up_neither_the_childs_end_nor_the_dump() {
    let (child, process) = target();
    let (capture, reached, go) = held(false);
    let watch = CrashWatch::start(CrashLink::new().expect("a link"), child, capture);
    let watch = watch.expect("a watch");
    // Dropped before the watch, whose drop waits for the capture.
    let go = go;
    let began = Instant::now();
    watch.end_hung().expect("the end begins");
    reached.recv_timeout(BOUND).expect("the capture begins");
    assert_eq!(code(&process), ENDED_BY_CORE);
    let took = began.elapsed();
    assert!(took < SNAPSHOT_LIMIT + TERMINATED_BOUND, "{took:?}");
    let missed = watch.resolve().expect_err("no snapshot comes");
    assert!(missed.to_string().contains("did not come"), "{missed}");
    drop(go);
}

/// A hung child that ends itself while it is snapshotted still leaves its
/// snapshot, and its end of an empty job is no failure.
#[test]
fn a_hung_child_that_ends_during_its_snapshot_leaves_it() {
    let (child, process) = target();
    let (capture, reached, go) = held(true);
    let watch = CrashWatch::start(CrashLink::new().expect("a link"), child, capture);
    let watch = watch.expect("a watch");
    // Dropped before the watch, whose drop waits for the capture.
    let go = go;
    watch.end_hung().expect("the end begins");
    reached.recv_timeout(BOUND).expect("the snapshot is taken");
    watch.child.process.terminate(0).expect("it ends");
    assert_eq!(code(&process), 0);
    assert_eq!(watch.asked(), Asked::Unrecorded);
    drop(go);
    let (_snapshot, record) = watch.resolve().expect("the snapshot");
    assert_eq!(record, None);
}

/// A child that asked before its watch was armed is snapshotted, with the
/// record it wrote; and one that asks and stays is ended.
#[test]
fn a_child_that_asked_before_its_watch_is_snapshotted_and_ended_if_it_stays() {
    let (child, process) = target();
    let link = CrashLink::new().expect("a link");
    link.page().write(7, CrashReason::Panicked);
    link.asked().set().expect("asked");
    let watch = CrashWatch::start(link, child, Snapshot::capture).expect("a watch");
    assert_eq!(watch.asked(), Asked::Crashed);
    assert_eq!(code(&process), ENDED_BY_CORE);
    let (_snapshot, record) = watch.resolve().expect("the snapshot");
    assert_eq!(record.expect("the record").reason, CrashReason::Panicked);
}

/// A page the child did not write whole still leaves its snapshot, with no
/// record.
#[test]
fn a_child_that_wrote_a_bad_record_is_snapshotted_without_it() {
    let (child, process) = target();
    let link = CrashLink::new().expect("a link");
    link.page().write(0, CrashReason::Panicked);
    link.asked().set().expect("asked");
    let watch = CrashWatch::start(link, child, Snapshot::capture).expect("a watch");
    let asked = watch.asked();
    let (_snapshot, record) = watch.resolve().expect("the snapshot");
    assert_eq!((asked, record), (Asked::Unrecorded, None));
    process.terminate(1).expect("it ends");
}

/// A child that is unwanted is ended without an ask.
#[test]
fn a_child_not_asked_of_has_no_snapshot() {
    let (child, process) = target();
    let watch = CrashWatch::start(CrashLink::new().expect("a link"), child, Snapshot::capture);
    let watch = watch.expect("a watch");
    process.terminate(1).expect("it ends");
    assert_eq!(code(&process), 1);
    assert_eq!(watch.asked(), Asked::No);
}
