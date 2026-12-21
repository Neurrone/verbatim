//! Replays a recording of Verbatim's own run: Core's reducer, the listener's and each outpost's roots,
//! their workers and their callbacks run again on one thread, each turn of
//! each thread at its recorded place, each call answered from the
//! recording, and every hand-off and message held against the recorded
//! one.
//!
//! Tier: tool. It replays a recording of Verbatim's own run on one thread with no desktop: Core's reducer, the listener's and each outpost's roots, their workers, registration threads and callbacks run again, each turn of each thread at its recorded place. Start reading at `turns` in `lib.rs` and `Recording::load`; `cargo xtask scenario replay` runs it.
//!
//! - Every call is answered from the recording: `World` answers a call by the first unused recorded call equal to it within the thread's turn, else a miss, since a call is never answered across a world input's arrival; a turn entered at a place its thread has no line at is a miss and ends the turn. A miss in a read of Core's shell stops the replayed Core there, so no step is taken on a read the recording lacks.
//! - Each recorded deed (`Call::deed`) that no replayed call took is a miss at the end.
//! - A panic a reader contained live is an input taken from the recording: the item its catch made, the event dropped, or the reader's end, never decided by whether the replay's own code panics (`reader`'s docs); what the replay's code reads that the recording lacks is listed until it has reached the live panic. Any other panic stops the replay there, one in a callback delivered inside a call listed first. Limit: a panic on a thread inside the recorder's locked section writes no `panic` line, so a callback's or a main thread's there is not replayed past.
//! - A callback delivered inside a call, its `delivered` line between the call's line and its answer on the call's thread, as UI Automation runs the focus handler inside `AddFocusChangedEventHandler`, is no turn of its own: it is delivered inside that call's turn as the call returns, after a registration's sink is kept, its lines its own (`Process::delivered_inside`, `Turns`'s `called_back`), and what it heard is handed over at the turn's end.
//! - A hand-off is compared with its objects named by the reference each was first received as, as a call is (`World::by_origin`): a live thread hands on a cloned reference's own id, which the replay's ids, cloning as themselves, never mint. Limit: a text equal to a cloned reference's id is read as that id.
//! - A departure, such as another order of hand-offs, is listed and fails nothing; `--exact` fails on one.
//! - Each recording is replayed twice, and the two must say and depart alike.
//! - Hand-offs and messages are compared whole, trace ids among them: each callback's event takes the number its `delivered` line holds, the one the live sink took before writing it (`World::number_of`); a number given twice is a departure, and a recorded callback never delivered a miss (`World::undelivered`).
//! - A scenario with no recording is listed in `awaiting-recording.txt`; one with no recording off it, one on it with a recording, and a name on it that is no scenario each fail.
//! - Core may start at a root part (`Options::core_from`, `docs/design/trace.md`, "Start points and the one rule"): restored from it with its shell's facts (`core/restored.rs`), its thread's turns before it not run, each key taken from its `take` (`keys::Hook`), a reader's message Core took before it never delivered, and Core's message written before it delivered to a reader from the reader's recorded `receive`; a message Core takes from a reader the replay does not run, as one whose ring a dump lost, is delivered from its recorded content with no departure. From Core's start, the hook's stand-in must give Core the `HookedKey` its `take` recorded, whole. A reader whose log wrapped starts at its newest usable root part, or where `Options::readers_from` says (`starts.rs`): its root, its shell's pipe places, each worker with its call caches and its registrations restored from their parts before any turn (`reader/restored.rs`), each saved registration's handler and the listener's desktop hooks given their sinks through `Source::handled` and `Source::hooked`; each thread's turns before its start point, its part's line or the process's, are not run (`restoring.rs`). A reader's message sent before its root part is delivered to Core from its recorded content with no departure. The replay names every object by its recorded id, so a thread with no part mints none and needs no next id. `checks` holds the checkpoint check and the start-at-each-checkpoint check, over Core and the readers.
//! - Not replayed: an input method's composition, the Alt keys down at a desktop switch, remote programs, and the speech side, whose progress comes from the recorded `Spoke` items.

// Unit tests may panic, index, cast and compute freely.
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used
    )
)]

pub mod alone;
mod caught;
pub mod checks;
pub mod core;
pub mod judge;
mod keys;
pub mod reader;
pub mod recording;
pub mod report;
mod restoring;
mod starts;
pub mod world;

pub use starts::{ReadersFrom, ThreadStart};

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::num::{NonZeroU32, NonZeroU64};
use std::rc::Rc;

use verbatim_core_rewrite::{Input, ToChild};
use verbatim_model::{Origin, ReaderGeneration};
use verbatim_protocol::peer::{PeerGeneration, RequestNumber};
use verbatim_recording::finalize::exit_codes;
use verbatim_recording::ids::{Dir, LogId, PipeId, PipePlace, ReaderRole, ThreadNo};
use verbatim_recording::line::{Kind, Sent, StopWhy, Take};
use verbatim_recording::load::{Folder, start_points};

use crate::core::{Core, Spoken};
use crate::judge::Judge;
use crate::reader::{Reader, RecordedEnd, Written};
use crate::recording::{Process, Recording, Role, Unloaded};
use crate::starts::{ReaderFrom, reader_from};
use crate::world::World;

/// A turn of a thread the replay runs, at its first line's recorded time:
/// its process, its first line's place and its thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Turn {
    pub(crate) time: u64,
    pub(crate) process: usize,
    pub(crate) place: usize,
    pub(crate) thread: ThreadNo,
}

/// What a replay did, and what of it differs from its recording.
#[derive(Debug)]
pub struct Replayed {
    /// What Core said, stopped and dropped, in order.
    pub spoken: Vec<Spoken>,
    /// The number of the line of Core's turn each of `spoken` was made
    /// in, one for each.
    pub spoken_at: Vec<u64>,
    /// What the recording's Core said, as its `Speak` hand-offs wrote it.
    pub recorded: Vec<Spoken>,
    /// Each utterance's words, by its id, as the recording's speech side
    /// queued them.
    pub words: BTreeMap<u64, String>,
    /// The misses and departures.
    pub judge: Judge,
    /// The answers Core gave the control plane, each with the number of
    /// the line its turn began at.
    pub answered: Vec<(u64, String)>,
    /// How many times the checkpoint check restored Core
    /// ([`Options::restore_at_quiet`]); 0 where it does not run.
    pub restored: usize,
    /// How many times the checkpoint check restored a reader's root; 0
    /// where it does not run.
    pub readers_restored: usize,
    /// How many items the readers' roots took from their recorded content,
    /// their sending turns begun before their threads' start points.
    pub readers_from_recorded: usize,
}

/// Replays the sealed recording's logs, `folder`, as
/// `verbatim_recording_db::load` reads them.
///
/// # Errors
///
/// When it holds no Core.
///
/// # Panics
///
/// When the code under test panics where the recording holds no contained
/// panic, which stops the replay there.
pub fn replay(folder: Folder) -> Result<Replayed, Unloaded> {
    replay_with(folder, Options::default())
}

/// How a replay runs: where Core starts, and the checks it adds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// The number of Core's root part it starts at; none for its start.
    pub core_from: Option<NonZeroU64>,
    /// Where the readers start.
    pub readers_from: ReadersFrom,
    /// Whether the checkpoint check runs: at each quiet turn, Core and each
    /// reader's root are restored from their own saved forms.
    pub restore_at_quiet: bool,
    /// Breaks the one rule on purpose, to show the start-at-each-checkpoint
    /// check failing: with a reader started at [`ReadersFrom::At`], the
    /// last message of Core's that the reader read before its start point
    /// is delivered again to the restored reader; else the last hand-off of
    /// Core's own process that Core took before its start point is
    /// delivered again to the restored Core. Either is a take delivered
    /// twice.
    pub deliver_before_start: bool,
}

/// [`replay`], run as `options` say.
///
/// # Errors
///
/// When it holds no Core, or `options` start Core at a line that is not
/// its root part.
///
/// # Panics
///
/// As [`replay`].
pub fn replay_with(folder: Folder, options: Options) -> Result<Replayed, Unloaded> {
    Ok(Replay::new(folder, options)?.run())
}

/// A replay under way.
struct Replay {
    processes: Vec<Rc<Process>>,
    judge: Rc<RefCell<Judge>>,
    worlds: Vec<Rc<RefCell<World>>>,
    core: Core,
    readers: BTreeMap<usize, Reader>,
    /// Core's messages to its children, by their place, until read.
    to_children: BTreeMap<PipePlace, ToChild>,
    /// The readers' messages to Core, by the place of Core's `receive` of
    /// each, until taken.
    to_core: BTreeMap<usize, Input>,
    /// The readers' messages Core never read, judged at the replay's end.
    unread: Vec<Unread>,
    /// Each process's exit code the recording holds, by its id and
    /// creation time ([`exit_codes`]).
    ends: BTreeMap<(NonZeroU32, u64), u32>,
    /// Core's process, and its start point's place: its root part's, or
    /// none from its start.
    core_at: (usize, Option<usize>),
    /// Each reader that does not start at its start, by its process.
    readers_at: BTreeMap<usize, ReaderFrom>,
    /// Whether the checkpoint check runs.
    restores: bool,
    /// The answers Core gave the control plane so far, each with the
    /// number of the line of the turn it gave it in.
    answered: Vec<(u64, String)>,
}

/// A reader's message to Core that Core never read: its reader's process
/// and its place on the reader's pipe to Core.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Unread {
    process: usize,
    at: PipePlace,
}

/// The messages of `unread` that Core should have read: those on a pipe
/// Core never closed, as `closed` says of each reader's log. Core reads a
/// pipe until it closes it, and its close drops what it had not read, so a
/// message written just before Core closed the pipe is not read, and is no
/// departure. So are the frames a write that failed as it completed lost:
/// the replay made their sends, as the live reader did. A write that failed
/// as it was made is none of these: its `unwritten` line failed the
/// replayed reader's same write, which wrote nothing.
fn never_read(unread: Vec<Unread>, closed: impl Fn(LogId) -> bool) -> Vec<Unread> {
    unread
        .into_iter()
        .filter(|each| !closed(each.at.pipe.child))
        .collect()
}

/// Whether Core's log `core` ends before Core read the reader's message at
/// `at`: the log holds no `end` line, so its process still ran when it was
/// copied, as a dump's Core does, and no `receive` of a later message on
/// the same pipe, which Core reads in order. A dump copies Core's section
/// before each reader's, so a reader's section can hold a message sent
/// as Core's was copied, or after: a spare outpost's answer to Core's
/// silence `Ping` was one.
fn in_flight_at_end(core: &Process, at: PipePlace) -> bool {
    let finalized = matches!(core.lines.last().map(|line| &line.kind), Some(Kind::End(_)));
    !finalized
        && !core.lines.iter().any(|line| {
            matches!(&line.kind, Kind::Receive(receive)
                if receive.at.pipe == at.pipe && receive.at.place > at.place)
        })
}

impl Replay {
    fn new(folder: Folder, options: Options) -> Result<Self, Unloaded> {
        let ends = exit_codes(folder.logs.iter());
        let points: BTreeMap<LogId, Vec<NonZeroU64>> = folder
            .logs
            .iter()
            .filter(|log| matches!(log.id, LogId::Reader { .. }))
            .map(|log| (log.id, start_points(log)))
            .collect();
        let recording = Recording::of(folder)?;
        let judge = Rc::new(RefCell::new(Judge::default()));
        let processes: Vec<Rc<Process>> = recording.processes.into_iter().map(Rc::new).collect();
        let worlds: Vec<Rc<RefCell<World>>> = processes
            .iter()
            .map(|process| {
                Rc::new(RefCell::new(World::new(
                    Rc::clone(process),
                    Rc::clone(&judge),
                )))
            })
            .collect();
        let found = processes.iter().enumerate().find_map(|(at, process)| {
            let LogId::Core { .. } = process.id else {
                return None;
            };
            let thread = process
                .threads
                .iter()
                .find(|(_, thread)| thread.role == Role::Core)
                .map(|(number, _)| *number)?;
            Some((at, process.id, thread))
        });
        let (at, log, thread) = found.ok_or(Unloaded::NoCore)?;
        lost(&processes, &mut judge.borrow_mut());
        let world = worlds.get(at).map(Rc::clone).ok_or(Unloaded::NoCore)?;
        let started = processes
            .get(at)
            .ok_or(Unloaded::NoCore)
            .and_then(|process| crate::core::started(process).map_err(Unloaded::Settings))?;
        let start = match options.core_from {
            None => None,
            Some(n) => {
                let place = processes.get(at).and_then(|process| process.place(n.get()));
                Some(place.ok_or(Unloaded::NoStart(n))?)
            }
        };
        let from = start.map_or(crate::core::From::Start, crate::core::From::Checkpoint);
        let readers_at: BTreeMap<usize, ReaderFrom> = processes
            .iter()
            .enumerate()
            .filter_map(|(at, process)| {
                let points = points.get(&process.id)?;
                Some((at, reader_from(process, points, options.readers_from)?))
            })
            .collect();
        // Each reader the replay runs, with the place of its first message
        // to Core it writes again: those before were written before its
        // root part.
        let senders = processes
            .iter()
            .enumerate()
            .filter(|(_, process)| matches!(process.id, LogId::Reader { .. }))
            .filter_map(|(at, process)| match readers_at.get(&at) {
                None => Some((process.id, NonZeroU32::MIN)),
                Some(ReaderFrom::Checkpoint(start)) => Some((process.id, start.shell.sent)),
                Some(ReaderFrom::Unrun(_)) => None,
            })
            .collect();
        let mut core = Core::new(
            (log, thread),
            world,
            started,
            (from, options.restore_at_quiet, senders),
        )
        .map_err(Unloaded::Gestures)?;
        let reader_broken = matches!(options.readers_from, ReadersFrom::At(..));
        if let Some(place) = start
            .filter(|_| options.deliver_before_start && !reader_broken)
            .and_then(|start| taken_before(processes.get(at)?, thread, start))
        {
            core.take_again(place);
        }
        let mut replay = Self {
            processes,
            judge,
            worlds,
            core,
            readers: BTreeMap::new(),
            to_children: BTreeMap::new(),
            to_core: BTreeMap::new(),
            unread: Vec::new(),
            ends,
            core_at: (at, start),
            readers_at,
            restores: options.restore_at_quiet,
            answered: Vec::new(),
        };
        replay.restore_readers();
        if options.deliver_before_start
            && let ReadersFrom::At(log, _) = options.readers_from
        {
            replay.read_again(log);
        }
        Ok(replay)
    }

    fn run(mut self) -> Replayed {
        for turn in turns(&self.processes) {
            if self.before_core_start(turn) || self.before_reader_start(turn) {
                continue;
            }
            self.turn(turn);
            let number = self
                .processes
                .get(turn.process)
                .and_then(|process| process.numbers.get(turn.place).copied());
            let answers: Vec<String> = self.core.answered.try_iter().collect();
            for answer in answers {
                match number {
                    Some(number) => self.answered.push((number, answer)),
                    None => self.world(turn.process).miss(format_args!(
                        "an answer in the turn at place {}, which its log does not number",
                        turn.place
                    )),
                }
            }
            self.deliver_core();
        }
        for (at, world) in self.worlds.iter().enumerate() {
            if self.unrun(at) {
                continue;
            }
            let world = world.borrow();
            world.unmade_deeds();
            world.undelivered();
            world.unreached_failures();
        }
        let mut unread = std::mem::take(&mut self.unread);
        unread.retain(|each| !self.read_before_window(*each) && !self.in_flight_at_end(*each));
        for each in never_read(unread, |child| self.core.closed(child)) {
            self.world(each.process).departure(format_args!(
                "a message at place {} that Core never read",
                each.at.place
            ));
        }
        let recorded = recorded_speech(&self.processes);
        let words = words(&self.processes);
        let answered = std::mem::take(&mut self.answered);
        let (spoken_at, spoken) = self.core.spoken().into_iter().unzip();
        let judge = std::mem::take(&mut *self.judge.borrow_mut());
        Replayed {
            restored: self.core.restored(),
            readers_restored: self.readers.values().map(Reader::restored).sum(),
            readers_from_recorded: self.readers.values().map(Reader::from_recorded).sum(),
            spoken,
            spoken_at,
            recorded,
            words,
            judge,
            answered,
        }
    }

    /// Whether `turn` is one of Core's thread's that begins before its
    /// start point, which the replay does not run: its hand-offs are in the
    /// restored Core's state. Core's other threads have no turns the
    /// replay runs.
    fn before_core_start(&self, turn: Turn) -> bool {
        let (core, start) = self.core_at;
        turn.process == core && start.is_some_and(|start| turn.place < start)
    }

    /// Whether the reader's message `each`, which Core's log holds no
    /// `receive` of, was sent before the first line of Core's dump window
    /// ([`Process::window_start`]): only then can the ring have overwritten
    /// Core's `receive` of it, so whether Core read it is not known, and it
    /// is not listed.
    fn read_before_window(&self, each: Unread) -> bool {
        let Some(core) = self.processes.get(self.core_at.0) else {
            return false;
        };
        let Some(first) = core.window_start().and_then(|place| core.lines.get(place)) else {
            return false;
        };
        let Some(reader) = self.processes.get(each.process) else {
            return false;
        };
        reader.lines.iter().any(|line| {
            line.t < first.t
                && matches!(&line.kind, Kind::Send(Sent::Pipe(place)) if *place == each.at)
        })
    }

    /// Whether the reader's message `each` was in flight at the end of
    /// Core's log ([`in_flight_at_end`]).
    fn in_flight_at_end(&self, each: Unread) -> bool {
        self.processes
            .get(self.core_at.0)
            .is_some_and(|core| in_flight_at_end(core, each.at))
    }

    /// Whether Core's message at `at` was written before Core's start
    /// point, so that the replayed Core never writes it: its `send` line
    /// comes before its root part, or a dump's window lost it.
    ///
    /// # Errors
    ///
    /// Core starts at a root part and its whole log holds no `send` of it.
    fn sent_before_core_start(&self, at: PipePlace) -> Result<bool, String> {
        let (core, Some(start)) = self.core_at else {
            return Ok(false);
        };
        let Some(process) = self.processes.get(core) else {
            return Ok(false);
        };
        let sent = process
            .lines
            .iter()
            .position(|line| matches!(&line.kind, Kind::Send(Sent::Pipe(place)) if *place == at));
        match sent {
            Some(sent) => Ok(sent < start),
            None if process.window_start().is_some() => Ok(true),
            None => Err(format!(
                "a message at place {} that Core's whole log holds no send of",
                at.place
            )),
        }
    }

    /// Runs one turn.
    fn turn(&mut self, turn: Turn) {
        let Some(process) = self.processes.get(turn.process).map(Rc::clone) else {
            return;
        };
        let Some(thread) = process.threads.get(&turn.thread) else {
            return;
        };
        let Some(line) = process.lines.get(turn.place) else {
            return;
        };
        match thread.role {
            Role::Core if matches!(line.kind, Kind::Due(_)) => self.core.due_line(turn.place),
            Role::Core => {
                let batch = batch(&process, &thread.lines, turn.place);
                if !batch.is_empty() {
                    self.core.woken(&batch, &mut self.to_core);
                }
            }
            Role::Root if matches!(line.kind, Kind::Thread(_)) => self.start(turn),
            Role::Root | Role::Worker(_) | Role::Registration | Role::Callbacks => {
                if let Kind::Receive(receive) = &line.kind {
                    self.receive(turn, receive);
                    return;
                }
                let Some(reader) = self.readers.get_mut(&turn.process) else {
                    self.world(turn.process)
                        .miss("a turn of a reader the replay never started");
                    return;
                };
                match thread.role {
                    Role::Root => {
                        let written = reader.main((turn.thread, turn.place), &line.kind);
                        self.written(turn.process, written);
                    }
                    Role::Worker(worker) => reader.work((turn.thread, turn.place), worker),
                    Role::Registration => reader.register((turn.thread, turn.place)),
                    Role::Callbacks => reader.callback((turn.thread, turn.place)),
                    Role::Core | Role::World => {}
                }
            }
            Role::World => {}
        }
    }

    /// A reader's root reads Core's message, the one replayed Core wrote
    /// at the recorded place.
    fn receive(&mut self, turn: Turn, receive: &verbatim_recording::line::Receive) {
        let at = receive.at;
        let before = if self.to_children.contains_key(&at) {
            Ok(false)
        } else {
            self.sent_before_core_start(at)
        };
        match before {
            Ok(false) => {}
            // Delivered from its recorded content: the replayed Core,
            // restored after it wrote it, does not write it again.
            Ok(true) => {
                let Some(reader) = self.readers.get_mut(&turn.process) else {
                    self.world(turn.process)
                        .miss("a message to a reader the replay never started");
                    return;
                };
                let text = receive.item.text().as_bytes();
                let written = reader.read((turn.thread, turn.place), text);
                self.written(turn.process, written);
                return;
            }
            Err(miss) => {
                self.world(turn.process).miss(miss);
                return;
            }
        }
        let Some(message) = self.to_children.remove(&at) else {
            self.world(turn.process).departure(format_args!(
                "a message at place {} that replayed Core never wrote",
                at.place
            ));
            return;
        };
        let recorded = serde_json::from_str::<serde_json::Value>(receive.item.text());
        let replayed = content_of(&message);
        if recorded.as_ref().ok() != replayed.as_ref().ok() {
            self.world(turn.process).departure(format_args!(
                "Core's message at place {} differs: replayed {replayed:?}, recorded {recorded:?}",
                at.place
            ));
        }
        let Some(reader) = self.readers.get_mut(&turn.process) else {
            self.world(turn.process)
                .miss("a message to a reader the replay never started");
            return;
        };
        let written = reader.message((turn.thread, turn.place), &message);
        self.written(turn.process, written);
    }

    /// Starts the reader whose main thread's first line the turn is.
    fn start(&mut self, turn: Turn) {
        let Some(process) = self.processes.get(turn.process) else {
            return;
        };
        let Some((generation, origin)) = reader_ids(process.id) else {
            return;
        };
        let Some(world) = self.worlds.get(turn.process).map(Rc::clone) else {
            return;
        };
        let Some(start) = process.start() else {
            self.judge
                .borrow_mut()
                .miss(&process.id, format_args!("its log holds no process line"));
            return;
        };
        let end = self.recorded_end(process);
        let Some((reader, written)) = Reader::start(
            start,
            (generation, origin),
            (&world, end, self.restores),
            (turn.thread, turn.place),
        ) else {
            self.judge.borrow_mut().miss(
                &process.id,
                format_args!("its log starts as no reader's: {start:?}"),
            );
            return;
        };
        self.readers.insert(turn.process, reader);
        self.written(turn.process, written);
    }

    /// How Core read the process ending: by the exit code the recording
    /// holds for its `process` line's id and creation time.
    fn recorded_end(&self, process: &Process) -> RecordedEnd {
        let end = process.lines.iter().find_map(|line| {
            if let Kind::Process(started) = &line.kind {
                self.ends.get(&(started.pid, started.created)).copied()
            } else {
                None
            }
        });
        RecordedEnd::of(end)
    }

    /// Holds what a reader wrote to Core against Core's recorded
    /// `receive` of it, for Core's `take`; what Core never read waits for
    /// the replay's end, by when Core may have closed its pipe.
    fn written(&mut self, process: usize, written: Written) {
        let Some(child) = self.processes.get(process).map(|process| process.id) else {
            return;
        };
        for (place, replayed, input) in written {
            let Some(place) = NonZeroU32::new(place) else {
                continue;
            };
            let at = PipePlace {
                pipe: PipeId {
                    child,
                    dir: Dir::ToCore,
                },
                place,
            };
            let Some((core, line, recorded)) = receive_of(&self.processes, at) else {
                self.unread.push(Unread { process, at });
                continue;
            };
            if Some(&replayed) != recorded.as_ref() {
                self.world(process).departure(format_args!(
                    "a message to Core at place {place} differs: replayed {replayed}"
                ));
            }
            if self.processes.get(core).map(|core| core.id) == Some(self.core.log()) {
                self.to_core.insert(line, input);
            }
        }
    }

    /// Moves Core's messages to its children onto their pipes.
    fn deliver_core(&mut self) {
        for (place, message) in self.core.written() {
            self.to_children.insert(place, message);
        }
    }

    fn world(&self, process: usize) -> std::cell::Ref<'_, World> {
        self.worlds
            .get(process)
            .unwrap_or_else(|| self.core.world())
            .borrow()
    }
}

/// The place of the last `take` on Core's `thread` before its start
/// point, at place `start`, of a hand-off of Core's own process, the one
/// the broken rule delivers again ([`Options::deliver_before_start`]).
fn taken_before(core: &Process, thread: ThreadNo, start: usize) -> Option<usize> {
    let lines = &core.threads.get(&thread)?.lines;
    lines
        .iter()
        .copied()
        .filter(|place| *place < start)
        .rfind(|place| {
            let Some(Kind::Take(Take::Line(sent))) = core.lines.get(*place).map(|line| &line.kind)
            else {
                return false;
            };
            let sent = core.place(sent.get()).and_then(|sent| core.lines.get(sent));
            sent.is_some_and(|sent| matches!(sent.kind, Kind::Send(Sent::Hand(_))))
        })
}

/// The generation and the events' origin of the reader whose log is `id`;
/// none for another log.
const fn reader_ids(id: LogId) -> Option<(PeerGeneration, Origin)> {
    let LogId::Reader {
        role,
        generation: core,
        peer,
        ..
    } = id
    else {
        return None;
    };
    let ids = ReaderGeneration { core, peer };
    let origin = match role {
        ReaderRole::Listener => Origin::Listener(ids),
        ReaderRole::Outpost => Origin::Outpost(ids),
    };
    Some((PeerGeneration(RequestNumber(peer)), origin))
}

/// Every turn of every thread the replay runs, in recorded order: a
/// reader's start at its main thread's `thread` line, then each line that
/// begins a turn.
pub(crate) fn turns(processes: &[Rc<Process>]) -> Vec<Turn> {
    let mut turns = Vec::new();
    for (at, process) in processes.iter().enumerate() {
        for (number, thread) in &process.threads {
            if thread.role == Role::World {
                continue;
            }
            for place in &thread.lines {
                let Some(line) = process.lines.get(*place) else {
                    continue;
                };
                let start = thread.role == Role::Root && matches!(line.kind, Kind::Thread(_));
                // A step of Core's own timer, which its loop took between or
                // before the inputs it was woken with.
                let due = thread.role == Role::Core && matches!(line.kind, Kind::Due(_));
                if start || due || process.begins_turn_at(*place) {
                    turns.push(Turn {
                        time: line.t,
                        process: at,
                        place: *place,
                        thread: *number,
                    });
                }
            }
        }
    }
    turns.sort_unstable();
    turns
}

/// The run of `take` and `key` lines of Core's thread from `place`, when
/// it begins one: what one wake brought.
fn batch(process: &Process, lines: &[usize], place: usize) -> Vec<usize> {
    let batched = |at: usize| {
        lines
            .get(at)
            .and_then(|place| process.lines.get(*place))
            .is_some_and(|line| matches!(line.kind, Kind::Take(_) | Kind::Key(_)))
    };
    let Some(at) = lines.iter().position(|each| *each == place) else {
        return Vec::new();
    };
    if at > 0 && batched(at.saturating_sub(1)) {
        return Vec::new();
    }
    let mut run = Vec::new();
    let mut each = at;
    while batched(each) {
        if let Some(place) = lines.get(each) {
            run.push(*place);
        }
        each = each.saturating_add(1);
    }
    run
}

/// Core's `receive` of the message at `at`: Core's process, the line's
/// place, and the message as it was read.
fn receive_of(
    processes: &[Rc<Process>],
    at: PipePlace,
) -> Option<(usize, usize, Option<serde_json::Value>)> {
    let generation = at.pipe.child.generation()?;
    let core = processes.iter().position(|process| {
        matches!(process.id, LogId::Core { .. }) && process.id.generation() == Some(generation)
    })?;
    let lines = &processes.get(core)?.lines;
    lines.iter().enumerate().find_map(|(place, line)| {
        let Kind::Receive(receive) = &line.kind else {
            return None;
        };
        (receive.at == at).then(|| (core, place, serde_json::from_str(receive.item.text()).ok()))
    })
}

/// A message of Core's as its pipe carries it.
fn content_of(message: &ToChild) -> Result<serde_json::Value, serde_json::Error> {
    match message {
        ToChild::Listener(message) => serde_json::to_value(message),
        ToChild::Unassigned(message) => serde_json::to_value(message),
        ToChild::Assigned(message) => serde_json::to_value(message),
    }
}

/// What the recording's Core said, as its thread's `Speak` hand-offs wrote
/// it.
fn recorded_speech(processes: &[Rc<Process>]) -> Vec<Spoken> {
    let mut spoken = Vec::new();
    for process in processes {
        let LogId::Core { .. } = process.id else {
            continue;
        };
        let Some(thread) = process
            .threads
            .values()
            .find(|thread| thread.role == Role::Core)
        else {
            continue;
        };
        for place in &thread.lines {
            let Some(text) = process
                .lines
                .get(*place)
                .and_then(|line| recording::hand_of(&line.kind))
            else {
                continue;
            };
            let Ok(sent) = serde_json::from_str::<serde_json::Value>(text) else {
                continue;
            };
            if let Some(speak) = sent.get("Speak")
                && let Some(id) = speak.get(0).and_then(serde_json::Value::as_u64)
            {
                let said = serde_json::json!([
                    id,
                    speak.get(1).and_then(|utterance| utterance.get("segments")),
                    speak.get(2)
                ]);
                spoken.push(Spoken::Say(id, said));
            }
        }
    }
    spoken
}

/// Each utterance's words, as the recording's speech side queued them.
fn words(processes: &[Rc<Process>]) -> BTreeMap<u64, String> {
    let mut words = BTreeMap::new();
    for process in processes {
        for line in &process.lines {
            let Kind::Speech(speech) = &line.kind else {
                continue;
            };
            if speech.what != "queued" {
                continue;
            }
            let Ok(item) = serde_json::from_str::<serde_json::Value>(speech.item.text()) else {
                continue;
            };
            if let (Some(id), Some(text)) = (
                item.get("utterance").and_then(serde_json::Value::as_u64),
                item.get("text").and_then(serde_json::Value::as_str),
            ) {
                words.insert(id, text.to_owned());
            }
        }
    }
    words
}

/// Lists as a miss each place a log lost lines: a `gap`, and a log that
/// stopped short. The recording then lacks what the lost lines held, so the
/// scenario fails whatever the replay of the rest says, and the replay goes
/// on with what it holds.
fn lost(processes: &[Rc<Process>], judge: &mut Judge) {
    for process in processes {
        for line in &process.lines {
            if let Kind::Gap(gap) = &line.kind {
                judge.miss(
                    &process.id,
                    format_args!("its log lost {} lines at {}", gap.lost, line.t),
                );
            }
            if let Kind::Stopped(stopped) = &line.kind
                && let StopWhy::Failed(why) = &stopped.why
            {
                judge.miss(&process.id, format_args!("its log stopped short: {why}"));
            }
        }
    }
}

#[cfg(test)]
mod tests;
