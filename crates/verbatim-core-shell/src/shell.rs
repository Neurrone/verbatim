//! Core's shell as Core's thread runs it (`docs/design/protocol.md`,
//! change 1): one completion port, whose inbox brings what the I/O thread
//! read, each launch's answer and each exit, and whose completions are the
//! children's writes; the resource table, which only this thread writes;
//! and the effects the reducer gives, applied in order.
//!
//! The shell I/O thread, started with it at `Highest` priority, reads every
//! child's message pipe (`verbatim_process::link::ReadSet`), decodes each
//! frame once, as its child's pair's message, and posts it and each pipe's
//! end to Core's inbox. Core's thread writes every pipe itself, through each
//! child's `PipeWriter`.

use std::convert::Infallible;
use std::os::windows::io::OwnedHandle;
use std::time::Duration;

use verbatim_core_rewrite::{
    ChildKind, Effect, Input, Integrity, LaunchTicket, Reducer, ToChild, WorkDone,
};
use verbatim_model::peer::end::{ChildEnd, ENDED_BY_CORE, ReaderEnd};
use verbatim_model::peer::{FromListener, FromOutpost, PeerGeneration, ProcessRun, Time};
use verbatim_model::{DEFECT_TARGET, Pid, ReaderSettings};
use verbatim_process::child::end_without_detach;
use verbatim_process::held::IgnoredProcesses;
use verbatim_process::link::{
    Arrived, Decode, Inbox, PipeWriter, ReadControl, ReadSet, RootPort, Unsent, Woke, WriterState,
    decode, encode,
};
use verbatim_process::overlapped::Completion;
use verbatim_process::scheduling::{ThreadPriority, prioritize_role};
use verbatim_process::{Kept, report_error};
use verbatim_win32::process::{ExitWait, Exiting, RunRead, open_run};

use crate::launch::{Launcher, Resources};
use crate::table::{Closed, Settles, Table};
use crate::windows::Windows;

/// The priority of the threads that move messages: Core's thread and the
/// shell I/O thread (`verbatim_process::scheduling`; Dickson, 2026-10-08
/// and 2026-11-14).
pub const PRIORITY: ThreadPriority = ThreadPriority::Highest;

/// A child's message, of its pair's.
#[derive(Debug)]
pub enum FromChild {
    /// The listener's.
    Listener(FromListener),
    /// An outpost's, in either of its states.
    Outpost(FromOutpost),
}

impl FromChild {
    /// How a child of `kind` has its frames decoded, as its pair's, on the
    /// I/O thread as each is read (`docs/design/protocol.md`, change 16).
    fn decode(kind: ChildKind) -> Decode<Self> {
        match kind {
            ChildKind::Listener => |parts| decode(parts).map(Self::Listener),
            ChildKind::Outpost => |parts| decode(parts).map(Self::Outpost),
        }
    }

    /// The reducer's input of it, from `generation`.
    fn input(self, generation: PeerGeneration) -> Input {
        match self {
            Self::Listener(message) => Input::Listener(generation, message),
            Self::Outpost(message) => Input::Outpost(generation, message),
        }
    }
}

/// What other threads send Core's thread.
#[derive(Debug)]
pub enum Item {
    /// What the I/O thread read from a child, decoded as its pair's.
    Arrived(Arrived<FromChild>),
    /// A launch's child started, with its resources.
    Launched(LaunchTicket, Resources),
    /// A launch's child could not be started.
    LaunchFailed(LaunchTicket),
    /// A closing child's process exited, told by its wait.
    Exited(Exit),
    /// A launched child's open pipe was dropped undischarged, a defect: the
    /// child is ended ([`verbatim_core_rewrite::Open`]).
    Strayed(PeerGeneration),
}

/// A closing child's exit, as its exit wait posts it: only the close that
/// starts the wait makes one, so no other path tells an exit.
#[derive(Clone, Debug)]
pub struct Exit(PeerGeneration);

/// What arrives in Core's inbox: an item to take, or the end of the shell
/// I/O thread.
#[derive(Debug)]
pub enum ToCore {
    /// An item Core's thread takes in turn.
    Item(Item),
    /// The shell I/O thread's wait failed, and nothing reads the children's
    /// pipes: Core's wait fails with it, so that both failed waits end the
    /// process on one path (`docs/design/guardian.md`).
    IoFailed(std::io::Error),
}

impl From<Item> for ToCore {
    fn from(item: Item) -> Self {
        Self::Item(item)
    }
}

impl From<Arrived<FromChild>> for ToCore {
    fn from(arrived: Arrived<FromChild>) -> Self {
        Self::Item(Item::Arrived(arrived))
    }
}

/// What a wait of Core's thread brought, taken in turn.
#[derive(Debug)]
pub struct Woken(Waking);

/// What a wait brought.
#[derive(Debug)]
enum Waking {
    /// An item of the inbox.
    Item(Item),
    /// A write's completion.
    Io(Completion),
    /// The wake asked for is due.
    Due,
}

/// A child's writer, as its entry holds it.
#[derive(Debug)]
enum Writer {
    /// Its pipe, on Core's port.
    Pipe(PipeWriter),
    /// No pipe to write: its end could not join Core's port, and the
    /// child's pipe was taken as ended, or a write to it failed, and its
    /// failed writer, which holds no write, was dropped. Each later
    /// message is dropped, since the child's end reaches the reducer by its
    /// pipe's read end.
    Broken,
}

impl Settles for Writer {
    fn close(&mut self) {
        if let Self::Pipe(writer) = self {
            writer.close();
        }
    }

    fn settled(&self) -> bool {
        match self {
            Self::Pipe(writer) => {
                matches!(writer.state(), WriterState::Closed | WriterState::Failed)
            }
            Self::Broken => true,
        }
    }
}

/// Writes `frame` to a child's writer. A write that fails leaves it
/// `Broken`, so that no message is given to a failed writer, which would
/// take it for a defect of Core's.
fn write(writer: &mut Writer, generation: PeerGeneration, frame: Vec<u8>) {
    let Writer::Pipe(pipe) = writer else {
        return;
    };
    match pipe.send(frame) {
        // `Ended` is logged as a defect by the writer: the table gives no
        // closed writer.
        Ok(()) | Err(Unsent::Ended) => {}
        // The pipe's end, read by the I/O thread, is the one path by
        // which the child's end reaches the reducer.
        Err(Unsent::Failed(error)) => {
            tracing::debug!(?generation, %error, "a write to a child failed");
            *writer = Writer::Broken;
        }
    }
}

/// Everything Core's run takes at its start, by value.
#[derive(Debug)]
pub struct Start {
    /// The `[reader]` settings, given to the reducer.
    settings: ReaderSettings,
    /// What each launch is given.
    launcher: Launcher,
    /// The processes Verbatim ignores, held open.
    ignored: IgnoredProcesses,
    /// Core's own process, whose outpost the reducer opens.
    own: ProcessRun,
}

impl Start {
    /// What Core's run takes: the `[reader]` settings, what each launch is
    /// given, the processes Verbatim ignores and Core's own process.
    #[must_use]
    pub const fn new(
        settings: ReaderSettings,
        launcher: Launcher,
        ignored: IgnoredProcesses,
        own: ProcessRun,
    ) -> Self {
        Self {
            settings,
            launcher,
            ignored,
            own,
        }
    }
}

/// Core's shell, on Core's thread.
pub struct CoreShell<W> {
    port: RootPort<ToCore>,
    inbox: Inbox<ToCore>,
    /// The I/O thread's inbox.
    io: Inbox<ReadControl<FromChild>>,
    table: Table<Writer, Kept, ExitWait>,
    launcher: Launcher,
    ignored: IgnoredProcesses,
    windows: W,
}

impl<W> std::fmt::Debug for CoreShell<W> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CoreShell")
            .field("table", &self.table)
            .finish_non_exhaustive()
    }
}

/// Runs Core on this thread, at `Highest` priority: the shell and its I/O
/// thread started, and the reducer made and served until a wait fails,
/// when the process ends ([`end_core`]). The process's main thread calls
/// it, or spawns a thread that does; it depends on neither.
///
/// # Errors
///
/// The error of a port or a thread that could not be made, before Core
/// runs.
pub fn run_core(start: Start, windows: impl Windows) -> std::io::Result<Infallible> {
    prioritize_role("verbatim-core", PRIORITY);
    let Start {
        settings,
        launcher,
        ignored,
        own,
    } = start;
    let mut shell = CoreShell::start(launcher, ignored, windows)?;
    let reducer = Reducer::new(crate::Shell::now(&shell), &settings, own);
    match crate::serve_to_end(reducer, &mut shell, end_core) {}
}

/// Ends the process at Core's failed wait, or the shell I/O thread's which
/// fails it: the restart path, as at a panic (`docs/design/guardian.md`).
/// The reducer is held until the process has ended, as the panic hook ends
/// it before unwinding, so no live child's open pipe is dropped and logged
/// as a stray.
fn end_core(error: &std::io::Error, _held: Reducer) -> Infallible {
    tracing::error!(target: DEFECT_TARGET, %error, "Core's thread ended; the process ends");
    report_error!("Core's thread ended: {error}");
    end_without_detach(ReaderEnd::Defect.code())
}

impl<W: Windows> CoreShell<W> {
    /// The shell, with its I/O thread started.
    ///
    /// # Errors
    ///
    /// The error of a port or a thread that could not be made.
    pub fn start(
        launcher: Launcher,
        ignored: IgnoredProcesses,
        windows: W,
    ) -> std::io::Result<Self> {
        let port = RootPort::<ToCore>::new()?;
        let inbox = port.inbox();
        let io = start_io(inbox.clone())?;
        Ok(Self {
            port,
            inbox,
            io,
            table: Table::default(),
            launcher,
            ignored,
            windows,
        })
    }

    /// Whether it holds resources of `generation`.
    #[must_use]
    pub fn holds(&self, generation: PeerGeneration) -> bool {
        self.table.holds(generation)
    }

    /// Sends a message to a child, unless the request's window is hung.
    fn send(
        &mut self,
        generation: PeerGeneration,
        message: &ToChild,
        window: Option<verbatim_model::WindowHandle>,
        inline: &mut Vec<Input>,
    ) {
        if let (Some(number), Some(window)) = (message.asks(), window)
            && self.windows.hung(window)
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
                tracing::error!(target: DEFECT_TARGET, ?generation, %error,
                    "a message of Core's could not be encoded");
                return;
            }
        };
        match self.table.writer(generation) {
            Some(writer) => write(writer, generation, frame),
            None => {
                tracing::error!(target: DEFECT_TARGET, ?generation,
                    "a message for a child with no open pipe");
            }
        }
    }

    /// Closes a child's pipe, which its launch opened, stops reading it,
    /// and waits for its exit.
    fn close_pipe(&mut self, generation: PeerGeneration, inline: &mut Vec<Input>) {
        let inbox = self.inbox.clone();
        let closed = self.table.close(generation, |child| {
            let exit = Exit(generation);
            let waited = child.process.try_clone().and_then(|process| {
                ExitWait::start(Exiting::new(process), move || {
                    let _ = inbox.send(Item::Exited(exit.clone()).into());
                })
            });
            match waited {
                Ok(wait) => Some(wait),
                Err(error) => {
                    tracing::warn!(?generation, %error,
                        "a child's exit cannot be awaited; it is ended");
                    if let Err(error) = child.terminate(ENDED_BY_CORE) {
                        tracing::error!(target: DEFECT_TARGET, ?generation, %error, "a child could not be ended");
                    }
                    None
                }
            }
        });
        match closed {
            Closed::Waiting => {}
            Closed::Ended => inline.push(Input::Exited(generation, ChildEnd::EndedByCore)),
            // Its `Open` was made as its entry was, and is taken here.
            Closed::NotOpen => {
                tracing::error!(target: DEFECT_TARGET, ?generation,
                    "a close of a child with no open pipe");
                return;
            }
        }
        if self.io.send(ReadControl::Close(generation)).is_err() {
            tracing::error!(target: DEFECT_TARGET, ?generation,
                "the I/O thread has gone");
        }
    }

    /// Ends a child's process with Core's code.
    fn end_child(&self, generation: PeerGeneration) {
        let ended = self
            .table
            .child(generation)
            .map(|child| child.terminate(ENDED_BY_CORE));
        match ended {
            Some(Ok(())) => {}
            Some(Err(error)) => {
                tracing::error!(target: DEFECT_TARGET, ?generation, %error, "a child could not be ended");
            }
            None => tracing::warn!(?generation, "an end of a child no longer held"),
        }
    }

    /// Ends a child whose open pipe Core dropped undischarged, as Core ends
    /// one: its pipe closed, its exit awaited, and its process ended. Core,
    /// which holds the child no more, takes its exit as one of a
    /// generation it does not hold.
    fn strayed(&mut self, generation: PeerGeneration) -> Vec<Input> {
        let mut inline = Vec::new();
        self.close_pipe(generation, &mut inline);
        self.end_child(generation);
        inline
    }

    /// Opens a program for its outpost, inline: one open by id, on which its
    /// creation time, a wait of zero and its integrity level are read.
    fn open(&self, generation: PeerGeneration, run: ProcessRun) -> Input {
        if self.ignored.contains(run.pid) {
            tracing::debug!(?generation, ?run, "an ignored program is not opened");
            return Input::Unopened(generation);
        }
        match open_run(run.pid.0, run.created) {
            RunRead::Running { integrity } => {
                let integrity = integrity.map_or(Integrity::Unreadable, Integrity::Level);
                Input::Opened(generation, run, integrity)
            }
            RunRead::Gone => Input::Unopened(generation),
            RunRead::Refused => {
                tracing::debug!(?generation, ?run, "a program refused its opening");
                Input::Unopened(generation)
            }
            RunRead::Failed(error) => {
                tracing::warn!(?generation, ?run, %error, "a program could not be opened");
                Input::Unopened(generation)
            }
        }
    }

    /// Holds a launched child's resources, has the I/O thread read its
    /// pipe, and says it launched: then, if its writing end could not join
    /// Core's port, that its pipe ended.
    fn launched(&mut self, ticket: LaunchTicket, resources: Resources) -> Vec<Input> {
        let inbox = self.inbox.clone();
        let open = ticket.launched(move |generation| {
            tracing::error!(target: DEFECT_TARGET, ?generation,
                "a launched child's open pipe was dropped undischarged; the child is ended");
            // Core's thread has gone only as the process ends.
            let _ = inbox.send(Item::Strayed(generation).into());
        });
        let generation = open.generation();
        let (commands, messages, child, kind) = resources.into_parts();
        let pid = Pid(child.pid);
        let writer = match self.port.associate(commands) {
            Ok(file) => Writer::Pipe(PipeWriter::new(file)),
            Err(error) => {
                tracing::warn!(?generation, %error, "a child's pipe could not join Core's port");
                Writer::Broken
            }
        };
        let joined = matches!(writer, Writer::Pipe(_));
        self.table.insert(generation, writer, child);
        if !joined {
            drop::<OwnedHandle>(messages);
            return vec![Input::Launched(open, pid), Input::PipeEnded(generation)];
        }
        if self
            .io
            .send(ReadControl::Open(
                generation,
                messages,
                FromChild::decode(kind),
            ))
            .is_err()
        {
            tracing::error!(target: DEFECT_TARGET, ?generation, "the I/O thread has gone");
        }
        vec![Input::Launched(open, pid)]
    }

    /// Takes a closing child's exit: its code read on the handle held, and
    /// parsed once.
    fn exited(&mut self, exit: &Exit) -> Vec<Input> {
        let Exit(generation) = *exit;
        let read = self
            .table
            .exited(generation, verbatim_process::Kept::exit_code);
        exit_input(generation, read)
    }

    /// Takes a write's completion.
    fn complete(&mut self, completion: &Completion) {
        let owner = self.table.owner(|writer| match writer {
            Writer::Pipe(writer) => writer.owns(completion),
            Writer::Broken => false,
        });
        let Some((generation, slot)) = owner else {
            tracing::error!(target: DEFECT_TARGET, key = completion.key,
                "a completion for no child's pipe");
            return;
        };
        if let Writer::Pipe(writer) = slot
            && let Err(error) = writer.complete(completion)
        {
            tracing::debug!(?generation, %error, "a write to a child failed");
            *slot = Writer::Broken;
        }
        self.table.settle(generation);
    }
}

/// The input of a closing child's exit, given what was read of its code:
/// `None` when no child of the generation awaited its exit.
fn exit_input(generation: PeerGeneration, read: Option<std::io::Result<u32>>) -> Vec<Input> {
    match read {
        Some(Ok(code)) => {
            let end = ChildEnd::parse(code);
            crate::log::child_end(generation, end);
            vec![Input::Exited(generation, end)]
        }
        Some(Err(error)) => {
            tracing::error!(target: DEFECT_TARGET, ?generation, %error,
                    "a child's exit code could not be read");
            vec![Input::Exited(generation, ChildEnd::Unread)]
        }
        None => {
            tracing::error!(target: DEFECT_TARGET, ?generation,
                    "an exit for no closing child");
            Vec::new()
        }
    }
}

impl<W: Windows> crate::Shell for CoreShell<W> {
    type Woken = Woken;

    fn now(&self) -> Time {
        Time(verbatim_process::clock::now_us())
    }

    fn apply(&mut self, effect: Effect, inline: &mut Vec<Input>) {
        match effect {
            Effect::Send(sending) => {
                let (generation, message, window) = sending.into_parts();
                self.send(generation, &message, window, inline);
            }
            Effect::ClosePipe(open) => self.close_pipe(open.close(), inline),
            Effect::Launch(ticket, kind) => {
                self.launcher.launch(ticket, kind, self.inbox.clone());
            }
            Effect::Open(generation, run) => inline.push(self.open(generation, run)),
            Effect::EndChild(generation) => self.end_child(generation),
            Effect::Check(windows) => {
                let hung = windows.into_iter();
                let hung = hung.filter(|(_, window)| self.windows.hung(*window));
                let hung = hung.map(|(number, _)| number).collect();
                inline.push(Input::Checked(hung, self.windows.in_use()));
            }
            Effect::Log(decision) => crate::log::decision(&decision),
            Effect::Ready => tracing::info!("Core is ready"),
            // Broadcast to the control plane's event subscribers once the
            // control plane is wired into this shell; `Decision::Exited` has
            // logged the exit at info.
            Effect::OutpostEnded(program, end) => {
                tracing::debug!(?program, ?end, "Core's shell has no control plane yet");
            }
            // The speech item's (`docs/design/protocol.md`, change 11): until
            // it, no speech or key is made.
            Effect::Say(..)
            | Effect::Profiles(_)
            | Effect::StopAllSpeech
            | Effect::DropStaleSpeech(_)
            | Effect::SendKeys(_)
            | Effect::Press(_) => {
                tracing::debug!(?effect, "Core's shell has no speech or keys yet");
            }
            Effect::Work(number, work, _) => {
                tracing::error!(target: DEFECT_TARGET, ?number, ?work,
                    "Core's shell does no blocking work yet");
                inline.push(Input::Worked(number, Some(WorkDone::Failed)));
            }
            // Every `Work` is answered at once.
            Effect::AbandonWork(_) => {}
        }
    }

    fn wait(&mut self, due: Option<Time>) -> std::io::Result<Vec<Woken>> {
        let timeout = due.map(|at| {
            let now = verbatim_process::clock::now_us();
            Duration::from_micros(at.0.saturating_sub(now))
        });
        Ok(match self.port.wait(timeout)? {
            Woke::Inbox(items) => items
                .into_iter()
                .map(|item| match item {
                    ToCore::Item(item) => Ok(Woken(Waking::Item(item))),
                    ToCore::IoFailed(error) => Err(error),
                })
                .collect::<std::io::Result<_>>()?,
            Woke::Io(completion) => vec![Woken(Waking::Io(completion))],
            Woke::Due => vec![Woken(Waking::Due)],
        })
    }

    fn take(&mut self, woken: Woken) -> Vec<Input> {
        match woken.0 {
            Waking::Item(Item::Arrived(Arrived::Message(generation, message))) => {
                vec![message.input(generation)]
            }
            Waking::Item(Item::Arrived(Arrived::Undecoded(generation))) => {
                vec![Input::Undecoded(generation)]
            }
            Waking::Item(Item::Arrived(Arrived::Ended(generation))) => {
                vec![Input::PipeEnded(generation)]
            }
            Waking::Item(Item::Launched(ticket, resources)) => self.launched(ticket, resources),
            Waking::Item(Item::LaunchFailed(ticket)) => vec![Input::LaunchFailed(ticket)],
            Waking::Item(Item::Exited(exit)) => self.exited(&exit),
            Waking::Item(Item::Strayed(generation)) => self.strayed(generation),
            Waking::Io(completion) => {
                self.complete(&completion);
                Vec::new()
            }
            // Stepped as `Time`, before it is taken.
            Waking::Due => Vec::new(),
        }
    }
}

/// Starts the shell I/O thread, which reads every child's message pipe and
/// hands what it reads to `core`, and returns its inbox.
fn start_io(core: Inbox<ToCore>) -> std::io::Result<Inbox<ReadControl<FromChild>>> {
    let (made, port) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("verbatim-core-io".to_owned())
        .spawn(move || {
            prioritize_role("verbatim-core-io", PRIORITY);
            let mut io = match RootPort::<ReadControl<FromChild>>::new() {
                Ok(io) => io,
                Err(error) => {
                    let _ = made.send(Err(error));
                    return;
                }
            };
            if made.send(Ok(io.inbox())).is_err() {
                return;
            }
            let read = ReadSet::<FromChild, ToCore>::new(core.clone());
            if let Err(error) = read.serve(&mut io) {
                tracing::error!(target: DEFECT_TARGET, %error, "the shell I/O thread's wait failed");
                // Core gone too means the process is already ending.
                let _ = core.send(ToCore::IoFailed(error));
            }
        })?;
    port.recv()
        .map_err(|ended| std::io::Error::other(format!("the shell I/O thread ended: {ended}")))?
}

#[cfg(test)]
mod tests {
    /// Counts the events logged on the defect target.
    struct Defects(std::sync::Arc<std::sync::atomic::AtomicUsize>);

    impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Defects {
        fn on_event(
            &self,
            event: &tracing::Event<'_>,
            _: tracing_subscriber::layer::Context<'_, S>,
        ) {
            if event.metadata().target() == verbatim_model::DEFECT_TARGET {
                self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        }
    }

    /// An exit whose code cannot be read is stepped at once as an end that
    /// names the miss, not left to the reducer's bound.
    #[test]
    fn an_unreadable_exit_code_is_an_end_naming_the_miss() {
        let generation = PeerGeneration(RequestNumber(std::num::NonZeroU64::MIN));
        let read = Some(Err(std::io::Error::other("refused")));
        let inputs = super::exit_input(generation, read);
        assert_eq!(
            format!("{inputs:?}"),
            format!("[Exited({generation:?}, Unread)]")
        );
    }

    /// A child's pipe that breaks: the first write fails, and every later
    /// one is dropped with no defect, since the child's end reaches the
    /// reducer by its pipe's read end (`Unsent::Ended` is a defect only
    /// after Core closed the pipe, which the table refuses).
    #[test]
    fn a_broken_pipe_takes_later_writes_with_no_defect() {
        use tracing_subscriber::layer::SubscriberExt;
        use verbatim_process::overlapped::{End, Flow, pipe};
        let count = std::sync::Arc::default();
        let subscriber =
            tracing_subscriber::registry().with(Defects(std::sync::Arc::clone(&count)));
        let mut port = RootPort::<()>::new().expect("a port");
        let (ours, theirs) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
        let mut writer = Writer::Pipe(PipeWriter::new(port.associate(ours).expect("joined")));
        drop(theirs);
        let generation = PeerGeneration(verbatim_model::peer::RequestNumber(
            std::num::NonZeroU64::MIN,
        ));
        tracing::subscriber::with_default(subscriber, || {
            for _ in 0..2 {
                super::write(&mut writer, generation, vec![0; 8]);
            }
        });
        assert_eq!(count.load(std::sync::atomic::Ordering::Relaxed), 0);
        assert!(writer.settled(), "a failed writer holds no write");
    }

    use verbatim_core_rewrite::{InUse, Input};
    use verbatim_model::peer::RequestNumber;
    use verbatim_model::peer::{PeerGeneration, ProcessRun};
    use verbatim_model::{Pid, WindowHandle};
    use verbatim_process::arguments::OutpostOptions;
    use verbatim_process::held::IgnoredProcesses;

    use super::{CoreShell, PipeWriter, RootPort, Settles, ToCore, Writer};
    use crate::launch::Launcher;
    use crate::windows::Windows;

    struct NoWindows;

    impl Windows for NoWindows {
        fn hung(&self, _: WindowHandle) -> bool {
            false
        }

        fn in_use(&self) -> Option<InUse> {
            None
        }
    }

    /// The shell I/O thread's failed wait, posted to Core's inbox, fails
    /// Core's wait with its error, so the process ends as at Core's own.
    #[test]
    fn the_io_threads_failed_wait_fails_cores_wait() {
        let launcher =
            Launcher::beside(&std::env::temp_dir(), OutpostOptions::default(), Vec::new());
        let mut shell = CoreShell::start(launcher, IgnoredProcesses::default(), NoWindows)
            .expect("the shell starts");
        let failed = std::io::Error::other("the I/O thread's wait failed");
        shell
            .inbox
            .send(ToCore::IoFailed(failed))
            .expect("Core's inbox takes it");
        let error = crate::Shell::wait(&mut shell, None).expect_err("Core's wait fails");
        assert_eq!(error.to_string(), "the I/O thread's wait failed");
    }

    /// The generation the tests open for.
    const GENERATION: PeerGeneration = PeerGeneration(RequestNumber(std::num::NonZeroU64::MIN));

    /// What the shell's `Open` of this test's own process steps, with it
    /// ignored or not.
    fn opened(ignored: IgnoredProcesses) -> verbatim_core_rewrite::Input {
        let launcher =
            Launcher::beside(&std::env::temp_dir(), OutpostOptions::default(), Vec::new());
        let shell = CoreShell::start(launcher, ignored, NoWindows).expect("the shell starts");
        let pid = std::process::id();
        let read = verbatim_win32::process::read_process(pid);
        let verbatim_win32::process::ProcessRead::Running { created, .. } = read else {
            panic!("this process reads as {read:?}");
        };
        let run = ProcessRun {
            pid: Pid(pid),
            created,
        };
        shell.open(GENERATION, run)
    }

    /// A process the harness names to ignore is never opened: its `Open`
    /// steps `Unopened`, the `Gone` path, while the same process not
    /// ignored is opened with its integrity level
    /// (`docs/design/protocol.md`, change 5).
    #[test]
    fn an_ignored_programs_open_is_unopened() {
        let ignored = IgnoredProcesses::hold([Pid(std::process::id())]);
        let unopened = opened(ignored);
        assert!(
            matches!(unopened, Input::Unopened(GENERATION)),
            "{unopened:?}"
        );
        let open = opened(IgnoredProcesses::default());
        assert!(
            matches!(open, Input::Opened(GENERATION, run, _) if run.pid == Pid(std::process::id())),
            "{open:?}"
        );
    }
}
