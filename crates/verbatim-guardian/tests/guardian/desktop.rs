//! A test run again in a child of this test's executable on a desktop made
//! for it, which holds no window and is never shown: the Verbatim it starts
//! there reads that desktop, whose own window, "Desktop window", has the
//! focus, so what it says and what its readers report do not depend on the
//! machine's desktop, and the user's desktop is left alone. A test whose
//! waits or assertions depend on Verbatim's speech or the focus it reads
//! calls [`on_own_desktop`] first, unless it needs a window in front, which
//! a desktop that takes no input never has: `SetForegroundWindow` refuses a
//! window there (Claude, 2026-12-22). The child's standard output and error go to a
//! file, which the parent prints; the child, and every process it starts,
//! is in a job that ends them as the parent's wait ends.

use std::ffi::OsString;
use std::os::windows::ffi::OsStrExt as _;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::sync::atomic::{AtomicUsize, Ordering};

use verbatim_test_temp::TempFolder;
use windows::Win32::Foundation::{GENERIC_ALL, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_WRITE, FILE_SHARE_READ, OPEN_EXISTING,
};
use windows::Win32::System::Console::{STD_ERROR_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, CreateDesktopW, DESKTOP_CONTROL_FLAGS, GetProcessWindowStation,
    GetUserObjectInformationW, UOI_NAME,
};
use windows::Win32::System::Threading::{
    CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, GetExitCodeProcess,
    PROCESS_INFORMATION, ResumeThread, STARTUPINFOW, WaitForSingleObject,
};
use windows::core::{HSTRING, PCWSTR, PWSTR};

/// Runs the test it is called in alone in a child on a desktop of its own,
/// and returns from the test, unless this process is that child, where the
/// test goes on.
macro_rules! on_own_desktop {
    () => {
        if !crate::desktop::in_child() {
            fn here() {}
            return crate::desktop::run(std::any::type_name_of_val(&here));
        }
    };
}

/// Numbers this process's desktops, so that each is new.
static DESKTOPS: AtomicUsize = AtomicUsize::new(0);

/// How long the child may run: past the longest bounds of its own, which
/// end it first.
const CHILD_BOUND: std::time::Duration = std::time::Duration::from_secs(30);

/// Set in the child: the file its standard output and error go to.
const OUTPUT: &str = "VERBATIM_GUARDIAN_TEST_OWN_DESKTOP";

/// Whether this process is the child [`run`] started, its standard output
/// and error then sent to the file it was given.
pub fn in_child() -> bool {
    let Some(output) = std::env::var_os(OUTPUT) else {
        return false;
    };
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

/// Runs the test whose function `here`, as [`on_own_desktop`] names it,
/// is in, alone in a child on a desktop of its own, and fails with the
/// child's output unless it passed.
pub fn run(here: &str) {
    let path = here.strip_suffix("::here").expect("a function in the test");
    let (_, test) = path.split_once("::").expect("a test in this executable");
    let folder = TempFolder::new("guardian-desktop");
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
    unsafe { AssignProcessToJobObject(HANDLE(job.as_raw_handle()), process) }
        .expect("the child joins the job");
    // SAFETY: the child's suspended first thread.
    unsafe { ResumeThread(HANDLE(thread.as_raw_handle())) };
    let bound = u32::try_from(CHILD_BOUND.as_millis()).expect("the bound in milliseconds");
    // SAFETY: the child's process handle.
    let waited = unsafe { WaitForSingleObject(process, bound) };
    // Ends the child, and what it started, if it has not ended.
    drop(job);
    let mut code = 0;
    // SAFETY: the same handle and a local out value.
    unsafe { GetExitCodeProcess(process, &raw mut code) }.expect("the child's exit");
    let said = std::fs::read_to_string(&output).expect("the child's output");
    eprintln!("{said}");
    assert_eq!(
        waited, WAIT_OBJECT_0,
        "the child did not end within the bound"
    );
    assert_eq!(code, 0, "the child failed");
    assert!(said.contains("1 passed"), "the child ran no test {test}");
    drop(desktop);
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
