//! The children of Core: each one's pipe, its writes, its launch, its exit and
//! its end.

use std::convert::Infallible;
use std::os::windows::io::OwnedHandle;
use std::time::{Duration, Instant};

use verbatim_config::gui::MenuEnded;
use verbatim_control::plane::Finished;
use verbatim_core_shell_logic::effects;
use verbatim_core_shell_logic::outside::NotOpen;
use verbatim_core_shell_logic::{ExitRead, items};
use verbatim_live::core_shell::door::guardian::{ExitingSignal, StampReader, StampWriter};
use verbatim_live::core_shell::door::link::{PipeWriter, ReadControl, Woke};
use verbatim_live::core_shell::door::process::{
    ExitWait, Exiting, RunState, end_without_detach, run_state,
};
use verbatim_live::core_shell::door::recording;
use verbatim_live::core_shell::door::run::{counter, frequency};
use verbatim_log::{self as log, Category};
use verbatim_model::{CoreThread, Pid, TraceId};
use verbatim_protocol::peer::end::{CoreEnd, ENDED_BY_CORE, EndWhy};
use verbatim_protocol::peer::{PeerGeneration, ProcessRun};
use verbatim_recording::recorder::{Carrier, Hands, Sends, carrier};
use verbatim_windows_calls::api::carrier::AfterTurns;
use verbatim_windows_calls::api::route::Route;
use verbatim_windows_calls::api::{HandOff, OutsideCall, Signalled};
use verbatim_windows_calls::json::Body;
use verbatim_windows_calls::utf16::Utf16;

use super::devices::Devices;
use super::dumping::{Dumping, DumpsFinished, DumpsTo, Ended};
use super::to_core::{
    Aside, Exit, Item, ToCore, Woken, Writer, WritingEnd, decode_of, pipe_places, write,
};
use super::{CoreShell, EXIT_LIMIT, PLANE_FINISH};
use crate::launch::Resources;
use crate::windows::Windows;
use verbatim_core_shell_logic::table::Closed;
use verbatim_live::core_shell::door::launch::Kept;

/// What Core's shell writes for its guardian: the busy stamp of Core's
/// thread, and the exiting event (ADR 0010, "The guardian"); and the first
/// trace the turn under way made an effect for, which its overrun report
/// names.
#[derive(Debug)]
pub struct Watched {
    pub(super) stamp: StampWriter,
    exiting: ExitTold,
    /// The pipe Core asks it for a recording on, until the shell takes it.
    pub(super) requests: Option<recording::CoreEnd>,
    turn: Option<TraceId>,
}

/// Who Core's exit is told to.
#[derive(Debug)]
enum ExitTold {
    /// The guardian, through its event.
    Guardian(ExitingSignal),
    /// No one: a shell tested with no guardian.
    Unwatched,
}

/// What Core told its guardian as it quit, and whether that failed: its line in
/// Core's log is for debugging, since the replay steps nothing of Core's exit.
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum ToGuardian {
    /// That it is quitting, by the set of its event, which ended so.
    Quitting(Signalled),
}

impl HandOff for ToGuardian {
    fn route(&self) -> Route {
        Route::CoreToGuardian
    }
}

impl ToGuardian {
    /// That Core is quitting, its event's set having `ended`.
    fn quitting(ended: &std::io::Result<()>) -> Self {
        Self::Quitting(match ended {
            Ok(()) => Signalled::Set,
            Err(error) => match error.raw_os_error() {
                Some(code) => Signalled::Code(code),
                None => Signalled::Text(Utf16::from(error.to_string().as_str())),
            },
        })
    }
}

impl Watched {
    /// The guardian's: its stamp, its exiting event and the pipe of Core's
    /// requests.
    #[must_use]
    pub const fn by_guardian(
        stamp: StampWriter,
        exiting: ExitingSignal,
        requests: recording::CoreEnd,
    ) -> Self {
        Self {
            stamp,
            exiting: ExitTold::Guardian(exiting),
            requests: Some(requests),
            turn: None,
        }
    }

    /// Notes that the turn under way made an effect for `trace`.
    pub(super) fn traced(&mut self, trace: Option<TraceId>) {
        if self.turn.is_none() {
            self.turn = trace;
        }
    }

    /// Marks Core's thread idle, just before it waits, and reports the turn
    /// it ends if it ran past the Core activity limit.
    pub(super) fn idle(&mut self) {
        let ended = self.stamp.idle();
        let trace = self.turn.take();
        if let CoreThread::Busy { .. } = ended {
            // The counter counts from the system's start, so it is never
            // negative.
            let counter = u64::try_from(counter()).unwrap_or(0);
            super::overrun::report(ended, (counter, frequency()), trace);
        }
    }

    /// A reader of the busy stamp, for the keyboard hook.
    #[must_use]
    pub fn reader(&self) -> StampReader {
        self.stamp.reader()
    }

    /// No guardian's, for a shell tested alone, with a reader of its stamp.
    #[must_use]
    pub fn unwatched() -> (Self, StampReader) {
        let (stamp, reader) = StampWriter::private();
        (
            Self {
                stamp,
                exiting: ExitTold::Unwatched,
                requests: None,
                turn: None,
            },
            reader,
        )
    }
}

/// A program's run Core had the shell watch for its exit.
pub(super) enum ProgramWatch {
    /// It runs: the wait on Windows' thread pool, which holds the process
    /// open and posts its exit.
    Waiting(ExitWait),
    /// Its exit is posted, and not yet stepped.
    Told,
}

impl<W: Windows<Miss = Infallible>, D: Devices> CoreShell<W, D> {
    /// Carries out Core's exit, in order: the guardian is told Core is
    /// exiting, so that it judges only its exiting limit, and Core's log says so and whether that failed; what [`Self::wind_down`] does; the control plane writes what
    /// was posted to it, the `sound: exit` frame among it, up to its bound;
    /// the log's writer drains; and the process ends with Core's code for a
    /// quit. It writes by `after`, what the thread's turns left once over, so
    /// nothing is stepped after it. Its lines show the farewell's trace.
    pub(super) fn leave(&mut self, asked: verbatim_core::Exit, after: &AfterTurns) -> Infallible {
        log::under(log::SpanKind::Effect, Some(asked.trace()), || {
            self.left(asked, after)
        })
    }

    /// [`Self::leave`], in its trace, what it hands on and takes by `after`.
    fn left(&mut self, asked: verbatim_core::Exit, after: &AfterTurns) -> ! {
        if let ExitTold::Guardian(exiting) = &self.watched.exiting {
            let ended = exiting.set();
            // Its line is all that is made of it: no channel carries it.
            let _ = after.send(ToGuardian::quitting(&ended));
            if let Err(error) = ended {
                log::defect!(
                    Category::Processes,
                    %error, "Core could not tell its guardian it is exiting"
                );
            }
        }
        self.fault.at_exit(&mut self.acts);
        self.dumps.exiting();
        #[expect(
            clippy::arithmetic_side_effects,
            clippy::disallowed_methods,
            reason = "it bounds the exit's waits, after Core's last step; a clock reading plus two seconds stays in the clock's range"
        )]
        let deadline = Instant::now() + EXIT_LIMIT;
        self.wind_down(asked, deadline, after);
        // No step follows, so none is asked of what stays here.
        let dumps = std::mem::replace(&mut self.dumps, Dumping::new(DumpsTo::Untraced));
        let dumped = dumps.finish(deadline);
        match self.plane.finish(PLANE_FINISH) {
            Finished::Done => {}
            Finished::TimedOut => {
                log::warning!(
                    Category::Processes,
                    bound = ?PLANE_FINISH, "the control plane did not finish writing by its bound"
                );
            }
            Finished::Gone => {
                log::warning!(Category::Processes, "the control plane had already ended");
            }
        }
        end_at_quit(dumped)
    }

    /// Asks the GUI to end and plays the exit sound or says the exit's words,
    /// unless Core is replaced; then waits for the GUI's end, and for the
    /// readers' exits and the end of the sound or words together, each until
    /// `deadline` ([`EXIT_LIMIT`] says how). Speech's thread ends once the sound
    /// or words were heard. Then the last audio passes
    /// are written to Core's log: the sound's end brings those before it
    /// there, but a Core that is replaced plays none, and one not heard by
    /// the deadline has not ended. The settings' saver, asked first to finish
    /// what was posted to it, is waited for last.
    pub(super) fn wind_down(
        &mut self,
        asked: verbatim_core::Exit,
        deadline: Instant,
        after: &AfterTurns,
    ) {
        // Asked first, so that the file is written beside the waits below.
        let saving = self.saver.finish();
        let ending = self.devices.end_menu(EXIT_LIMIT);
        self.devices.await_events();
        effects::farewell(self, asked, after);
        match self.devices.menu_ended(ending) {
            MenuEnded::Gone => {}
            MenuEnded::TimedOut => {
                log::warning!(
                    Category::Processes,
                    bound = ?EXIT_LIMIT, "the GUI did not end by its bound"
                );
            }
        }
        self.await_exits(deadline, after);
        if !self.devices.awaits_events() {
            self.devices.end_speech(deadline);
        }
        if let Some(passes) = self.devices.passes() {
            #[expect(
                clippy::disallowed_methods,
                reason = "what is left of the exit's bound, after Core's last step"
            )]
            let left = deadline.saturating_duration_since(Instant::now());
            super::recording::write_passes(&passes, left);
        }
        #[expect(
            clippy::disallowed_methods,
            reason = "what is left of the exit's bound, after Core's last step"
        )]
        let left = deadline.saturating_duration_since(Instant::now());
        if !saving.within(left) {
            log::warning!(
                Category::Processes,
                bound = ?EXIT_LIMIT, "the settings were not saved by the exit's bound"
            );
        }
    }

    /// Waits, until `deadline`, for the end of the exit's sound or words, and for
    /// the exits of the readers whose pipes Core's quit closed, and records each
    /// exit as it comes, so that a recording holds every reader's exit code. What
    /// is asked of a synthesizer's host, or came of it, is done meanwhile, since
    /// the words may wait for one that starts.
    /// Anything else Core's inbox brings now is too late to step, and is
    /// taken and dropped; a reader still running at the deadline is left to its
    /// guardian, as before (ADR 0010, "The guardian").
    pub(super) fn await_exits(&mut self, deadline: Instant, after: &AfterTurns) {
        loop {
            let (exits, events) = (self.table.awaiting(), self.devices.awaits_events());
            let awaiting = exits || events;
            #[expect(
                clippy::disallowed_methods,
                reason = "what is left of the exit's bound, after Core's last step"
            )]
            let left = deadline.saturating_duration_since(Instant::now());
            // With nothing left to come, only what waits on the port is taken.
            let within = if awaiting { left } else { Duration::ZERO };
            let woke = match self.port.port().wait(Some(within)) {
                Ok(woke) => woke,
                Err(error) => {
                    log::warning!(
                        Category::Processes,
                        %error, "Core's wait at its exit failed"
                    );
                    return;
                }
            };
            match woke {
                Woke::Item(item) => self.drop_item(item, after),
                Woke::Due if !awaiting => return,
                // What came before the deadline is found first, though Core
                // looks after it.
                Woke::Due if left.is_zero() => {
                    if exits {
                        log::warning!(
                            Category::Processes,
                            bound = ?EXIT_LIMIT, "a reader had not exited by Core's exit bound"
                        );
                    }
                    if events {
                        log::warning!(
                            Category::Processes,
                            bound = ?EXIT_LIMIT,
                            "the exit's sound or words were not heard to their end by its bound"
                        );
                    }
                    return;
                }
                Woke::Due | Woke::Io(_) => {}
            }
        }
    }

    /// Takes by `after` and drops `item`, but records a reader's exit. Each is
    /// taken, a key behind the quit (ADR 0010, "Limits") and a reader's message
    /// among them, so that the recording shows what Core's inbox gave it after its
    /// last step, and only what never reached Core has no `take`. A key's `key`
    /// line is written already, as the hook stopped.
    fn drop_item(&mut self, item: ToCore, after: &AfterTurns) {
        match item.woken() {
            Ok(woken) => {
                if let Woken::Item(item) = after.take(woken) {
                    let Ok(()) = items::at_exit(self, item);
                }
            }
            Err(Aside::Host(item)) => self.devices.host(item),
            Err(Aside::EventEnded(ended)) => self.devices.event_ended(ended),
            Err(Aside::KeyRecords | Aside::Failed(_)) => {}
        }
    }

    /// Writes a message to a child, its frame's body `body`, its line written
    /// by `by`.
    ///
    /// # Errors
    ///
    /// The child has no open pipe.
    pub(super) fn write_to(
        &mut self,
        generation: PeerGeneration,
        body: &Body,
        by: &impl Sends,
    ) -> Result<(), NotOpen> {
        let writer = self.table.writer(generation).ok_or(NotOpen)?;
        write(writer, generation, body, by);
        Ok(())
    }

    /// What writes the acts that Core's thread carries out, each with its time.
    pub(super) const fn carried_out(&self) -> Carrier<carrier::Outside> {
        Carrier::of(self.recorder)
    }

    /// Closes a child's pipe, which its launch opened, stops reading it,
    /// and waits for its exit: a wait that cannot start ends the child, and
    /// its exit comes as [`Item::Unwaited`], its line written by `by`.
    ///
    /// # Errors
    ///
    /// The child has no open pipe.
    pub(super) fn close_pipe(
        &mut self,
        generation: PeerGeneration,
        by: &impl Hands,
    ) -> Result<(), NotOpen> {
        self.close_pipe_by(generation, ExitWait::start, by)
    }

    /// [`Self::close_pipe`], its wait started by `start`.
    ///
    /// # Errors
    ///
    /// As [`Self::close_pipe`].
    pub(super) fn close_pipe_by(
        &mut self,
        generation: PeerGeneration,
        start: impl FnOnce(Exiting, Box<dyn FnOnce() + Send>) -> std::io::Result<ExitWait>,
        by: &impl Hands,
    ) -> Result<(), NotOpen> {
        let inbox = self.inbox.outside();
        let outside = self.carried_out();
        let mut unwaited = None;
        let closed = self.table.close(generation, |child| {
            let exit = Exit(generation);
            let waited = child.process.try_clone().and_then(|process| {
                let told = move || {
                    inbox.send(Item::Exited(exit));
                };
                start(Exiting::from(process), Box::new(told))
            });
            match waited {
                Ok(wait) => Some(wait),
                Err(error) => {
                    log::warning!(Category::Processes, ?generation, %error,
                        "a child's exit cannot be awaited; it is ended");
                    let ended =
                        outside.attempt(OutsideCall::EndChild, || child.terminate(ENDED_BY_CORE));
                    if let Err(error) = ended {
                        log::defect!(
                            Category::Processes,
                            ?generation, %error, "a child could not be ended"
                        );
                    }
                    unwaited = Some(Ended::unwaited(child));
                    None
                }
            }
        });
        match closed {
            Closed::Waiting => {}
            Closed::Ended => self.inbox.send(Item::Unwaited(generation), by),
            // Its `Open` was made as its entry was, and is taken here.
            Closed::NotOpen => return Err(NotOpen),
        }
        // Dumped here, since its entry may have left the table, and after its
        // end is posted: the dump drains the hook's key records, and the post
        // before their `key` lines tells the replay that this turn wrote them.
        if let Some(ended) = unwaited {
            self.dump_at(generation, ExitRead::Code(ENDED_BY_CORE), ended);
        }
        if self.io.post(ReadControl::Close(generation)).is_err() {
            log::defect!(Category::Processes, ?generation, "the I/O thread has gone");
        }
        Ok(())
    }

    /// Ends a child's process with the code of `why`, a hung one's once it is
    /// snapshotted ([`Kept::end`]).
    pub(super) fn end_process(&self, generation: PeerGeneration, why: EndWhy) {
        let outside = self.carried_out();
        let ended = (self.table.child(generation))
            .map(|child| outside.attempt(OutsideCall::EndChild, || child.end(why)));
        match ended {
            Some(Ok(())) => {}
            Some(Err(error)) => {
                log::defect!(
                    Category::Processes,
                    ?generation, %error, "a child could not be ended"
                );
            }
            None => log::warning!(
                Category::Processes,
                ?generation,
                "an end of a child no longer held"
            ),
        }
    }

    /// Holds a launched child's resources, has the I/O thread read its
    /// pipe, and gives its process and what it was launched to record into: if its writing end could not join
    /// Core's port, Core's inbox is told its pipe ended
    /// ([`Item::Unjoined`]).
    pub(super) fn hold(
        &mut self,
        generation: PeerGeneration,
        resources: Resources,
        by: &impl Hands,
    ) -> (Pid, Option<Utf16>) {
        let (commands, messages, child, kind, recording) = resources.into_parts();
        let pid = child.pid;
        let (to_child, to_core) = pipe_places(self.recorder, kind, pid, generation).unzip();
        let end = match self.port.port().associate(commands) {
            Ok(file) => WritingEnd::Pipe(PipeWriter::new(file)),
            Err(error) => {
                log::warning!(
                    Category::Processes,
                    ?generation, %error, "a child's pipe could not join Core's port"
                );
                WritingEnd::Broken
            }
        };
        let joined = matches!(end, WritingEnd::Pipe(_));
        let writer = Writer {
            places: to_child,
            end,
        };
        self.table.insert(generation, writer, child);
        if !joined {
            drop::<OwnedHandle>(messages);
            self.inbox.send(Item::Unjoined(generation), by);
            return (pid, recording);
        }
        if self
            .io
            .post(ReadControl::Open(
                generation,
                messages,
                decode_of(kind),
                to_core,
            ))
            .is_err()
        {
            log::defect!(Category::Processes, ?generation, "the I/O thread has gone");
        }
        (pid, recording)
    }

    /// Watches `run` for its exit, posted as [`Item::ProgramExited`]: at
    /// once for a run that has ended by the one rule for "ended", or whose
    /// id names a later process; otherwise by a wait on Windows' thread
    /// pool. A run watched already is not watched again; one that cannot be
    /// opened is not watched, and its exit is never told, as an
    /// `Unopenable` program's is not.
    pub(super) fn watch_run(&mut self, run: ProcessRun, by: &impl Hands) {
        if self.programs.contains_key(&run) {
            return;
        }
        let state = (self.carried_out()).judged(
            OutsideCall::OpenRun,
            || run_state(run),
            |state| match state {
                RunState::Runs(_) | RunState::Ended => Ok(()),
                RunState::Refused => Err("refused".to_owned()),
                RunState::Failed(code) => Err(format!("os error {code}")),
            },
        );
        let exiting = match state {
            RunState::Runs(process) => Exiting::from(process),
            RunState::Ended => {
                self.programs.insert(run, ProgramWatch::Told);
                self.inbox.send(Item::ProgramExited(run), by);
                return;
            }
            RunState::Refused => {
                log::handled!(
                    Category::Processes,
                    pid = run.pid.get(),
                    "a program to watch cannot be opened now"
                );
                return;
            }
            RunState::Failed(code) => {
                log::handled!(
                    Category::Processes,
                    pid = run.pid.get(),
                    code,
                    "a program to watch could not be opened"
                );
                return;
            }
        };
        let inbox = self.inbox.outside();
        match ExitWait::start(exiting, move || {
            inbox.send(Item::ProgramExited(run));
        }) {
            Ok(wait) => {
                self.programs.insert(run, ProgramWatch::Waiting(wait));
            }
            // A failure of Windows' pool, such as no memory, outside
            // Verbatim's code: the run is not watched, and Core runs on.
            Err(error) => {
                log::defect!(Category::Processes, pid = run.pid.get(), %error,
                    "a program's exit cannot be waited for; it is not watched");
            }
        }
    }

    /// Ends the watch of a run whose exit is taken, its wait, which holds
    /// the process open, kept until the exit is stepped. The exit of a run
    /// not watched is a defect of the shell's, logged.
    pub(super) fn end_watch(&mut self, run: ProcessRun) {
        match self.programs.remove(&run) {
            Some(ProgramWatch::Waiting(wait)) => self.stepped_exits.push(wait),
            Some(ProgramWatch::Told) => {}
            None => log::defect!(
                Category::Processes,
                pid = run.pid.get(),
                "an exit of a program not watched"
            ),
        }
    }

    /// Lets go of the closing child of `generation`, whose exit was taken
    /// with its code read as `read`: its end logged, and its dump made, when
    /// the exit is dumped ([`Dumping::child_ended`]).
    pub(super) fn let_go(&mut self, generation: PeerGeneration, pid: Pid, read: ExitRead) {
        let ended = self.table.exited(generation, |child| {
            crate::log::exit_read(&child.log_name, &read);
            Ended::exited(child)
        });
        match read {
            ExitRead::Code(_) => crate::log::child_end(generation, pid, read.end()),
            ExitRead::Unopened(_) | ExitRead::Unread(_) => log::defect!(
                Category::Processes,
                ?generation,
                pid = pid.get(),
                ?read,
                "a child's exit code could not be read"
            ),
        }
        if let Some(ended) = ended {
            self.dump_at(generation, read, ended);
        }
    }

    /// Hands what `generation`'s child left, whose code was read as `read`, to
    /// the dumps, with every live child's section and the hook's drain.
    fn dump_at(&mut self, generation: PeerGeneration, read: ExitRead, ended: Ended) {
        let (table, devices) = (&self.table, &mut self.devices);
        self.dumps.child_ended(
            read,
            ended,
            self.facts.recording.folder().and_then(Utf16::path),
            || table.each(Some(generation), |child: &Kept| child.ring.clone()),
            || devices.drain_keys(),
        );
    }
}

/// Core's end at a quit, its last act: the log's writer drains and the
/// process ends. It takes what only [`Dumping::finish`] gives, so Core cannot
/// quit without having waited for its dumps.
fn end_at_quit(_dumped: DumpsFinished) -> ! {
    log::info!(Category::Processes, "Core has quit; the process ends");
    verbatim_live::core_shell::door::run::finish(verbatim_recording::recorder::quit());
    end_without_detach(CoreEnd::Stopped.code())
}

#[cfg(test)]
mod tests {
    use super::ToGuardian;

    /// What Core told its guardian as it quit says whether that failed, with
    /// Windows' code where it gave one.
    #[test]
    fn what_the_guardian_was_told_says_whether_it_failed() {
        let written = |ended| serde_json::to_string(&ToGuardian::quitting(&ended)).unwrap();
        assert_eq!(written(Ok(())), r#"{"quitting":"set"}"#);
        let refused = written(Err(std::io::Error::from_raw_os_error(6)));
        assert_eq!(refused, r#"{"quitting":{"code":6}}"#);
    }
}
