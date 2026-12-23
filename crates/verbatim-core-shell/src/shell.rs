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
//! The keyboard hook's thread ([`crate::keys`]) puts each key Core takes
//! something from in Core's ring, which wakes Core's port, and speech's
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
use verbatim_windows_calls::api::{LiveTurns, Stamped, Turn, Untaken};

use verbatim_live::core_shell::door::guardian::{Started, Stops};
use verbatim_protocol::peer::end::CoreEnd;

use verbatim_control::plane::{ControlPlane, CoreSink, PlaneInbox};
use verbatim_core_rewrite::{Reducer, Wake};

use crate::windows::IgnoredProcesses;
use verbatim_core_shell_logic::child::FromChild;
use verbatim_live::core_shell::door::launch::Kept;
use verbatim_live::core_shell::door::link::Completion;
use verbatim_live::core_shell::door::link::{Arrived, Inbox, ReadControl, ReadSet, RootPort};
use verbatim_live::core_shell::door::process::end_without_detach;
use verbatim_live::core_shell::door::run::report_error;
use verbatim_live::core_shell::door::run::{ThreadPriority, prioritize_role};
use verbatim_protocol::peer::{PeerGeneration, ProcessRun};

use verbatim_live::core_shell::door::process::{ExitWait, Exiting};

use crate::harness::{Acts, Fault, Keyboard, ReadyEvent};
use crate::launch::Launcher;
use crate::windows::Windows;
use crate::{Ended, Lost};
use verbatim_core_shell_logic::table::Table;

pub use inbox::Stop;

use children::ProgramWatch;
pub use children::Watched;
pub use devices::{Attached, Detached, Devices, Heard, MenuEnding};
pub use dumping::{Dumps, NOTHING_TRACED};
#[cfg(test)]
pub(crate) use start::test_pipe;
pub use start::{Start, Unstarted};
pub use to_core::{CoreInbox, Exit, Item, Live, OutsideInbox, ToCore, Woken};
use to_core::{Writer, WritingEnd};
use verbatim_recording::recorder::Recorder;
use verbatim_speech::Renderer;
use waiting::{Came, Waiting};

/// The priority of the threads that move messages: Core's thread and the
/// shell I/O thread (`verbatim_process::scheduling`).
pub const PRIORITY: ThreadPriority = ThreadPriority::Highest;

/// How long Core waits at its exit for the control plane to write what was
/// posted to it.
const PLANE_FINISH: Duration = Duration::from_secs(1);

pub use verbatim_core_shell_logic::items::EXIT_LIMIT;

/// Core's shell, on Core's thread.
pub struct CoreShell<W, D> {
    port: Waiting,
    inbox: CoreInbox,
    /// The I/O thread's inbox.
    io: Inbox<ReadControl<FromChild>>,
    table: Table<Writer, Kept, ExitWait>,
    /// The runs Core has the shell watch, each until its exit is taken.
    programs: std::collections::BTreeMap<ProcessRun, ProgramWatch>,
    /// The waits of the exits taken since Core's thread last waited, each
    /// holding its process open until its step is made, so that no other process
    /// takes the id while Core still holds a record of the run.
    stepped_exits: Vec<ExitWait>,
    launcher: Launcher,
    ignored: IgnoredProcesses,
    windows: W,
    devices: D,
    /// What Core's words and sounds are rendered with.
    renderer: Renderer,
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
    /// Whether it records.
    recording: recording::Records,
    /// The pipe it asks its guardian for a recording on.
    guardian: recording::Guardian,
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
    start: Start,
    windows: impl Windows<Miss = Infallible>,
) -> Result<Infallible, Unstarted> {
    prioritize_role(verbatim_recording::threads::CORE, PRIORITY);
    let Start {
        reducing,
        launcher,
        ignored,
        keys,
        keyboard,
        speech,
        renderer,
        ready,
        menu,
        link,
        pipe,
        fault,
        before,
        recorder,
        dumps,
    } = start;
    fault.hold_start(&mut Acts::new(verbatim_live::core_shell::Shell, recorder));
    let (stamp, started, exiting, stops, requests) = link.into_parts();
    let watched = Watched::by_guardian(stamp, exiting, requests);
    let core_thread = watched.reader();
    let control = (pipe.as_str(), ready, keyboard);
    let mut shell = CoreShell::start(
        launcher,
        (ignored, renderer),
        windows,
        control,
        (watched, fault, dumps),
        recorder,
        |port, core| {
            let devices = ((keys, keyboard, core_thread), speech, menu);
            Attached::start(devices, port, core, &before)
        },
    )?;
    crate::core_exit::connect(shell.inbox.outside());
    let errors = shell.inbox.outside();
    verbatim_live::core_shell::door::run::on_error(move |line| {
        // Refused only as the process ends.
        let _ = errors.send(Item::ErrorLogged { line });
    });
    let _stops = watch_stops(stops, &shell.inbox.outside())?;
    let mut turns = LiveTurns::of_thread(verbatim_live::System, before)
        .map_err(|_before| std::io::Error::other("this thread's turns are open already"))?;
    let Ok((reducing, mut turn)) = Turn::start(&mut turns, reducing);
    let Ok(reducer) = reducing.reducer(&mut turn, shell.launcher.generation());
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
            // Refused only as the process ends.
            let _ = inbox.send(Item::Stop(stop));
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
    /// The shell, with its I/O thread started, the control plane serving
    /// the pipe `control`'s name, setting its event at readiness, told
    /// whether `attach` installs the keyboard hook, and its
    /// devices made by `attach` on its port, its inbox and the plane's:
    /// the plane first, so that speech's first frame is in its history.
    /// Its lines are written through `recorder`.
    ///
    /// # Errors
    ///
    /// The error of a control pipe another process holds, of a port or a
    /// thread that could not be made, or of devices that could not start.
    pub fn start(
        launcher: Launcher,
        (ignored, renderer): (IgnoredProcesses, Renderer),
        windows: W,
        (pipe, ready, keyboard): (&str, ReadyEvent, Keyboard),
        (mut watched, fault, dumps): (Watched, Fault, Dumps),
        recorder: &'static Recorder,
        attach: impl FnOnce(&mut RootPort<ToCore>, (&CoreInbox, &PlaneInbox)) -> std::io::Result<D>,
    ) -> Result<Self, Unstarted> {
        let mut port = RootPort::<ToCore>::new()?;
        let inbox = CoreInbox::new(port.inbox(), recorder);
        let io = start_io(inbox.outside())?;
        let plane = ControlPlane::start_on(pipe, keyboard, forward_to(inbox.outside()))
            .map_err(Unstarted::ControlPipe)?;
        let frames = plane.inbox();
        let guardian = recording::Guardian::on(watched.requests.take(), &mut port)?;
        let devices = attach(&mut port, (&inbox, &frames))?;
        let Dumps { to, recording } = dumps;
        Ok(Self {
            port: Waiting::new(port)?,
            inbox,
            io,
            table: Table::default(),
            programs: std::collections::BTreeMap::new(),
            stepped_exits: Vec::new(),
            launcher,
            ignored,
            windows,
            devices,
            renderer,
            plane,
            frames,
            ready,
            watched,
            fault,
            acts: Acts::new(verbatim_live::core_shell::Shell, recorder),
            recorder,
            dumps: dumping::Dumping::new(to).holding(fault),
            recording,
            guardian,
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
            // Of what one wake brought, the stamp stays busy throughout.
            if let Some(next) = self.port.next_waiting() {
                match self.given(next)? {
                    Some(item) => return Ok(Untaken::items([item])),
                    None => continue,
                }
            }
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
                Came::Io(completion) => match self.devices.keys(&completion) {
                    // A wake whose posts an earlier drain took, or the hook's
                    // empty wake of its half-full key records, which the
                    // drain has written: no turn.
                    Some(told) if told.is_empty() => {}
                    Some(told) => {
                        let told = told.into_iter().map(|told| told.map(Woken::Hooked));
                        return Ok(Untaken::items(told));
                    }
                    None => self.complete(&completion),
                },
            }
        }
    }
}

impl<W: Windows<Miss = Infallible>, D: Devices> CoreShell<W, D> {
    /// The turn's item of what the inbox gave: none for what is asked of a
    /// synthesizer host's process, which is done here, as a write's completion
    /// is, since the reducer never sees it.
    ///
    /// # Errors
    ///
    /// The failed wait another thread of Core's posted.
    fn given(&mut self, next: ToCore) -> std::io::Result<Option<Stamped<Woken>>> {
        Ok(Some(match next {
            ToCore::Item(item) | ToCore::Arrived(Arrived::Ended(item)) => item.map(Woken::Item),
            ToCore::Arrived(Arrived::Message(generation, message)) => {
                message.map(|message| Woken::Message(generation, message))
            }
            ToCore::Arrived(Arrived::Undecoded(frame)) => frame.map(Woken::Undecoded),
            ToCore::Host(item) => {
                self.devices.host(item);
                return Ok(None);
            }
            ToCore::IoFailed(error) | ToCore::PlaneFailed(error) => return Err(error),
        }))
    }
}

/// The plane's sink: each request it forwards posted to Core's inbox, and
/// its failure as the end of Core's wait. A request Core's inbox refuses,
/// as the process ends, is dropped, and its token's drop answers it.
fn forward_to(core: OutsideInbox) -> CoreSink {
    Box::new(move |forwarded| {
        let _ = match crate::control::control_of(forwarded) {
            Ok(control) => core.send(Item::Control(control)),
            Err(error) => core.inbox().send(ToCore::PlaneFailed(error)),
        };
    })
}

/// Starts the shell I/O thread, which reads every child's message pipe and
/// hands what it reads to `core`, and returns its inbox.
fn start_io(core: OutsideInbox) -> std::io::Result<Inbox<ReadControl<FromChild>>> {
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
                // Core gone too means the process is already ending.
                let _ = core.inbox().send(ToCore::IoFailed(error));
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
mod crash_tests;
#[cfg(test)]
mod frames_tests;
#[cfg(test)]
mod passes_tests;
#[cfg(test)]
mod tests;
