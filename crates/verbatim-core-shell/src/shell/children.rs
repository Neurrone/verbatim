//! The children of Core: each one's pipe, its writes, its launch, its exit and
//! its end.

use std::convert::Infallible;
use std::os::windows::io::OwnedHandle;
use std::time::Instant;

use verbatim_control::plane::Finished;
use verbatim_core_rewrite::{Input, LaunchTicket, Leaving, ToChild};
use verbatim_core_shell_logic::{ExitRead, RunOpened, live};
use verbatim_live::core_shell::door::guardian::{ExitingSignal, StampReader, StampWriter};
use verbatim_live::core_shell::door::link::{PipeWriter, ReadControl, Woke, encode};
use verbatim_live::core_shell::door::process::{
    ExitWait, Exiting, RunState, end_without_detach, run_state,
};
use verbatim_live::core_shell::door::run::{counter, frequency};
use verbatim_log::{self as log, Category};
use verbatim_model::{CoreThread, Pid, TraceId};
use verbatim_protocol::peer::end::{ChildEnd, CoreEnd, ENDED_BY_CORE, EndWhy};
use verbatim_protocol::peer::{PeerGeneration, ProcessRun};
use verbatim_recording::recorder::{Carrier, Hands, Sends, carrier};
use verbatim_windows_calls::api::MenuEnded;

use super::devices::{Devices, Heard};
use super::dumping::{Dumping, Dumps, DumpsFinished, Ended};
use super::to_core::{Exit, FromChild, Item, ToCore, Writer, WritingEnd, pipe_places, write};
use super::{CoreShell, EXIT_LIMIT, PLANE_FINISH};
use crate::launch::Resources;
use crate::table::Closed;
use crate::windows::Windows;
use verbatim_live::core_shell::door::launch::Kept;

/// What Core's shell writes for its guardian: the busy stamp of Core's
/// thread, and the exiting event (ADR 0010, "The guardian"); and the first
/// trace the turn under way made an effect for, which its overrun report
/// names.
#[derive(Debug)]
pub struct Watched {
    pub(super) stamp: StampWriter,
    exiting: ExitTold,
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

impl Watched {
    /// The guardian's: its stamp and its exiting event.
    #[must_use]
    pub const fn by_guardian(stamp: StampWriter, exiting: ExitingSignal) -> Self {
        Self {
            stamp,
            exiting: ExitTold::Guardian(exiting),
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
    /// exiting, so that it judges only its exiting limit; the GUI is asked
    /// to end; the exit sound is played and waited for, unless Core is
    /// replaced, and then the GUI's end, the readers' exits and the dumps
    /// being written, each bounded by [`EXIT_LIMIT`] from the exit's start
    /// ([`EXIT_LIMIT`] says how); the control plane writes what
    /// was posted to it, the `sound: exit` frame among it, up to its bound;
    /// the log's writer drains; and the process ends with Core's code for a
    /// quit. Nothing is applied after it.
    pub(super) fn exit(&mut self, leaving: Leaving, trace: TraceId, by: &impl Hands) -> ! {
        if let ExitTold::Guardian(exiting) = &self.watched.exiting
            && let Err(error) = exiting.set()
        {
            log::defect!(
                Category::Processes,
                %error, "Core could not tell its guardian it is exiting"
            );
        }
        self.fault.at_exit(&mut self.acts);
        #[expect(
            clippy::arithmetic_side_effects,
            reason = "a clock reading plus two seconds stays in the clock's range"
        )]
        let deadline = Instant::now() + EXIT_LIMIT;
        let ending = self.devices.end_menu(EXIT_LIMIT);
        match leaving {
            Leaving::Quit => {
                if self.devices.farewell(trace, deadline, by) == Heard::NotHeard {
                    log::warning!(
                        Category::Processes,
                        bound = ?EXIT_LIMIT, "the exit sound was not heard by its bound"
                    );
                }
            }
            Leaving::Replaced => log::info!(
                Category::Processes,
                "Core is replaced, and plays no exit sound"
            ),
        }
        match self.devices.menu_ended(ending) {
            MenuEnded::Gone => {}
            MenuEnded::TimedOut => {
                log::warning!(
                    Category::Processes,
                    bound = ?EXIT_LIMIT, "the GUI did not end by its bound"
                );
            }
        }
        self.await_exits(deadline);
        // No step follows, so none is asked of what stays here.
        let dumps = std::mem::replace(&mut self.dumps, Dumping::new(Dumps::untraced()));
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

    /// Waits, until `deadline`, for the exits of the readers whose pipes
    /// Core's quit closed, and records each as it comes, so that a
    /// recording holds every reader's exit code.
    /// Anything else Core's inbox brings now is too late to step, and is
    /// taken and dropped; a reader still running at the deadline is left to its
    /// guardian, as before (ADR 0010, "The guardian").
    pub(super) fn await_exits(&mut self, deadline: Instant) {
        // What the inbox gave before the quit's turn is held here.
        let held = self.port.take_waiting();
        self.drop_items(held);
        while self.table.awaiting() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                log::warning!(
                    Category::Processes,
                    bound = ?EXIT_LIMIT, "a reader had not exited by Core's exit bound"
                );
                return;
            }
            let woke = match self.port.port().wait(Some(left)) {
                Ok(woke) => woke,
                Err(error) => {
                    log::warning!(
                        Category::Processes,
                        %error, "Core's wait for its readers' exits failed"
                    );
                    return;
                }
            };
            if let Woke::Inbox(items) = woke {
                self.drop_items(items);
            }
        }
    }

    /// Takes and drops `items`, but records each reader's exit among them.
    fn drop_items(&mut self, items: impl IntoIterator<Item = ToCore>) {
        let at_exit = Carrier::<carrier::AtExit>::of(self.recorder);
        for item in items {
            let ToCore::Item(item) = item else {
                continue;
            };
            // Taken, so that the recording shows what Core's inbox gave
            // it after its last step.
            let Item::Exited(Exit(generation)) = at_exit.take(item) else {
                continue;
            };
            // Core has stepped its last: the exit is logged, not stepped.
            drop(self.take_exit(generation));
        }
    }

    /// Sends a message to a child, its line written by `by`, unless the
    /// request's window is hung.
    pub(super) fn send(
        &mut self,
        generation: PeerGeneration,
        message: &ToChild,
        window: Option<verbatim_model::WindowHandle>,
        by: &impl Sends,
        inline: &mut Vec<Input>,
    ) {
        if let (Some(number), Some(window)) = (message.asks(), window)
            && live(self.windows.hung(window))
        {
            inline.push(Input::RefusedHung(number));
            return;
        }
        let encoded = match message {
            ToChild::Listener(message) => encode(message),
            ToChild::Unassigned(message) => encode(message),
            ToChild::Assigned(message) => encode(message),
        };
        let frame = match encoded {
            Ok(frame) => frame,
            Err(error) => {
                log::defect!(Category::Processes, ?generation, %error,
                    "a message of Core's could not be encoded");
                return;
            }
        };
        match self.table.writer(generation) {
            Some(writer) => write(writer, generation, frame, by),
            None => {
                log::defect!(
                    Category::Processes,
                    ?generation,
                    "a message for a child with no open pipe"
                );
            }
        }
    }

    /// Closes a child's pipe, which its launch opened, stops reading it,
    /// and waits for its exit: a wait that cannot start ends the child, and
    /// its exit comes as [`Item::Unwaited`], its line written by `by`.
    pub(super) fn close_pipe(&mut self, generation: PeerGeneration, by: &impl Hands) {
        self.close_pipe_by(generation, ExitWait::start, by);
    }

    /// [`Self::close_pipe`], its wait started by `start`.
    pub(super) fn close_pipe_by(
        &mut self,
        generation: PeerGeneration,
        start: impl FnOnce(Exiting, Box<dyn FnOnce() + Send>) -> std::io::Result<ExitWait>,
        by: &impl Hands,
    ) {
        let inbox = self.inbox.outside();
        let mut unwaited = None;
        let closed = self.table.close(generation, |child| {
            let exit = Exit(generation);
            let waited = child.process.try_clone().and_then(|process| {
                let told = move || {
                    let _ = inbox.send(Item::Exited(exit));
                };
                start(Exiting::from(process), Box::new(told))
            });
            match waited {
                Ok(wait) => Some(wait),
                Err(error) => {
                    log::warning!(Category::Processes, ?generation, %error,
                        "a child's exit cannot be awaited; it is ended");
                    if let Err(error) = child.terminate(ENDED_BY_CORE) {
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
        // Dumped here, since its entry may have left the table.
        if let Some(ended) = unwaited {
            self.dump_at(generation, ExitRead::Code(ENDED_BY_CORE), ended);
        }
        match closed {
            Closed::Waiting => {}
            // Refused only as the process ends.
            Closed::Ended => drop(self.inbox.send(Item::Unwaited(generation), by)),
            // Its `Open` was made as its entry was, and is taken here.
            Closed::NotOpen => {
                log::defect!(
                    Category::Processes,
                    ?generation,
                    "a close of a child with no open pipe"
                );
                return;
            }
        }
        if self.io.send(ReadControl::Close(generation)).is_err() {
            log::defect!(Category::Processes, ?generation, "the I/O thread has gone");
        }
    }

    /// Ends a child's process with the code of `why`, a hung one's once it is
    /// snapshotted ([`Kept::end`]).
    pub(super) fn end_child(&self, generation: PeerGeneration, why: EndWhy) {
        let ended = self.table.child(generation).map(|child| child.end(why));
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

    /// Ends a child whose open pipe Core dropped undischarged, as Core ends
    /// one it does not want: its pipe closed, its exit awaited, and its process ended. Core,
    /// which holds the child no more, takes its exit as one of a
    /// generation it does not hold.
    pub(super) fn strayed(&mut self, generation: PeerGeneration, by: &impl Hands) -> Vec<Input> {
        self.close_pipe(generation, by);
        self.end_child(generation, EndWhy::Unwanted);
        Vec::new()
    }

    /// Opens a program for its outpost, inline, unless the harness names it
    /// to be ignored: by the one rule for "ended" over Core's recorded
    /// process calls, then its integrity level read on the same process.
    pub(super) fn open(&mut self, generation: PeerGeneration, run: ProcessRun) -> Input {
        let opened = live(self.ignored.open_run(&mut self.windows, run));
        match opened {
            RunOpened::Ignored => {
                log::debug!(
                    Category::Processes,
                    ?generation,
                    ?run,
                    "an ignored program is not opened"
                );
            }
            RunOpened::Refused => {
                log::handled!(
                    Category::Processes,
                    ?generation,
                    ?run,
                    "a program refused its opening"
                );
            }
            RunOpened::Failed(code) => {
                log::handled!(
                    Category::Processes,
                    ?generation,
                    ?run,
                    code,
                    "a program could not be opened"
                );
            }
            RunOpened::Running(_) | RunOpened::Gone => {}
        }
        opened.input(generation, run)
    }

    /// Holds a launched child's resources, has the I/O thread read its
    /// pipe, and says it launched: then, if its writing end could not join
    /// Core's port, that its pipe ended.
    pub(super) fn launched(
        &mut self,
        ticket: LaunchTicket,
        resources: Resources,
        by: &impl Hands,
    ) -> Vec<Input> {
        let inbox = self.inbox.outside();
        let open = ticket.launched(move |generation| {
            log::defect!(
                Category::Processes,
                ?generation,
                "a launched child's open pipe was dropped undischarged; the child is ended"
            );
            // Core's thread has gone only as the process ends.
            let _ = inbox.send(Item::Strayed(generation));
        });
        let generation = open.generation();
        let (commands, messages, child, kind) = resources.into_parts();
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
            // Refused only as the process ends.
            drop(self.inbox.send(Item::Unjoined(generation), by));
            return vec![Input::Launched(open, pid)];
        }
        if self
            .io
            .send(ReadControl::Open(
                generation,
                messages,
                FromChild::decode(kind),
                to_core,
            ))
            .is_err()
        {
            log::defect!(Category::Processes, ?generation, "the I/O thread has gone");
        }
        vec![Input::Launched(open, pid)]
    }

    /// Watches `run` for its exit, posted as [`Item::ProgramExited`]: at
    /// once for a run that has ended by the one rule for "ended", or whose
    /// id names a later process; otherwise by a wait on Windows' thread
    /// pool. A run watched already is not watched again; one that cannot be
    /// opened is not watched, and its exit is never told, as an
    /// `Unopenable` program's is not.
    pub(super) fn watch(&mut self, run: ProcessRun, by: &impl Hands) {
        if self.programs.contains_key(&run) {
            return;
        }
        let exiting = match run_state(run) {
            RunState::Runs(process) => Exiting::from(process),
            RunState::Ended => {
                self.programs.insert(run, ProgramWatch::Told);
                // Refused only as the process ends.
                drop(self.inbox.send(Item::ProgramExited(run), by));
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
            let _ = inbox.send(Item::ProgramExited(run));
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

    /// Takes a watched run's exit: its watch ends, its wait, which holds
    /// the process open, kept until the exit is stepped.
    pub(super) fn program_exited(&mut self, run: ProcessRun) -> Vec<Input> {
        match self.programs.remove(&run) {
            Some(ProgramWatch::Waiting(wait)) => self.stepped_exits.push(wait),
            Some(ProgramWatch::Told) => {}
            None => {
                log::defect!(
                    Category::Processes,
                    pid = run.pid.get(),
                    "an exit of a program not watched"
                );
                return Vec::new();
            }
        }
        vec![Input::ProgramExited(run)]
    }

    /// Takes a closing child's exit: its code read through Core's recorded
    /// process calls while its handle is held, and parsed once.
    pub(super) fn exited(&mut self, exit: &Exit) -> Vec<Input> {
        let Exit(generation) = *exit;
        self.take_exit(generation)
    }

    /// The input of the exit of `generation`'s child, logged; and its dump,
    /// when the exit is dumped ([`Dumping::child_ended`]).
    fn take_exit(&mut self, generation: PeerGeneration) -> Vec<Input> {
        let read = self.table.exited(generation, |child| {
            let read = live(self.windows.exit_code(child.pid));
            crate::log::exit_read(&child.log_name, &read);
            ((child.pid, read), Ended::exited(child))
        });
        let (read, ended) = read.unzip();
        let inputs = exit_input(generation, read);
        if let Some(((_, read), ended)) = read.zip(ended) {
            self.dump_at(generation, read, ended);
        }
        inputs
    }

    /// The input of the exit of `generation`'s child, whose exit could not
    /// be awaited and which Core ended, and dumped, as its pipe closed.
    pub(super) fn unwaited(generation: PeerGeneration) -> Vec<Input> {
        vec![Input::Exited(generation, ChildEnd::EndedByCore)]
    }

    /// Hands what `generation`'s child left, whose code was read as `read`, to
    /// the dumps, with every live child's section and the hook's drain.
    fn dump_at(&mut self, generation: PeerGeneration, read: ExitRead, ended: Ended) {
        let (table, devices) = (&self.table, &mut self.devices);
        self.dumps.child_ended(
            read,
            ended,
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

/// The input of a closing child's exit, given its pid and what was read of
/// its code: `None` when no child of the generation awaited its exit.
pub(super) fn exit_input(generation: PeerGeneration, read: Option<(Pid, ExitRead)>) -> Vec<Input> {
    match read {
        Some((pid, ExitRead::Code(code))) => {
            let end = ChildEnd::parse(code);
            crate::log::child_end(generation, pid, end);
            vec![Input::Exited(generation, end)]
        }
        Some((pid, read @ (ExitRead::Unopened(_) | ExitRead::Unread(_)))) => {
            log::defect!(
                Category::Processes,
                ?generation,
                pid = pid.get(),
                ?read,
                "a child's exit code could not be read"
            );
            vec![Input::Exited(generation, read.end())]
        }
        None => {
            log::defect!(
                Category::Processes,
                ?generation,
                "an exit for no closing child"
            );
            Vec::new()
        }
    }
}
