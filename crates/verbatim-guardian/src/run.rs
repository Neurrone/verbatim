//! The guardian's one thread (ADR 0010, "The guardian"): its phase, its
//! instance pipe, the session mark, the breaker, and its one wait over its
//! handles and its hidden window's messages.

mod dumps;
mod flag;
mod generations;
mod requests;

use std::convert::Infallible;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use serde::Serialize;
use verbatim_log::{self as log, Category};
use verbatim_process::child::end_without_detach;
use verbatim_process::crash::{DumpWriter, Minidump};
use verbatim_process::guardian::job::ProcessHandle;
use verbatim_process::guardian::pipe::{InstancePipe, Pending};
use verbatim_process::guardian::requests::Request;
use verbatim_process::guardian::window::{
    GuardianWindow, SessionMessage, Waitable, Woken, unbiased_now,
};
use verbatim_protocol::peer::recording::Stopped;
use verbatim_recording::extra::DumpReason;
use verbatim_recording::line::Apartment;
use verbatim_win32::threads::MayBlock;

use crate::lines::{FromWindows, Leaves, Observed, OtherLaunch, Turn};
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
    verbatim_process::log::finish(verbatim_recording::recorder::quit());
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
            dumps: DumpWriter::default(),
            dumping: None,
            generations: 0,
        };
        let (why, ended) = match guardian.serve() {
            Ok(why) => (why, Ok(())),
            Err(error) => (Leaves::Failed(error.to_string()), Err(error)),
        };
        guardian.options.recording.observe(|| Observed::Leaves(why));
        guardian.options.recording.read_exit();
        guardian.finish_dumps();
        ended
    })?;
    guardian
        .join()
        .map_err(|_panic| io::Error::other("the guardian's thread panicked"))?
}

impl Guardian<'_> {
    /// The guardian's loop, until it exits: why it does.
    fn serve(&mut self) -> io::Result<Leaves> {
        let now = unbiased_now()?;
        let gone = GenerationGone::at_start();
        let (mut instance, mut phase) = self.listen(Phase::AwaitingRecorder { gone }, now)?;
        loop {
            let now = unbiased_now()?;
            let (passed, checked) = self.check_times(instance, phase, now)?;
            instance = passed;
            phase = match checked {
                Next::Go(phase) => phase,
                Next::Exit(_gone, why) => return Ok(why),
            };
            let (wakes, woken) = {
                let (wakes, waitables, due) = self.wait_set(&instance, &phase);
                // Read again: the times checked may have started a process, which
                // Windows can hold for seconds.
                let now = unbiased_now()?;
                let timeout = due.map(|due| due.saturating_sub(now));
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
                            // At its own time: the one before may have started a Core.
                            Next::Go(phase) => {
                                let now = unbiased_now()?;
                                self.session_message(message, phase, &instance, now)?
                            }
                            exit @ Next::Exit(..) => exit,
                        };
                    }
                    next
                }
            };
            phase = match next {
                Next::Go(phase) => phase,
                Next::Exit(_gone, why) => return Ok(why),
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
        waited.extend(requests.map(|requests| (Wake::Requests, requests)));
        if let Some((due, process, ready)) = self.options.recording.preparing() {
            waited.push((Wake::Recorder, Waitable::process(process)));
            waited.push((Wake::Recorder, Waitable::signal(ready)));
            at(due);
        }
        let (wakes, waitables) = waited.into_iter().unzip();
        (wakes, waitables, due)
    }

    /// Acts on every time that has come: the instance's deadline, the
    /// phase's limits, the stamp's read, the generation's wait and a recording's
    /// preparing.
    fn check_times(
        &mut self,
        instance: Instance,
        phase: Phase,
        now: Duration,
    ) -> io::Result<(Instance, Next)> {
        let prepared = self.options.recording.prepared(now);
        let next = match phase {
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
            Phase::AwaitingRecorder { gone } if prepared => self.start_core(gone, now),
            Phase::Starting { core, deadline } if now >= deadline => {
                if debugged(&core) {
                    Next::Go(Phase::Starting {
                        core,
                        deadline: now.saturating_add(STARTUP_LIMIT),
                    })
                } else {
                    log::defect!(
                        Category::Processes,
                        "Core did not start within its limit; it is ended"
                    );
                    Next::Go(self.end_core(core, Asked::Unasked, End::Hung(Hung::AtStart))?)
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
                    log::defect!(
                        Category::Processes,
                        "Core did not stop within its limit; it is ended"
                    );
                    Next::Go(self.end_core(core, Asked::Stop(then), End::Hung(Hung::AtExit))?)
                }
            }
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
                    Verdict::Stuck { .. } if !debugged(&core) => {
                        log::defect!(
                            Category::Processes,
                            pid = core.pid,
                            "Core's thread is stuck in a turn; it is ended"
                        );
                        Next::Go(self.end_core(core, Asked::Unasked, End::Hung(Hung::InATurn))?)
                    }
                    Verdict::Stuck { .. } | Verdict::Again { .. } | Verdict::Fine => {
                        Next::Go(Phase::Running { core })
                    }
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
            Next::Go(phase) => self.check_crash_bound(phase, now)?,
            exit @ Next::Exit(..) => return Ok((instance, exit)),
        };
        let Next::Go(phase) = phase else {
            return Ok((instance, phase));
        };
        match instance {
            Instance::Asked { read, deadline, .. } | Instance::Declined { read, deadline }
                if now >= deadline =>
            {
                log::warning!(
                    Category::Processes,
                    "a launch's request passed its deadline; the instance listens again"
                );
                drop(read);
                // Read again: this pass may have started a Core.
                let (instance, phase) = self.relisten(phase, unbiased_now()?)?;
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
    fn check_crash_bound(&mut self, phase: Phase, now: Duration) -> io::Result<Next> {
        let passed = phase.core().is_some_and(
            |core| matches!(core.crash, Crash::Snapshotted { end_by, .. } if now >= end_by),
        );
        if !passed {
            return Ok(Next::Go(phase));
        }
        log::defect!(
            Category::Processes,
            "Core did not exit after its crash snapshot; it is ended"
        );
        let why = End::Hung(Hung::AfterItsCrash);
        Ok(Next::Go(match phase {
            Phase::Stopping { core, then, .. } => self.end_core(core, Asked::Stop(then), why)?,
            Phase::Starting { core, .. } | Phase::Running { core } => {
                self.end_core(core, Asked::Unasked, why)?
            }
            phase @ (Phase::Ending { .. }
            | Phase::AwaitingSession { .. }
            | Phase::AwaitingRecorder { .. }) => phase,
        }))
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
            Wake::Recorder => (instance, Next::Go(phase)),
            Wake::Requests => {
                let mut phase = phase;
                if let Some(core) = phase.core_mut() {
                    self.take_requests(core);
                }
                (instance, Next::Go(phase))
            }
            Wake::Pipe => {
                let (instance, phase) = self.pipe_event(instance, phase, now)?;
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
                let (instance, phase) = self.relisten(phase, now)?;
                (instance, Next::Go(phase))
            }
            Wake::Started => match phase {
                Phase::Starting { mut core, .. } => {
                    log::info!(Category::Processes, pid = core.pid, "Core started");
                    core.judging = Judging::starting(now);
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
                    Some(stopped) => stopped.seal(&mut self.dumps, Some(asked)),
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
        now: Duration,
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
                log::info!(
                    Category::Processes,
                    "Restart Manager closes Verbatim; it quits"
                );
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
