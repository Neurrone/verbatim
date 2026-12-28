//! One generation of Core: starting it, ending it, and what follows its end.

use std::io;
use std::num::NonZeroU32;
use std::time::Duration;

use verbatim_log::{self as log, Category};
use verbatim_process::ExitRead;
use verbatim_process::arguments::GENERATION;
use verbatim_process::crash::{Answered, Snapshot};
use verbatim_process::guardian::job::{Access, GenerationJob, InJob, JobList, ProcessHandle};
use verbatim_process::guardian::page::CoreLink;
use verbatim_process::guardian::window::unbiased_now;
use verbatim_process::log::ProcessName;
use verbatim_process::recording::args::CoreRecording;
use verbatim_process::recording::trace::{self, RingOf, Traced};
use verbatim_protocol::peer::end::{CoreEnd, CoreExit, ENDED_BY_GUARDIAN, SHUTDOWN_LIMIT};
use verbatim_recording::extra::DumpReason;
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{GenerationLine, Json};
use verbatim_recording::recorder::{Carrier, GuardianLines as _, carrier};
use verbatim_win32::section::Section;

use super::dumps::{Saves, exit_reason, minidump};
use super::{Crash, End, Guardian, Instance, Next, Phase, Process};
use crate::lines::{Ended, Judged, Leaves};
use crate::logic::{
    After, Asked, CRASH_EXIT_BOUND, Extensions, Generation, GenerationEvent, GenerationGone,
    GenerationWait, Judgement, Judging, Opened, Progress, STARTUP_LIMIT, Then, after_generation,
    judge_exit, start_within,
};
use crate::recording::write_exit;

/// One Core: its process, its link, its generation's job and its
/// judgement.
#[derive(Debug)]
pub(super) struct CoreRun {
    pub(super) process: ProcessHandle,
    pub(super) pid: NonZeroU32,
    /// Its generation, the guardian's count of the Cores it started.
    pub(super) generation: NonZeroU32,
    pub(super) link: CoreLink,
    job: GenerationJob,
    pub(super) judging: Judging,
    pub(super) crash: Crash,
}

impl CoreRun {
    /// Writes that this Core runs to the guardian's log.
    pub(super) fn write_start(&self, lines: Carrier<carrier::Guardian>) {
        match self.process.created() {
            Ok(created) => lines.generation(|| {
                Ok(GenerationLine::Start {
                    n: self.generation,
                    pid: self.pid,
                    created,
                })
            }),
            Err(error) => log::warning!(
                Category::Processes,
                %error,
                "Core's creation time is unread; its generation's start is not recorded"
            ),
        }
    }
}

/// A dead Core's generation: its job, the wait for it, and what to save of
/// it once the next Core has started.
#[derive(Debug)]
pub(super) struct DeadGeneration {
    job: GenerationJob,
    pub(super) wait: GenerationWait<Process>,
    saves: Saves,
}

/// The generation's job as the generation wait reaches it.
struct JobView<'a>(&'a GenerationJob, Carrier<carrier::Guardian>);

impl Generation for JobView<'_> {
    type Process = Process;

    fn list(&self) -> Option<Vec<u32>> {
        match self.0.processes() {
            JobList::Read(pids) => Some(pids),
            JobList::Failed(error) => {
                log::defect!(
                    Category::Processes,
                    %error, "the generation's processes could not be listed"
                );
                None
            }
        }
    }

    fn open(&self, pid: u32) -> Opened<Process> {
        let handle = match ProcessHandle::open(pid, Access::Watch) {
            Ok(handle) => handle,
            Err(error) => {
                log::warning!(
                    Category::Processes,
                    pid, %error, "a process of the generation could not be opened; it is not waited on"
                );
                return Opened::Passed;
            }
        };
        match self.0.holds(&handle) {
            InJob::Yes => Opened::Process(Process { handle }),
            InJob::No => Opened::Passed,
            InJob::Unknown(error) => {
                log::defect!(
                    Category::Processes,
                    pid, %error, "whether a process is in the generation could not be read"
                );
                Opened::Passed
            }
        }
    }

    fn terminate(&self) {
        if let Err(error) = self.0.terminate(ENDED_BY_GUARDIAN) {
            log::defect!(Category::Processes, %error, "the generation's job could not be ended");
        }
    }

    fn exited(&self, pid: u32, process: &Process) {
        match process.handle.exit() {
            ExitRead::Exited(code) => {
                log::info!(
                    Category::Processes,
                    pid, image = ?process.handle.image().ok(), code, "a process of the old generation exited"
                );
                if let Some(pid) = NonZeroU32::new(pid) {
                    write_exit(self.1, pid, &process.handle, code);
                }
            }
            exit @ (ExitRead::Running | ExitRead::WaitFailed(_)) => {
                log::defect!(
                    Category::Processes,
                    pid,
                    ?exit,
                    "a process woke the wait but is not read as exited"
                );
            }
            ExitRead::Unread(error) => {
                log::warning!(
                    Category::Processes,
                    pid, %error, "a process of the old generation exited; its code is unread"
                );
            }
        }
    }

    fn left(&self, pid: u32, process: &Process) {
        log::defect!(Category::Processes, pid, image = ?process.handle.image().ok(),
            "a process of the old generation outlived its bound; the next Core starts beside it");
    }
}

/// The section of Core `pid`'s ring, given up by its link, as its dump
/// copies it; none when Core had none.
fn core_ring(ring: Option<Section>, pid: NonZeroU32, generation: NonZeroU32) -> Option<Traced> {
    ring.map(|section| Traced::new(LogId::Core { pid, generation }, section))
}

impl Guardian<'_> {
    /// Core's process exited: its code judged ([`Self::judged`]), and its
    /// generation waited out. What it had asked by now is taken: a stop it asked
    /// for last ends the recording. The time it is judged at is read after that,
    /// which may have started a recording process.
    pub(super) fn core_exited(&mut self, phase: Phase, instance: &Instance) -> io::Result<Next> {
        let (mut core, asked) = match phase {
            Phase::Stopping { core, then, .. } => (core, Asked::Stop(then)),
            Phase::Starting { core, .. } | Phase::Running { core } => (core, Asked::Unasked),
            phase @ (Phase::Ending { .. }
            | Phase::AwaitingSession { .. }
            | Phase::AwaitingRecorder { .. }) => {
                return Ok(Next::Go(phase));
            }
        };
        self.take_requests(&mut core);
        let now = unbiased_now()?;
        let exit = match core.process.exit() {
            ExitRead::Exited(exit_code) => {
                write_exit(
                    self.options.recording.lines(),
                    core.pid,
                    &core.process,
                    exit_code,
                );
                CoreExit::parse(exit_code)
            }
            ExitRead::Unread(error) => {
                log::defect!(Category::Processes, %error, "Core's exit code could not be read");
                CoreExit::Unread
            }
            // Its handle is signalled only at its exit; were it to run, the
            // generation's wait ends it with the rest.
            exit @ (ExitRead::Running | ExitRead::WaitFailed(_)) => {
                log::defect!(
                    Category::Processes,
                    ?exit,
                    "Core's process woke the wait but is not read as exited"
                );
                CoreExit::Unread
            }
        };
        let judged = self.judged(core.generation, &core.link, asked, Ended::Exited(exit), now);
        let then = judged.then;
        if exit == CoreExit::Ended(CoreEnd::Stopped) {
            log::info!(Category::Processes, pid = core.pid, ?then, "Core exited");
            verbatim_process::log::ended(&ProcessName::core(core.generation));
        } else {
            log::defect!(
                Category::Processes,
                pid = core.pid,
                ?exit,
                ?then,
                "Core exited abnormally"
            );
        }
        self.tripped(judged);
        let CoreRun {
            job,
            crash,
            mut link,
            pid,
            generation,
            ..
        } = core;
        let ring = link.take_ring();
        drop(link);
        self.options.recording.withdraw_start();
        let minidump = match crash {
            Crash::Clear => None,
            Crash::Snapshotted { dump, .. } => dump,
        };
        // A panic during a quit is kept too, asked or not.
        let traced = minidump.is_some()
            || !matches!(
                exit,
                CoreExit::Ended(CoreEnd::Stopped | CoreEnd::StartFailed)
            );
        let ring = core_ring(ring, pid, generation);
        let saves = self.saves_of((minidump, ring), traced, pid, exit_reason(exit));
        Ok(
            match GenerationWait::after_exit(
                &JobView(&job, self.options.recording.lines()),
                now,
                SHUTDOWN_LIMIT,
            ) {
                Progress::Gone(gone) => self.generation_gone(gone, then, saves, instance, now),
                Progress::Waiting(wait) => Next::Go(Phase::Ending {
                    generation: DeadGeneration { job, wait, saves },
                    then,
                }),
            },
        )
    }

    /// Judges the end of the Core of `generation`, which `ended`, and records
    /// the judgement with its facts. `asked` is the guardian's own stop; a Core
    /// that set `exiting` on its `link` began a quit, and its end is judged as
    /// asked whether or not the wait saw that first. The wait gives the lowest of
    /// the handles signalled, and a turn's limit is looked at before the wait, so a
    /// Core that set `exiting` while the guardian was busy may be found exited, or
    /// ended as hung, before that wake.
    fn judged(
        &mut self,
        generation: NonZeroU32,
        link: &CoreLink,
        asked: Asked,
        ended: Ended,
        now: Duration,
    ) -> Judgement {
        let asked = asked.or_quitting(link.exiting.is_set());
        let session = self.session;
        let judged = judge_exit(asked, ended.exit(), session, &mut self.breaker, now);
        self.options.recording.lines().generation(|| {
            Ok(GenerationLine::End {
                n: generation,
                judged: Json::of(&Judged {
                    ended,
                    asked,
                    session,
                    counted: judged.counted,
                    then: judged.then,
                })?,
            })
        });
        judged
    }

    /// Logs the breaker's third, if this judgement counted it.
    fn tripped(&self, judged: Judgement) {
        if judged.then == Then::Exit && judged.counted.is_some() {
            log::defect!(Category::Processes, exits = ?self.breaker.history(),
                "Core ended abnormally three times within 120 seconds; Verbatim stops");
        }
    }

    /// Snapshots Core at its crash handshake and answers it.
    pub(super) fn snapshot_wanted(phase: Phase, now: Duration) -> io::Result<Phase> {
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
        let (process, pid) = (&core.process, core.pid.get());
        let (Answered { record, snapshot }, told) = core
            .link
            .crash
            .answer(|| Snapshot::capture(process, pid), |answered| answered);
        log::defect!(
            Category::Processes,
            pid = core.pid,
            ?record,
            "Core crashed; it is snapshotted"
        );
        // A record Core did not write whole is logged above; the dump is
        // written without its exception.
        let of = (core.pid, core.generation);
        let dump = minidump(snapshot, record.ok(), of, DumpReason::Crash);
        told?;
        core.crash = Crash::Snapshotted {
            dump,
            end_by: now.saturating_add(CRASH_EXIT_BOUND),
        };
        Ok(phase)
    }

    /// Ends a Core, hung or replaced as it starts: snapshots a hung one
    /// unless it was, terminates it, judges its end and waits out its
    /// generation, its own exit first. What it had asked by now is taken, as at
    /// an exit of its own, and the time read after it.
    pub(super) fn end_core(
        &mut self,
        mut core: CoreRun,
        asked: Asked,
        why: End,
    ) -> io::Result<Phase> {
        self.take_requests(&mut core);
        let now = unbiased_now()?;
        let CoreRun {
            process,
            pid,
            generation,
            mut link,
            job,
            crash,
            ..
        } = core;
        let minidump = match (crash, why) {
            (Crash::Snapshotted { dump, .. }, End::Hung(_) | End::Replaced) => dump,
            (Crash::Clear, End::Hung(reason)) => {
                let snapshot = Snapshot::capture(&process, pid.get());
                minidump(snapshot, None, (pid, generation), reason.dumped())
            }
            (Crash::Clear, End::Replaced) => None,
        };
        let ring = link.take_ring();
        self.options.recording.withdraw_start();
        // Never at a replacement.
        let traced = matches!(why, End::Hung(_));
        let ring = core_ring(ring, pid, generation);
        let (ended, word) = match why {
            End::Hung(hung) => (Ended::Hung(hung), hung.dumped().word()),
            End::Replaced => (Ended::Replaced, "replaced"),
        };
        let saves = self.saves_of((minidump, ring), traced, pid, word);
        if let Err(error) = process.terminate(ENDED_BY_GUARDIAN) {
            log::defect!(Category::Processes, %error, "Core could not be ended");
        }
        // Once it is ended, so that a word it gave while it was snapshotted counts.
        let judged = self.judged(generation, &link, asked, ended, now);
        drop(link);
        let then = judged.then;
        match why {
            End::Hung(_) => {
                log::defect!(
                    Category::Processes,
                    pid, reason = word, exit = ?CoreExit::EndedByGuardian, ?then,
                    "Core exited abnormally"
                );
            }
            End::Replaced => {
                log::info!(
                    Category::Processes,
                    pid,
                    ?then,
                    "a starting Core was ended for the launch that replaces it"
                );
            }
        }
        self.tripped(judged);
        let wait = GenerationWait::after_ending(Process { handle: process }, pid.get(), now);
        Ok(Phase::Ending {
            generation: DeadGeneration { job, wait, saves },
            then,
        })
    }

    /// Moves a dead generation's wait.
    pub(super) fn step_generation(
        &mut self,
        generation: DeadGeneration,
        then: Then,
        event: GenerationEvent,
        instance: &Instance,
        now: Duration,
    ) -> Next {
        let DeadGeneration { job, wait, saves } = generation;
        match wait.step(
            &JobView(&job, self.options.recording.lines()),
            event,
            now,
            SHUTDOWN_LIMIT,
        ) {
            Progress::Waiting(wait) => Next::Go(Phase::Ending {
                generation: DeadGeneration { job, wait, saves },
                then,
            }),
            Progress::Gone(gone) => {
                drop(job);
                self.generation_gone(gone, then, saves, instance, now)
            }
        }
    }

    /// The one rule at a generation's end, a recording the dead Core had begun to
    /// stop ended before it, so that the next Core does not record; then what is
    /// saved of it, after the next Core's start so that its writing does not delay
    /// the start, and at last that recording's seal, which lists its dump.
    fn generation_gone(
        &mut self,
        gone: GenerationGone,
        then: Then,
        saves: Saves,
        instance: &Instance,
        now: Duration,
    ) -> Next {
        let stopped =
            (saves.recorded()).and_then(|core| self.options.recording.finish_stop_of(core));
        let next = self.after_gone(gone, then, instance, now);
        self.write_saves(saves);
        if let Some(stopped) = stopped {
            stopped.seal(&mut self.dumps, None);
        }
        next
    }

    /// The one rule with the old generation gone: a launch
    /// taking over makes the guardian exit; else `then` decides, a restart
    /// held while the session may be ending.
    pub(super) fn after_gone(
        &mut self,
        gone: GenerationGone,
        then: Then,
        instance: &Instance,
        now: Duration,
    ) -> Next {
        let handing_over = matches!(instance, Instance::HandingOver { .. });
        match after_generation(handing_over, then, self.session) {
            After::Exit => {
                log::info!(
                    Category::Processes,
                    handing_over,
                    "the old generation is gone; the guardian exits"
                );
                let why = if handing_over {
                    Leaves::LaunchTakesOver
                } else {
                    Leaves::CoreEnded
                };
                Next::Exit(gone, why)
            }
            After::Start => self.start_core(gone, now),
            After::AwaitSession => {
                log::info!(
                    Category::Processes,
                    "the session may be ending; the restart waits for it"
                );
                Next::Go(Phase::AwaitingSession { gone })
            }
        }
    }

    /// Starts a Core in a new generation job.
    pub(super) fn start_core(&mut self, gone: GenerationGone, now: Duration) -> Next {
        let extensions = self.breaker.extensions(now);
        let Some(generation) = self.generations.checked_add(1).and_then(NonZeroU32::new) else {
            log::defect!(
                Category::Processes,
                "the guardian's count of generations ran out; Verbatim exits"
            );
            return Next::Exit(gone, Leaves::CoresRanOut);
        };
        self.generations = generation.get();
        // Its ring's section, which its link owns
        // (`books/dev/src/explanation/design/dumps.md`, "The ring").
        let ring = trace::section(RingOf::Core);
        let recording = CoreRecording {
            generation: self.options.recording.for_next_core(),
            section: ring.as_ref().map(trace::SectionValue::of),
        };
        let started = (|| {
            let (link, end) = CoreLink::new(ring)?;
            let job = GenerationJob::create()?;
            let mut arguments = std::ffi::OsString::from(link.argument(&end));
            arguments.push(format!(" {GENERATION} {generation}"));
            if extensions == Extensions::Off {
                arguments.push(" --extensions-off");
            }
            arguments.push(recording.arguments());
            arguments.push(trace::dumps_argument(&self.options.dumps));
            let start = || job.start(&self.options.core, &arguments, &link.inherited(&end));
            let ((process, pid), deadline) = start_within(STARTUP_LIMIT, start, unbiased_now)?;
            let pid = NonZeroU32::new(pid)
                .ok_or_else(|| io::Error::other("Core's process id reads as 0"))?;
            let core = CoreRun {
                process,
                pid,
                generation,
                link,
                job,
                judging: Judging::Off,
                crash: Crash::Clear,
            };
            Ok::<_, io::Error>((core, deadline))
        })();
        match started {
            Ok((core, deadline)) => {
                log::info!(
                    Category::Processes,
                    pid = core.pid,
                    generation,
                    ?extensions,
                    ?recording,
                    "Core is starting"
                );
                core.write_start(self.options.recording.lines());
                let GenerationGone { .. } = gone;
                Next::Go(Phase::Starting { core, deadline })
            }
            Err(error) => {
                log::error!(
                    Category::Processes,
                    %error, core = %self.options.core.display(), "Core could not be started; Verbatim exits"
                );
                Next::Exit(gone, Leaves::CoreNotStarted(error.to_string()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use verbatim_process::crash::DumpWriter;
    use verbatim_process::guardian::pipe::{self, Created};
    use verbatim_process::guardian::window::GuardianWindow;
    use verbatim_process::recording::args::Record;

    use super::super::{Hung, Options};
    use super::*;
    use crate::logic::{Breaker, Session};
    use crate::recording;

    /// A Core ended as hung once it said it is quitting does not come back, and
    /// one that said nothing does: its word is read as its end is judged, however
    /// the guardian came to end it.
    #[test]
    fn a_hung_core_that_said_it_is_quitting_does_not_come_back() {
        let name = format!(r"\\.\pipe\verbatim-judged-{}", std::process::id());
        let Created::Instance(pipe) = pipe::create(&name) else {
            panic!("no pipe");
        };
        let folder = std::env::temp_dir();
        let mut guardian = Guardian {
            pipe: &pipe,
            window: GuardianWindow::create(super::super::session_ended).expect("a window"),
            options: Options {
                core: folder.clone(),
                dumps: folder.clone(),
                recording: recording::start(Record::Off, &folder),
            },
            session: Session::Going,
            breaker: Breaker::default(),
            dumps: DumpWriter::default(),
            dumping: None,
            generations: 1,
        };
        let (link, _end) = CoreLink::new(None).expect("a link");
        let mut judged = |hung| {
            let ended = Ended::Hung(hung);
            guardian.judged(
                NonZeroU32::MIN,
                &link,
                Asked::Unasked,
                ended,
                Duration::ZERO,
            )
        };
        for (counted, hung) in [(1, Hung::InATurn), (2, Hung::AtStart)] {
            let restarts = Judgement {
                then: Then::Restart,
                counted: Some(counted),
            };
            assert_eq!(judged(hung), restarts);
        }
        link.exiting.set().expect("it says so");
        let exits = Judgement {
            then: Then::Exit,
            counted: None,
        };
        assert_eq!(judged(Hung::InATurn), exits);
    }
}
