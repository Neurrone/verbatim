//! The crash link of a process under a sandboxed host's limits: a job of one
//! process, which lets one break away for the snapshot, and child processes
//! refused as it is created, without which the first would let it start a
//! process that outlives its job (`books/dev/src/explanation/design/dumps.md`,
//! "Security").

use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::time::Duration;

use verbatim_model::Pid;
use verbatim_recording::recorder::unrecorded;
use verbatim_test_temp::TempFolder;
use verbatim_win32::values::{raw, usize_from};
use windows::Win32::Foundation::{ERROR_CHILD_PROCESS_BLOCKED, HANDLE};
use windows::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows::Win32::System::Threading::{
    CreateProcessW, DETACHED_PROCESS, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
    InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
    PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
    PROC_THREAD_ATTRIBUTE_JOB_LIST, PROCESS_INFORMATION, STARTUPINFOEXW, UpdateProcThreadAttribute,
};
use windows::Win32::System::WindowsProgramming::PROCESS_CREATION_CHILD_PROCESS_RESTRICTED;
use windows::core::PWSTR;

use super::{CrashLink, CrashWatch, Snapshot};
use crate::ExitRead;
use crate::job::ProcessHandle;
use verbatim_process_record::crash::{CrashReason, handshake, take};

/// How long the test waits for what must come.
const BOUND: Duration = Duration::from_secs(10);

/// This test, run again as the host.
const THIS: &str =
    "watch::host_tests::a_process_under_a_hosts_limits_is_snapshotted_and_starts_none";

/// What the host's link follows on its line, a filter that names no test.
const LINK: &str = "link=";

/// The code of a host that started a process.
const STARTED: u32 = 1;

/// Windows' `ping`.
fn ping() -> std::path::PathBuf {
    let system = std::env::var_os("SystemRoot").expect("SystemRoot");
    std::path::Path::new(&system)
        .join("System32")
        .join("PING.EXE")
}

/// The host: tries to start a process, asks its parent for its snapshot, and
/// ends with why the start failed.
fn host(link: &str) -> ! {
    // SAFETY: the values its parent made inheritable for it, taken once.
    unsafe { take(Some(link)) }.expect("the link is taken");
    let started = std::process::Command::new(ping())
        .args(["-n", "1", "127.0.0.1"])
        .spawn();
    let code = match started {
        Ok(_) => STARTED,
        Err(error) => error.raw_os_error().map_or(2, i32::cast_unsigned),
    };
    handshake(CrashReason::Panicked);
    verbatim_win32::ending::end_without_detach(code)
}

/// A job of one process, which lets one break away, and which ends its
/// process as it closes.
fn job_of_one() -> OwnedHandle {
    // SAFETY: an unnamed job with default security, owned below.
    let job = unsafe { CreateJobObjectW(None, PWSTR::null()) }.expect("a job");
    // SAFETY: a handle just made, owned by nothing else.
    let job = unsafe { OwnedHandle::from_raw_handle(job.0) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.ActiveProcessLimit = 1;
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_ACTIVE_PROCESS
        | JOB_OBJECT_LIMIT_BREAKAWAY_OK
        | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: the job above, and limits of the class and size given.
    unsafe {
        SetInformationJobObject(
            raw(&job),
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            u32::try_from(size_of_val(&limits)).expect("a small size"),
        )
    }
    .expect("the limits are set");
    job
}

/// This test run as the host, in `job`, inheriting `link`, and refused child
/// processes.
fn start_host(link: &CrashLink, job: &OwnedHandle) -> (ProcessHandle, Pid) {
    let exe = std::env::current_exe().expect("this test");
    let argument = link.argument();
    let value = argument.split(' ').nth(1).expect("a value");
    let command = format!(
        "\"{}\" --exact {THIS} {LINK}{value} --nocapture",
        exe.display()
    );
    let mut command: Vec<u16> = command.encode_utf16().chain(std::iter::once(0)).collect();
    let handles = link.inherited().map(raw);
    // SAFETY: the link's open handles, for the process created below.
    unsafe { verbatim_win32::inheriting::set_inheritable(&handles, true) }.expect("inheritable");
    let jobs = [raw(job)];
    let policy = PROCESS_CREATION_CHILD_PROCESS_RESTRICTED;
    let given: [(u32, *const core::ffi::c_void, usize); 3] = [
        (
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
            handles.as_ptr().cast(),
            size_of_val(&handles),
        ),
        (
            PROC_THREAD_ATTRIBUTE_JOB_LIST,
            jobs.as_ptr().cast(),
            size_of_val(&jobs),
        ),
        (
            PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY,
            (&raw const policy).cast(),
            size_of_val(&policy),
        ),
    ];
    let mut size = 0;
    // SAFETY: only gives the size a list of three needs, as its error says.
    let _ = unsafe { InitializeProcThreadAttributeList(None, 3, None, &raw mut size) };
    let mut buffer = vec![0usize; size.div_ceil(size_of::<usize>())];
    let list = LPPROC_THREAD_ATTRIBUTE_LIST(buffer.as_mut_ptr().cast());
    // SAFETY: a buffer of the size asked for, which outlives the list.
    unsafe { InitializeProcThreadAttributeList(Some(list), 3, None, &raw mut size) }
        .expect("a list");
    for (attribute, value, size) in given {
        // SAFETY: the list above, and a value of the size given that outlives
        // the process's creation.
        unsafe {
            UpdateProcThreadAttribute(
                list,
                0,
                usize_from(attribute),
                Some(value),
                size,
                None,
                None,
            )
        }
        .expect("an attribute");
    }
    let mut startup = STARTUPINFOEXW::default();
    startup.StartupInfo.cb = u32::try_from(size_of_val(&startup)).expect("a small size");
    startup.lpAttributeList = list;
    let mut made = PROCESS_INFORMATION::default();
    // SAFETY: a writable line ending in a zero, the list above and a local.
    // With no console, since a console's host is a process too.
    unsafe {
        CreateProcessW(
            None,
            Some(PWSTR(command.as_mut_ptr())),
            None,
            None,
            true,
            DETACHED_PROCESS | EXTENDED_STARTUPINFO_PRESENT,
            None,
            None,
            (&raw const startup).cast(),
            &raw mut made,
        )
    }
    .expect("the host starts");
    // SAFETY: the list above, no longer used.
    unsafe { DeleteProcThreadAttributeList(list) };
    crate::launch::close_handle(made.hThread);
    // SAFETY: the process's handle just made, owned by nothing else.
    let process = unsafe { OwnedHandle::from_raw_handle(made.hProcess.0) };
    let process = verbatim_win32::process::QueryHandle::from(process);
    (
        process.into(),
        Pid::known(made.dwProcessId).expect("a process id"),
    )
}

/// A process in a job of one, refused child processes, asks for its snapshot
/// and has a minidump written from it, though the snapshot is a process that
/// breaks away from the job; and it can start none itself, as Windows'
/// refusal says.
#[test]
fn a_process_under_a_hosts_limits_is_snapshotted_and_starts_none() {
    if let Some(link) = std::env::args().find_map(|arg| arg.strip_prefix(LINK).map(str::to_owned)) {
        host(&link);
    }
    let job = job_of_one();
    let link = CrashLink::new().expect("a link");
    let (process, pid) = start_host(&link, &job);
    let ends = {
        let copy = HANDLE(process.handle().as_raw_handle());
        // SAFETY: borrowed for the copy alone, from the handle held above.
        let copy = unsafe { std::os::windows::io::BorrowedHandle::borrow_raw(copy.0) };
        let copy = copy.try_clone_to_owned().expect("a second handle");
        ProcessHandle::from(verbatim_win32::process::QueryHandle::from(copy))
    };
    let job = crate::ReaderJob::new(job, pid, std::sync::Arc::new(|_, _| {}));
    let watch = CrashWatch::start(link, (process, job, pid), |process, pid| {
        Snapshot::capture(process.handle(), pid, unrecorded())
    })
    .expect("a watch");
    assert!(ends.wait_exit(BOUND).expect("the wait"), "it ends");
    let exit = ends.exit();
    assert!(
        matches!(exit, ExitRead::Exited(code) if code == ERROR_CHILD_PROCESS_BLOCKED.0),
        "{exit:?}"
    );
    let coming = watch.close().expect("it asked");
    let (snapshot, record) = coming.resolved().expect("the snapshot");
    assert_eq!(record.expect("a record").reason, CrashReason::Panicked);
    let folder = TempFolder::new("host-limits");
    let path = folder.join("host.dmp");
    snapshot.write_dump(&path, None).expect("the minidump");
    let written = std::fs::read(&path).expect("the minidump reads");
    assert!(written.starts_with(b"MDMP"));
}
