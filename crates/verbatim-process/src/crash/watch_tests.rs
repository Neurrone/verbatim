//! The watch over real processes, its capture given as a value: one that never
//! returns, one that outlasts its child, and children that ask in every order,
//! take their ask back and write any page.

use std::os::windows::io::OwnedHandle;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use verbatim_protocol::peer::end::TERMINATED_BOUND;
use verbatim_recording::recorder::unrecorded;

use super::*;
use crate::ExitRead;
use crate::crash::CrashReason;
use crate::launch::{JobEnd, create_job, spawn_listed};

/// How long a test waits for what must come.
const BOUND: Duration = Duration::from_secs(10);

/// A process in a job as a reader's is, with two more handles of it.
fn target() -> ((ProcessHandle, ReaderJob, Pid), ProcessHandle) {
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
    let job = ReaderJob::new(job, pid, Arc::new(|_, _| {}));
    ((process.into(), job, pid), watched.into())
}

/// A held capture, what tells that it was reached and what lets it go.
type Held = (
    Box<dyn FnOnce(&ProcessHandle, u32) -> Result<Snapshot, u32> + Send>,
    Receiver<()>,
    Sender<()>,
);

/// The live capture, with no line written of it.
fn unwritten(process: &ProcessHandle, pid: u32) -> Result<Snapshot, u32> {
    Snapshot::capture(process, pid, unrecorded())
}

/// A capture that says it was reached, then waits for `go`'s drop.
fn held(snapshots: bool) -> Held {
    let (reach, reached) = channel();
    let (go, gone) = channel::<()>();
    let capture = Box::new(move |process: &ProcessHandle, pid: u32| {
        let snapshot = if snapshots {
            Snapshot::capture(process, pid, unrecorded())
        } else {
            Err(0)
        };
        let _ = reach.send(());
        let _ = gone.recv();
        snapshot
    });
    (capture, reached, go)
}

/// What is coming of a hung child whose capture does not return until the
/// sender is dropped.
pub(in crate::crash) fn stuck() -> (Coming, Sender<()>) {
    let (child, _process) = target();
    let (capture, reached, go) = held(false);
    let watch = CrashWatch::start(CrashLink::new().expect("a link"), child, capture);
    let watch = watch.expect("a watch");
    watch.end_hung().expect("the end begins");
    reached.recv_timeout(BOUND).expect("the capture begins");
    (watch.close().expect("Core asked"), go)
}

/// A hung child that Windows will not end is told by its ender, with Windows' code. A
/// pipe stands for its job, which Windows refuses as no job.
#[test]
fn a_hung_child_windows_will_not_end_is_told() {
    use crate::overlapped::{End, Flow, pipe};
    let ((process, job, pid), _watched) = target();
    let (no_job, _other) = pipe(Flow::Outbound, 0, End::Synchronous).expect("a pipe");
    let (tell, told) = channel();
    let refused = Arc::new(move |pid: Pid, error: &io::Error| {
        let _ = tell.send((pid, error.raw_os_error()));
    });
    let child = (process, ReaderJob::new(no_job, pid, refused), pid);
    let capture = |_: &ProcessHandle, _: u32| Err(0);
    let watch = CrashWatch::start(CrashLink::new().expect("a link"), child, capture);
    let watch = watch.expect("a watch");
    watch.end_hung().expect("the end begins");
    assert_eq!(told.recv_timeout(BOUND), Ok((pid, Some(6))));
    job.end(ENDED_BY_CORE).expect("its own job ends it");
}

/// What `act` gives on a thread of its own, which nothing the test holds
/// may keep from answering.
fn unheld<T: Send + 'static>(act: impl FnOnce() -> T + Send + 'static) -> T {
    let (answer, answered) = channel();
    std::thread::spawn(move || answer.send(act()));
    answered
        .recv_timeout(BOUND)
        .expect("it waits for nothing the test holds")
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
    let began = Instant::now();
    watch.end_hung().expect("the end begins");
    reached.recv_timeout(BOUND).expect("the capture begins");
    assert_eq!(code(&process), ENDED_BY_CORE);
    let took = began.elapsed();
    assert!(took < SNAPSHOT_LIMIT + TERMINATED_BOUND, "{took:?}");
    let missed = watch.close().expect("Core asked");
    let missed = missed.resolve().expect_err("no snapshot comes");
    assert!(missed.to_string().contains("did not come"), "{missed}");
    drop(go);
}

/// A hung child that ends itself while it is snapshotted still leaves its
/// snapshot, and its ender, ending an empty job, changes nothing. The ender's
/// work is done here, once the child has ended, so that its limit decides
/// nothing.
#[test]
fn a_hung_child_that_ends_during_its_snapshot_leaves_it() {
    let (child, process) = target();
    let (capture, reached, go) = held(true);
    let watch = CrashWatch::start(CrashLink::new().expect("a link"), child, capture);
    let watch = watch.expect("a watch");
    let child = Arc::clone(&watch.child);
    child.link.asked().set().expect("asked");
    reached.recv_timeout(BOUND).expect("the snapshot is taken");
    process.terminate(0).expect("it ends");
    assert_eq!(code(&process), 0);
    let coming = watch.close().expect("Core asked");
    assert_eq!(coming.asked(), Asked::Unrecorded);
    drop(go);
    let (_snapshot, record) = coming.resolve().expect("the snapshot");
    assert_eq!(record, None);
    child.end_answered();
    assert_eq!(code(&process), 0);
}

/// A child that asks, takes its ask back and exits was asked for all the
/// same; and neither the end of its watch nor a drop of what is coming waits
/// for the capture, which is held until both have returned.
#[test]
fn an_ask_taken_back_is_still_an_ask_and_holds_no_one() {
    for dropped in [true, false] {
        let (child, process) = target();
        let (capture, reached, go) = held(false);
        let link = CrashLink::new().expect("a link");
        link.asked().set().expect("asked");
        let watch = CrashWatch::start(link, child, capture).expect("a watch");
        reached.recv_timeout(BOUND).expect("the capture begins");
        watch.child.link.asked().reset().expect("taken back");
        process.terminate(0).expect("it ends");
        assert_eq!(code(&process), 0);
        if dropped {
            unheld(move || drop(watch));
        } else {
            let asked = unheld(move || watch.close().map(|coming| coming.asked()));
            assert_eq!(asked, Some(Asked::Unrecorded));
        }
        drop(go);
    }
}

/// A watch whose child asked of nothing, and Core neither, has nothing
/// coming, and its later ask is not answered.
#[test]
fn a_watch_closed_before_an_ask_answers_none() {
    let (child, process) = target();
    let (capture, reached, _go) = held(false);
    let watch = CrashWatch::start(CrashLink::new().expect("a link"), child, capture);
    let watch = watch.expect("a watch");
    let child = Arc::clone(&watch.child);
    assert!(watch.close().is_none());
    child.link.asked().set().expect("asked");
    // The capture went with the wait, never called.
    assert_eq!(
        reached.recv_timeout(BOUND),
        Err(RecvTimeoutError::Disconnected)
    );
    process.terminate(1).expect("it ends");
}

/// A drop of a watch, or of what is coming from it, frees no snapshot: the
/// clone of one taken and waiting for the dump thread still runs after it.
#[test]
fn a_drop_frees_no_snapshot() {
    use crate::guardian::job::Access;
    for closed in [false, true] {
        let (child, process) = target();
        let (cloned, clone) = channel();
        let capture = move |process: &ProcessHandle, pid: u32| {
            let snapshot = Snapshot::capture(process, pid, unrecorded())?;
            let _ = cloned.send(snapshot.clone_pid()?);
            Ok(snapshot)
        };
        let link = CrashLink::new().expect("a link");
        link.asked().set().expect("asked");
        let watch = CrashWatch::start(link, child, capture).expect("a watch");
        let clone = clone.recv_timeout(BOUND).expect("a snapshot");
        let clone = ProcessHandle::open(clone, Access::Watch).expect("the clone opens");
        // Set once the snapshot was sent.
        let taken = watch.child.link.taken().wait(BOUND);
        assert!(taken.expect("the wait"), "it is answered");
        if closed {
            drop(watch.close().expect("it was asked"));
        } else {
            drop(watch);
        }
        assert!(matches!(clone.exit(), ExitRead::Running));
        process.terminate(1).expect("it ends");
    }
}

/// A child that asked before its watch was armed is snapshotted, with the
/// record it wrote; and one that asks and stays is ended.
#[test]
fn a_child_that_asked_before_its_watch_is_snapshotted_and_ended_if_it_stays() {
    let (child, process) = target();
    let link = CrashLink::new().expect("a link");
    link.page().write(7, CrashReason::Panicked);
    link.asked().set().expect("asked");
    let watch = CrashWatch::start(link, child, unwritten).expect("a watch");
    assert_eq!(code(&process), ENDED_BY_CORE);
    let coming = watch.close().expect("it asked");
    assert_eq!(coming.asked(), Asked::Crashed);
    let (_snapshot, record) = coming.resolve().expect("the snapshot");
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
    let watch = CrashWatch::start(link, child, unwritten).expect("a watch");
    let coming = watch.close().expect("it asked");
    let asked = coming.asked();
    let (_snapshot, record) = coming.resolve().expect("the snapshot");
    assert_eq!((asked, record), (Asked::Unrecorded, None));
    process.terminate(1).expect("it ends");
}
