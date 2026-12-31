//! The instance pipe: each request a second instance makes, and its answer.

use std::io;
use std::time::Duration;

use verbatim_guardian_live::instance::{Begun, Finished};
use verbatim_guardian_live::process::{Access, ProcessHandle, system_time};
use verbatim_guardian_live::window::unbiased_now;
use verbatim_log::{self as log, Category};

use super::{End, Guardian, Instance, Phase, stop};
use crate::launch::{DECLINED, REPLACE, REPLACING};
use crate::lines::{Answer, NoRequest, Observed, OtherLaunch};
use crate::logic::{Asked, CONNECTION_DEADLINE, Then};

impl Guardian<'_> {
    /// Listens on the instance pipe.
    pub(super) fn listen(&mut self, phase: Phase) -> io::Result<(Instance, Phase)> {
        for _ in 0..2 {
            match self.pipe.listen() {
                Begun::Waiting(pending) => return Ok((Instance::Listening(pending), phase)),
                Begun::Done(Finished::Connected) => return self.connected(phase),
                Begun::Done(finished) => {
                    log::defect!(
                        Category::Processes,
                        ?finished,
                        "the instance pipe's listen failed"
                    );
                    self.disconnect();
                }
            }
        }
        Err(io::Error::other("the instance pipe cannot be listened on"))
    }

    /// Ends the connection, logging a failure.
    fn disconnect(&self) {
        if let Err(error) = self.pipe.disconnect() {
            log::defect!(
                Category::Processes,
                %error, "the instance pipe could not be disconnected"
            );
        }
    }

    /// Disconnects the launch and listens again.
    pub(super) fn relisten(&mut self, phase: Phase) -> io::Result<(Instance, Phase)> {
        self.disconnect();
        self.listen(phase)
    }

    /// A launch connected: its request is read.
    fn connected(&mut self, phase: Phase) -> io::Result<(Instance, Phase)> {
        let connected_at = system_time();
        let deadline = unbiased_now()?.saturating_add(CONNECTION_DEADLINE);
        match self.pipe.read() {
            Begun::Waiting(read) => Ok((
                Instance::Asked {
                    read,
                    deadline,
                    connected_at,
                },
                phase,
            )),
            Begun::Done(finished) => self.read_request(finished, phase, connected_at, deadline),
        }
    }

    /// A launch's request, read.
    fn read_request(
        &mut self,
        finished: Finished,
        phase: Phase,
        connected_at: u64,
        deadline: Duration,
    ) -> io::Result<(Instance, Phase)> {
        match finished {
            Finished::Read(REPLACE) => self.request(phase, connected_at, deadline),
            finished @ (Finished::Connected
            | Finished::Read(_)
            | Finished::Closed
            | Finished::Failed(_)) => {
                log::warning!(
                    Category::Processes,
                    ?finished,
                    "a launch's request was not read; the instance listens again"
                );
                self.let_go(|| match finished {
                    Finished::Read(byte) => NoRequest::Unknown(byte),
                    Finished::Closed => NoRequest::Closed,
                    Finished::Failed(error) => NoRequest::Unread(error.to_string()),
                    Finished::Connected => {
                        NoRequest::Unread("a read ended as a connect".to_owned())
                    }
                });
                self.relisten(phase)
            }
        }
    }

    /// Records that a launch that connected is let go unanswered, for `why`.
    pub(super) fn let_go(&self, why: impl FnOnce() -> NoRequest) {
        let told = || Observed::Launch(OtherLaunch::LetGo(why()));
        self.options.recording.observe(told);
    }

    /// As the guardian exits, records a launch that has connected and is unanswered, its
    /// request not read, or not even its connection.
    pub(super) fn leave_unanswered(&self, instance: Instance) {
        let connected = match instance {
            Instance::Asked { .. } => true,
            Instance::Listening(pending) => matches!(pending.poll(), Ok(Finished::Connected)),
            Instance::Declined { .. } | Instance::HandingOver { .. } => false,
        };
        if connected {
            self.let_go(|| NoRequest::GuardianLeft);
        }
    }

    /// The instance pipe's event: its operation ended.
    pub(super) fn pipe_event(
        &mut self,
        instance: Instance,
        phase: Phase,
    ) -> io::Result<(Instance, Phase)> {
        match instance {
            Instance::Listening(pending) => match pending.poll() {
                Err(pending) => Ok((Instance::Listening(pending), phase)),
                Ok(Finished::Connected) => self.connected(phase),
                Ok(finished) => {
                    log::defect!(
                        Category::Processes,
                        ?finished,
                        "the instance pipe's connect failed"
                    );
                    self.relisten(phase)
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
                Ok(finished) => self.read_request(finished, phase, connected_at, deadline),
            },
            Instance::Declined { read, deadline } => match read.poll() {
                Err(read) => Ok((Instance::Declined { read, deadline }, phase)),
                Ok(_) => self.relisten(phase),
            },
            handing @ Instance::HandingOver { .. } => Ok((handing, phase)),
        }
    }

    /// Decides a launch's `Replace` by the phase at its turn, always
    /// answered `Replacing`: a Core that has not started is
    /// ended at once, as at a hang but with no dump, so that a user can
    /// always restart a Verbatim stuck as it starts by launching it again;
    /// a running Core is told to stop; a Core
    /// already ending or gone is left to its end.
    fn request(
        &mut self,
        phase: Phase,
        connected_at: u64,
        deadline: Duration,
    ) -> io::Result<(Instance, Phase)> {
        let launch = match self.launch_process(connected_at) {
            Ok(launch) => launch,
            Err(miss) => {
                log::warning!(
                    Category::Processes,
                    %miss,
                    "the replacing launch could not be checked; declined"
                );
                return self.decline(miss, phase, deadline);
            }
        };
        if let Err(error) = self.pipe.answer(REPLACING, CONNECTION_DEADLINE) {
            log::warning!(
                Category::Processes,
                %error, "the replacing launch could not be answered; the instance listens again"
            );
            self.not_answered(Answer::Replacing, &error);
            return self.relisten(phase);
        }
        self.answered(Answer::Replacing);
        // The connection is kept: a disconnect discards an answer the
        // launch has not read yet, and the guardian listens no more while
        // it hands over, so only its exit, or the launch's, closes it.
        let phase = match phase {
            Phase::Starting { core, .. } => {
                log::info!(
                    Category::Processes,
                    phase = "starting",
                    "a launch replaces Verbatim"
                );
                self.end_core(core, Asked::Stop(Then::Restart), End::Replaced)?
            }
            Phase::Running { core } => {
                log::info!(
                    Category::Processes,
                    phase = "running",
                    "a launch replaces Verbatim"
                );
                stop(core, Then::Restart)?
            }
            phase @ (Phase::Stopping { .. }
            | Phase::Ending { .. }
            | Phase::AwaitingSession { .. }) => {
                log::info!(
                    Category::Processes,
                    phase = "ending",
                    "a launch replaces Verbatim"
                );
                phase
            }
            // The guardian exits at its next pass, once the launch is
            // answered.
            phase @ Phase::AwaitingRecorder { .. } => {
                log::info!(
                    Category::Processes,
                    phase = "awaiting the recording process",
                    "a launch replaces Verbatim"
                );
                phase
            }
        };
        Ok((Instance::HandingOver { launch }, phase))
    }

    /// Records that a launch was given `answer`.
    fn answered(&self, answer: Answer) {
        let told = || Observed::Launch(OtherLaunch::Answered(answer));
        self.options.recording.observe(told);
    }

    /// Records that a launch could not be given `answer`.
    fn not_answered(&self, answer: Answer, error: &io::Error) {
        self.options.recording.observe(|| {
            let error = error.to_string();
            Observed::Launch(OtherLaunch::NotAnswered { answer, error })
        });
    }

    /// Answers `Declined`, for `why`, and waits for the launch's close.
    fn decline(
        &mut self,
        why: String,
        phase: Phase,
        deadline: Duration,
    ) -> io::Result<(Instance, Phase)> {
        if let Err(error) = self.pipe.answer(DECLINED, CONNECTION_DEADLINE) {
            log::warning!(Category::Processes, %error, "a declined launch could not be answered");
            self.not_answered(Answer::Declined(why), &error);
            return self.relisten(phase);
        }
        self.answered(Answer::Declined(why));
        match self.pipe.read() {
            Begun::Waiting(read) => Ok((Instance::Declined { read, deadline }, phase)),
            Begun::Done(_) => self.relisten(phase),
        }
    }

    /// The connected launch's process, kept only if it was created before
    /// its connection.
    fn launch_process(&self, connected_at: u64) -> Result<ProcessHandle, String> {
        let recorder = self.options.recording.log();
        let pid = self
            .pipe
            .client_pid(recorder)
            .map_err(|error| format!("its pid is unread: {error}"))?;
        let launch = ProcessHandle::open_recorded(pid, Access::Watch, recorder)
            .map_err(|error| format!("it cannot be opened: {error}"))?;
        match launch.created() {
            Ok(created) if created < connected_at => Ok(launch),
            Ok(_) => Err("its pid names a process made later".to_owned()),
            Err(error) => Err(format!("its creation time is unread: {error}")),
        }
    }
}
