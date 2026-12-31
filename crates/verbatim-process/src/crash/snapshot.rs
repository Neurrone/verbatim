//! A snapshot of a child's process, taken in milliseconds, and the minidump
//! written from it later on a dump thread (ADR 0010, "The guardian"), so a dump's hundreds of milliseconds come after the next
//! child has started.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;

use windows::Win32::Foundation::{
    DUPLICATE_HANDLE_OPTIONS, DuplicateHandle, HANDLE, S_FALSE, TRUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::Storage::FileSystem::{
    CREATE_ALWAYS, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_WRITE, FILE_SHARE_NONE,
};
use windows::Win32::System::Diagnostics::Debug::{
    EXCEPTION_POINTERS, IsProcessSnapshotCallback, MINIDUMP_CALLBACK_INFORMATION,
    MINIDUMP_CALLBACK_INPUT, MINIDUMP_CALLBACK_OUTPUT, MINIDUMP_EXCEPTION_INFORMATION,
    MINIDUMP_TYPE, MiniDumpWriteDump,
};
use windows::Win32::System::Diagnostics::ProcessSnapshotting::{
    HPSS, PSS_CAPTURE_FLAGS, PSS_CAPTURE_HANDLE_BASIC_INFORMATION,
    PSS_CAPTURE_HANDLE_NAME_INFORMATION, PSS_CAPTURE_HANDLE_TRACE,
    PSS_CAPTURE_HANDLE_TYPE_SPECIFIC_INFORMATION, PSS_CAPTURE_HANDLES, PSS_CAPTURE_THREAD_CONTEXT,
    PSS_CAPTURE_THREAD_CONTEXT_EXTENDED, PSS_CAPTURE_THREADS, PSS_CAPTURE_VA_CLONE,
    PSS_CREATE_BREAKAWAY, PSS_CREATE_RELEASE_SECTION, PSS_CREATE_USE_VM_ALLOCATIONS,
    PSS_QUERY_VA_CLONE_INFORMATION, PSS_VA_CLONE_INFORMATION, PssCaptureSnapshot, PssFreeSnapshot,
    PssQuerySnapshot,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetProcessId, PROCESS_ACCESS_RIGHTS, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    TerminateProcess, WaitForSingleObject,
};
use windows::core::{BOOL, HSTRING};

use super::record::{CrashRecord, ExceptionAt};
use super::watch;
use crate::guardian::job::ProcessHandle;
use crate::overlapped::win32_error;
use crate::recording::dump::calls;
use verbatim_log::{self as log, Category};
use verbatim_recording::extra::CrashDump;
use verbatim_recording::recorder::Recorder;
use verbatim_windows_calls::api::Told;
use verbatim_windows_calls::api::passed::DumpApi as _;

/// What a snapshot captures: Microsoft's set for a minidump, the address
/// space cloned, threads with their contexts, and handles. The clone
/// breaks away from the child's job, which that job must allow, so the
/// job's wait and end never meet it and it lives until the dump is
/// written; without the breakaway it would be a process of the job.
const CAPTURE: PSS_CAPTURE_FLAGS = PSS_CAPTURE_FLAGS(
    PSS_CAPTURE_VA_CLONE.0
        | PSS_CAPTURE_HANDLES.0
        | PSS_CAPTURE_HANDLE_NAME_INFORMATION.0
        | PSS_CAPTURE_HANDLE_BASIC_INFORMATION.0
        | PSS_CAPTURE_HANDLE_TYPE_SPECIFIC_INFORMATION.0
        | PSS_CAPTURE_HANDLE_TRACE.0
        | PSS_CAPTURE_THREADS.0
        | PSS_CAPTURE_THREAD_CONTEXT.0
        | PSS_CAPTURE_THREAD_CONTEXT_EXTENDED.0
        | PSS_CREATE_BREAKAWAY.0
        | PSS_CREATE_USE_VM_ALLOCATIONS.0
        | PSS_CREATE_RELEASE_SECTION.0,
);

/// Every part of each thread's context.
#[cfg(target_arch = "x86_64")]
const CONTEXT_ALL: u32 = windows::Win32::System::Diagnostics::Debug::CONTEXT_ALL_AMD64.0;
#[cfg(target_arch = "aarch64")]
const CONTEXT_ALL: u32 = windows::Win32::System::Diagnostics::Debug::CONTEXT_ALL_ARM64.0;

/// What a minidump holds beside its threads and stacks: thread
/// information, handle data and unloaded modules, as the end-to-end
/// agent's dumps do.
const DUMP_TYPE: MINIDUMP_TYPE = MINIDUMP_TYPE(0x1000 | 0x4 | 0x20);

/// A process's minidump to be written.
#[derive(Debug)]
pub struct Minidump {
    /// The process and why it is dumped, which name the file in a
    /// recording's folder. Both are known before a snapshot is.
    pub name: CrashDump,
    /// What it is written from.
    pub stacks: Stacks,
}

/// What a minidump is written from.
#[derive(Debug)]
pub enum Stacks {
    /// Taken already.
    Taken {
        /// The snapshot, whose clone broke away from the process's job, so
        /// neither the wait for that job nor its end touches it.
        snapshot: Snapshot,
        /// What the process wrote as it crashed; none where it did not
        /// crash, or did not write it whole.
        record: Option<CrashRecord>,
    },
    /// Coming from the watch of a child that asked.
    Coming(watch::Coming),
}

impl Stacks {
    /// The snapshot and the record, waited for where they are coming, at
    /// most [`SNAPSHOT_LIMIT`](verbatim_protocol::peer::end::SNAPSHOT_LIMIT).
    ///
    /// # Errors
    ///
    /// The snapshot failed or did not come in time.
    pub(crate) fn resolve(self) -> io::Result<(Snapshot, Option<CrashRecord>)> {
        match self {
            Self::Taken { snapshot, record } => Ok((snapshot, record)),
            Self::Coming(coming) => coming.resolve(),
        }
    }
}

/// Why a snapshot's minidump could not be written.
#[derive(Debug)]
pub enum MinidumpError {
    /// The snapshot's clone was ended from outside, so nothing of its memory
    /// is left to write.
    CloneEnded,
    /// The file could not be made or written, or the clone's state could not
    /// be read.
    Failed(io::Error),
}

impl From<MinidumpError> for io::Error {
    fn from(error: MinidumpError) -> Self {
        match error {
            MinidumpError::CloneEnded => Self::other(
                "the snapshot's clone was ended before its memory was written, by something else",
            ),
            MinidumpError::Failed(error) => error,
        }
    }
}

/// A snapshot of a process, freed at its drop. It is `Send`, so it moves
/// to its dump thread.
#[derive(Debug)]
pub struct Snapshot {
    snapshot: HPSS,
    pid: u32,
    /// What its capture was written by, and its freeing is.
    recorder: &'static Recorder,
}

// SAFETY: a snapshot handle has no thread affinity; the one value that
// owns it frees it once.
unsafe impl Send for Snapshot {}

impl Snapshot {
    /// Snapshots `process`, whose id is `pid`: a line of `recorder`, as the freeing is.
    ///
    /// # Errors
    ///
    /// The capture's error code.
    pub fn capture(
        process: &ProcessHandle,
        pid: u32,
        recorder: &'static Recorder,
    ) -> Result<Self, u32> {
        calls(recorder).snapshot(Captured { process, pid })
    }

    /// [`Self::capture`], as the live call it is.
    pub(crate) fn capture_now(
        Captured { process, pid }: Captured<'_>,
        recorder: &'static Recorder,
    ) -> Result<Self, u32> {
        let mut snapshot = HPSS::default();
        // SAFETY: a process handle the parent holds with every right its
        // creation gave; `snapshot` is a local, owned below on success.
        let code = unsafe {
            PssCaptureSnapshot(
                HANDLE(process.handle().as_raw_handle()),
                CAPTURE,
                Some(CONTEXT_ALL),
                &raw mut snapshot,
            )
        };
        if code != 0 {
            return Err(code);
        }
        Ok(Self {
            snapshot,
            pid,
            recorder,
        })
    }

    /// The process id of the snapshot's clone of the address space, which
    /// lives until the snapshot is freed.
    ///
    /// # Errors
    ///
    /// The query's error code.
    pub fn clone_pid(&self) -> Result<u32, u32> {
        let clone = self.clone_handle()?;
        // SAFETY: the clone's handle, which the snapshot owns and keeps
        // open while it lives.
        match unsafe { GetProcessId(clone) } {
            0 => Err(io::Error::last_os_error()
                .raw_os_error()
                .map_or(1, i32::cast_unsigned)),
            pid => Ok(pid),
        }
    }

    /// The handle of the snapshot's clone of the address space, which the
    /// snapshot owns and keeps open while it lives.
    fn clone_handle(&self) -> Result<HANDLE, u32> {
        let mut information = PSS_VA_CLONE_INFORMATION::default();
        let size = u32::try_from(size_of::<PSS_VA_CLONE_INFORMATION>()).unwrap_or(u32::MAX);
        // SAFETY: the snapshot this value owns; `information` is a local of
        // the size given.
        let code = unsafe {
            PssQuerySnapshot(
                self.snapshot,
                PSS_QUERY_VA_CLONE_INFORMATION,
                (&raw mut information).cast(),
                size,
            )
        };
        if code != 0 {
            return Err(code);
        }
        Ok(information.VaCloneHandle)
    }

    /// Writes a minidump of the snapshot to the file at `path`, made or
    /// emptied first, with `exception` when there is one.
    ///
    /// Windows writes a minidump with no memory, and gives no error, from a
    /// clone that has ended, so the clone is checked after the write.
    ///
    /// # Errors
    ///
    /// [`MinidumpError::CloneEnded`] whatever the write gave, else the
    /// file's creation's error or the dump's. The dump fails where
    /// `exception`'s address cannot be read in the process; the same
    /// snapshot can then be written without it.
    pub fn write_dump(
        &self,
        path: &Path,
        exception: Option<ExceptionAt>,
    ) -> Result<(), MinidumpError> {
        let written = self.write_unchecked(path, exception);
        if self.clone_ended().map_err(MinidumpError::Failed)? {
            return Err(MinidumpError::CloneEnded);
        }
        written.map_err(MinidumpError::Failed)
    }

    /// Whether the snapshot's clone has ended, read without waiting.
    fn clone_ended(&self) -> io::Result<bool> {
        let clone = self
            .clone_handle()
            .map_err(|code| io::Error::from_raw_os_error(code.cast_signed()))?;
        has_ended(&with_rights(clone, PROCESS_SYNCHRONIZE).map_err(win32_error)?)
    }

    /// Writes the minidump, whatever has become of the clone.
    fn write_unchecked(&self, path: &Path, exception: Option<ExceptionAt>) -> io::Result<()> {
        // SAFETY: a NUL-terminated path; the handle is owned below.
        let file = unsafe {
            CreateFileW(
                &HSTRING::from(path.as_os_str()),
                FILE_GENERIC_WRITE.0,
                FILE_SHARE_NONE,
                None,
                CREATE_ALWAYS,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
        }
        .map_err(win32_error)?;
        // SAFETY: a valid handle just made, owned by nothing else.
        let file = unsafe {
            <OwnedHandle as std::os::windows::io::FromRawHandle>::from_raw_handle(file.0)
        };
        let exception = exception.map(|ExceptionAt { thread, pointers }| {
            MINIDUMP_EXCEPTION_INFORMATION {
                ThreadId: thread.get(),
                // A 64-bit address, as the crash handler wrote it.
                ExceptionPointers: std::ptr::with_exposed_provenance_mut::<EXCEPTION_POINTERS>(
                    usize::from_ne_bytes(pointers.get().to_ne_bytes()),
                ),
                // The pointers are in the dumped process's memory.
                ClientPointers: TRUE,
            }
        });
        let callback = MINIDUMP_CALLBACK_INFORMATION {
            CallbackRoutine: Some(snapshot_callback),
            CallbackParam: std::ptr::null_mut(),
        };
        // SAFETY: the snapshot this value owns, passed as the process, as
        // the documentation of a dump from a snapshot says, with the
        // callback that answers that it is one; a file this function owns;
        // the exception's pointers are read in the dumped process.
        unsafe {
            MiniDumpWriteDump(
                HANDLE(self.snapshot.0),
                self.pid,
                HANDLE(file.as_raw_handle()),
                DUMP_TYPE,
                exception.as_ref().map(std::ptr::from_ref),
                None,
                Some(&raw const callback),
            )
        }
        .map_err(win32_error)
    }
}

impl Drop for Snapshot {
    /// Frees it. A failure to end its clone is a defect.
    fn drop(&mut self) {
        let recorder = self.recorder;
        if let Err(error) = calls(recorder).free(Freed(self)) {
            log::defect!(
                Category::Processes,
                %error,
                "a snapshot's clone could not be ended; a job it is in, such as a launcher's, holds it until that job ends"
            );
        }
    }
}

/// A snapshot as it is dropped, which alone makes one, so that each is freed once.
pub(crate) struct Freed<'a>(&'a mut Snapshot);

impl Freed<'_> {
    /// Ends the clone, then frees the snapshot. The clone has no thread,
    /// so it never exits by itself, and freeing the snapshot only closes
    /// its handle: a job the clone is in, such as the one a launcher put
    /// the guardian in, holds it, so it would outlive the dump and keep that
    /// job from emptying. A clone found ended already is no failure; any other
    /// failure to end it, or to read its handle, is.
    pub(crate) fn free_now(self) -> Result<(), String> {
        let Self(snapshot) = self;
        let ended = match snapshot.clone_handle() {
            Ok(clone) => end_clone(clone)
                .map(drop)
                .map_err(|error| error.to_string()),
            Err(code) => Err(format!("its handle is unread: error {code}")),
        };
        // SAFETY: this process's pseudo-handle; no precondition.
        let own = unsafe { GetCurrentProcess() };
        // SAFETY: the snapshot that is being dropped, freed once, here, against
        // this process, which holds its clone.
        let _ = unsafe { PssFreeSnapshot(own, snapshot.snapshot) };
        ended
    }
}

/// A process to snapshot, with every right its creation gave, and its id.
pub(crate) struct Captured<'a> {
    process: &'a ProcessHandle,
    pid: u32,
}

impl Told for Captured<'_> {
    fn told(&self) -> serde_json::Value {
        serde_json::json!({ "pid": self.pid })
    }
}

/// Named by the process it is of.
impl Told for Snapshot {
    fn told(&self) -> serde_json::Value {
        serde_json::json!({ "pid": self.pid })
    }
}

impl Told for Freed<'_> {
    fn told(&self) -> serde_json::Value {
        self.0.told()
    }
}

/// How a snapshot's clone was found as it was ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CloneEnd {
    /// It was ended here.
    Ended,
    /// It had ended already: `TerminateProcess` refuses a process that
    /// has, with access denied, as its documentation says.
    AlreadyEnded,
}

/// A handle of the caller's own to the clone whose handle is `clone`, with
/// `rights`, which the snapshot's handle lacks.
fn with_rights(clone: HANDLE, rights: PROCESS_ACCESS_RIGHTS) -> windows::core::Result<OwnedHandle> {
    let mut handle = HANDLE::default();
    // SAFETY: this process's pseudo-handle; no precondition.
    let own = unsafe { GetCurrentProcess() };
    // SAFETY: the clone's handle, open while the snapshot lives, duplicated
    // within this process into a local owned below.
    let duplicated = unsafe {
        DuplicateHandle(
            own,
            clone,
            own,
            &raw mut handle,
            rights.0,
            false,
            DUPLICATE_HANDLE_OPTIONS(0),
        )
    };
    duplicated?;
    // SAFETY: a handle just duplicated, owned here alone.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle.0) })
}

/// Whether the process of `handle`, which has the right to wait on it, has
/// ended, read without waiting.
fn has_ended(handle: &OwnedHandle) -> io::Result<bool> {
    // SAFETY: an open handle; a wait of no time.
    match unsafe { WaitForSingleObject(HANDLE(handle.as_raw_handle()), 0) } {
        WAIT_OBJECT_0 => Ok(true),
        WAIT_TIMEOUT => Ok(false),
        _ => Err(io::Error::last_os_error()),
    }
}

/// Ends the clone whose handle is `clone`.
///
/// # Errors
///
/// The duplication's error, or the end's when the clone is not read as
/// ended.
fn end_clone(clone: HANDLE) -> windows::core::Result<CloneEnd> {
    let ending = with_rights(clone, PROCESS_TERMINATE | PROCESS_SYNCHRONIZE)?;
    // SAFETY: a handle with the right to end the process.
    let ended = unsafe { TerminateProcess(HANDLE(ending.as_raw_handle()), 0) };
    match ended {
        Ok(()) => Ok(CloneEnd::Ended),
        Err(_) if matches!(has_ended(&ending), Ok(true)) => Ok(CloneEnd::AlreadyEnded),
        Err(error) => Err(error),
    }
}

/// The dump's callback: says the handle given is a snapshot.
unsafe extern "system" fn snapshot_callback(
    _param: *mut core::ffi::c_void,
    input: *const MINIDUMP_CALLBACK_INPUT,
    output: *mut MINIDUMP_CALLBACK_OUTPUT,
) -> BOOL {
    // SAFETY: the dump's input for this call, valid during it.
    let kind = unsafe { &raw const (*input).CallbackType };
    // SAFETY: as above, read by value from its packed layout.
    let kind = unsafe { kind.read_unaligned() };
    if i32::try_from(kind).ok() == Some(IsProcessSnapshotCallback.0) {
        // SAFETY: the dump's output for this call, valid during it.
        let status = unsafe { &raw mut (*output).Anonymous.Status };
        // SAFETY: as above, written once, unaligned as the layout is
        // packed.
        unsafe { status.write_unaligned(S_FALSE) };
    }
    TRUE
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use verbatim_recording::recorder::unrecorded;
    use verbatim_test_temp::TempFolder;

    use super::Snapshot;
    use crate::guardian::job::{GenerationJob, JobList};

    /// A process in a generation job, started as the guardian starts Core
    /// and so held with the rights its creation gave, is snapshotted, and
    /// its dump written from the snapshot (ADR 0010, "The guardian": the ADR names neither the rights nor whether the target
    /// is suspended, so this test reads both).
    #[test]
    fn a_process_in_its_job_is_snapshotted_and_dumped() {
        let job = GenerationJob::create().expect("a job");
        let system = std::env::var_os("SystemRoot").expect("SystemRoot");
        let exe = Path::new(&system).join("System32").join("PING.EXE");
        let (process, pid) = job
            .start(&exe, "-n 30 127.0.0.1".as_ref(), &[])
            .expect("started");
        let snapshot = Snapshot::capture(&process, pid, unrecorded()).expect("the snapshot");
        let clone = snapshot.clone_pid().expect("the clone's pid");
        let JobList::Read(pids) = job.processes() else {
            panic!("the job's list");
        };
        assert!(
            !pids.contains(&clone),
            "the clone {clone} broke away from the job: {pids:?}"
        );
        assert!(
            matches!(process.exit(), crate::ExitRead::Running),
            "the snapshot leaves the process running"
        );
        let folder = TempFolder::new("snapshot");
        let path = folder.join("core.dmp");
        snapshot.write_dump(&path, None).expect("the dump");
        let size = std::fs::metadata(&path).expect("the dump's file").len();
        assert!(size > 4096, "a dump of {size} bytes");
        job.terminate(1).expect("ended");
    }

    /// A clone ended already is found ended by its end, which is no failure,
    /// and by its minidump, which is.
    #[test]
    fn a_clone_ended_already_is_found_ended() {
        use super::{CloneEnd, ExceptionAt, MinidumpError, end_clone};

        let job = GenerationJob::create().expect("a job");
        let system = std::env::var_os("SystemRoot").expect("SystemRoot");
        let exe = Path::new(&system).join("System32").join("PING.EXE");
        let (process, pid) = job
            .start(&exe, "-n 30 127.0.0.1".as_ref(), &[])
            .expect("started");
        let snapshot = Snapshot::capture(&process, pid, unrecorded()).expect("the snapshot");
        let clone = snapshot.clone_handle().expect("the clone's handle");
        assert_eq!(end_clone(clone), Ok(CloneEnd::Ended));
        assert_eq!(end_clone(clone), Ok(CloneEnd::AlreadyEnded));
        // With an exception too, so that the write is not tried without it.
        let folder = TempFolder::new("snapshot-ended");
        let exception = ExceptionAt {
            thread: verbatim_model::ThreadId::new(7).expect("an id"),
            pointers: std::num::NonZeroU64::new(0x1000).expect("an address"),
        };
        for exception in [None, Some(exception)] {
            let written = snapshot.write_dump(&folder.join("core.dmp"), exception);
            assert!(
                matches!(written, Err(MinidumpError::CloneEnded)),
                "{exception:?}: {written:?}"
            );
        }
        drop(snapshot);
        job.terminate(1).expect("ended");
    }

    /// A freed snapshot's clone ends, though another handle holds it, as
    /// a job the clone is in does: it has no thread to exit by itself.
    #[test]
    fn a_freed_snapshots_clone_ends_while_another_handle_holds_it() {
        use windows::Win32::System::Threading::{PROCESS_SYNCHRONIZE, WaitForSingleObject};

        use super::{
            AsRawHandle as _, DUPLICATE_HANDLE_OPTIONS, DuplicateHandle, FromRawHandle as _,
            GetCurrentProcess, HANDLE, OwnedHandle,
        };

        let job = GenerationJob::create().expect("a job");
        let system = std::env::var_os("SystemRoot").expect("SystemRoot");
        let exe = Path::new(&system).join("System32").join("PING.EXE");
        let (process, pid) = job
            .start(&exe, "-n 30 127.0.0.1".as_ref(), &[])
            .expect("started");
        let snapshot = Snapshot::capture(&process, pid, unrecorded()).expect("the snapshot");
        let clone = snapshot.clone_handle().expect("the clone's handle");
        let mut held = HANDLE::default();
        // SAFETY: this process's pseudo-handle; no precondition.
        let own = unsafe { GetCurrentProcess() };
        // SAFETY: the clone's handle, open while the snapshot lives,
        // duplicated within this process into a local owned below.
        unsafe {
            DuplicateHandle(
                own,
                clone,
                own,
                &raw mut held,
                PROCESS_SYNCHRONIZE.0,
                false,
                DUPLICATE_HANDLE_OPTIONS(0),
            )
        }
        .expect("the clone's handle held");
        // SAFETY: a handle just duplicated, owned here alone.
        let held = unsafe { OwnedHandle::from_raw_handle(held.0) };
        drop(snapshot);
        // SAFETY: a handle this test owns.
        let waited = unsafe { WaitForSingleObject(HANDLE(held.as_raw_handle()), 5000) };
        assert_eq!(waited.0, 0, "the clone outlived its freed snapshot");
        job.terminate(1).expect("ended");
    }

    /// The variable that makes this test's process the snapshot's owner.
    const OWNER: &str = "VERBATIM_SNAPSHOT_OWNER";

    /// A snapshot's clone ends with the process that took the snapshot,
    /// which dies without freeing it, as a parent may.
    #[test]
    fn a_snapshots_clone_ends_with_its_owners_death() {
        if std::env::var_os(OWNER).is_some() {
            // The owner: snapshots a process of its own, prints the clone's
            // pid, and dies holding the snapshot.
            let job = GenerationJob::create().expect("a job");
            let system = std::env::var_os("SystemRoot").expect("SystemRoot");
            let exe = Path::new(&system).join("System32").join("PING.EXE");
            let (process, pid) = job
                .start(&exe, "-n 30 127.0.0.1".as_ref(), &[])
                .expect("started");
            let snapshot = Snapshot::capture(&process, pid, unrecorded()).expect("the snapshot");
            println!("clone={}", snapshot.clone_pid().expect("the clone's pid"));
            std::mem::forget(snapshot);
            std::process::exit(0);
        }
        let mut owner = std::process::Command::new(std::env::current_exe().expect("this test"))
            .args([
                "--exact",
                "crash::snapshot::tests::a_snapshots_clone_ends_with_its_owners_death",
                "--nocapture",
            ])
            .env(OWNER, "1")
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("the owner runs");
        let stdout = std::io::BufRead::lines(std::io::BufReader::new(
            owner.stdout.take().expect("its output"),
        ));
        let clone: u32 = stdout
            .map_while(Result::ok)
            .find_map(|line| line.strip_prefix("clone=").map(str::to_owned))
            .expect("the clone's pid")
            .parse()
            .expect("a pid");
        // Its death, not its output's end, which a process it started may
        // hold open.
        owner.wait().expect("the owner ended");
        let ended = match crate::guardian::job::ProcessHandle::open(
            clone,
            crate::guardian::job::Access::Watch,
        ) {
            Ok(process) => process
                .wait_exit(std::time::Duration::from_secs(5))
                .expect("the wait"),
            // No process has the id: it has ended and been reaped.
            Err(error) if error.raw_os_error() == Some(87) => true,
            Err(error) => panic!("the clone {clone} could not be opened: {error}"),
        };
        assert!(ended, "the clone {clone} outlived its owner");
    }
}
