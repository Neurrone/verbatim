//! Core's shell as Core's thread runs it: one completion port, whose inbox brings what the I/O thread
//! read, each launch's answer and each exit, and whose completions are the
//! children's writes; the resource table, which only this thread writes;
//! and the effects the reducer gives, applied in order.
//!
//! The shell I/O thread, started with it at `Highest` priority, reads every
//! child's message pipe (`verbatim_live::core_shell::door::link::ReadSet`), decodes each
//! frame once, as its child's pair's message, and posts it and each pipe's
//! end to Core's inbox. Core's thread writes every pipe itself, through each
//! child's `PipeWriter`.
//!
//! The keyboard hook's thread ([`crate::keys`]) posts each key Core takes
//! something from to Core's port, behind what came before it, and speech's
//! thread ([`crate::speech`]) carries out Core's speech effects, tells Core's
//! inbox what speech reached, and asks it for the synthesizers' hosts.
//!
//! The control plane's thread (`verbatim_control::plane`) serves the
//! control pipe, and posts each request it forwards to Core's inbox
//! ([`crate::control`]); Core's thread answers through each request's
//! token, which posts to the plane, and posts it the frames it broadcasts.
//!
//! Its dumps ([`dumping`]) are written on one thread of their own;
//! its checkpoints ([`checkpoint`]) on Core's thread, between two turns.

mod checkpoint;
mod children;
mod devices;
mod dumping;
mod outside;
mod overrun;
mod recording;
mod sending;
mod start;
mod to_core;
mod waiting;

use std::convert::Infallible;
use std::os::windows::io::OwnedHandle;
use std::time::Duration;
use verbatim_core_shell_logic::inbox;
use verbatim_log::Category;
use verbatim_windows_calls::api::{LiveTurns, OutsideCall, Stamped, Turn, Untaken};

use verbatim_live::core_shell::door::guardian::{Started, Stops};
use verbatim_protocol::peer::end::CoreEnd;

use verbatim_control::plane::{ControlPlane, CoreSink, Forwarded, PlaneInbox, Responder};
use verbatim_core::{Posted, Reducer, Wake};

use crate::saver::Saver;
use crate::windows::HeldProcess;
use verbatim_core_shell_logic::checkpoint::ShellFacts;
use verbatim_core_shell_logic::child::FromChild;
use verbatim_live::core_shell::door::launch::Kept;
use verbatim_live::core_shell::door::link::Completion;
use verbatim_live::core_shell::door::link::{Poster, ReadControl, ReadSet, RootPort};
use verbatim_live::core_shell::door::process::end_without_detach;
use verbatim_live::core_shell::door::run::report_error;
use verbatim_live::core_shell::door::run::{ThreadPriority, prioritize_role};
use verbatim_protocol::peer::{PeerGeneration, ProcessRun};

use verbatim_live::core_shell::door::process::{ExitWait, Exiting};

use crate::harness::{Acts, Fault, ReadyEvent};
use crate::launch::Launcher;
use crate::loader::Loader;
use crate::windows::Windows;
use crate::{Ended, Lost};
use verbatim_core_shell_logic::table::Table;

pub use inbox::Stop;

pub use children::Watched;
pub use devices::{Attached, AttachedStart, Detached, Devices, MenuEnding};
pub use dumping::{Dumps, NOTHING_TRACED};
#[cfg(test)]
pub(crate) use start::test_pipe;
pub use start::{RunStart, ShellStart, Unstarted};
use to_core::{Aside, Writer, WritingEnd};
pub use to_core::{CoreInbox, Exit, Inboxes, Item, Live, OutsideInbox, ToCore, Woken};
use verbatim_recording::recorder::{Carrier, Recorder, carrier};
use waiting::{Came, Waiting};

/// The priority of the threads that move messages: Core's thread and the
/// shell I/O thread (`verbatim_process::scheduling`).
pub const PRIORITY: ThreadPriority = ThreadPriority::Highest;

/// How long Core waits at its exit for the control plane to write what was
/// posted to it.
const PLANE_FINISH: Duration = Duration::from_secs(1);

pub use verbatim_core_shell_logic::items::EXIT_LIMIT;

/// The facts Core's shell holds that a root part keeps whole.
type Facts = ShellFacts<HeldProcess, Option<recording::OwnCopying>, Responder>;

/// Core's shell, on Core's thread.
pub struct CoreShell<W, D> {
    port: Waiting,
    inbox: CoreInbox,
    /// The I/O thread's inbox.
    io: Poster<ReadControl<FromChild>>,
    table: Table<Writer, Kept, ExitWait>,
    /// The runs Core has the shell watch, each by the wait that holds its process
    /// open and posts its exit, until that exit is taken.
    programs: std::collections::BTreeMap<ProcessRun, ExitWait>,
    /// The waits of the exits taken since Core's thread last waited, each
    /// holding its process open until its step is made, so that no other process
    /// takes the id while Core still holds a record of the run.
    stepped_exits: Vec<ExitWait>,
    launcher: Launcher,
    loader: Loader,
    /// What it holds that a root part keeps whole.
    facts: Facts,
    windows: W,
    devices: D,
    /// The control plane, served until Core exits.
    plane: ControlPlane,
    /// Where the frames Core broadcasts are posted.
    frames: PlaneInbox,
    /// The event set at readiness.
    ready: ReadyEvent,
    /// What the shell writes for its guardian.
    watched: Watched,
    /// A test's start fault, of which the shell acts only those taken at
    /// Core's exit.
    fault: Fault,
    /// The shell's recorded acts on its process and its harness.
    acts: Acts,
    /// The process's recorder.
    recorder: &'static Recorder,
    /// Its dumps, and the thread writing them.
    dumps: dumping::Dumping,
    /// The pipe it asks its guardian for a recording on.
    guardian: recording::Guardian,
    /// The settings file's one writer.
    saver: Saver,
}

impl<W, D> std::fmt::Debug for CoreShell<W, D> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CoreShell")
            .field("table", &self.table)
            .finish_non_exhaustive()
    }
}

/// Runs Core on this thread, at `Highest` priority: the shell and its I/O
/// thread started, speech and the keyboard hook started, and the reducer
/// made and served until a wait fails, when the process ends
/// ([`end_core`]). The process's main thread calls it, or spawns a thread
/// that does; it depends on neither.
///
/// # Errors
///
/// The error of a control pipe another process holds, of a port or a
/// thread that could not be made, of an audio device or a synthesizer that
/// could not start, or of a hook that could not be installed, before Core
/// runs.
pub fn run_core(
    start: RunStart,
    windows: impl Windows<Miss = Infallible>,
) -> Result<Infallible, Unstarted> {
    prioritize_role(verbatim_recording::threads::CORE, PRIORITY);
    let RunStart {
        shell,
        reducing,
        begins,
        keys,
        speech,
        menu,
        link,
        before,
    } = start;
    let recorder = shell.recorder;
    shell
        .fault
        .hold_start(&mut Acts::new(verbatim_live::core_shell::Shell, recorder));
    let (stamp, started, exiting, stops, requests) = link.into_parts();
    let watched = Watched::by_guardian(stamp, exiting, requests);
    let devices = AttachedStart {
        keys,
        keyboard: shell.keyboard,
        core_thread: watched.reader(),
        speech,
        menu,
    };
    let mut shell = CoreShell::start(shell, watched, windows, |inboxes| {
        Attached::start(devices, inboxes, &before)
    })?;
    crate::core_exit::connect(shell.inbox.outside());
    let errors = shell.inbox.outside();
    verbatim_live::core_shell::door::run::on_error(move |line| {
        // Refused, only its sound is lost: a refusal must not panic here, since
        // a panic's own line is among those logged.
        drop(errors.try_send(Item::Posted(Posted::ErrorLogged { line })));
    });
    let _stops = watch_stops(stops, &shell.inbox.outside())?;
    let mut turns = LiveTurns::of_thread(verbatim_live::System, before)
        .map_err(|_before| std::io::Error::other("this thread's turns are open already"))?;
    let Ok((reducing, mut turn)) = Turn::start(&mut turns, reducing);
    let Ok(reducer) = reducing.reducer(&mut turn, shell.launcher.generation(), begins);
    if let Err(error) = shell.mark_started(started) {
        verbatim_log::defect!(
            Category::Processes,
            %error, "Core could not tell its guardian it started"
        );
        end_without_detach(CoreEnd::Defect.code());
    }
    let (ended, reducer) = crate::serve_to_end(reducer, &mut shell, turn);
    let ended = ended.leaving(turns, |asked, after| shell.leave(asked, &after));
    let mut acts = Acts::new(verbatim_live::core_shell::Shell, recorder);
    match end_core(ended, reducer, &mut acts) {}
}

/// Waits on the guardian's two stop events on Windows' pool, each wait's
/// callback posting its stop to Core's inbox and nothing else, as an exit
/// wait's does. The waits are held for the process's life.
fn watch_stops(stops: Stops, inbox: &OutsideInbox) -> std::io::Result<[ExitWait; 2]> {
    let Stops { quit, replaced } = stops;
    let wait = |event: OwnedHandle, stop: Stop| {
        let inbox = inbox.clone();
        ExitWait::start(Exiting::event(event), move || {
            inbox.send(Item::Stop(stop));
        })
    };
    Ok([wait(quit, Stop::Quit)?, wait(replaced, Stop::Replaced)?])
}

/// Core's end (ADR 0010, "The guardian"), on Core's thread,
/// taking the reducer by value so no step can follow it: its unsent keys
/// sent, in order, with one `SendInput` through `acts`, none when a panic
/// tore them; then the process ended with the reason's code, its records
/// still held, so no live child's open pipe is dropped and logged as a
/// stray. The keys go first, before the reason's lines, one of which
/// finishes the log.
fn end_core(ended: Ended, reducer: Reducer, acts: &mut Acts) -> Infallible {
    let _held = sending::send_unsent(acts, reducer);
    end_without_detach(why_ended(ended).code())
}

/// Logs why Core's loop stopped, and gives Core's end for it.
pub(crate) fn why_ended(ended: Ended) -> CoreEnd {
    match ended {
        Ended::WaitFailed(error) => {
            verbatim_log::defect!(
                Category::Processes,
                %error, "Core's wait failed; the process ends"
            );
            report_error!("Core's wait failed: {error}");
            CoreEnd::Defect
        }
        Ended::Released(Lost::Panicked { thread }) => {
            verbatim_log::defect!(
                Category::Processes,
                %thread, "another thread of Core's panicked; the process ends"
            );
            CoreEnd::Panicked
        }
        // Core's restart path: a Core without its GUI cannot open its menu.
        Ended::Released(Lost::GuiLoopEnded) => {
            verbatim_log::defect!(
                Category::Processes,
                "the GUI's loop ended without being asked; the process ends"
            );
            // Unlike a panic's end, the log's writer is healthy here, so
            // the line is written before the process ends.
            verbatim_live::core_shell::door::run::finish(verbatim_recording::recorder::quit());
            CoreEnd::Panicked
        }
        Ended::NoSpeech(tried) => {
            for one in &tried {
                verbatim_log::error!(
                    Category::Synthesizers,
                    synth = %one.synthesizer, step = one.step, why = one.why,
                    "a synthesizer could not be started"
                );
            }
            verbatim_log::error!(
                Category::Processes,
                "no synthesizer could be started; the process ends"
            );
            report_error!("Core could start no synthesizer");
            // As at the GUI's end: no panic, so the log's writer is healthy.
            verbatim_live::core_shell::door::run::finish(verbatim_recording::recorder::quit());
            CoreEnd::NoSpeech
        }
        // The panic hook logged it.
        Ended::Panicked(_) => CoreEnd::Panicked,
        Ended::Exited(never) => match never {},
    }
}

impl<W: Windows<Miss = Infallible>, D: Devices> CoreShell<W, D> {
    /// The shell of `start`, watched by its guardian as `watched` says and
    /// reading `windows`, with its I/O thread and the control plane started, and
    /// its devices made by `attach` of its inbox and the plane's:
    /// the plane first, so that speech's first frame is in its history.
    ///
    /// # Errors
    ///
    /// The error of a control pipe another process holds, of a port or a
    /// thread that could not be made, or of devices that could not start.
    pub fn start(
        start: ShellStart,
        mut watched: Watched,
        windows: W,
        attach: impl FnOnce(Inboxes<'_>) -> std::io::Result<D>,
    ) -> Result<Self, Unstarted> {
        let ShellStart {
            launcher,
            loader,
            ignored,
            renderer,
            pipe,
            ready,
            keyboard,
            fault,
            dumps,
            saver,
            recorder,
        } = start;
        let outside = Carrier::<carrier::Outside>::of(recorder);
        let started = outside.attempt(OutsideCall::StartPorts, || {
            let port = RootPort::<ToCore>::new()?;
            let inbox = CoreInbox::new(port.inbox(), recorder);
            let io = start_io(inbox.outside())?;
            let plane = ControlPlane::start_on(&pipe, keyboard, forward_to(inbox.outside()))
                .map_err(Unstarted::ControlPipe)?;
            Ok::<_, Unstarted>((port, inbox, io, plane))
        });
        let (mut port, inbox, io, plane) = started?;
        let frames = plane.inbox();
        let guardian = recording::Guardian::on(watched.requests.take(), &mut port)?;
        let devices = attach(Inboxes {
            core: &inbox,
            plane: &frames,
        })?;
        let Dumps { to, recording } = dumps;
        Ok(Self {
            port: Waiting::new(port)?,
            inbox,
            io,
            table: Table::default(),
            programs: std::collections::BTreeMap::new(),
            stepped_exits: Vec::new(),
            launcher,
            loader,
            facts: Facts {
                recording,
                ignored,
                renderer,
            },
            windows,
            devices,
            plane,
            frames,
            ready,
            watched,
            fault,
            acts: Acts::new(verbatim_live::core_shell::Shell, recorder),
            recorder,
            dumps: dumping::Dumping::new(to).holding(fault),
            guardian,
            saver,
        })
    }

    /// Marks Core's thread busy for its first turn and tells the guardian
    /// Core has started (ADR 0010, "The guardian").
    ///
    /// # Errors
    ///
    /// The error of an event that could not be set.
    pub fn mark_started(&self, started: Started) -> std::io::Result<()> {
        started.set(&self.watched.stamp)
    }

    /// Whether it holds resources of `generation`.
    #[must_use]
    pub fn holds(&self, generation: PeerGeneration) -> bool {
        self.table.holds(generation)
    }

    /// Takes a write's completion, or one of the guardian's pipe.
    fn complete(&mut self, completion: &Completion) {
        if self.guardian.complete(completion, self.port.port()) {
            return;
        }
        let owner = self.table.owner(|writer: &Writer| match &writer.end {
            WritingEnd::Pipe(pipe) => pipe.owns(completion),
            WritingEnd::Broken => false,
        });
        let Some((generation, slot)) = owner else {
            verbatim_log::defect!(
                Category::Processes,
                key = completion.key,
                "a completion for no child's pipe"
            );
            return;
        };
        if let WritingEnd::Pipe(pipe) = &mut slot.end
            && let Err(error) = pipe.complete(completion)
        {
            verbatim_log::handled!(
                Category::Processes,
                ?generation, %error, "a write to a child failed"
            );
            slot.end = WritingEnd::Broken;
        }
        self.table.settle(generation);
    }
}

impl<W: Windows<Miss = Infallible>, D: Devices> crate::Waits for CoreShell<W, D> {
    fn between<S: crate::Steps>(&mut self, reducer: &S) {
        // The exits taken were stepped, so their processes close.
        self.stepped_exits.clear();
        self.checkpoint(reducer);
        self.look();
    }

    /// A write's completion is settled here, since it changes nothing the
    /// reducer reads.
    fn wait(&mut self, due: Option<Wake>) -> std::io::Result<Untaken<Woken>> {
        loop {
            // The stamp covers the whole turn: 0 just before the wait, busy
            // as it returns (ADR 0010, "The guardian"). This is the one
            // place Core's thread waits.
            let watched = &mut self.watched;
            let came = self.port.wait(due, || watched.idle());
            self.watched.stamp.busy();
            match came? {
                Came::Item(item) => {
                    if let Some(item) = self.given(item)? {
                        return Ok(Untaken::items([item]));
                    }
                }
                Came::Due(due) | Came::Slept(due) => return Ok(Untaken::due(due.0)),
                Came::Io(completion) => self.complete(&completion),
            }
        }
    }
}

impl<W: Windows<Miss = Infallible>, D: Devices> CoreShell<W, D> {
    /// The turn's item of what came: none for what is asked of a
    /// synthesizer host's process, or of the key records, which is done here,
    /// as a write's completion is, since the reducer never sees it.
    ///
    /// # Errors
    ///
    /// The failed wait another thread of Core's posted.
    fn given(&mut self, next: ToCore) -> std::io::Result<Option<Stamped<Woken>>> {
        // The hook pushes a key's record before it posts anything of the
        // key, so the record is in by now, and its `key` line comes before
        // the post's `take`.
        if matches!(next, ToCore::Hooked(_)) {
            self.devices.drain_keys();
        }
        match next.woken() {
            Ok(woken) => return Ok(Some(woken)),
            Err(Aside::KeyRecords) => self.devices.drain_keys(),
            Err(Aside::Host(item)) => self.devices.host(item),
            Err(Aside::EventEnded(ended)) => self.devices.event_ended(ended),
            Err(Aside::Failed(error)) => return Err(error),
        }
        Ok(None)
    }
}

/// The plane's sink: each request it forwards posted to Core's inbox, and
/// its failure as the end of Core's wait. A request that finds Core's port
/// gone, as the process ends, is dropped, and its token's drop answers it.
fn forward_to(core: OutsideInbox) -> CoreSink {
    Box::new(move |forwarded| match forwarded {
        Forwarded::Asked(asked) => core.send(Item::Control(asked)),
        Forwarded::PlaneFailed(error) => core.post(ToCore::PlaneFailed(error)),
    })
}

/// Starts the shell I/O thread, which reads every child's message pipe and
/// hands what it reads to `core`, and returns its inbox.
fn start_io(core: OutsideInbox) -> std::io::Result<Poster<ReadControl<FromChild>>> {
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
            let read = ReadSet::<FromChild, Item, ToCore>::new(
                core.inbox().clone(),
                core.recorder(),
                Item::Ended,
            );
            if let Err(error) = read.serve(&mut io) {
                verbatim_log::defect!(
                    Category::Processes,
                    %error, "the shell I/O thread's wait failed"
                );
                core.post(ToCore::IoFailed(error));
            }
        })?;
    port.recv()
        .map_err(|ended| std::io::Error::other(format!("the shell I/O thread ended: {ended}")))?
}

#[cfg(test)]
#[path = "control_tests.rs"]
mod control_tests;

#[cfg(test)]
#[path = "item_tests.rs"]
mod item_tests;

#[cfg(test)]
mod children_tests;
#[cfg(test)]
mod crash_tests;
#[cfg(test)]
mod exit_tests;
#[cfg(test)]
mod frames_tests;
#[cfg(test)]
mod held_tests;
#[cfg(test)]
mod loader_tests;
#[cfg(test)]
mod passes_tests;
#[cfg(test)]
mod tests;
