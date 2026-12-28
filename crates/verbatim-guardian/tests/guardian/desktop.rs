//! A test run again in a child of this test's executable on a desktop made
//! for it, which holds no window and is never shown: the Verbatim it starts
//! there reads that desktop, whose own window, "Desktop window", has the
//! focus, so what it says and what its readers report do not depend on the
//! machine's desktop, and the user's desktop is left alone. A test whose
//! waits or assertions depend on Verbatim's speech or the focus it reads
//! calls [`on_own_desktop`] first.
//!
//! So does one that waits for a Verbatim to be ready or to quit: with several
//! on one desktop at once, their listeners were held 5 to 10 seconds inside
//! `AddFocusChangedEventHandler`, in which UI Automation sends to the desktop's
//! windows (Claude, 2026-12-24). Left on the machine's own desktop are the tests
//! of its tray, its screen and Low integrity, which run one at a time before the
//! rest (`SERIAL_TESTS` in `xtask/src/ci.rs`), and those with no Verbatim that
//! comes that far.
//!
//! One that needs a window in front replays a
//! committed recording: a desktop that takes no input never has such a window,
//! since `SetForegroundWindow` refuses it there (Claude, 2026-12-24). The tests of
//! the screen's video, on the machine's own desktop, put a window of their own in
//! front of it (`front.rs`).
//!
//! The child's standard output and error go to a file, which the parent
//! gives once the child has ended, with why it failed if it did. The
//! child's waits all end by its [`deadline`], and the child, with every
//! process it starts, is in a job the parent ends at its own limit,
//! [`CHILD_BOUND`], or once the child has ended, and which ends them too
//! if the parent itself is ended.
//!
//! A test that replays its run many times makes only the run there
//! ([`made_on_own_desktop`]) and replays it in the parent ([`replaying`]): the
//! child's limit is for what a run waits on, and seconds of replaying beside
//! other work ran out of it (Claude, 2026-12-28).

use std::convert::Infallible;
use std::ffi::OsString;
use std::os::windows::ffi::OsStrExt as _;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use verbatim_test_temp::TempFolder;
use windows::Win32::Foundation::{FILETIME, GENERIC_ALL, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_WRITE, FILE_SHARE_READ, OPEN_EXISTING,
};
use windows::Win32::System::Console::{STD_ERROR_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, CreateDesktopW, DESKTOP_CONTROL_FLAGS, GetProcessWindowStation,
    GetUserObjectInformationW, UOI_NAME,
};
use windows::Win32::System::Threading::{
    CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, GetExitCodeProcess,
    GetProcessTimes, PROCESS_INFORMATION, ResumeThread, STARTUPINFOW, TerminateProcess,
    WaitForSingleObject,
};
use windows::core::{HSTRING, PCWSTR, PWSTR};

/// Runs the test it is called in alone in a child on a desktop of its own,
/// and returns from the test, unless this process is that child, where the
/// test goes on.
macro_rules! on_own_desktop {
    () => {
        if !crate::desktop::in_child() {
            fn here() {}
            drop(crate::desktop::run(std::any::type_name_of_val(&here)));
            return;
        }
    };
}

/// Runs the test it is called in as [`on_own_desktop`] does, but the child only
/// as far as `$make`, given a folder to leave what it makes in; the test then goes
/// on in this process, with that folder.
macro_rules! made_on_own_desktop {
    ($make:expr) => {{
        fn here() {}
        if crate::desktop::in_child() {
            $make(&crate::desktop::made_in());
            return;
        }
        crate::desktop::run(std::any::type_name_of_val(&here))
    }};
}

/// Numbers this process's desktops, so that each is new.
static DESKTOPS: AtomicUsize = AtomicUsize::new(0);

/// How long the child may run before it is ended and the test fails: a
/// test's own limit, which is at most 10 seconds (Dickson, 2026-12-22).
const CHILD_BOUND: Duration = Duration::from_secs(10);

/// How long after its start the child's own waits all end ([`deadline`]),
/// short of [`CHILD_BOUND`] by the time a failing child takes to end its
/// guardian and say why, so that a wait that runs out fails the child with
/// what it waited for rather than the backstop with no reason.
pub const CHILD_WAITS: Duration = Duration::from_secs(9);

/// In the child, when its waits end: [`CHILD_WAITS`] after its start.
static DEADLINE: OnceLock<Instant> = OnceLock::new();

/// Set in the child: the file its standard output and error go to.
const OUTPUT: &str = "VERBATIM_GUARDIAN_TEST_OWN_DESKTOP";

/// Whether this process is the child [`run`] started, its standard output
/// and error then sent to the file it was given.
pub fn in_child() -> bool {
    let Some(output) = std::env::var_os(OUTPUT) else {
        return false;
    };
    DEADLINE.get_or_init(|| Instant::now() + CHILD_WAITS);
    // SAFETY: a nul-terminated path; the handle is kept for the process's
    // life as its standard output and error.
    let file = unsafe {
        CreateFileW(
            &HSTRING::from(output.as_os_str()),
            FILE_GENERIC_WRITE.0,
            FILE_SHARE_READ,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    }
    .expect("the child's output file");
    for which in [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: an open handle, never closed.
        unsafe { SetStdHandle(which, file) }.expect("the child's output");
    }
    true
}

/// In the child, the folder [`run`] gives its caller.
pub fn made_in() -> PathBuf {
    let output = std::env::var_os(OUTPUT).expect("the child's output file");
    let folder = Path::new(&output).parent();
    folder.expect("the output's folder").to_owned()
}

/// How long the replays of a run made in a child may take: a hang limit, within
/// nextest's 30 seconds of the whole test with the child's [`CHILD_BOUND`].
const REPLAYS_BOUND: Duration = Duration::from_secs(15);

/// Runs `replays`, on a thread of its own, and fails where it does not end within
/// [`REPLAYS_BOUND`].
pub fn replaying(replays: impl FnOnce() + Send + 'static) {
    let (ends, ended) = channel::<Infallible>();
    let thread = std::thread::spawn(move || {
        let _ends = ends;
        replays();
    });
    let Err(why) = ended.recv_timeout(REPLAYS_BOUND);
    assert!(
        why == RecvTimeoutError::Disconnected,
        "the replays did not end within {REPLAYS_BOUND:?}"
    );
    if let Err(panicked) = thread.join() {
        std::panic::resume_unwind(panicked);
    }
}

/// In the child, when every wait of its test ends, however long the wait's
/// own bound; elsewhere none.
pub fn deadline() -> Option<Instant> {
    DEADLINE.get().copied()
}

/// Runs the test whose function `here`, as [`on_own_desktop`] names it,
/// is in, alone in a child on a desktop of its own, and fails with the
/// child's output unless it passed. Gives the folder the child had for what it
/// makes ([`made_in`]).
pub fn run(here: &str) -> TempFolder {
    let path = here.strip_suffix("::here").expect("a function in the test");
    let (_, test) = path.split_once("::").expect("a test in this executable");
    let folder = TempFolder::new_in(Path::new(super::TEMP), "guardian-desktop");
    let output = folder.join("output.txt");
    std::fs::File::create(&output).expect("the output file");
    let desktop = Desktop::new();
    let exe = std::env::current_exe().expect("this test's executable");
    let line = format!(
        "\"{}\" {test} --exact --nocapture --test-threads=1",
        exe.display()
    );
    let mut line: Vec<u16> = line.encode_utf16().chain([0]).collect();
    let mut environment: Vec<(OsString, OsString)> = std::env::vars_os()
        .filter(|(name, _)| name != OUTPUT)
        .collect();
    environment.push((OUTPUT.into(), output.clone().into_os_string()));
    let block: Vec<u16> = environment
        .iter()
        .flat_map(|(name, value)| {
            name.encode_wide()
                .chain([u16::from(b'=')])
                .chain(value.encode_wide())
                .chain([0])
        })
        .chain([0])
        .collect();
    let mut path = desktop.path.clone();
    let startup = STARTUPINFOW {
        cb: u32::try_from(size_of::<STARTUPINFOW>()).expect("its size"),
        lpDesktop: PWSTR(path.as_mut_ptr()),
        ..Default::default()
    };
    let job = job();
    let mut info = PROCESS_INFORMATION::default();
    // SAFETY: a nul-terminated, writable command line and desktop name; a
    // Unicode environment block ended by two nuls, which outlives the call;
    // no handle inherited; and local in and out structures.
    unsafe {
        CreateProcessW(
            &HSTRING::from(exe.as_os_str()),
            Some(PWSTR(line.as_mut_ptr())),
            None,
            None,
            false,
            CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT,
            Some(block.as_ptr().cast()),
            None,
            &raw const startup,
            &raw mut info,
        )
    }
    .expect("the child starts");
    // SAFETY: just returned, owned here.
    let process = unsafe { OwnedHandle::from_raw_handle(info.hProcess.0) };
    // SAFETY: just returned, owned here.
    let thread = unsafe { OwnedHandle::from_raw_handle(info.hThread.0) };
    let process = HANDLE(process.as_raw_handle());
    // SAFETY: both handles are open.
    if let Err(error) = unsafe { AssignProcessToJobObject(HANDLE(job.as_raw_handle()), process) } {
        // SAFETY: the suspended child, which nothing else ends.
        let _ = unsafe { TerminateProcess(process, 1) };
        panic!("{test}'s child could not join its job: {error}");
    }
    // SAFETY: the child's suspended first thread.
    unsafe { ResumeThread(HANDLE(thread.as_raw_handle())) };
    let waited = wait(process, CHILD_BOUND);
    let worked = processor_time(process);
    // Ends the child, and what it started, if it has not ended, and waits
    // for its end, after which its output is whole.
    // SAFETY: the job's open handle.
    let _ = unsafe { TerminateJobObject(HANDLE(job.as_raw_handle()), 1) };
    drop(job);
    // Termination is at once; the bound only keeps a failure from hanging.
    let _ = wait(process, Duration::from_secs(1));
    let mut code = 0;
    // SAFETY: the same handle and a local out value.
    unsafe { GetExitCodeProcess(process, &raw mut code) }.expect("the child's exit");
    let said = std::fs::read_to_string(&output).expect("the child's output");
    let failed = if !waited {
        format!(
            "did not end within {CHILD_BOUND:?}, having used {worked:?} of processor time, and was ended"
        )
    } else if code != 0 {
        format!("failed with exit code {code:#x}")
    } else if !said.contains("1 passed") {
        "ran no test of that name".to_owned()
    } else {
        eprintln!("{said}");
        drop(desktop);
        return folder;
    };
    panic!("{test}, run on a desktop of its own, {failed}; its output:\n{said}");
}

/// The processor time `process` has used, which tells one that was still at
/// work from one that waited.
fn processor_time(process: HANDLE) -> Duration {
    let mut times = [FILETIME::default(); 4];
    let [created, ended, kernel, user] = &mut times;
    // SAFETY: an open process handle and local out values.
    unsafe { GetProcessTimes(process, created, ended, kernel, user) }.expect("the child's times");
    let ticks =
        |time: &FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    Duration::from_nanos((ticks(kernel) + ticks(user)) * 100)
}

/// Whether `process` ended within `bound`.
fn wait(process: HANDLE, bound: Duration) -> bool {
    let bound = u32::try_from(bound.as_millis()).expect("the bound in milliseconds");
    // SAFETY: an open process handle.
    let waited = unsafe { WaitForSingleObject(process, bound) };
    waited == WAIT_OBJECT_0
}

/// A job that ends its processes once it is closed.
fn job() -> OwnedHandle {
    // SAFETY: an unnamed job with no security attributes.
    let job = unsafe { CreateJobObjectW(None, PCWSTR::null()) }.expect("a job");
    // SAFETY: just returned, owned by nothing else.
    let job = unsafe { OwnedHandle::from_raw_handle(job.0) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: `limits` is the structure the class names, sized.
    unsafe {
        SetInformationJobObject(
            HANDLE(job.as_raw_handle()),
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>()).expect("its size"),
        )
    }
    .expect("the job's limit");
    job
}

/// A desktop made for one child, in this process's window station; the
/// system destroys it once nothing uses it.
struct Desktop {
    handle: windows::Win32::System::StationsAndDesktops::HDESK,
    /// Its name after its window station's, nul-terminated, as a process
    /// is started on it.
    path: Vec<u16>,
}

impl Desktop {
    fn new() -> Self {
        let name = format!(
            "verbatim-guardian-test-{}-{}",
            std::process::id(),
            DESKTOPS.fetch_add(1, Ordering::Relaxed)
        );
        // SAFETY: a nul-terminated name, no device or mode, and no
        // security attributes: the desktop gets this user's default access.
        let handle = unsafe {
            CreateDesktopW(
                &HSTRING::from(name.as_str()),
                PCWSTR::null(),
                None,
                DESKTOP_CONTROL_FLAGS(0),
                GENERIC_ALL.0,
                None,
            )
        }
        .unwrap_or_else(|error| panic!("the desktop {name} could not be made: {error}"));
        let path = format!("{}\\{name}", station_name())
            .encode_utf16()
            .chain([0])
            .collect();
        Self { handle, path }
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        // SAFETY: the handle `new` made, closed once.
        let _ = unsafe { CloseDesktop(self.handle) };
    }
}

/// The name of this process's window station.
fn station_name() -> String {
    // SAFETY: no preconditions; the handle is not to be closed.
    let station = unsafe { GetProcessWindowStation() }.expect("a window station");
    let mut name = [0u16; 256];
    // SAFETY: `name` is writable for the size given, in bytes.
    unsafe {
        GetUserObjectInformationW(
            HANDLE(station.0),
            UOI_NAME,
            Some(name.as_mut_ptr().cast()),
            u32::try_from(size_of_val(&name)).expect("its size"),
            None,
        )
    }
    .expect("the window station's name");
    let length = name
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(name.len());
    String::from_utf16_lossy(&name[..length])
}
