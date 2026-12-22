//! Replays a recording of Verbatim's own run: Core's reducer, the listener's and each outpost's roots,
//! their workers and their callbacks run again on one thread, each turn of
//! each thread at its recorded place, each call answered from the
//! recording, and every hand-off and message held against the recorded
//! one.
//!
//! Tier: tool. It replays a recording of Verbatim's own run on one thread with no desktop: Core's reducer, the listener's and each outpost's roots, their workers, registration threads and callbacks run again, each turn of each thread at its recorded place. Start reading at `turns` in `lib.rs` and `Recording::load`; `cargo xtask scenario replay` runs it.
//!
//! - Every call is answered from the recording: `World` answers a call by the first unused recorded call equal to it within the thread's turn, else a miss, since a call is never answered across a world input's arrival; a turn entered at a place its thread has no line at is a miss and ends the turn. A miss in a read of Core's shell stops the replayed Core there, so no step is taken on a read the recording lacks; it is judged only on what the turn finished, never on what the stop drops (`core/finished.rs`).
//! - Each recorded line of a turn run again that the replay never used is listed at the end (`World::every_line_used`): a call that acts (`Call::acts`), a failed write, a take or a callback as a miss, a hand-off, a clock read or a call that only reads as a departure.
//! - A panic a reader contained live is an input taken from the recording: the item its catch made, the event dropped, or the reader's end, never decided by whether the replay's own code panics (`reader`'s docs); what the replay's code does past the live panic is excused once it has used every line before it, and what Core's end sends past Core's own panic is held against what the live one sent there. A panic in a thread's last turn, which may have stopped anywhere past its last line, is judged as any other lack is; any other stops the replay there, one in a callback delivered inside a call listed first. Limit: a panic on a thread inside the recorder's locked section writes no `panic` line, so a callback's or a main thread's there is not replayed past.
//! - A callback delivered inside a call, its `delivered` line between the call's line and its answer on the call's thread, as UI Automation runs the focus handler inside `AddFocusChangedEventHandler`, is no turn of its own: it is delivered inside that call's turn as the call returns, after a registration's sink is kept, its lines its own (`Process::delivered_inside`, `Turns`'s `called_back`), and what it heard is handed over at the turn's end.
//! - Every line and saved part names an object by its one id, whichever clone the live thread held, as the replay's own references do, so calls, hand-offs and parts are compared as they were written.
//! - Everything the replay makes that the recording lacks is judged by one function, `Judge::lacks`, by how the turn ended (`recording::TurnEnd`) and what its later lines prove (`proof`): a thread's last turn whose end the log does not prove may have stopped anywhere past its last line, so what comes past every line of it is excused, in a list of its own; with a recorded line still ahead, or in any other turn, it is a miss or a departure. Every hand-off a replayed turn makes is held against that turn's own `send` lines, in order. What becomes of every recorded hand-off, whether the replay makes it again, delivers it from its recorded content, or it was in flight, never taken or broken, is decided once as a part loads, by `delivery::deliver` over the table in `delivery/table.rs`, and every reader of a hand-off reads that table.
//! - A departure, such as another order of hand-offs, is listed and fails nothing; `--exact` fails on one.
//! - A recording is split by its Cores (`parts::split`), and each part, one Core's log with its readers' and the guardian's, is replayed and judged by itself (`whole::check`), since nothing carries over from one Core to the next. Readers with no Core's log are a miss that names their generation.
//! - What Core's thread takes is one type, live and replayed (`verbatim_core_shell_logic::inbox::Waking`), so that no kind of it is written that the replay does not read back.
//! - One body turns it into inputs, live and replayed (`verbatim_core_shell_logic::items`); `core/replaying.rs` is its outside over the recording. A read of Core's shell's the recording lacks, or a `take` that does not read back, is listed and stops Core there; a fault whose recorded call never returned ends it with nothing listed.
//! - Each part is replayed twice, and the two must say and depart alike.
//! - Hand-offs and messages are compared whole, trace ids among them: each callback's event takes the number its `delivered` line holds, the one the live sink took before writing it (`World::number_of`); a number given twice is a departure, and a recorded callback never delivered a miss (`World::every_line_used`).
//! - A scenario's recording must also say, step by step, what the scenario's snapshot holds, by the comparison the live run uses (`heard`), and a recorded run is kept as a scenario's only where nothing refuses it (`keep::refusals`), its build, its logs, its replay and its speech among them.
//! - A scenario with no recording is listed in `awaiting-recording.txt`; one with no recording off it, one on it with a recording, and a name on it that is no scenario each fail. One that ends `check dump` is never recorded, so none is asked for.
//! - Core may start at a root part (`Options::core_from`, `docs/design/trace.md`, "Start points and the one rule"): restored from it with its shell's facts (`core/restored.rs`), its thread's turns before it not run, each key taken from its `take` (`keys::Hook`), a reader's message Core took before it never delivered, and Core's message written before it delivered to a reader from the reader's recorded `receive`; a message Core takes from a reader the replay does not run, as one whose ring a dump lost, is delivered from its recorded content with no departure. From Core's start, the hook's stand-in must give Core the `HookedKey` its `take` recorded, whole. A reader whose log wrapped starts at its newest usable root part, or where `Options::readers_from` says (`starts.rs`): its root, its shell's pipe places, each worker with its call caches and its registrations restored from their parts before any turn (`reader/restored.rs`), each saved registration's handler and the listener's desktop hooks given their sinks through `Source::handled` and `Source::hooked`; each thread's turns before its start point, its part's line or the process's, are not run (`restoring.rs`). A reader's message sent before its root part is delivered to Core from its recorded content with no departure. The replay names every object by its recorded id, so a thread with no part mints none and needs no next id. `checks` holds the checkpoint check and the start-at-each-checkpoint check, over Core and the readers.
//! - A dump is loaded for the replay by one loader, `dump::load`, and checked as a recording's part is, from Core's oldest usable root part where its ring wrapped (`whole::check_dump`), which `cargo xtask scenario replay <dump folder>` runs, and the end-to-end suite's `check dump` by this crate's program (`--check-dump`), and the guardian's checkpoint tests load their dumps through it; a reader whose section was not copied, does not load, wrapped with no whole checkpoint, or holds no line though Core took a message from it is not run, named with its reason (`dump::NotRun`) and a miss, while the rest replays; one with no line that Core took nothing from, and one the dump does not list, are named and are no miss (`dump::PassedOver`); only Core's own section refuses the dump.
//! - Not replayed: remote programs, and the speech side, whose progress comes from the recorded `Spoke` items.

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

mod again;
pub mod alone;
mod caught;
pub mod checks;
pub mod core;
pub mod delivery;
pub mod dump;
pub mod heard;
pub mod judge;
pub mod keep;
pub mod keys;
pub mod parts;
pub mod proof;
pub mod reader;
pub mod recording;
pub mod report;
mod restoring;
mod starts;
pub mod whole;
pub mod world;

pub use again::Again;
pub use starts::{ReadersFrom, ThreadStart};

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::num::NonZeroU64;
use std::rc::Rc;

use verbatim_core_rewrite::ToChild;
use verbatim_core_shell_logic::child::{Carried, FromChild};
use verbatim_model::{Origin, ReaderGeneration};
use verbatim_recording::ids::{Dir, LogId, PipeId, PipePlace, ReaderRole, ThreadNo};
use verbatim_recording::line::{Kind, StopWhy};
use verbatim_recording::load::start_points;

use crate::core::{Core, Spoken};
use crate::delivery::Delivery;
use crate::delivery::table::{At, Deliveries};
use crate::judge::Judge;
use crate::parts::Part;
use crate::reader::{Reader, Written};
use crate::recording::{Process, ReaderThread, Recording, Role, Unloaded};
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

/// Replays `part`, one Core of a recording ([`parts::split`]).
///
/// # Errors
///
/// As [`Unloaded`] says.
///
/// # Panics
///
/// When the code under test panics where the recording holds no contained
/// panic, which stops the replay there.
pub fn replay(part: Part) -> Result<Replayed, Unloaded> {
    replay_with(part, Options::default())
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
    /// check failing: what Core or a reader took before the root part it
    /// starts at is delivered again to it, restored: a take delivered twice.
    pub deliver_again: Option<Again>,
    /// Breaks Core on purpose, to show a stray of a finished step listed: a
    /// copy of Core, saved and restored as its turn at the line of this
    /// number begins, is dropped with its children's open pipes in that
    /// turn's first step. A turn Core is not quiet before lists that it
    /// could not be broken, and one it never takes lists that too.
    pub drop_pipes_at: Option<NonZeroU64>,
}

/// [`replay`], run as `options` say.
///
/// # Errors
///
/// As [`Unloaded`] says, `options` starting Core at a line that is not its
/// root part among it.
///
/// # Panics
///
/// As [`replay`].
pub fn replay_with(part: Part, options: Options) -> Result<Replayed, Unloaded> {
    Ok(Replay::new(part, options)?.run())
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
    to_core: BTreeMap<usize, (PipePlace, FromChild)>,
    /// What becomes of every recorded hand-off.
    deliveries: Rc<Deliveries>,
    /// Each reader that does not start at its start, by its process.
    readers_at: BTreeMap<usize, ReaderFrom>,
    /// Whether the checkpoint check runs.
    restores: bool,
    /// The answers Core gave the control plane so far, each with the
    /// number of the line of the turn it gave it in.
    answered: Vec<(u64, String)>,
}

impl Replay {
    fn new(part: Part, options: Options) -> Result<Self, Unloaded> {
        let points: BTreeMap<LogId, Vec<NonZeroU64>> = part
            .logs()
            .filter(|log| is_reader(log.id))
            .map(|log| (log.id, start_points(log)))
            .collect();
        let recording = Recording::of(part);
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
        let mut core = Core::new(
            (log, thread),
            world,
            started,
            (from, options.restore_at_quiet),
        )
        .map_err(Unloaded::Gestures)?;
        core.break_in(options.drop_pipes_at);
        let (of_core, of_reader) = match options.deliver_again {
            Some(again) if again.log() == log => (Some(again), None),
            again => (None, again),
        };
        if let Some(again) = of_core {
            core.take_again(again.place());
        }
        let mut replay = Self {
            processes,
            judge,
            worlds,
            core,
            readers: BTreeMap::new(),
            to_children: BTreeMap::new(),
            to_core: BTreeMap::new(),
            deliveries: Rc::default(),
            readers_at,
            restores: options.restore_at_quiet,
            answered: Vec::new(),
        };
        replay.restore_readers();
        replay.deliveries();
        if let Some(again) = of_reader {
            replay.read_again(again);
        }
        Ok(replay)
    }

    fn run(mut self) -> Replayed {
        for turn in turns(&self.processes) {
            if !self.runs(turn.process, turn.place) {
                continue;
            }
            self.turn(turn);
            let number = self
                .processes
                .get(turn.process)
                .and_then(|process| process.numbers.get(turn.place).copied());
            let answers: Vec<String> = self.core.answered();
            for answer in answers {
                match number {
                    Some(number) => self.answered.push((number, answer)),
                    None => self.world(turn.process).wrong(format_args!(
                        "an answer in the turn at place {}, which its log does not number",
                        turn.place
                    )),
                }
            }
            self.deliver_core();
        }
        for reader in self.readers.values_mut() {
            reader.end_registrations();
        }
        for (at, world) in self.worlds.iter().enumerate() {
            if self.unrun(at) {
                continue;
            }
            world.borrow().every_line_used();
        }
        self.still_held();
        self.core.broken_nowhere();
        let recorded = recorded_speech(&self.processes, |process, place| {
            self.worlds
                .get(process)
                .is_some_and(|world| world.borrow().runs_line(place))
        });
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

    /// Whether the replay runs the turn of the process at `process` that its
    /// line at `place` begins, by the one start-point rule: not in a reader
    /// it does not run, and not before its thread's start point, Core's
    /// root part's or a reader's part's ([`World::turn_before_start`]).
    fn runs(&self, process: usize, place: usize) -> bool {
        !self.unrun(process) && !self.world(process).turn_before_start(place)
    }

    /// Makes the table of what becomes of every recorded hand-off, once
    /// every start point is known, gives it to each process's world, and
    /// lists each that no sound recording holds.
    fn deliveries(&mut self) {
        let runs = |process: usize, place: usize| {
            !self.unrun(process)
                && self
                    .worlds
                    .get(process)
                    .is_some_and(|world| world.borrow().runs_line(place))
        };
        let deliveries = Rc::new(Deliveries::of_part(&self.processes, runs));
        for world in &self.worlds {
            world.borrow_mut().deliver(Rc::clone(&deliveries));
        }
        for (at, delivery) in deliveries.each() {
            let Delivery::Broken(why) = delivery else {
                continue;
            };
            let log = match at {
                At::Pipe(place) => match place.pipe.dir {
                    Dir::ToChild => place.pipe.child,
                    Dir::ToCore => self.core.log(),
                },
                At::Line(log, _) => log,
            };
            self.judge.borrow_mut().wrong(
                &log,
                format_args!("the hand-off at {at:?} is broken: {why:?}"),
            );
        }
        self.deliveries = deliveries;
    }

    /// Judges every message the replay made that is still held, each way, at
    /// its end, by its delivery: one its receiver took live in a turn the
    /// replay runs and the replay never delivered is listed; one its receiver
    /// took before its start point, whose restored state holds it, one in
    /// flight, never taken, or whose taking a log lost, is not; a broken one
    /// was listed as the recording loaded.
    fn still_held(&mut self) {
        let to_core = std::mem::take(&mut self.to_core)
            .into_values()
            .map(|(at, _)| at);
        let held: Vec<PipePlace> = std::mem::take(&mut self.to_children)
            .into_keys()
            .chain(to_core)
            .collect();
        for at in held {
            let delivery = self.deliveries.of(At::Pipe(at));
            if let Some(delivery @ (Delivery::Remade | Delivery::Recorded)) = delivery {
                self.judge.borrow_mut().wrong(
                    &at.pipe.child,
                    format_args!(
                        "a message at {at:?}, {delivery:?}, that the replay never delivered"
                    ),
                );
            }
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
            Role::Core => self.core.woken(turn.place, &mut self.to_core),
            Role::Reader(ReaderThread::Root) if matches!(line.kind, Kind::Thread(_)) => {
                self.start(turn);
            }
            Role::Reader(ran) => {
                if let Kind::Receive(receive) = &line.kind {
                    self.receive(turn, receive);
                    return;
                }
                let Some(reader) = self.readers.get_mut(&turn.process) else {
                    self.world(turn.process)
                        .wrong("a turn of a reader the replay never started");
                    return;
                };
                let written = reader.turn((ran, &line.kind), (turn.thread, turn.place));
                self.written(turn.process, written);
            }
            Role::World => {}
        }
    }

    /// A reader's root reads Core's message, the one replayed Core wrote
    /// at the recorded place.
    fn receive(&mut self, turn: Turn, receive: &verbatim_recording::line::Receive) {
        let at = receive.at;
        match self.deliveries.of(At::Pipe(at)) {
            Some(Delivery::Remade) => {}
            // Delivered from its recorded content: the replayed Core,
            // restored after it wrote it, or a dump's copy of whose log lost
            // its `send`, does not write it again.
            Some(Delivery::Recorded) => {
                let Some(reader) = self.readers.get_mut(&turn.process) else {
                    self.world(turn.process)
                        .wrong("a message to a reader the replay never started");
                    return;
                };
                let text = receive.item.text().as_bytes();
                let written = reader.read((turn.thread, turn.place), text);
                self.written(turn.process, written);
                return;
            }
            // Listed as the recording loaded.
            Some(Delivery::Broken(_)) => return,
            other => {
                self.world(turn.process).wrong(format_args!(
                    "a message at place {} that a replayed turn took, delivered as {other:?}",
                    at.place
                ));
                return;
            }
        }
        let Some(message) = self.to_children.remove(&at) else {
            self.world(turn.process).differs(format_args!(
                "a message at place {} that replayed Core never wrote",
                at.place
            ));
            return;
        };
        let recorded = serde_json::from_str::<serde_json::Value>(receive.item.text());
        let replayed = serde_json::to_value(Carried(&message));
        if recorded.as_ref().ok() != replayed.as_ref().ok() {
            self.world(turn.process).differs(format_args!(
                "Core's message at place {} differs: replayed {replayed:?}, recorded {recorded:?}",
                at.place
            ));
        }
        let Some(reader) = self.readers.get_mut(&turn.process) else {
            self.world(turn.process)
                .wrong("a message to a reader the replay never started");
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
        let Some(origin) = origin_of(process.id) else {
            return;
        };
        let Some(world) = self.worlds.get(turn.process).map(Rc::clone) else {
            return;
        };
        let Some(start) = process.start() else {
            self.judge
                .borrow_mut()
                .wrong(&process.id, format_args!("its log holds no process line"));
            return;
        };
        let Some((reader, written)) = Reader::start(
            start,
            origin,
            (&world, self.restores),
            (turn.thread, turn.place),
        ) else {
            self.judge.borrow_mut().wrong(
                &process.id,
                format_args!("its log starts as no reader's: {start:?}"),
            );
            return;
        };
        self.readers.insert(turn.process, reader);
        self.written(turn.process, written);
    }

    /// Holds what a reader wrote to Core against Core's recorded
    /// `receive` of it, for Core's `take`; one Core never read is left as
    /// its delivery says ([`Deliveries`]).
    fn written(&mut self, process: usize, written: Written) {
        let Some(child) = self.processes.get(process).map(|process| process.id) else {
            return;
        };
        for (place, replayed, message) in written {
            let at = PipePlace {
                pipe: PipeId {
                    child,
                    dir: Dir::ToCore,
                },
                place,
            };
            let Some((line, recorded)) = receive_of(&self.processes, at) else {
                continue;
            };
            if Some(&replayed) != recorded.as_ref() {
                self.world(process).differs(format_args!(
                    "a message to Core at place {place} differs: replayed {replayed}"
                ));
            }
            self.to_core.insert(line, (at, message));
        }
    }

    /// Moves Core's messages to its children onto their pipes.
    fn deliver_core(&mut self) {
        for (place, message) in self.core.written() {
            self.to_children.insert(place, message);
        }
    }

    fn world(&self, process: usize) -> std::cell::Ref<'_, World> {
        self.shared(process).borrow()
    }

    fn shared(&self, process: usize) -> &std::cell::RefCell<World> {
        self.worlds
            .get(process)
            .unwrap_or_else(|| self.core.world())
    }
}

/// Whether `id` is a reader's log.
pub(crate) const fn is_reader(id: LogId) -> bool {
    matches!(id, LogId::Reader { .. })
}

/// The events' origin of the reader whose log is `id`;
/// none for another log.
const fn origin_of(id: LogId) -> Option<Origin> {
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
    Some(match role {
        ReaderRole::Listener => Origin::Listener(ids),
        ReaderRole::Outpost => Origin::Outpost(ids),
    })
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
                let start = thread.role == Role::Reader(ReaderThread::Root)
                    && matches!(line.kind, Kind::Thread(_));
                if start || process.begins_turn_at(*place) {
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

/// Core's `receive` of the message at `at`: the line's place, and the
/// message as it was read.
fn receive_of(
    processes: &[Rc<Process>],
    at: PipePlace,
) -> Option<(usize, Option<serde_json::Value>)> {
    let core = processes
        .iter()
        .find(|process| matches!(process.id, LogId::Core { .. }))?;
    core.lines.iter().enumerate().find_map(|(place, line)| {
        let Kind::Receive(receive) = &line.kind else {
            return None;
        };
        (receive.at == at).then(|| (place, serde_json::from_str(receive.item.text()).ok()))
    })
}

/// What the recording's Core said, as its thread's `Speak` hand-offs wrote
/// it, in the turns the replay runs, as `runs` says by a process's index and
/// a line's place: from a root part of Core's, what was said in the turns
/// before it is not the replay's to say again (a dump of a run that spoke,
/// replayed from its checkpoint, was once held to its whole window's speech).
fn recorded_speech(processes: &[Rc<Process>], runs: impl Fn(usize, usize) -> bool) -> Vec<Spoken> {
    let mut spoken = Vec::new();
    for (index, process) in processes.iter().enumerate() {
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
        for place in thread.lines.iter().filter(|place| runs(index, **place)) {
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
                judge.wrong(
                    &process.id,
                    format_args!("its log lost {} lines at {}", gap.lost, line.t),
                );
            }
            if let Kind::Stopped(stopped) = &line.kind
                && let StopWhy::Failed(why) = &stopped.why
            {
                judge.wrong(&process.id, format_args!("its log stopped short: {why}"));
            }
        }
    }
}

#[cfg(test)]
mod tests;
