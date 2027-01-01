//! The guardian's one thread (ADR 0010, "The guardian"): its phase, its
//! instance pipe, the session mark, the breaker, and its one wait over its
//! handles and its hidden window's messages.

mod dumps;
mod flag;
mod generations;
mod requests;
#[cfg(test)]
mod start_tests;

use std::convert::Infallible;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use serde::Serialize;
use verbatim_guardian_live::core::Request;
use verbatim_guardian_live::dump::{DumpWriter, Minidump};
use verbatim_guardian_live::instance::{InstancePipe, Pending};
use verbatim_guardian_live::process::{ExitRead, ProcessHandle, end_without_detach};
use verbatim_guardian_live::run::{MayBlock, finish as finish_log};
use verbatim_guardian_live::window::{
    GuardianWindow, SessionMessage, Waitable, Woken, unbiased_now,
};
use verbatim_log::{self as log, Category};
use verbatim_protocol::peer::recording::Stopped;
use verbatim_recording::extra::DumpReason;
use verbatim_recording::line::Apartment;

use crate::lines::{FromWindows, Leaves, NoRequest, Observed, OtherLaunch, Turn};
use crate::recording::GuardianRecording;

use crate::logic::{
    Asked, Breaker, EXITING_LIMIT, GenerationEvent, GenerationGone, Judging, STARTUP_LIMIT,
    Session, Then, Verdict,
};

pub use flag::{Flag, clear_flag, raise_flag};
use generations::{CoreRun, DeadGeneration};

/// What the guardian runs with.
#[derive(Debug)]
pub struct Options {
    /// Core's executable.
    pub core: PathBuf,
    /// The folder dumps of Core are written to in a run that does not record.
    pub dumps: PathBuf,
    /// The run's recording.
    pub recording: GuardianRecording,
}

/// A confirmed end of the session, inside the window's procedure: the
/// session may end the moment it returns, so the flag is cleared, then the
/// recording's `stopped` line and the log's last lines are written, and the
/// process ends; kill-on-close ends the generation. The log's end waits at
/// most 1.1 seconds of the 5 that Windows gives this message, and gives up
/// saying nothing.
fn session_ended() -> ! {
    log::info!(Category::Processes, "the session is ending; Verbatim exits");
    clear_flag();
    finish_log(verbatim_recording::recorder::quit());
    end_without_detach(0)
}

/// Why the guardian ends a Core.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    /// It is judged hung: it is snapshotted unless it was, and its end logged
    /// as a defect.
    Hung(Hung),
    /// It had not started when a launch replaced it: no dump, no defect.
    Replaced,
}

/// Where a Core the guardian judged hung was stuck.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Hung {
    /// It did not start within its limit.
    AtStart,
    /// Its thread did not leave a turn.
    InATurn,
    /// It did not exit within its limit, once it was quitting or told to stop.
    AtExit,
    /// It did not exit after its crash snapshot.
    AfterItsCrash,
}

impl Hung {
    /// The reason its dump's name gives.
    const fn dumped(self) -> DumpReason {
        match self {
            Self::AtStart => DumpReason::Start,
            Self::InATurn => DumpReason::Hang,
            Self::AtExit => DumpReason::Exit,
            Self::AfterItsCrash => DumpReason::Crash,
        }
    }

    /// What the log says as it is ended.
    const fn said(self) -> &'static str {
        match self {
            Self::AtStart => "Core did not start within its limit; it is ended",
            Self::InATurn => "Core's thread is stuck in a turn; it is ended",
            Self::AtExit => "Core did not stop within its limit; it is ended",
            Self::AfterItsCrash => "Core did not exit after its crash snapshot; it is ended",
        }
    }
}

/// Whether Core asked for a crash snapshot.
#[derive(Debug)]
enum Crash {
    /// No.
    Clear,
    /// It did, and it was taken, or failed; Core must exit by `end_by`.
    Snapshotted {
        dump: Option<Minidump>,
        end_by: Duration,
    },
}

/// A process of a dead generation in the wait.
#[derive(Debug)]
struct Process {
    handle: ProcessHandle,
}

/// The guardian's phase.
#[derive(Debug)]
enum Phase {
    /// Before Core's first generation, the recording the launch asked for, if
    /// any, is waited for until it is prepared.
    AwaitingRecorder { gone: GenerationGone },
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
    /// The limit of its Core's that has passed by `now`, if one has; a turn's is
    /// found by its reads ([`Judging`]).
    fn passed(&self, now: Duration) -> Option<Hung> {
        match self {
            Self::Starting { deadline, .. } if now >= *deadline => Some(Hung::AtStart),
            Self::Stopping { deadline, .. } if now >= *deadline => Some(Hung::AtExit),
            Self::Starting { .. }
            | Self::Running { .. }
            | Self::Stopping { .. }
            | Self::Ending { .. }
            | Self::AwaitingSession { .. }
            | Self::AwaitingRecorder { .. } => match self.core()?.crash {
                Crash::Snapshotted { end_by, .. } if now >= end_by => Some(Hung::AfterItsCrash),
                Crash::Snapshotted { .. } | Crash::Clear => None,
            },
        }
    }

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

    const fn core_mut(&mut self) -> Option<&mut CoreRun> {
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

/// The instance pipe's state.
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
    /// Exit for this reason, the old generation gone.
    Exit(GenerationGone, Leaves),
}

/// What one of the wait's handles is.
#[derive(Clone, Copy, Debug)]
enum Wake {
    /// The recording process of a recording being made exited or set `ready`,
    /// which the next pass acts on.
    Recorder,
    /// Core asked for something of a recording, or closed its pipe.
    Requests,
    Pipe,
    Launch,
    Core,
    Started,
    Exiting,
    SnapshotWanted,
    Generation(usize),
}

/// The guardian, on its one thread.
struct Guardian<'a> {
    pipe: &'a InstancePipe,
    window: GuardianWindow,
    options: Options,
    session: Session,
    breaker: Breaker,
    dumps: DumpWriter,
    /// Held until the last dump sent is written ([`dumps::limit`]); none was
    /// sent before the first.
    dumping: Option<Receiver<Infallible>>,
    /// The Core generations started, the last one's number.
    generations: u32,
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
        let recorder = options.recording.log();
        let _ = recorder.thread("verbatim-guardian", "guardian", Apartment::None);
        let window = GuardianWindow::create(session_ended)?;
        let mut guardian = Guardian {
            pipe: &pipe,
            window,
            options,
            session: Session::Going,
            breaker: Breaker::default(),
            dumps: DumpWriter::new(recorder),
            dumping: None,
            generations: 0,
        };
        let (why, ended) = match guardian.serve() {
            Ok(why) => (why, Ok(())),
            Err(error) => (Leaves::Failed(error.to_string()), Err(error)),
        };
        guardian.leave(why, clear_flag);
        ended
    })?;
    guardian
        .join()
        .map_err(|_panic| io::Error::other("the guardian's thread panicked"))?
}

impl Guardian<'_> {
    /// The guardian's last steps, no Core running, as it leaves for `why`. The dumps come
    /// first, while this thread takes no message: a session's end meanwhile waits, for as
    /// long as Windows lets it, 5 seconds where a dump takes milliseconds. `clear_flag` runs
    /// the window's procedure, where such an end ends the process
    /// ([`session_ended`]), so only the guardian's own rest is then left out, as at any
    /// session's end. It comes before the recorder quits, so that the call has its line.
    fn leave(mut self, why: Leaves, clear_flag: impl FnOnce()) {
        self.options.recording.observe(|| Observed::Leaves(why));
        self.options.recording.read_exit();
        self.await_dumps();
        clear_flag();
        self.finish_own_log();
    }

    /// The guardian's loop, until it exits: why it does. A step can take seconds,
    /// where Windows holds the start of a process, so what counts a limit from now
    /// reads the clock itself and is handed no time.
    fn serve(&mut self) -> io::Result<Leaves> {
        let gone = GenerationGone::at_start();
        let (mut instance, mut phase) = self.listen(Phase::AwaitingRecorder { gone })?;
        loop {
            let (passed, checked) = self.check_times(instance, phase)?;
            instance = passed;
            phase = match checked {
                Next::Go(phase) => phase,
                Next::Exit(_gone, why) => {
                    self.leave_unanswered(instance);
                    return Ok(why);
                }
            };
            let (wakes, woken) = {
                let (wakes, waitables, due) = self.wait_set(&instance, &phase);
                (wakes, self.window.wait(&waitables, due)?)
            };
            let next = match woken {
                Woken::Timeout => Next::Go(phase),
                Woken::Handle(index) => {
                    let Some(&wake) = wakes.get(index) else {
                        return Err(io::Error::other(format!(
                            "the wait woke for handle {index}, which it was not given"
                        )));
                    };
                    let (moved, next) = self.woken(wake, instance, phase)?;
                    instance = moved;
                    next
                }
                Woken::Message => {
                    self.session_messages(self.window.messages(), phase, &instance)?
                }
            };
            phase = match next {
                Next::Go(phase) => phase,
                Next::Exit(_gone, why) => {
                    self.leave_unanswered(instance);
                    return Ok(why);
                }
            };
        }
    }

    /// The handles to wait on, what each is, and when to wake.
    fn wait_set<'a>(
        &'a self,
        instance: &'a Instance,
        phase: &'a Phase,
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
            Phase::AwaitingRecorder { .. } | Phase::AwaitingSession { .. } => {}
        }
        // After Core's own handles, so that a Core that has ended wakes the guardian
        // as that first.
        let requests = phase.core().and_then(|core| core.link.requests.waitable());
        waited.extend(requests.map(|requests| (Wake::Requests, Waitable::of(requests))));
        if let Some((due, process, ready)) = self.options.recording.preparing() {
            waited.push((Wake::Recorder, Waitable::process(process)));
            waited.push((Wake::Recorder, Waitable::signal(ready)));
            at(due);
        }
        let (wakes, waitables) = waited.into_iter().unzip();
        (wakes, waitables, due)
    }

    /// Acts on each of `messages`, in order, until one makes the guardian exit.
    fn session_messages(
        &mut self,
        messages: Vec<SessionMessage>,
        phase: Phase,
        instance: &Instance,
    ) -> io::Result<Next> {
        let mut next = Next::Go(phase);
        for message in messages {
            next = match next {
                Next::Go(phase) => self.session_message(message, phase, instance)?,
                exit @ Next::Exit(..) => exit,
            };
        }
        Ok(next)
    }

    /// Acts on every time that has come: the instance's deadline, the
    /// phase's limits, the stamp's read, the generation's wait and a recording's
    /// preparing.
    fn check_times(&mut self, instance: Instance, phase: Phase) -> io::Result<(Instance, Next)> {
        let now = unbiased_now()?;
        let prepared = self.options.recording.prepared(now);
        let next = match phase.passed(now) {
            Some(hung) => self.limit_passed(phase, hung, &instance)?,
            None => match phase {
                // A launch that replaces Verbatim while no Core has started:
                // the guardian exits, as it hands over at a generation's end.
                Phase::AwaitingRecorder { gone }
                    if matches!(instance, Instance::HandingOver { .. }) =>
                {
                    log::info!(
                        Category::Processes,
                        "a launch replaces Verbatim before its first Core; the guardian exits"
                    );
                    return Ok((instance, Next::Exit(gone, Leaves::LaunchTakesOver)));
                }
                Phase::AwaitingRecorder { gone } if prepared => self.start_core(gone)?,
                Phase::Running { mut core } => {
                    let link = &core.link;
                    let verdict = core.judging.read_if_due(now, || link.stamp());
                    if let Some(turn) = Turn::seen_again(core.generation, verdict) {
                        log::info!(
                            Category::Processes,
                            pid = core.pid,
                            ?turn,
                            "Core's thread is still in the turn the last read found"
                        );
                        self.options.recording.observe(|| Observed::Turn(turn));
                    }
                    match verdict {
                        Verdict::Stuck { .. } => {
                            self.limit_passed(Phase::Running { core }, Hung::InATurn, &instance)?
                        }
                        Verdict::Again { .. } | Verdict::Fine => Next::Go(Phase::Running { core }),
                    }
                }
                Phase::Ending { generation, then } if now >= generation.wait.due() => {
                    self.step_generation(generation, then, GenerationEvent::Time, &instance)?
                }
                phase @ (Phase::Starting { .. }
                | Phase::Stopping { .. }
                | Phase::Ending { .. }
                | Phase::AwaitingSession { .. }
                | Phase::AwaitingRecorder { .. }) => Next::Go(phase),
            },
        };
        let phase = match next {
            Next::Go(phase) => phase,
            exit @ Next::Exit(..) => return Ok((instance, exit)),
        };
        let unanswered = matches!(instance, Instance::Asked { .. });
        match instance {
            Instance::Asked { read, deadline, .. } | Instance::Declined { read, deadline }
                if now >= deadline =>
            {
                if unanswered {
                    self.let_go(|| NoRequest::OutOfTime);
                }
                log::warning!(
                    Category::Processes,
                    "a launch's request passed its deadline; the instance listens again"
                );
                drop(read);
                let (instance, phase) = self.relisten(phase)?;
                Ok((instance, Next::Go(phase)))
            }
            instance @ (Instance::Listening(_)
            | Instance::Asked { .. }
            | Instance::Declined { .. }
            | Instance::HandingOver { .. }) => Ok((instance, Next::Go(phase))),
        }
    }

    /// The Core of `phase` has passed the limit of `hung`. One that has exited by
    /// now is judged by its exit, which the guardian, busy meanwhile, had not seen.
    /// One a debugger is attached to has the limit again, but for a crash's; any
    /// other is ended as hung.
    fn limit_passed(&mut self, phase: Phase, hung: Hung, instance: &Instance) -> io::Result<Next> {
        let exited = phase.core().is_some_and(|core| match core.process.exit() {
            ExitRead::Exited(_) | ExitRead::Unread(_) => true,
            ExitRead::Running | ExitRead::WaitFailed(_) => false,
        });
        if exited {
            return self.core_exited(phase, instance);
        }
        let again = |core: &CoreRun| hung != Hung::AfterItsCrash && debugged(core);
        let (core, asked) = match phase {
            Phase::Starting { core, .. } if again(&core) => {
                let deadline = unbiased_now()?.saturating_add(STARTUP_LIMIT);
                return Ok(Next::Go(Phase::Starting { core, deadline }));
            }
            Phase::Stopping { core, then, .. } if again(&core) => {
                return Ok(Next::Go(stopping(core, then)?));
            }
            Phase::Running { core } if again(&core) => {
                return Ok(Next::Go(Phase::Running { core }));
            }
            Phase::Starting { core, .. } | Phase::Running { core } => (core, Asked::Unasked),
            Phase::Stopping { core, then, .. } => (core, Asked::Stop(then)),
            phase @ (Phase::Ending { .. }
            | Phase::AwaitingSession { .. }
            | Phase::AwaitingRecorder { .. }) => return Ok(Next::Go(phase)),
        };
        log::defect!(Category::Processes, pid = core.pid, "{}", hung.said());
        Ok(Next::Go(self.end_core(core, asked, End::Hung(hung))?))
    }

    /// Acts on the handle that woke the wait.
    fn woken(
        &mut self,
        wake: Wake,
        instance: Instance,
        phase: Phase,
    ) -> io::Result<(Instance, Next)> {
        Ok(match wake {
            Wake::Recorder => (instance, Next::Go(phase)),
            Wake::Requests => {
                let mut phase = phase;
                if let Some(core) = phase.core_mut() {
                    self.take_requests(core);
                }
                (instance, Next::Go(phase))
            }
            Wake::Pipe => {
                let (instance, phase) = self.pipe_event(instance, phase)?;
                (instance, Next::Go(phase))
            }
            Wake::Launch => {
                log::warning!(
                    Category::Processes,
                    "the launch that was replacing Verbatim exited; the instance listens again"
                );
                let gone = || Observed::Launch(OtherLaunch::Gone);
                self.options.recording.observe(gone);
                drop(instance);
                let (instance, phase) = self.relisten(phase)?;
                (instance, Next::Go(phase))
            }
            Wake::Started => match phase {
                Phase::Starting { mut core, .. } => {
                    log::info!(Category::Processes, pid = core.pid, "Core started");
                    core.judging = Judging::starting(unbiased_now()?);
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
                    log::info!(Category::Processes, pid = core.pid, "Core is exiting");
                    (instance, Next::Go(stopping(core, Then::Exit)?))
                }
                phase @ (Phase::Stopping { .. }
                | Phase::Ending { .. }
                | Phase::AwaitingSession { .. }
                | Phase::AwaitingRecorder { .. }) => (instance, Next::Go(phase)),
            },
            Wake::SnapshotWanted => (instance, Next::Go(self.snapshot_wanted(phase)?)),
            Wake::Core => {
                let next = self.core_exited(phase, &instance)?;
                (instance, next)
            }
            Wake::Generation(index) => match phase {
                Phase::Ending { generation, then } => {
                    let next = self.step_generation(
                        generation,
                        then,
                        GenerationEvent::Exited(index),
                        &instance,
                    )?;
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

    /// Acts on what `core` asks of a recording; its pipe closed, it takes no answer
    /// to a start, which is withdrawn.
    pub(super) fn take_requests(&mut self, core: &mut CoreRun) {
        for request in core.link.requests.take() {
            let recording = &mut self.options.recording;
            match request {
                Request::Start {
                    level,
                    folder,
                    asked,
                } => {
                    if recording.prepare(level, folder, asked) {
                        // Copied from here on, the guardian's log says again that
                        // this Core runs, for finalizing.
                        core.write_start(recording.lines());
                    }
                }
                Request::Stop(asked) => match recording.stop() {
                    Some(stopped) => {
                        stopped.seal(&mut self.dumps, Some(asked), recording.log());
                    }
                    None => asked.answer(Stopped::Unsealed("no recording runs".to_owned())),
                },
            }
        }
        if core.link.requests.waitable().is_none() {
            self.options.recording.withdraw_start();
        }
    }

    /// A message the hidden window was told.
    fn session_message(
        &mut self,
        message: SessionMessage,
        phase: Phase,
        instance: &Instance,
    ) -> io::Result<Next> {
        let told = match message {
            SessionMessage::QueryEnd => FromWindows::SessionMayEnd,
            SessionMessage::Cancelled => FromWindows::SessionGoesOn,
            SessionMessage::CloseApp => FromWindows::RestartManager,
            SessionMessage::Resumed => FromWindows::Resumed,
        };
        self.options.recording.observe(|| Observed::Windows(told));
        Ok(match message {
            SessionMessage::QueryEnd => {
                log::info!(Category::Processes, "the session may be ending");
                self.session = Session::MayEnd;
                Next::Go(phase)
            }
            SessionMessage::Cancelled => {
                log::info!(Category::Processes, "the end of the session was cancelled");
                self.session = Session::Going;
                match phase {
                    // The held restart, decided again by the one rule: a
                    // launch that asked meanwhile takes over.
                    Phase::AwaitingSession { gone } => {
                        self.after_gone(gone, Then::Restart, instance)?
                    }
                    phase @ (Phase::Starting { .. }
                    | Phase::Running { .. }
                    | Phase::Stopping { .. }
                    | Phase::Ending { .. }
                    | Phase::AwaitingRecorder { .. }) => Next::Go(phase),
                }
            }
            SessionMessage::CloseApp => {
                log::info!(
                    Category::Processes,
                    "Restart Manager closes Verbatim; it quits"
                );
                match phase {
                    Phase::Starting { core, .. } | Phase::Running { core } => {
                        Next::Go(stop(core, Then::Exit)?)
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
                    Phase::AwaitingSession { gone } | Phase::AwaitingRecorder { gone } => {
                        Next::Exit(gone, Leaves::RestartManager)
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
}

/// Sets Core's stop event for `then` and gives the stopping phase.
fn stop(core: CoreRun, then: Then) -> io::Result<Phase> {
    match then {
        Then::Exit => core.link.stop_quit.set()?,
        Then::Restart => core.link.stop_replaced.set()?,
    }
    stopping(core, then)
}

/// The phase of a `core` that has from now to exit.
fn stopping(core: CoreRun, then: Then) -> io::Result<Phase> {
    Ok(Phase::Stopping {
        core,
        deadline: unbiased_now()?.saturating_add(EXITING_LIMIT),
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
            log::warning!(
                Category::Processes,
                %error, "whether a debugger is attached to Core could not be read; Core is judged"
            );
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
            Waitable::signal(core.link.crash.asked()),
        )),
        Crash::Snapshotted { end_by, .. } => at(end_by),
    }
}
