//! Launching a contained child: the job it starts in, its command line and
//! its process, with the handles it inherits listed.

use std::ffi::{OsStr, OsString, c_void};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, IntoRawHandle, OwnedHandle};
use std::path::Path;
use std::sync::Arc;

use verbatim_log::{self as log, Category};
use verbatim_model::{Pid, ReaderGeneration};
use verbatim_process_record::crash::{CrashLink, Snapshot};
use verbatim_process_record::recording::trace::Traced;
use verbatim_protocol::peer::end::EndWhy;
use verbatim_recording::extra::DumpedProcess;
use verbatim_recording::ids::ReaderRole;
use verbatim_recording::recorder::Recorder;
use verbatim_win32::integrity::ProcessLabel;
use verbatim_win32::process::QueryHandle;
use verbatim_win32::section::Section;
use verbatim_windows_calls::api::passed::ChildrenApi;
use verbatim_windows_calls::api::{Live, Misses, Recorded, Told};
use windows::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CreateProcessW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
    InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST, PROCESS_CREATION_FLAGS,
    PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOEXW, UpdateProcThreadAttribute,
};
use windows::core::PWSTR;

use verbatim_win32::inheriting::set_inheritable;
use verbatim_win32::values::{raw, usize_from, win32_error};

use crate::links::arguments;
use crate::watch::CrashWatch;
use crate::{ChildSpec, Contained};
use verbatim_process_record::launch_logs::child_log_handle;
use verbatim_process_record::log::ProcessName;
use verbatim_win32::command_line::quote;

/// The child's ends of two pipes the caller made, for
/// [`launch_host`] and [`launch_reader`]: typically the other ends of
/// [`overlapped::pipe`](verbatim_pipes::overlapped::pipe)s, whose Verbatim ends the caller keeps.
pub struct ChildEnds {
    /// The end the child reads commands from.
    pub commands: OwnedHandle,
    /// The end the child writes messages to.
    pub messages: OwnedHandle,
}

/// What a child is launched with, by its process: what it runs, the pipes it
/// inherits and, for a reader, `given`.
struct Launch<'a, Given> {
    spec: &'a ChildSpec<'a>,
    ends: ChildEnds,
    given: Given,
}

/// Its command line, as the child is given it.
impl<Given> Told for Launch<'_, Given> {
    fn told(&self) -> serde_json::Value {
        let at = |end: &OwnedHandle| end.as_raw_handle().expose_provenance();
        let arguments = (self.spec.arguments)(at(&self.ends.commands), at(&self.ends.messages));
        let line = command_line(self.spec.exe, &arguments);
        line.to_string_lossy().into_owned().told()
    }
}

impl Told for Kept {
    fn told(&self) -> serde_json::Value {
        serde_json::json!({ "pid": self.pid.get() })
    }
}

impl Told for Contained {
    fn told(&self) -> serde_json::Value {
        serde_json::json!({ "pid": self.pid })
    }
}

/// A child's job, named by the process launched in it.
struct Job<'a> {
    job: &'a OwnedHandle,
    pid: u32,
}

impl Told for Job<'_> {
    fn told(&self) -> serde_json::Value {
        serde_json::json!({ "pid": self.pid })
    }
}

/// The calls on Verbatim's children, each written by `recorder`, which a child that is
/// launched by them keeps for its end.
const fn calls<'a>(recorder: &'static Recorder) -> Recorded<Raw<'a>> {
    let raw = Raw {
        recorder,
        given: std::marker::PhantomData,
    };
    Recorded::new(raw, recorder)
}

/// The live calls, whose arguments are borrowed for `'a`.
struct Raw<'a> {
    recorder: &'static Recorder,
    given: std::marker::PhantomData<&'a ()>,
}

impl Misses for Raw<'_> {
    type Miss = std::convert::Infallible;
}

impl Live for Raw<'_> {}

impl<'a> ChildrenApi for Raw<'a> {
    type ReaderLaunch = Launch<'a, ReaderGiven>;
    type HostLaunch = Launch<'a, ()>;
    type Reader = Kept;
    type Host = Contained;
    type Job = Job<'a>;

    fn launch_reader(&mut self, launch: Launch<'a, ReaderGiven>) -> io::Result<Kept> {
        kept(launch, self.recorder)
    }

    fn launch_host(&mut self, launch: Launch<'a, ()>) -> io::Result<Contained> {
        let (job, process, pid) =
            launch_in_job(launch.spec, launch.ends, &[], JobEnd::KillOnClose)?;
        Ok(Contained {
            job,
            process,
            pid,
            recorder: self.recorder,
            #[cfg(coverage)]
            kill_on_drop: true,
        })
    }

    fn end(&mut self, Job { job, .. }: Job<'a>, code: u32) -> io::Result<()> {
        // SAFETY: the job's handle, borrowed and so open for the call.
        unsafe { TerminateJobObject(raw(job), code) }.map_err(win32_error)
    }
}

/// Launches a test's child as [`launch_host`] does, with no line written of it or of its
/// end.
///
/// # Errors
///
/// As [`launch_host`].
#[cfg(any(test, feature = "test-support"))]
pub fn launch_with_ends(spec: &ChildSpec<'_>, ends: ChildEnds) -> io::Result<Contained> {
    launch_host(spec, ends, verbatim_recording::recorder::unrecorded())
}

/// Launches a contained child as `spec` describes, over pipes the caller
/// made: the child inherits `ends`, and the caller keeps its own ends of
/// those pipes, overlapped or synchronous as it made them. The ends are
/// closed here once the child has inherited them, whether or not the spawn
/// succeeded, so the child's exit is seen as the end of the stream on the
/// caller's end. The launch and the child's end are written by `recorder`.
///
/// # Errors
///
/// Returns the error of whichever step failed: creating the job or
/// spawning the process.
pub fn launch_host(
    spec: &ChildSpec<'_>,
    ends: ChildEnds,
    recorder: &'static Recorder,
) -> io::Result<Contained> {
    let given = ();
    calls(recorder).launch_host(Launch { spec, ends, given })
}

/// A child launched by [`launch_reader`]: its job, which does not kill on
/// close, its process, and the section of its trace. Dropping it lets the
/// child run; its owner ends it with [`Kept::end`].
#[derive(Debug)]
pub struct Kept {
    /// The child's job, by which it is ended.
    pub job: ReaderJob,
    /// The process handle, with every access its creator has.
    pub process: QueryHandle,
    /// The process's id.
    pub pid: Pid,
    /// Its name in the log.
    pub log_name: ProcessName,
    /// The section its trace is in, which it inherited, shared with any
    /// dump thread that copies it; none when it is not traced.
    pub ring: Option<Traced>,
    /// The process as a dump names it.
    pub dumped: DumpedProcess,
    /// The watch that answers its ask; none where it runs unlinked.
    pub watch: Option<CrashWatch>,
}

/// What a reader is launched with beside its pipes, which its line names and
/// it inherits.
#[expect(missing_debug_implementations, reason = "it holds a function")]
pub struct ReaderGiven {
    /// What reader it is.
    pub role: ReaderRole,
    /// Its generation, which its line holds.
    pub generation: ReaderGeneration,
    /// The section of its trace, when it is traced.
    pub section: Option<Section>,
    /// Its crash link; none where one could not be made.
    pub crash: Option<CrashLink>,
    /// Told where Windows will not end it.
    pub refused: EndRefused,
}

/// Told that Windows would not end a reader, with its process and the error, on
/// whichever thread asked for the end.
pub type EndRefused = Arc<dyn Fn(Pid, &io::Error) + Send + Sync>;

/// A reader's job, by which Core ends it. Every end of a reader is asked here, so
/// that one refused is told whichever thread asked.
pub struct ReaderJob {
    job: OwnedHandle,
    pid: Pid,
    refused: EndRefused,
    /// What its launch was written by, and each end is.
    recorder: &'static Recorder,
}

impl std::fmt::Debug for ReaderJob {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "ReaderJob({})", self.pid)
    }
}

impl ReaderJob {
    /// A test's job `job` of the reader whose process is `pid`, a refusal to end it
    /// told to `refused`, with no line written of its ends.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn new(job: OwnedHandle, pid: Pid, refused: EndRefused) -> Self {
        Self::recorded(
            job,
            pid,
            refused,
            verbatim_recording::recorder::unrecorded(),
        )
    }

    /// The job `job` of the reader whose process is `pid`, a refusal to end it told
    /// to `refused`, each end written by `recorder`.
    const fn recorded(
        job: OwnedHandle,
        pid: Pid,
        refused: EndRefused,
        recorder: &'static Recorder,
    ) -> Self {
        Self {
            job,
            pid,
            refused,
            recorder,
        }
    }

    /// The same job, by a second handle.
    ///
    /// # Errors
    ///
    /// The error of a handle that could not be made.
    pub fn try_clone(&self) -> io::Result<Self> {
        let refused = Arc::clone(&self.refused);
        let job = self.job.try_clone()?;
        Ok(Self::recorded(job, self.pid, refused, self.recorder))
    }

    /// Ends every process in it with `code`, without waiting for them to end.
    ///
    /// # Errors
    ///
    /// Windows' refusal, which is told too.
    pub(crate) fn end(&self, code: u32) -> io::Result<()> {
        let ended = end_job((&self.job, self.pid.get()), code, self.recorder);
        ended.inspect_err(|error| (self.refused)(self.pid, error))
    }
}

impl Kept {
    /// Ends the child for `why`: an unwanted one at once; a hung one once it
    /// is snapshotted, on a thread of its own, or at once where it has no
    /// watch or that thread cannot start.
    ///
    /// # Errors
    ///
    /// Returns the error if the job cannot be terminated.
    pub fn end(&self, why: EndWhy) -> io::Result<()> {
        match (why, &self.watch) {
            (EndWhy::Hung, Some(watch)) => watch.end_hung().or_else(|error| {
                log::warning!(
                    Category::Processes,
                    pid = self.pid.get(), %error,
                    "a hung child cannot be snapshotted; it is ended at once"
                );
                self.terminate(why.code())
            }),
            (EndWhy::Hung, None) | (EndWhy::Unwanted, _) => self.terminate(why.code()),
        }
    }

    /// Ends every process in the child's job with `code`, without waiting
    /// for them to end.
    ///
    /// # Errors
    ///
    /// Returns the error if the job cannot be terminated.
    pub fn terminate(&self, code: u32) -> io::Result<()> {
        self.job.end(code)
    }
}

/// Ends every process in `job`, which the process `pid` was launched in, with `code`,
/// without waiting for them to end: a line of `recorder`.
pub(crate) fn end_job(
    (job, pid): (&OwnedHandle, u32),
    code: u32,
    recorder: &'static Recorder,
) -> io::Result<()> {
    calls(recorder).end(Job { job, pid }, code)
}

/// Launches a test's reader as [`launch_reader`] does, with no line written of it or
/// of its end.
///
/// # Errors
///
/// As [`launch_reader`].
#[cfg(any(test, feature = "test-support"))]
pub fn launch_kept(spec: &ChildSpec<'_>, ends: ChildEnds, given: ReaderGiven) -> io::Result<Kept> {
    launch_reader(
        spec,
        ends,
        given,
        verbatim_recording::recorder::unrecorded(),
    )
}

/// Launches a child as [`launch_host`] does, but in a job that does
/// not kill on close, so that the child outlives the handles its launcher
/// holds: Core's shell ends a child by closing its pipe, or by
/// [`Kept::end`]. The child inherits what `given` holds too: its trace's
/// section, which [`Kept`] keeps, named by the child's process id, and its
/// crash link, whose watch is armed as soon as the child runs, so that a
/// crash before its launcher has taken it in is answered. A watch that cannot
/// be made is logged, and the child's ask then runs into its own bound.
///
/// # Errors
///
/// Returns the error of whichever step failed: creating the job or
/// spawning the process; or says that Windows gave the process no id.
pub fn launch_reader(
    spec: &ChildSpec<'_>,
    ends: ChildEnds,
    given: ReaderGiven,
    recorder: &'static Recorder,
) -> io::Result<Kept> {
    calls(recorder).launch_reader(Launch { spec, ends, given })
}

/// The launch of a reader, whose ends are written by `recorder`.
fn kept(launch: Launch<'_, ReaderGiven>, recorder: &'static Recorder) -> io::Result<Kept> {
    let Launch { spec, ends, given } = launch;
    let ReaderGiven {
        role,
        generation,
        section,
        crash,
        refused,
    } = given;
    let inherited: Vec<HANDLE> = section
        .iter()
        .map(Section::handle)
        .chain(crash.iter().flat_map(CrashLink::inherited))
        .map(|handle| HANDLE(handle.as_raw_handle()))
        .collect();
    let (job, process, pid) = launch_in_job(spec, ends, &inherited, JobEnd::Kept)?;
    let pid = Pid::known(pid)
        .ok_or_else(|| io::Error::other("Windows gave the launched process no id"))?;
    let job = ReaderJob::recorded(job, pid, refused, recorder);
    let watch = crash.and_then(|link| {
        process
            .try_clone()
            .and_then(|process| {
                let child = (process.into(), job.try_clone()?, pid);
                CrashWatch::start(link, child, move |process, pid| {
                    Snapshot::capture(process.handle(), pid, recorder)
                })
            })
            .map_err(|error| {
                log::warning!(
                    Category::Processes,
                    pid = pid.get(), %error, "a child's crash cannot be watched for"
                );
            })
            .ok()
    });
    let number = std::num::NonZeroU32::from(pid);
    let log = arguments::rewrite::reader_log(role, generation, number);
    let ring = section.map(|section| Traced::new(log, section));
    Ok(Kept {
        job,
        process,
        pid,
        log_name: spec.log_name.clone(),
        ring,
        dumped: DumpedProcess::reader(role, number, (generation.core, generation.peer)),
        watch,
    })
}

/// What closing a child's job does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum JobEnd {
    /// Kills the child.
    KillOnClose,
    /// Leaves it running, and lets a process break away as `Generation`
    /// does, for the snapshot of a reader, whose own job this is
    /// (`docs/design/security-model.md`, "Outposts and the listener").
    Kept,
    /// Kills every process of a generation, and lets a process break away
    /// only when it asks to: the guardian's snapshot of Core asks, so that
    /// its clone of Core's address space is no process of the generation
    /// (ADR 0010, "The guardian").
    Generation,
}

/// Launches `spec` over `ends` in a job of its own, the child inheriting
/// `also` too, which the caller keeps, and returns the job, the process
/// and its id.
fn launch_in_job(
    spec: &ChildSpec<'_>,
    ends: ChildEnds,
    also: &[HANDLE],
    end: JobEnd,
) -> io::Result<(OwnedHandle, QueryHandle, u32)> {
    let child_in = HANDLE(ends.commands.into_raw_handle());
    let child_out = HANDLE(ends.messages.into_raw_handle());
    match create_job(end) {
        Ok(job) => spawn_contained(spec, job, [child_in, child_out], also)
            .map(|(job, process, pid)| (job, QueryHandle::from(process), pid)),
        Err(error) => {
            close_handle(child_in);
            close_handle(child_out);
            Err(error)
        }
    }
}

/// Spawns `spec`'s executable in `job`, inheriting `pipe_ends` (the end it
/// reads commands from, then the end it writes messages to), which are
/// closed here whatever the outcome, and `also`, which is not.
fn spawn_contained(
    spec: &ChildSpec<'_>,
    job: OwnedHandle,
    pipe_ends: [HANDLE; 2],
    also: &[HANDLE],
) -> io::Result<(OwnedHandle, OwnedHandle, u32)> {
    let [child_in, child_out] = pipe_ends;
    let arguments = (spec.arguments)(
        child_in.0.expose_provenance(),
        child_out.0.expose_provenance(),
    );
    let command_line = command_line(spec.exe, &arguments);
    // Best-effort: a failed log open leaves the child unredirected, never
    // unspawned.
    let log = child_log_handle(spec.exe, spec.log_name);
    let spawned = spawn_in_job(&command_line, &job, pipe_ends, also, log.as_ref().map(raw));
    // The child inherited its own copy; drop ours whether or not the spawn
    // succeeded.
    drop(log);
    // The child has inherited its pipe ends; close ours so end of stream is
    // seen when it exits.
    close_handle(child_in);
    close_handle(child_out);
    let spawned = spawned?;
    // SAFETY: `spawned.process` is a valid process handle we now own.
    let process = unsafe { OwnedHandle::from_raw_handle(spawned.process.0) };
    Ok((job, process, spawned.pid))
}

/// A job that ends every process in it once its handle closes: the
/// recording process's for its ffmpeg, so that ffmpeg never outlives it.
#[derive(Debug)]
pub struct KillOnClose(OwnedHandle);

impl KillOnClose {
    /// A new job.
    ///
    /// # Errors
    ///
    /// The job could not be made.
    pub fn new() -> io::Result<Self> {
        create_job(JobEnd::KillOnClose).map(Self)
    }

    /// Puts `child` in the job, which a child that starts no process of
    /// its own needs no suspended start for.
    ///
    /// # Errors
    ///
    /// The assignment failed.
    pub fn assign(&self, child: &std::process::Child) -> io::Result<()> {
        use std::os::windows::io::AsRawHandle as _;
        let process = HANDLE(child.as_raw_handle());
        // SAFETY: the job this value owns and the child's live process
        // handle, both open for the call.
        unsafe {
            windows::Win32::System::JobObjects::AssignProcessToJobObject(
                HANDLE(self.0.as_raw_handle()),
                process,
            )
        }
        .map_err(io::Error::other)
    }
}

/// Creates a job object that kills on close or not, as `end` says.
pub(super) fn create_job(end: JobEnd) -> io::Result<OwnedHandle> {
    // SAFETY: CreateJobObjectW with null attributes and name creates an
    // unnamed job; the returned handle is validated before use.
    let job = unsafe { CreateJobObjectW(None, PWSTR::null()).map_err(io::Error::other)? };
    if job.is_invalid() {
        return Err(io::Error::other(
            "CreateJobObjectW returned an invalid handle",
        ));
    }
    // SAFETY: `job` is a valid job handle we now own; owned from here, it
    // is closed on every path below.
    let job = unsafe { OwnedHandle::from_raw_handle(job.0) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    // In a build instrumented for coverage a closed job kills nothing, so
    // the children Verbatim leaves running as it exits end when their
    // pipes close, and write their profiles;
    // every drop of a `Contained` still ends its child.
    let kill = if cfg!(coverage) {
        JOB_OBJECT_LIMIT(0)
    } else {
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
    };
    limits.BasicLimitInformation.LimitFlags = match end {
        JobEnd::Kept => JOB_OBJECT_LIMIT_BREAKAWAY_OK,
        JobEnd::KillOnClose => kill,
        JobEnd::Generation => kill | JOB_OBJECT_LIMIT_BREAKAWAY_OK,
    };
    // SAFETY: `limits` is a correctly sized JOBOBJECT_EXTENDED_LIMIT_INFORMATION
    // matching the information class.
    unsafe {
        SetInformationJobObject(
            HANDLE(job.as_raw_handle().cast::<c_void>()),
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>()).unwrap_or(0),
        )
        .map_err(io::Error::other)?;
    }
    Ok(job)
}

/// The command line that starts `exe` with `arguments`: the executable
/// quoted, then the arguments as given, each already quoted
/// ([`quote`]).
#[must_use]
pub fn command_line(exe: &Path, arguments: &OsStr) -> OsString {
    let mut line = quote(exe.as_os_str());
    line.push(" ");
    line.push(arguments);
    line
}

/// The handle and id a spawned process yields.
pub(super) struct Spawned {
    pub(super) process: HANDLE,
    pub(super) pid: u32,
}

/// Creates the child inside `job`. The child inherits only the handles
/// named in a `PROC_THREAD_ATTRIBUTE_HANDLE_LIST`:
/// its two pipe ends, `pipe_ends`, `also`, and,
/// when `log` is `Some`, the log file its standard output and error are
/// redirected to (its standard input too, harmlessly — a child reads its
/// command pipe, never stdin).
fn spawn_in_job(
    command_line: &OsStr,
    job: &OwnedHandle,
    pipe_ends: [HANDLE; 2],
    also: &[HANDLE],
    log: Option<HANDLE>,
) -> io::Result<Spawned> {
    let mut inherited = pipe_ends.to_vec();
    inherited.extend_from_slice(also);
    inherited.extend(log);
    spawn_listed(
        command_line,
        Some(job),
        &inherited,
        log.map(|log| [log; 3]),
        CREATE_NO_WINDOW,
    )
}

/// Creates a process from `command_line` inside `job`, or, given none, in
/// the jobs this process is in alone, inheriting exactly `inherited`,
/// which are made inheritable for the `CreateProcessW` call alone, with
/// `standard` as its standard input, output and error when given (each of
/// them among `inherited`), and `flags`. Every process Verbatim starts, but
/// the ffmpeg its recording process starts, is started here, and labelled
/// from its creation at this process's level, which its token gives it too,
/// with no read, write or execute up ([`ProcessLabel`]), so no moment of its
/// life lets a Low-integrity process terminate, wait on or query it.
pub(super) fn spawn_listed(
    command_line: &OsStr,
    job: Option<&OwnedHandle>,
    inherited: &[HANDLE],
    standard: Option<[HANDLE; 3]>,
    flags: PROCESS_CREATION_FLAGS,
) -> io::Result<Spawned> {
    let mut command: Vec<u16> = command_line
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let inherited = inherited.to_vec();
    let label = ProcessLabel::own()?;
    let jobs: Vec<HANDLE> = job
        .map(|job| HANDLE(job.as_raw_handle().cast::<c_void>()))
        .into_iter()
        .collect();

    // Size, allocate, and fill the attribute list naming the inherited
    // handles.
    let mut size = 0usize;
    // SAFETY: the first call only reports the size needed; its failure with
    // "insufficient buffer" is expected.
    unsafe {
        let _ = InitializeProcThreadAttributeList(None, 2, None, &raw mut size);
    }
    // The list holds pointer-sized fields, so its buffer is allocated in
    // `usize`s, which aligns it for them.
    let mut buffer = vec![0usize; size.div_ceil(size_of::<usize>())];
    let attributes = LPPROC_THREAD_ATTRIBUTE_LIST(buffer.as_mut_ptr().cast());
    // SAFETY: `buffer` is at least `size` bytes, as the first call asked
    // for, aligned for a pointer, and outlives every use of `attributes`
    // below, which ends with the delete.
    unsafe {
        InitializeProcThreadAttributeList(Some(attributes), 2, None, &raw mut size)
            .map_err(io::Error::other)?;
    }
    let result = (|| {
        // SAFETY: `attributes` is initialized; `inherited` outlives the
        // CreateProcessW call that reads it, and its size is given.
        unsafe {
            UpdateProcThreadAttribute(
                attributes,
                0,
                usize_from(PROC_THREAD_ATTRIBUTE_HANDLE_LIST),
                Some(inherited.as_ptr().cast()),
                size_of_val(inherited.as_slice()),
                None,
                None,
            )
        }
        .map_err(io::Error::other)?;
        if !jobs.is_empty() {
            // SAFETY: as above, for `jobs`, one handle.
            unsafe {
                UpdateProcThreadAttribute(
                    attributes,
                    0,
                    usize_from(PROC_THREAD_ATTRIBUTE_JOB_LIST),
                    Some(jobs.as_ptr().cast()),
                    size_of_val(jobs.as_slice()),
                    None,
                    None,
                )
            }
            .map_err(io::Error::other)?;
        }
        let mut startup = STARTUPINFOEXW::default();
        startup.StartupInfo.cb = u32::try_from(size_of::<STARTUPINFOEXW>()).unwrap_or(0);
        startup.lpAttributeList = attributes;
        if let Some([input, output, error]) = standard {
            startup.StartupInfo.dwFlags |= STARTF_USESTDHANDLES;
            startup.StartupInfo.hStdInput = input;
            startup.StartupInfo.hStdOutput = output;
            startup.StartupInfo.hStdError = error;
        }
        let mut info = PROCESS_INFORMATION::default();
        // The handle list names only inheritable handles, so the child's
        // handles are inheritable for this call alone.
        // SAFETY: `inherited` is the handles the launch was given to pass on,
        // open until it returns, made inheritable for the creation below.
        if let Err(error) = unsafe { set_inheritable(&inherited, true) } {
            // SAFETY: the same handles, no longer to be inherited.
            let _ = unsafe { set_inheritable(&inherited, false) };
            return Err(error);
        }
        let labelled = label.attributes();
        // SAFETY: `command` is a NUL-terminated writable UTF-16 buffer; the
        // process's attributes point into `label`, alive for the call; the
        // startup information is correctly sized and carries the attribute
        // list; bInheritHandles is true, restricted by that list.
        let created = unsafe {
            CreateProcessW(
                None,
                Some(PWSTR(command.as_mut_ptr())),
                Some(&raw const labelled),
                None,
                true,
                flags | EXTENDED_STARTUPINFO_PRESENT,
                None,
                None,
                (&raw const startup).cast(),
                &raw mut info,
            )
        };
        // Straight after the call, which may have replaced the error mode,
        // whether or not it succeeded.
        verbatim_win32::error_reporting::hold();
        // Best effort: the caller closes these handles next anyway.
        // SAFETY: the same handles, no longer to be inherited.
        let _ = unsafe { set_inheritable(&inherited, false) };
        created.map_err(io::Error::other)?;
        close_handle(info.hThread);
        Ok(Spawned {
            process: info.hProcess,
            pid: info.dwProcessId,
        })
    })();
    // SAFETY: `attributes` was initialized above (a failed initialization
    // returned before here) and is no longer used.
    unsafe {
        DeleteProcThreadAttributeList(attributes);
    }
    result
}

/// Closes a raw handle we own, ignoring invalid ones.
pub(super) fn close_handle(handle: HANDLE) {
    if handle.is_invalid() || handle == INVALID_HANDLE_VALUE {
        return;
    }
    // SAFETY: `handle` is a valid handle we own and are done with.
    unsafe {
        let _ = windows::Win32::Foundation::CloseHandle(handle);
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::os::windows::process::CommandExt as _;
    use std::process::Command;
    use std::time::Duration;

    use verbatim_test_temp::TempFolder;
    use windows::Win32::System::Console::{GetConsoleProcessList, GetConsoleWindow};

    use super::*;
    use crate::job::ProcessHandle;

    /// This test, run again as the launcher and as its child.
    const THIS: &str = "launch::tests::a_contained_child_has_no_console_window";

    /// What the launcher finds on its line, and then the file its child writes
    /// to: filters that name no test.
    const LAUNCHER: &str = "launches";

    /// What the child finds on its line.
    const CHILD: &str = "says-its-console";

    /// Launches the child, its output to the file `output`, and waits for it to end.
    fn launcher(output: &str) {
        let job = create_job(JobEnd::KillOnClose).expect("a job");
        let nul = || File::open("NUL").expect("NUL opens");
        let (commands, messages) = (nul(), nul());
        let output = File::create(output).expect("the file");
        let handle = |file: &File| HANDLE(file.as_raw_handle());
        let arguments = format!("--exact {THIS} {CHILD} --nocapture");
        let exe = std::env::current_exe().expect("this program");
        let child = spawn_in_job(
            &command_line(&exe, arguments.as_ref()),
            &job,
            [handle(&commands), handle(&messages)],
            &[],
            Some(handle(&output)),
        )
        .expect("launched");
        // SAFETY: the handle the launch made, owned by nothing else.
        let process = unsafe { OwnedHandle::from_raw_handle(child.process.0) };
        let process = ProcessHandle::from(QueryHandle::from(process));
        let ended = process.wait_exit(Duration::from_secs(10));
        assert!(ended.expect("the wait"), "the child ends");
    }

    /// A child has no console window, which a user would see and hear opening.
    /// The launcher, unlike Core, has a console, with no window. A child launched
    /// without the flag would be on that one, which says what the launch lacks,
    /// where Core's would be given one with a window, and that terminal keep it.
    #[test]
    fn a_contained_child_has_no_console_window() {
        let line: Vec<String> = std::env::args().collect();
        if line.iter().any(|argument| argument == CHILD) {
            let mut on_it = [0; 8];
            // SAFETY: writes at most the array's length of ids to it.
            let on_it = unsafe { GetConsoleProcessList(&mut on_it) };
            // SAFETY: no arguments; reads this process's console.
            let window = !unsafe { GetConsoleWindow() }.is_invalid();
            println!("window {window}, {on_it} on its console");
            return;
        }
        let mut output = line.iter().skip_while(|argument| *argument != LAUNCHER);
        if let Some(output) = output.nth(1) {
            launcher(output);
            return;
        }
        let folder = TempFolder::new("launch-console-window");
        let output = folder.join("output.txt");
        let launched = Command::new(std::env::current_exe().expect("this program"))
            .args(["--exact", THIS, "--nocapture", LAUNCHER])
            .arg(&output)
            .creation_flags(CREATE_NO_WINDOW.0)
            .output()
            .expect("the launcher");
        assert!(launched.status.success(), "{launched:?}");
        let said = std::fs::read_to_string(&output).expect("the child's output");
        assert!(said.contains("window false, 1 on its console"), "{said}");
    }
}
