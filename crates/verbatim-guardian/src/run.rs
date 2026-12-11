//! The guardian's one thread (`docs/design/guardian.md`): its phase, its
//! instance pipe, the session mark, the breaker, and its one wait over its
//! handles and its hidden window's messages.

use std::io;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::Sender;
use std::thread::JoinHandle;
use std::time::Duration;

use verbatim_model::DEFECT_TARGET;
use verbatim_process::ExitRead;
use verbatim_process::child::end_without_detach;
use verbatim_process::guardian::job::{
    Access, GenerationJob, InJob, JobList, ProcessHandle, system_time,
};
use verbatim_process::guardian::page::{CoreLink, CrashRecord};
use verbatim_process::guardian::pipe::{Begun, Finished, InstancePipe, Pending};
use verbatim_process::guardian::snapshot::Snapshot;
use verbatim_process::guardian::window::{
    GuardianWindow, SessionMessage, Waitable, Woken, set_screen_reader_flag, unbiased_now,
};
use verbatim_process::scheduling::ThreadPriority;
use verbatim_protocol::peer::end::{CoreEnd, CoreExit, ENDED_BY_GUARDIAN, SHUTDOWN_LIMIT};
use verbatim_recording::line::{Apartment, GenerationLine};
use verbatim_recording::recorder::{Observed, Recorder};
use verbatim_win32::threads::MayBlock;

use crate::recording::{GuardianRecording, write_exit};

use crate::launch::{DECLINED, REPLACE, REPLACING};
use crate::logic::{
    After, Asked, Breaker, CONNECTION_DEADLINE, CRASH_EXIT_BOUND, EXITING_LIMIT, Extensions,
    Generation, GenerationEvent, GenerationGone, GenerationWait, Judging, Opened, Progress,
    STARTUP_LIMIT, Session, Then, Verdict, after_generation, judge_exit,
};

/// How many dumps of Core are kept (section 9).
const DUMPS_KEPT: usize = 10;

/// The screen reader flag as the guardian left it, so that its every way
/// out clears it once, a second clearer waiting for the first.
static FLAG: Mutex<FlagState> = Mutex::new(FlagState::Untouched);

/// What the guardian did to the screen reader flag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FlagState {
    /// Neither raised nor cleared.
    Untouched,
    /// Raised, and to be cleared.
    Raised,
    /// Cleared after it was raised.
    Cleared,
}

/// The flag's state, whose lock no holder can poison, since nothing under
/// it panics; a poisoned lock still holds a valid state.
fn flag_state() -> std::sync::MutexGuard<'static, FlagState> {
    FLAG.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Whether the guardian raises Windows' screen reader flag: a test's
/// guardian leaves it, since the user may be running another screen
/// reader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flag {
    /// Raised at the start and cleared at the exit.
    Raise,
    /// Left as it is.
    Leave,
}

/// What the guardian runs with.
#[derive(Debug)]
pub struct Options {
    /// Core's executable.
    pub core: PathBuf,
    /// The folder dumps of Core are written to.
    pub dumps: PathBuf,
    /// Whether the step-limit judgement is on: `--judge-steps`.
    pub judge_steps: bool,
    /// The run's recording.
    pub recording: GuardianRecording,
}

/// Raises the screen reader flag, if the options say to, holding the
/// flag's lock across the raise, so that a clear on another thread, as at
/// a console close, waits for it and then clears the flag.
pub fn raise_flag(flag: Flag) {
    if flag == Flag::Raise {
        let mut state = flag_state();
        match set_screen_reader_flag(true) {
            Ok(()) => *state = FlagState::Raised,
            Err(error) => tracing::warn!(%error, "the screen reader flag could not be raised"),
        }
    }
}

/// Clears the screen reader flag if the guardian raised it; any thread
/// may call it, the first call clearing it.
pub fn clear_flag() {
    let mut state = flag_state();
    match *state {
        FlagState::Raised => {
            *state = FlagState::Cleared;
            if let Err(error) = set_screen_reader_flag(false) {
                tracing::warn!(%error, "the screen reader flag could not be cleared");
            }
        }
        FlagState::Untouched | FlagState::Cleared => {}
    }
}

/// A confirmed end of the session, inside the window's procedure: the
/// session may end the moment it returns, so the flag is cleared and the
/// process ends; kill-on-close ends the generation (section 3.5).
fn session_ended() -> ! {
    tracing::info!("the session is ending; Verbatim exits");
    clear_flag();
    end_without_detach(0)
}

/// A snapshot of Core, kept until its dump is written. Its clone of Core's
/// address space broke away from Core's job, so neither the generation's
/// wait nor its end touches it.
#[derive(Debug)]
struct Dump {
    snapshot: Snapshot,
    record: Option<CrashRecord>,
    reason: &'static str,
    pid: u32,
}

/// Why the guardian ends a Core.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    /// It is judged hung, for this reason: it is snapshotted unless it
    /// was, and its end logged as a defect.
    Hung(&'static str),
    /// It had not started when a launch replaced it: no dump, no defect.
    Replaced,
}

/// Whether Core asked for a crash snapshot.
#[derive(Debug)]
enum Crash {
    /// No.
    Clear,
    /// It did, and it was taken, or failed; Core must exit by `end_by`.
    Snapshotted {
        dump: Option<Dump>,
        end_by: Duration,
    },
}

/// One Core: its process, its link, its generation's job and its
/// judgement.
#[derive(Debug)]
struct CoreRun {
    process: ProcessHandle,
    pid: u32,
    /// Its generation, the guardian's count of the Cores it started.
    generation: NonZeroU32,
    link: CoreLink,
    job: GenerationJob,
    judging: Judging,
    crash: Crash,
}

/// A dead Core's generation: its job, the wait for it, and the dump to
/// write once the next Core has started.
#[derive(Debug)]
struct DeadGeneration {
    job: GenerationJob,
    wait: GenerationWait<Process>,
    dump: Option<Dump>,
}

/// A process of a dead generation in the wait.
#[derive(Debug)]
struct Process {
    handle: ProcessHandle,
}

/// The guardian's phase (section 8).
#[derive(Debug)]
enum Phase {
    /// Before Core's first generation, the recording process is waited
    /// for: its `ready`, its exit or the deadline (`recording.md` 7.3).
    AwaitingRecorder {
        deadline: Duration,
        gone: GenerationGone,
    },
    /// Core has not set `started`.
    Starting { core: CoreRun, deadline: Duration },
    /// Core runs.
    Running { core: CoreRun },
    /// Core is asked to end: the guardian set a stop event, or Core set
    /// `exiting` of itself as its quit began, which is a stop with
    /// `Then::Exit`, so its end is judged as asked.
    Stopping {
        core: CoreRun,
        deadline: Duration,
        then: Then,
    },
    /// Core is gone, and its generation is waited out.
    Ending {
        generation: DeadGeneration,
        then: Then,
    },
    /// A restart held while the session may be ending.
    AwaitingSession { gone: GenerationGone },
}

impl Phase {
    const fn core(&self) -> Option<&CoreRun> {
        match self {
            Self::Starting { core, .. } | Self::Running { core } | Self::Stopping { core, .. } => {
                Some(core)
            }
            Self::Ending { .. } | Self::AwaitingSession { .. } | Self::AwaitingRecorder { .. } => {
                None
            }
        }
    }
}

/// The instance pipe's state (section 3.2).
#[derive(Debug)]
enum Instance {
    /// A connect is pending.
    Listening(Pending),
    /// A launch connected; its request is being read.
    Asked {
        read: Pending,
        deadline: Duration,
        connected_at: u64,
    },
    /// The launch was declined; the guardian waits for its close.
    Declined { read: Pending, deadline: Duration },
    /// The launch was told `Replacing`, and is waited on.
    HandingOver { launch: ProcessHandle },
}

/// What the guardian does next.
#[derive(Debug)]
#[expect(
    clippy::large_enum_variant,
    reason = "one value moved per pass on the guardian's one thread, off the event path"
)]
enum Next {
    /// Go on, in this phase.
    Go(Phase),
    /// Exit, the old generation gone.
    Exit(GenerationGone),
}

/// What one of the wait's handles is.
#[derive(Clone, Copy, Debug)]
enum Wake {
    /// The recording process exited or set `ready`.
    Recorder,
    Pipe,
    Launch,
    Core,
    Started,
    Exiting,
    SnapshotWanted,
    Generation(usize),
}

/// The generation's job as the generation wait reaches it.
struct JobView<'a>(&'a GenerationJob, &'a Recorder);

impl Generation for JobView<'_> {
    type Process = Process;

    fn list(&self) -> Option<Vec<u32>> {
        match self.0.processes() {
            JobList::Read(pids) => Some(pids),
            JobList::Failed(error) => {
                tracing::error!(target: DEFECT_TARGET, %error, "the generation's processes could not be listed");
                None
            }
        }
    }

    fn open(&self, pid: u32) -> Opened<Process> {
        let handle = match ProcessHandle::open(pid, Access::Watch) {
            Ok(handle) => handle,
            Err(error) => {
                tracing::warn!(pid, %error, "a process of the generation could not be opened; it is not waited on");
                return Opened::Passed;
            }
        };
        match self.0.holds(&handle) {
            InJob::Yes => Opened::Process(Process { handle }),
            InJob::No => Opened::Passed,
            InJob::Unknown(error) => {
                tracing::error!(target: DEFECT_TARGET, pid, %error, "whether a process is in the generation could not be read");
                Opened::Passed
            }
        }
    }

    fn terminate(&self) {
        if let Err(error) = self.0.terminate(ENDED_BY_GUARDIAN) {
            tracing::error!(target: DEFECT_TARGET, %error, "the generation's job could not be ended");
        }
    }

    fn exited(&self, pid: u32, process: &Process) {
        match process.handle.exit() {
            ExitRead::Exited(code) => {
                tracing::info!(pid, image = ?process.handle.image().ok(), code, "a process of the old generation exited");
                if let Some(pid) = NonZeroU32::new(pid) {
                    write_exit(self.1, pid, &process.handle, code);
                }
            }
            exit @ (ExitRead::Running | ExitRead::WaitFailed(_)) => {
                tracing::error!(target: DEFECT_TARGET, pid, ?exit, "a process woke the wait but is not read as exited");
            }
            ExitRead::Unread(error) => {
                tracing::warn!(pid, %error, "a process of the old generation exited; its code is unread");
            }
        }
    }

    fn left(&self, pid: u32, process: &Process) {
        tracing::error!(target: DEFECT_TARGET, pid, image = ?process.handle.image().ok(),
            "a process of the old generation outlived its bound; the next Core starts beside it");
    }
}

/// The guardian, on its one thread.
struct Guardian<'a> {
    pipe: &'a InstancePipe,
    window: GuardianWindow,
    options: Options,
    session: Session,
    breaker: Breaker,
    dumps: DumpWorker,
    /// The Core generations started, the last one's number.
    generations: u32,
}

/// The one thread that writes Core's dumps, one at a time and in order,
/// since the debug help library's functions, `MiniDumpWriteDump` among them, are
/// single-threaded: it is started at the first dump and joined at the
/// guardian's exit, once the last dump sent to it is written.
#[derive(Debug)]
enum DumpWorker {
    /// No dump has been asked for.
    Unstarted,
    /// It runs, writing each dump sent to it.
    Running {
        sender: Sender<Dump>,
        thread: JoinHandle<()>,
    },
}

impl DumpWorker {
    /// Sends `dump` to the worker, starting it at the first, on a
    /// low-priority thread; a worker that cannot start or that has ended is
    /// logged, with no dump.
    fn write(&mut self, folder: &Path, dump: Dump) {
        match self {
            Self::Running { sender, .. } => send_dump(sender, dump),
            Self::Unstarted => match spawn_dumps(folder) {
                Ok((sender, thread)) => {
                    send_dump(&sender, dump);
                    *self = Self::Running { sender, thread };
                }
                Err(error) => {
                    tracing::error!(target: DEFECT_TARGET, %error, "the dump thread could not start; no dump");
                }
            },
        }
    }

    /// Waits for every dump sent to be written.
    fn finish(self) {
        match self {
            Self::Unstarted => {}
            Self::Running { sender, thread } => {
                drop(sender);
                if thread.join().is_err() {
                    tracing::error!(target: DEFECT_TARGET, "the dump thread panicked");
                }
            }
        }
    }
}

/// Starts the dump thread, on a low-priority thread, giving its sender.
fn spawn_dumps(folder: &Path) -> io::Result<(Sender<Dump>, JoinHandle<()>)> {
    let (sender, receiver) = std::sync::mpsc::channel::<Dump>();
    let folder = folder.to_owned();
    let thread = MayBlock::spawn("verbatim-guardian-dump", move |_| {
        verbatim_process::scheduling::prioritize_role("dump", ThreadPriority::BelowNormal);
        for dump in receiver {
            write_dump(&folder, dump);
        }
    })?;
    Ok((sender, thread))
}

/// Sends `dump` to the dump thread, logging one that has ended.
fn send_dump(sender: &Sender<Dump>, dump: Dump) {
    if sender.send(dump).is_err() {
        tracing::error!(target: DEFECT_TARGET, "the dump thread has ended; no dump");
    }
}

/// Runs the guardian on a thread that may block, holding `pipe`, which
/// only a successful first-instance create makes, until it exits.
///
/// # Errors
///
/// The error that ended it: its window that could not be made, its wait
/// or an event that failed, or a thread that could not start.
pub fn run(pipe: InstancePipe, options: Options) -> io::Result<()> {
    let guardian = MayBlock::spawn("verbatim-guardian", move |_| {
        let _ = options
            .recording
            .log()
            .thread("verbatim-guardian", "guardian", Apartment::None);
        let window = GuardianWindow::create(session_ended)?;
        let mut guardian = Guardian {
            pipe: &pipe,
            window,
            options,
            session: Session::Going,
            breaker: Breaker::default(),
            dumps: DumpWorker::Unstarted,
            generations: 0,
        };
        let ended = guardian.serve();
        guardian.options.recording.read_exit();
        guardian.dumps.finish();
        ended
    })?;
    guardian
        .join()
        .map_err(|_panic| io::Error::other("the guardian's thread panicked"))?
}

impl Guardian<'_> {
    /// The guardian's loop, until it exits.
    fn serve(&mut self) -> io::Result<()> {
        let now = unbiased_now()?;
        let mut phase = match self.options.recording.awaits() {
            Some(limit) => Phase::AwaitingRecorder {
                deadline: now.saturating_add(limit),
                gone: GenerationGone::at_start(),
            },
            None => match self.start_core(GenerationGone::at_start(), now) {
                Next::Go(phase) => phase,
                Next::Exit(_gone) => return Ok(()),
            },
        };
        let (mut instance, listening) = self.listen(phase, now)?;
        phase = listening;
        loop {
            let now = unbiased_now()?;
            let (passed, checked) = self.check_times(instance, phase, now)?;
            instance = passed;
            phase = match checked {
                Next::Go(phase) => phase,
                Next::Exit(_gone) => return Ok(()),
            };
            let (wakes, woken) = {
                let (wakes, waitables, timeout) = self.wait_set(&instance, &phase, now);
                (wakes, self.window.wait(&waitables, timeout)?)
            };
            let now = unbiased_now()?;
            let next = match woken {
                Woken::Timeout => Next::Go(phase),
                Woken::Handle(index) => {
                    let Some(&wake) = wakes.get(index) else {
                        return Err(io::Error::other(format!(
                            "the wait woke for handle {index}, which it was not given"
                        )));
                    };
                    let (moved, next) = self.woken(wake, instance, phase, now)?;
                    instance = moved;
                    next
                }
                Woken::Message => {
                    let mut next = Next::Go(phase);
                    for message in self.window.messages() {
                        next = match next {
                            Next::Go(phase) => {
                                self.session_message(message, phase, &instance, now)?
                            }
                            exit @ Next::Exit(_) => exit,
                        };
                    }
                    next
                }
            };
            phase = match next {
                Next::Go(phase) => phase,
                Next::Exit(_gone) => return Ok(()),
            };
        }
    }

    /// The handles to wait on, what each is, and when to wake.
    fn wait_set<'a>(
        &'a self,
        instance: &'a Instance,
        phase: &'a Phase,
        now: Duration,
    ) -> (Vec<Wake>, Vec<Waitable<'a>>, Option<Duration>) {
        let mut waited: Vec<(Wake, Waitable<'a>)> = Vec::new();
        let mut due: Option<Duration> = None;
        let mut at = |time: Duration| due = Some(due.map_or(time, |due| due.min(time)));
        match instance {
            Instance::Listening(_) => {
                waited.push((Wake::Pipe, Waitable::signal(self.pipe.signal())));
            }
            Instance::Asked { deadline, .. } | Instance::Declined { deadline, .. } => {
                waited.push((Wake::Pipe, Waitable::signal(self.pipe.signal())));
                at(*deadline);
            }
            Instance::HandingOver { launch } => {
                waited.push((Wake::Launch, Waitable::process(launch)));
            }
        }
        match phase {
            Phase::Starting { core, deadline } => {
                waited.push((Wake::Core, Waitable::process(&core.process)));
                waited.push((Wake::Started, Waitable::signal(&core.link.started)));
                waited.push((Wake::Exiting, Waitable::signal(&core.link.exiting)));
                at(*deadline);
                crash_wakes(core, &mut waited, &mut at);
            }
            Phase::Running { core } => {
                waited.push((Wake::Core, Waitable::process(&core.process)));
                waited.push((Wake::Exiting, Waitable::signal(&core.link.exiting)));
                if let Some(read) = core.judging.due() {
                    at(read);
                }
                crash_wakes(core, &mut waited, &mut at);
            }
            Phase::Stopping { core, deadline, .. } => {
                waited.push((Wake::Core, Waitable::process(&core.process)));
                at(*deadline);
                crash_wakes(core, &mut waited, &mut at);
            }
            Phase::Ending { generation, .. } => {
                for (index, process) in generation.wait.waited().into_iter().enumerate() {
                    waited.push((Wake::Generation(index), Waitable::process(&process.handle)));
                }
                at(generation.wait.due());
            }
            Phase::AwaitingRecorder { deadline, .. } => {
                if let Some((process, ready)) = self.options.recording.awaited() {
                    waited.push((Wake::Recorder, Waitable::process(process)));
                    waited.push((Wake::Recorder, Waitable::signal(ready)));
                }
                at(*deadline);
            }
            Phase::AwaitingSession { .. } => {}
        }
        let (wakes, waitables) = waited.into_iter().unzip();
        (wakes, waitables, due.map(|due| due.saturating_sub(now)))
    }

    /// Acts on every time that has come: the instance's deadline, the
    /// phase's limits, the stamp's read and the generation's wait.
    fn check_times(
        &mut self,
        instance: Instance,
        phase: Phase,
        now: Duration,
    ) -> io::Result<(Instance, Next)> {
        let next = match phase {
            // A launch that replaces Verbatim while no Core has started:
            // the guardian exits, as it hands over at a generation's end.
            Phase::AwaitingRecorder { gone, .. }
                if matches!(instance, Instance::HandingOver { .. }) =>
            {
                tracing::info!(
                    "a launch replaces Verbatim before its first Core; the guardian exits"
                );
                return Ok((instance, Next::Exit(gone)));
            }
            Phase::AwaitingRecorder { deadline, gone } if now >= deadline => {
                tracing::warn!("the recording process set no ready within its limit; Core starts");
                self.start_core(gone, now)
            }
            Phase::Starting { core, deadline } if now >= deadline => {
                if debugged(&core) {
                    Next::Go(Phase::Starting {
                        core,
                        deadline: now.saturating_add(STARTUP_LIMIT),
                    })
                } else {
                    tracing::error!(target: DEFECT_TARGET, "Core did not start within its limit; it is ended");
                    Next::Go(self.end_core(core, Asked::Unasked, End::Hung("start"), now))
                }
            }
            Phase::Stopping {
                core,
                deadline,
                then,
            } if now >= deadline => {
                if debugged(&core) {
                    Next::Go(Phase::Stopping {
                        core,
                        deadline: now.saturating_add(EXITING_LIMIT),
                        then,
                    })
                } else {
                    tracing::error!(target: DEFECT_TARGET, "Core did not stop within its limit; it is ended");
                    Next::Go(self.end_core(core, Asked::Stop(then), End::Hung("exit"), now))
                }
            }
            Phase::Running { mut core } => {
                let link = &core.link;
                match core.judging.read_if_due(now, || link.stamp()) {
                    Verdict::Stuck if !debugged(&core) => {
                        tracing::error!(target: DEFECT_TARGET, "Core's thread is stuck in a turn; it is ended");
                        Next::Go(self.end_core(core, Asked::Unasked, End::Hung("hang"), now))
                    }
                    Verdict::Stuck | Verdict::Fine => Next::Go(Phase::Running { core }),
                }
            }
            Phase::Ending { generation, then } if now >= generation.wait.due() => {
                self.step_generation(generation, then, GenerationEvent::Time, &instance, now)
            }
            phase @ (Phase::Starting { .. }
            | Phase::Stopping { .. }
            | Phase::Ending { .. }
            | Phase::AwaitingSession { .. }
            | Phase::AwaitingRecorder { .. }) => Next::Go(phase),
        };
        let phase = match next {
            Next::Go(phase) => self.check_crash_bound(phase, now),
            exit @ Next::Exit(_) => return Ok((instance, exit)),
        };
        let Next::Go(phase) = phase else {
            return Ok((instance, phase));
        };
        match instance {
            Instance::Asked { read, deadline, .. } | Instance::Declined { read, deadline }
                if now >= deadline =>
            {
                tracing::warn!(
                    "a launch's request passed its deadline; the instance listens again"
                );
                drop(read);
                let (instance, phase) = self.relisten(phase, now)?;
                Ok((instance, Next::Go(phase)))
            }
            instance @ (Instance::Listening(_)
            | Instance::Asked { .. }
            | Instance::Declined { .. }
            | Instance::HandingOver { .. }) => Ok((instance, Next::Go(phase))),
        }
    }

    /// Ends a Core that asked for a snapshot and did not exit within its
    /// bound.
    fn check_crash_bound(&mut self, phase: Phase, now: Duration) -> Next {
        let passed = phase.core().is_some_and(
            |core| matches!(core.crash, Crash::Snapshotted { end_by, .. } if now >= end_by),
        );
        if !passed {
            return Next::Go(phase);
        }
        tracing::error!(target: DEFECT_TARGET, "Core did not exit after its crash snapshot; it is ended");
        match phase {
            Phase::Stopping { core, then, .. } => {
                Next::Go(self.end_core(core, Asked::Stop(then), End::Hung("crash"), now))
            }
            Phase::Starting { core, .. } | Phase::Running { core } => {
                Next::Go(self.end_core(core, Asked::Unasked, End::Hung("crash"), now))
            }
            phase @ (Phase::Ending { .. }
            | Phase::AwaitingSession { .. }
            | Phase::AwaitingRecorder { .. }) => Next::Go(phase),
        }
    }

    /// Acts on the handle that woke the wait.
    fn woken(
        &mut self,
        wake: Wake,
        instance: Instance,
        phase: Phase,
        now: Duration,
    ) -> io::Result<(Instance, Next)> {
        Ok(match wake {
            Wake::Recorder => match phase {
                Phase::AwaitingRecorder { gone, .. } => {
                    tracing::info!("the recording process is ready or has exited; Core starts");
                    let next = self.start_core(gone, now);
                    (instance, next)
                }
                phase @ (Phase::Starting { .. }
                | Phase::Running { .. }
                | Phase::Stopping { .. }
                | Phase::Ending { .. }
                | Phase::AwaitingSession { .. }) => (instance, Next::Go(phase)),
            },
            Wake::Pipe => {
                let (instance, phase) = self.pipe_event(instance, phase, now)?;
                (instance, Next::Go(phase))
            }
            Wake::Launch => {
                tracing::warn!(
                    "the launch that was replacing Verbatim exited; the instance listens again"
                );
                drop(instance);
                let (instance, phase) = self.relisten(phase, now)?;
                (instance, Next::Go(phase))
            }
            Wake::Started => match phase {
                Phase::Starting { mut core, .. } => {
                    tracing::info!(pid = core.pid, "Core started");
                    core.judging = Judging::starting(self.options.judge_steps, now);
                    (instance, Next::Go(Phase::Running { core }))
                }
                phase @ (Phase::Running { .. }
                | Phase::Stopping { .. }
                | Phase::Ending { .. }
                | Phase::AwaitingSession { .. }
                | Phase::AwaitingRecorder { .. }) => (instance, Next::Go(phase)),
            },
            Wake::Exiting => match phase {
                Phase::Starting { core, .. } | Phase::Running { core } => {
                    tracing::info!(pid = core.pid, "Core is exiting");
                    let deadline = now.saturating_add(EXITING_LIMIT);
                    (
                        instance,
                        Next::Go(Phase::Stopping {
                            core,
                            deadline,
                            then: Then::Exit,
                        }),
                    )
                }
                phase @ (Phase::Stopping { .. }
                | Phase::Ending { .. }
                | Phase::AwaitingSession { .. }
                | Phase::AwaitingRecorder { .. }) => (instance, Next::Go(phase)),
            },
            Wake::SnapshotWanted => (instance, Next::Go(Self::snapshot_wanted(phase, now)?)),
            Wake::Core => {
                let next = self.core_exited(phase, &instance, now);
                (instance, next)
            }
            Wake::Generation(index) => match phase {
                Phase::Ending { generation, then } => {
                    let next = self.step_generation(
                        generation,
                        then,
                        GenerationEvent::Exited(index),
                        &instance,
                        now,
                    );
                    (instance, next)
                }
                phase @ (Phase::Starting { .. }
                | Phase::Running { .. }
                | Phase::Stopping { .. }
                | Phase::AwaitingSession { .. }
                | Phase::AwaitingRecorder { .. }) => (instance, Next::Go(phase)),
            },
        })
    }

    /// Core's process exited: its code judged, and its generation waited
    /// out. A Core that set `exiting` before it exited began a quit, which
    /// is judged as asked whether or not the wait saw `exiting` first: the
    /// wait gives the lowest of the handles signalled, so a Core that set
    /// `exiting` and exited while the guardian was busy wakes it as an
    /// exit.
    fn core_exited(&mut self, phase: Phase, instance: &Instance, now: Duration) -> Next {
        let (core, asked) = match phase {
            Phase::Stopping { core, then, .. } => (core, Asked::Stop(then)),
            Phase::Starting { core, .. } | Phase::Running { core } => {
                let asked = if core.link.exiting.is_set() {
                    tracing::info!(pid = core.pid, "Core is exiting");
                    Asked::Stop(Then::Exit)
                } else {
                    Asked::Unasked
                };
                (core, asked)
            }
            phase @ (Phase::Ending { .. }
            | Phase::AwaitingSession { .. }
            | Phase::AwaitingRecorder { .. }) => {
                return Next::Go(phase);
            }
        };
        let exit = match core.process.exit() {
            ExitRead::Exited(exit_code) => {
                if let Some(pid) = NonZeroU32::new(core.pid) {
                    write_exit(self.options.recording.log(), pid, &core.process, exit_code);
                }
                CoreExit::parse(exit_code)
            }
            ExitRead::Unread(error) => {
                tracing::error!(target: DEFECT_TARGET, %error, "Core's exit code could not be read");
                CoreExit::Unread
            }
            // Its handle is signalled only at its exit; were it to run, the
            // generation's wait ends it with the rest.
            exit @ (ExitRead::Running | ExitRead::WaitFailed(_)) => {
                tracing::error!(target: DEFECT_TARGET, ?exit, "Core's process woke the wait but is not read as exited");
                CoreExit::Unread
            }
        };
        let counted = self.breaker.history().len();
        let then = judge_exit(asked, exit, self.session, &mut self.breaker, now);
        if exit == CoreExit::Ended(CoreEnd::Stopped) {
            tracing::info!(pid = core.pid, ?then, "Core exited");
        } else {
            tracing::error!(target: DEFECT_TARGET, pid = core.pid, ?exit, ?then, "Core exited abnormally");
        }
        self.tripped(counted, then);
        let why = format!("{exit:?}, then {then:?}");
        self.options.recording.log().observe(|| {
            Observed::Generation(GenerationLine::End {
                n: core.generation,
                why,
            })
        });
        let CoreRun {
            job, crash, link, ..
        } = core;
        drop(link);
        let dump = match crash {
            Crash::Clear => None,
            Crash::Snapshotted { dump, .. } => dump,
        };
        match GenerationWait::after_exit(
            &JobView(&job, self.options.recording.log()),
            now,
            SHUTDOWN_LIMIT,
        ) {
            Progress::Gone(gone) => self.generation_gone(gone, then, dump, instance, now),
            Progress::Waiting(wait) => Next::Go(Phase::Ending {
                generation: DeadGeneration { job, wait, dump },
                then,
            }),
        }
    }

    /// Logs the breaker's third, if this judgement counted it.
    fn tripped(&self, counted: usize, then: Then) {
        if then == Then::Exit && self.breaker.history().len() > counted {
            tracing::error!(target: DEFECT_TARGET, exits = ?self.breaker.history(),
                "Core ended abnormally three times within 120 seconds; Verbatim stops");
        }
    }

    /// Snapshots Core at its crash handshake and answers it.
    fn snapshot_wanted(phase: Phase, now: Duration) -> io::Result<Phase> {
        let mut phase = phase;
        let core = match &mut phase {
            Phase::Starting { core, .. }
            | Phase::Running { core }
            | Phase::Stopping { core, .. } => core,
            Phase::Ending { .. }
            | Phase::AwaitingSession { .. }
            | Phase::AwaitingRecorder { .. } => {
                return Ok(phase);
            }
        };
        let record = core.link.crash();
        tracing::error!(target: DEFECT_TARGET, pid = core.pid, ?record, "Core crashed; it is snapshotted");
        // A record Core did not write whole is logged above; the dump is
        // written without its exception.
        let dump = snapshot((&core.process, core.pid), record.ok(), "crash");
        core.link.snapshot_taken.set()?;
        core.crash = Crash::Snapshotted {
            dump,
            end_by: now.saturating_add(CRASH_EXIT_BOUND),
        };
        Ok(phase)
    }

    /// Ends a Core, hung or replaced as it starts: snapshots a hung one
    /// unless it was, terminates it, judges its end and waits out its
    /// generation, its own exit first.
    fn end_core(&mut self, core: CoreRun, asked: Asked, why: End, now: Duration) -> Phase {
        let CoreRun {
            process,
            pid,
            generation,
            link,
            job,
            crash,
            ..
        } = core;
        let dump = match (crash, why) {
            (Crash::Snapshotted { dump, .. }, End::Hung(_) | End::Replaced) => dump,
            (Crash::Clear, End::Hung(reason)) => snapshot((&process, pid), None, reason),
            (Crash::Clear, End::Replaced) => None,
        };
        drop(link);
        if let Err(error) = process.terminate(ENDED_BY_GUARDIAN) {
            tracing::error!(target: DEFECT_TARGET, %error, "Core could not be ended");
        }
        let counted = self.breaker.history().len();
        let then = judge_exit(
            asked,
            CoreExit::EndedByGuardian,
            self.session,
            &mut self.breaker,
            now,
        );
        match why {
            End::Hung(reason) => {
                tracing::error!(target: DEFECT_TARGET, pid, reason, exit = ?CoreExit::EndedByGuardian, ?then,
                    "Core exited abnormally");
            }
            End::Replaced => {
                tracing::info!(
                    pid,
                    ?then,
                    "a starting Core was ended for the launch that replaces it"
                );
            }
        }
        self.tripped(counted, then);
        let ended = match why {
            End::Hung(reason) => format!("hung at {reason}, then {then:?}"),
            End::Replaced => format!("replaced as it started, then {then:?}"),
        };
        self.options.recording.log().observe(|| {
            Observed::Generation(GenerationLine::End {
                n: generation,
                why: ended,
            })
        });
        let wait = GenerationWait::after_ending(Process { handle: process }, pid, now);
        Phase::Ending {
            generation: DeadGeneration { job, wait, dump },
            then,
        }
    }

    /// Moves a dead generation's wait.
    fn step_generation(
        &mut self,
        generation: DeadGeneration,
        then: Then,
        event: GenerationEvent,
        instance: &Instance,
        now: Duration,
    ) -> Next {
        let DeadGeneration { job, wait, dump } = generation;
        match wait.step(
            &JobView(&job, self.options.recording.log()),
            event,
            now,
            SHUTDOWN_LIMIT,
        ) {
            Progress::Waiting(wait) => Next::Go(Phase::Ending {
                generation: DeadGeneration { job, wait, dump },
                then,
            }),
            Progress::Gone(gone) => {
                drop(job);
                self.generation_gone(gone, then, dump, instance, now)
            }
        }
    }

    /// The one rule at a generation's end, then the dump written, after
    /// the next Core's start so that its writing does not delay the start.
    fn generation_gone(
        &mut self,
        gone: GenerationGone,
        then: Then,
        dump: Option<Dump>,
        instance: &Instance,
        now: Duration,
    ) -> Next {
        let next = self.after_gone(gone, then, instance, now);
        if let Some(dump) = dump {
            self.write_dump(dump);
        }
        next
    }

    /// The one rule with the old generation gone (section 3.3): a launch
    /// taking over makes the guardian exit; else `then` decides, a restart
    /// held while the session may be ending.
    fn after_gone(
        &mut self,
        gone: GenerationGone,
        then: Then,
        instance: &Instance,
        now: Duration,
    ) -> Next {
        let handing_over = matches!(instance, Instance::HandingOver { .. });
        match after_generation(handing_over, then, self.session) {
            After::Exit => {
                tracing::info!(
                    handing_over,
                    "the old generation is gone; the guardian exits"
                );
                Next::Exit(gone)
            }
            After::Start => self.start_core(gone, now),
            After::AwaitSession => {
                tracing::info!("the session may be ending; the restart waits for it");
                Next::Go(Phase::AwaitingSession { gone })
            }
        }
    }

    /// Starts a Core in a new generation job.
    fn start_core(&mut self, gone: GenerationGone, now: Duration) -> Next {
        let extensions = self.breaker.extensions(now);
        let Some(generation) = self.generations.checked_add(1).and_then(NonZeroU32::new) else {
            tracing::error!(target: DEFECT_TARGET, "the guardian's count of generations ran out; Verbatim exits");
            return Next::Exit(gone);
        };
        self.generations = generation.get();
        let recording = self.options.recording.for_generation(generation);
        let started = (|| {
            let link = CoreLink::new()?;
            let job = GenerationJob::create(None)?;
            let mut arguments = std::ffi::OsString::from(format!("--guardian {}", link.argument()));
            if extensions == Extensions::Off {
                arguments.push(" --extensions-off");
            }
            arguments.push(recording.arguments());
            let (process, pid) = job.start(&self.options.core, &arguments, &link.inherited())?;
            Ok::<_, io::Error>(CoreRun {
                process,
                pid,
                generation,
                link,
                job,
                judging: Judging::Off,
                crash: Crash::Clear,
            })
        })();
        match started {
            Ok(core) => {
                tracing::info!(
                    pid = core.pid,
                    generation,
                    ?extensions,
                    ?recording,
                    "Core is starting"
                );
                match (NonZeroU32::new(core.pid), core.process.created()) {
                    (Some(pid), Ok(created)) => self.options.recording.log().observe(|| {
                        Observed::Generation(GenerationLine::Start {
                            n: generation,
                            pid,
                            created,
                        })
                    }),
                    (None, _) => tracing::warn!(
                        "Core's process id reads as 0; its generation's start is not recorded"
                    ),
                    (Some(_), Err(error)) => tracing::warn!(
                        %error,
                        "Core's creation time is unread; its generation's start is not recorded"
                    ),
                }
                let GenerationGone { .. } = gone;
                Next::Go(Phase::Starting {
                    core,
                    deadline: now.saturating_add(STARTUP_LIMIT),
                })
            }
            Err(error) => {
                tracing::error!(%error, core = %self.options.core.display(), "Core could not be started; Verbatim exits");
                Next::Exit(gone)
            }
        }
    }

    /// A message the hidden window was told.
    fn session_message(
        &mut self,
        message: SessionMessage,
        phase: Phase,
        instance: &Instance,
        now: Duration,
    ) -> io::Result<Next> {
        Ok(match message {
            SessionMessage::QueryEnd => {
                tracing::info!("the session may be ending");
                self.session = Session::MayEnd;
                Next::Go(phase)
            }
            SessionMessage::Cancelled => {
                tracing::info!("the end of the session was cancelled");
                self.session = Session::Going;
                match phase {
                    // The held restart, decided again by the one rule: a
                    // launch that asked meanwhile takes over.
                    Phase::AwaitingSession { gone } => {
                        self.after_gone(gone, Then::Restart, instance, now)
                    }
                    phase @ (Phase::Starting { .. }
                    | Phase::Running { .. }
                    | Phase::Stopping { .. }
                    | Phase::Ending { .. }
                    | Phase::AwaitingRecorder { .. }) => Next::Go(phase),
                }
            }
            SessionMessage::CloseApp => {
                tracing::info!("Restart Manager closes Verbatim; it quits");
                match phase {
                    Phase::Starting { core, .. } | Phase::Running { core } => {
                        Next::Go(stop(core, Then::Exit, now)?)
                    }
                    Phase::Stopping { core, deadline, .. } => {
                        core.link.stop_quit.set()?;
                        Next::Go(Phase::Stopping {
                            core,
                            deadline,
                            then: Then::Exit,
                        })
                    }
                    Phase::Ending { generation, .. } => Next::Go(Phase::Ending {
                        generation,
                        then: Then::Exit,
                    }),
                    Phase::AwaitingSession { gone } | Phase::AwaitingRecorder { gone, .. } => {
                        Next::Exit(gone)
                    }
                }
            }
            SessionMessage::Resumed => match phase {
                Phase::Running { mut core } => {
                    core.judging.resume();
                    Next::Go(Phase::Running { core })
                }
                phase @ (Phase::Starting { .. }
                | Phase::Stopping { .. }
                | Phase::Ending { .. }
                | Phase::AwaitingSession { .. }
                | Phase::AwaitingRecorder { .. }) => Next::Go(phase),
            },
        })
    }

    /// Listens on the instance pipe.
    fn listen(&mut self, phase: Phase, now: Duration) -> io::Result<(Instance, Phase)> {
        for _ in 0..2 {
            match self.pipe.listen() {
                Begun::Waiting(pending) => return Ok((Instance::Listening(pending), phase)),
                Begun::Done(Finished::Connected) => return self.connected(phase, now),
                Begun::Done(finished) => {
                    tracing::error!(target: DEFECT_TARGET, ?finished, "the instance pipe's listen failed");
                    self.disconnect();
                }
            }
        }
        Err(io::Error::other("the instance pipe cannot be listened on"))
    }

    /// Ends the connection, logging a failure.
    fn disconnect(&self) {
        if let Err(error) = self.pipe.disconnect() {
            tracing::error!(target: DEFECT_TARGET, %error, "the instance pipe could not be disconnected");
        }
    }

    /// Disconnects the launch and listens again.
    fn relisten(&mut self, phase: Phase, now: Duration) -> io::Result<(Instance, Phase)> {
        self.disconnect();
        self.listen(phase, now)
    }

    /// A launch connected: its request is read.
    fn connected(&mut self, phase: Phase, now: Duration) -> io::Result<(Instance, Phase)> {
        let connected_at = system_time();
        let deadline = now.saturating_add(CONNECTION_DEADLINE);
        match self.pipe.read() {
            Begun::Waiting(read) => Ok((
                Instance::Asked {
                    read,
                    deadline,
                    connected_at,
                },
                phase,
            )),
            Begun::Done(finished) => {
                self.read_request(finished, phase, connected_at, deadline, now)
            }
        }
    }

    /// A launch's request, read.
    fn read_request(
        &mut self,
        finished: Finished,
        phase: Phase,
        connected_at: u64,
        deadline: Duration,
        now: Duration,
    ) -> io::Result<(Instance, Phase)> {
        match finished {
            Finished::Read(REPLACE) => self.request(phase, connected_at, deadline, now),
            finished @ (Finished::Connected
            | Finished::Read(_)
            | Finished::Closed
            | Finished::Failed(_)) => {
                tracing::warn!(
                    ?finished,
                    "a launch's request was not read; the instance listens again"
                );
                self.relisten(phase, now)
            }
        }
    }

    /// The instance pipe's event: its operation ended.
    fn pipe_event(
        &mut self,
        instance: Instance,
        phase: Phase,
        now: Duration,
    ) -> io::Result<(Instance, Phase)> {
        match instance {
            Instance::Listening(pending) => match pending.poll() {
                Err(pending) => Ok((Instance::Listening(pending), phase)),
                Ok(Finished::Connected) => self.connected(phase, now),
                Ok(finished) => {
                    tracing::error!(target: DEFECT_TARGET, ?finished, "the instance pipe's connect failed");
                    self.relisten(phase, now)
                }
            },
            Instance::Asked {
                read,
                deadline,
                connected_at,
            } => match read.poll() {
                Err(read) => Ok((
                    Instance::Asked {
                        read,
                        deadline,
                        connected_at,
                    },
                    phase,
                )),
                Ok(finished) => self.read_request(finished, phase, connected_at, deadline, now),
            },
            Instance::Declined { read, deadline } => match read.poll() {
                Err(read) => Ok((Instance::Declined { read, deadline }, phase)),
                Ok(_) => self.relisten(phase, now),
            },
            handing @ Instance::HandingOver { .. } => Ok((handing, phase)),
        }
    }

    /// Decides a launch's `Replace` by the phase at its turn, always
    /// answered `Replacing` (section 3.3): a Core that has not started is
    /// ended at once, as at a hang but with no dump, so that a user can
    /// always restart a Verbatim stuck as it starts by launching it again
    /// (Dickson, 2026-12-09); a running Core is told to stop; a Core
    /// already ending or gone is left to its end.
    fn request(
        &mut self,
        phase: Phase,
        connected_at: u64,
        deadline: Duration,
        now: Duration,
    ) -> io::Result<(Instance, Phase)> {
        let launch = match self.launch_process(connected_at) {
            Ok(launch) => launch,
            Err(miss) => {
                tracing::warn!(miss, "the replacing launch could not be checked; declined");
                return self.decline(phase, deadline, now);
            }
        };
        if let Err(error) = self.pipe.answer(REPLACING, CONNECTION_DEADLINE) {
            tracing::warn!(%error, "the replacing launch could not be answered; the instance listens again");
            return self.relisten(phase, now);
        }
        // The connection is kept: a disconnect discards an answer the
        // launch has not read yet, and the guardian listens no more while
        // it hands over, so only its exit, or the launch's, closes it.
        let phase = match phase {
            Phase::Starting { core, .. } => {
                tracing::info!(phase = "starting", "a launch replaces Verbatim");
                self.end_core(core, Asked::Stop(Then::Restart), End::Replaced, now)
            }
            Phase::Running { core } => {
                tracing::info!(phase = "running", "a launch replaces Verbatim");
                stop(core, Then::Restart, now)?
            }
            phase @ (Phase::Stopping { .. }
            | Phase::Ending { .. }
            | Phase::AwaitingSession { .. }) => {
                tracing::info!(phase = "ending", "a launch replaces Verbatim");
                phase
            }
            // The guardian exits at its next pass, once the launch is
            // answered (`recording.md` 7.3).
            phase @ Phase::AwaitingRecorder { .. } => {
                tracing::info!(
                    phase = "awaiting the recording process",
                    "a launch replaces Verbatim"
                );
                phase
            }
        };
        Ok((Instance::HandingOver { launch }, phase))
    }

    /// Answers `Declined` and waits for the launch's close.
    fn decline(
        &mut self,
        phase: Phase,
        deadline: Duration,
        now: Duration,
    ) -> io::Result<(Instance, Phase)> {
        if let Err(error) = self.pipe.answer(DECLINED, CONNECTION_DEADLINE) {
            tracing::warn!(%error, "a declined launch could not be answered");
            return self.relisten(phase, now);
        }
        match self.pipe.read() {
            Begun::Waiting(read) => Ok((Instance::Declined { read, deadline }, phase)),
            Begun::Done(_) => self.relisten(phase, now),
        }
    }

    /// The connected launch's process, kept only if it was created before
    /// its connection.
    fn launch_process(&self, connected_at: u64) -> Result<ProcessHandle, String> {
        let pid = self
            .pipe
            .client_pid()
            .map_err(|error| format!("its pid is unread: {error}"))?;
        let launch = ProcessHandle::open(pid, Access::Watch)
            .map_err(|error| format!("it cannot be opened: {error}"))?;
        match launch.created() {
            Ok(created) if created < connected_at => Ok(launch),
            Ok(_) => Err("its pid names a process made later".to_owned()),
            Err(error) => Err(format!("its creation time is unread: {error}")),
        }
    }

    /// Writes a dump on a short-lived low-priority thread, the 10 newest
    /// kept.
    fn write_dump(&mut self, dump: Dump) {
        self.dumps.write(&self.options.dumps, dump);
    }
}

/// Sets Core's stop event for `then` and gives the stopping phase.
fn stop(core: CoreRun, then: Then, now: Duration) -> io::Result<Phase> {
    match then {
        Then::Exit => core.link.stop_quit.set()?,
        Then::Restart => core.link.stop_replaced.set()?,
    }
    Ok(Phase::Stopping {
        core,
        deadline: now.saturating_add(EXITING_LIMIT),
        then,
    })
}

/// Whether a debugger is attached to Core, which suspends judging. A read
/// that fails is logged and judged as no debugger, since a hang must not
/// go unjudged for want of the read.
fn debugged(core: &CoreRun) -> bool {
    match core.process.debugged() {
        Ok(debugged) => debugged,
        Err(error) => {
            tracing::warn!(%error, "whether a debugger is attached to Core could not be read; Core is judged");
            false
        }
    }
}

/// The waits of a Core's crash handshake, while it has not asked.
fn crash_wakes<'a>(
    core: &'a CoreRun,
    waited: &mut Vec<(Wake, Waitable<'a>)>,
    at: &mut impl FnMut(Duration),
) {
    match core.crash {
        Crash::Clear => waited.push((
            Wake::SnapshotWanted,
            Waitable::signal(&core.link.snapshot_wanted),
        )),
        Crash::Snapshotted { end_by, .. } => at(end_by),
    }
}

/// Snapshots Core, giving the dump to write, or none at a failure, logged.
fn snapshot(
    (process, pid): (&ProcessHandle, u32),
    record: Option<CrashRecord>,
    reason: &'static str,
) -> Option<Dump> {
    match Snapshot::capture(process, pid) {
        Ok(snapshot) => Some(Dump {
            snapshot,
            record,
            reason,
            pid,
        }),
        Err(code) => {
            tracing::error!(target: DEFECT_TARGET, code, "Core could not be snapshotted; no dump");
            None
        }
    }
}

/// Writes a dump into `folder`, keeping the newest.
fn write_dump(folder: &Path, dump: Dump) {
    if let Err(error) = std::fs::create_dir_all(folder) {
        tracing::error!(%error, folder = %folder.display(), "the dumps folder could not be made; no dump");
        return;
    }
    prune(folder);
    // Core's pid keeps apart the dumps of Cores that end within one
    // millisecond.
    let path = folder.join(format!(
        "core-{}-{}-{}.dmp",
        utc_now(),
        dump.pid,
        dump.reason
    ));
    let Dump {
        snapshot, record, ..
    } = dump;
    match snapshot.write_dump(&path, record) {
        Ok(()) => tracing::info!(path = %path.display(), "Core's dump was written"),
        Err(error) => {
            tracing::error!(target: DEFECT_TARGET, %error, path = %path.display(), "Core's dump could not be written");
        }
    }
}

/// Deletes the oldest dumps of Core, leaving room for one more within
/// [`DUMPS_KEPT`]; their names sort by time.
fn prune(folder: &Path) {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) => {
            tracing::warn!(%error, folder = %folder.display(), "the dumps folder could not be read; no old dump is deleted");
            return;
        }
    };
    let mut dumps: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    name.starts_with("core-")
                        && Path::new(name)
                            .extension()
                            .is_some_and(|extension| extension.eq_ignore_ascii_case("dmp"))
                })
        })
        .collect();
    dumps.sort();
    let surplus = dumps.len().saturating_sub(DUMPS_KEPT - 1);
    for old in dumps.into_iter().take(surplus) {
        if let Err(error) = std::fs::remove_file(&old) {
            tracing::warn!(%error, path = %old.display(), "an old dump could not be deleted");
        }
    }
}

/// The time now in UTC, as `YYYYMMDDTHHMMSS.mmmZ`, which sorts by time;
/// a clock before 1970 is logged and reads as 1970, the dump still
/// written, its pid keeping it apart.
fn utc_now() -> String {
    let (seconds, millis) = match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
    {
        Ok(since) => (since.as_secs(), since.subsec_millis()),
        Err(before) => {
            tracing::warn!(by = ?before.duration(), "the clock is before 1970; the dump's name reads 1970");
            (0, 0)
        }
    };
    let days = seconds / 86_400;
    let rest = seconds % 86_400;
    let (year, month, day) = civil(days);
    format!(
        "{year:04}{month:02}{day:02}T{:02}{:02}{:02}.{millis:03}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// The calendar date of a day count since 1970-01-01, after Howard
/// Hinnant's `civil_from_days`.
///
/// Every operation saturates; none can reach a bound for a day count of
/// this era.
const fn civil(days: u64) -> (u64, u64, u64) {
    let shifted = days.saturating_add(719_468);
    let era = shifted.wrapping_div(146_097);
    let of_era = shifted.saturating_sub(era.saturating_mul(146_097));
    let year_of_era = of_era
        .saturating_sub(of_era.wrapping_div(1460))
        .saturating_add(of_era.wrapping_div(36_524))
        .saturating_sub(of_era.wrapping_div(146_096))
        .wrapping_div(365);
    let day_of_year = of_era.saturating_sub(
        year_of_era
            .saturating_mul(365)
            .saturating_add(year_of_era.wrapping_div(4))
            .saturating_sub(year_of_era.wrapping_div(100)),
    );
    let shifted_month = day_of_year
        .saturating_mul(5)
        .saturating_add(2)
        .wrapping_div(153);
    let day = day_of_year
        .saturating_sub(
            shifted_month
                .saturating_mul(153)
                .saturating_add(2)
                .wrapping_div(5),
        )
        .saturating_add(1);
    let month = if shifted_month < 10 {
        shifted_month.saturating_add(3)
    } else {
        shifted_month.saturating_sub(9)
    };
    let year = year_of_era
        .saturating_add(era.saturating_mul(400))
        .saturating_add(if month <= 2 { 1 } else { 0 });
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::civil;

    #[test]
    fn a_day_count_is_its_calendar_date() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(11_016), (2000, 2, 29));
        assert_eq!(civil(20_796), (2026, 12, 9));
    }
}
