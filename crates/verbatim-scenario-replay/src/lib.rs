//! Replays a recording of Verbatim's own run: Core's reducer, the speech reducer, the listener's and each outpost's roots,
//! their workers and their callbacks run again on one thread, each turn of
//! each thread at its recorded place, each call answered from the
//! recording, and every hand-off and message held against the recorded
//! one.
//!
//! Tier: tool. It replays a recording of Verbatim's own run on one thread with no desktop: Core's reducer, the speech reducer, the listener's and each outpost's roots, their workers, registration threads and callbacks run again, each turn of each thread at its recorded place. Start reading at `turns` in `lib.rs` and `Recording::load`; `cargo xtask scenario replay` runs it.
//!
//! - A thread's `Cursor` (`world/cursor.rs`, a private module) is the only way from replaying code to a recorded line. It stands at the thread's next line and gives it as the kind asked for. Another kind or other content is a miss, listed once, after which that thread's replay is over: its later turns are not run, and what it asks is quietly missed. At the log's end what is asked is a note that the recording ends there, and fails nothing. A line the replay never used is a miss wherever the thread next asks, at its next turn or at the end (`World::every_line_used`). What no replayed code makes is passed over by one `match`. A miss in a read of Core's shell stops the replayed Core there, so no step is taken on a read the recording lacks; it is judged only on what the turn finished, never on what the stop drops (`core/finished.rs`).
//! - A panic a reader contained live is an input taken from the recording: its `panic` line, or, for one inside the recorder's locked section, the line its catch wrote, which the replay names before the contained work (`World::contain`); never decided by whether the replay's own code panics. What the replay's code does past the live panic is a note, and a panic only the replay has is a miss (`World::unwound`). Limit: a callback's panic inside the recorder's locked section writes no line at all, and the loader refuses the log where a later one is heard on that thread.
//! - A callback delivered inside a call, whose `delivered` line names the call, as UI Automation runs the focus handler inside `AddFocusChangedEventHandler`, is no turn of its own: it is delivered inside that call's turn as the call returns, after a registration's sink is kept, and what it heard is handed on as it runs (`Turns`'s `called_back`).
//! - Every line and saved part names an object by its one id, whichever clone the live thread held, as the replay's own references do, so calls, hand-offs and parts are compared as they were written.
//! - Every hand-off a replayed turn makes is held against its thread's next line: other content on the same route is a departure, and another route a miss. What a receiver takes is what its own log says it took: the replayed sender's version where a replayed sender made one, else the recorded content, listed as a miss where the sender's turn is run, whether it made nothing or what it made never reached the receiver (`World::not_given`). What its log does not say it took is never asked for. As a part loads, each log is checked alone for a message its reader passed over on a pipe, which is a miss (`passed_over`).
//! - A key the replayed hook gave Core that Core never took is a miss where Core took an item posted after it, by the lines' times (`core/keys_left.rs`), and a note where it may have waited still as Core's log ended.
//! - A message that its receiver never took is a note with what this build wrote of it, since no replay runs what brings one (`untaken.rs`).
//! - A defect a replayed reader's root finds is a miss, as one of Core's shell's is, whether or not the recorded reader found it, which no line says.
//! - Told what Core holds, a replayed reader keeps those objects and no others, in its root's table and with its workers (`leaks`): each other one, and each it let go of too soon, is a miss that names it and the line.
//! - What Core does outside its thread, a launch, a close of a child's pipe, a view given to the keyboard hook and a save of the settings file among it, is held against its own `send` line (`verbatim_core_shell_logic::act`); that no thread takes one is not asked. A save's line holds the whole file and the number of the settings dialog's change it is for, where there is one, both compared, the file as settings: one the recording was made without counts as its default (`judge::same_settings`). What the settings dialog is told and speech is asked holds every setting recorded with its value, and one the recording was made without as today's code has it of the recording's own settings file (`judge::same_but_for_added`).
//! - A reader's abandonment of a worker is held against its own `send` line too, which names the worker (`verbatim_reader_process::shell::workers`).
//! - A departure fails a scenario's recording and whatever this build made itself, and is listed for what another build made (`whole::Of`).
//! - A recording is split by its Cores (`parts::split`), and each part, one Core's log with its readers' and the guardian's, is replayed and judged by itself (`whole::check`), since nothing carries over from one Core to the next. Readers with no Core's log are a miss that names their generation.
//! - What Core's thread takes is one type, live and replayed (`verbatim_core_shell_logic::inbox::Waking`), so that no kind of it is written that the replay does not read back.
//! - One body turns it into inputs, live and replayed (`verbatim_core_shell_logic::items`); `core/replaying.rs` is its outside over the recording. A read of Core's shell's the recording lacks, or a `take` that does not read back, is listed and stops Core there; a fault whose recorded call never returned ends it with nothing listed.
//! - Each part is replayed once and judged. By `whole::Checks::Restores` it is replayed again, Core and the readers' roots restored from their own saved forms at each quiet turn, and speech's reducer after each of its turns, and the two must say, answer, miss, depart and note alike, which one that is not repeatable does not either. A Core that went on past its start's turn and was restored nowhere fails too (`checks::Base::restored_at_quiet_turns`).
//! - Hand-offs and messages are compared whole, trace ids among them: each callback's event takes the number its `delivered` line holds, the one the live sink took before writing it (`World::number_of`); a number given twice is a departure, and a recorded callback never delivered a miss (`World::every_line_used`).
//! - A scenario's recording must also say, step by step, what the scenario's snapshot holds, by the comparison the live run uses (`heard`), and a recorded run is kept as a scenario's only where nothing refuses it (`keep::refusals`), its build, its logs, its replay and its speech among them.
//! - A scenario with no recording is listed in `awaiting-recording.txt` with why; one with no recording off it, one on it with a recording, and a line of it that names no scenario or gives no reason each fail. `cargo xtask ci` replays every recording there is on each push, four at once in a process each (`apart.rs`), each within 30 seconds (`LIMIT`, `main.rs`), after which it fails by name. One that ends `check dump` is never recorded, so none is asked for.
//! - Core may start at a root part (`Options::core_from`, `books/dev/src/explanation/design/dumps.md`, "Start points and the one rule"): restored from it with its shell's facts (`core/restored.rs`), its thread's turns before it not run, each key taken from its `take` (`keys::Hook`), a reader's message Core took before it never delivered, and Core's message written before it delivered to a reader from the reader's recorded `receive`; a message Core takes from a reader the replay does not run, as one whose ring a dump lost, is delivered from its recorded content with no departure. From Core's start, the hook's stand-in must give Core the `HookedKey` its `take` recorded, whole. A reader whose log wrapped starts at its newest usable root part, or where `Options::readers_from` says (`starts.rs`): its root, its shell's pipe places, each worker with its call caches and its registrations restored from their parts before any turn (`reader/restored.rs`), each saved registration's handler and the listener's desktop hooks given their sinks through `Source::handled` and `Source::hooked`; each thread's turns before its start point, its part's line or the process's, are not run (`restoring.rs`). A reader's message sent before its root part is delivered to Core from its recorded content with no departure. The replay names every object by its recorded id, so a thread with no part mints none and needs no next id. `checks` holds the checkpoint check and the start-at-each-checkpoint check, over Core and the readers.
//! - A dump is loaded for the replay by one loader, `dump::load`, and checked as a recording's part is, from Core's oldest usable root part where its ring wrapped (`whole::check_dump`), which `cargo xtask scenario replay <dump folder>` runs, and the end-to-end suite's `check dump` by this crate's program (`--check-dump`), and the guardian's checkpoint tests load their dumps through it; a reader whose section was not copied, does not load, wrapped with no whole checkpoint, or holds no line though Core took a message from it is not run, named with its reason (`dump::NotRun`) and a miss, while the rest replays; one with no line that Core took nothing from, and one the dump does not list, are named and are no miss (`dump::PassedOver`); only Core's own section refuses the dump.
//! - A recording begun in mid-run is replayed by the rules of a wrapped dump: its Core from the first root part a replay may start at, and `whole::check` fails one that holds none, while a reader with none is not run and is named with its reason.
//! - What Core says and plays is rendered again, by the live renderer over the recorded theme and language, and compared whole with its lines (`report::verdict`): any word or sound missing, added, doubled, out of order or another fails, named.
//! - Speech's thread runs again by the body its live one runs (`verbatim_speech::thread`, over `speech.rs`), the synthesizers' hosts and the audio thread being its recorded inputs. It takes what the replayed Core gave it, and the replayed Core takes what it tells. From a root part of Core's it starts at its own part, which comes later: Core takes what it sent before that part from the recording, and the rest from the replayed reducer. What no replayed code makes of speech is `speech.rs`'s to say, and what no step can tell is held as a part loads (`commands`).
//! - What is not replayed, and so not compared, is in the explanation of the recording (`books/dev/src/explanation/design/recording.md`, "What is compared, and what is not"); `debugging` tells in plain words what a recording holds of it.
//! - `compare` tells how what two recordings say differs, by the same reading of a recording's speech that a replay is held to (`recorded_speech`). It is for a person, and judges no replay.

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
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]

mod again;
pub mod alone;
mod caught;
pub mod checks;
mod commands;
pub mod compare;
pub mod core;
pub mod debugging;
pub mod dump;
pub mod heard;
mod held;
pub mod judge;
pub mod keep;
pub mod keys;
mod leaks;
pub mod parts;
pub mod reader;
pub mod recording;
pub mod report;
mod restoring;
pub mod speech;
mod starts;
pub mod tables;
#[cfg(test)]
mod testing;
mod untaken;
pub mod whole;
pub mod world;

pub use again::Again;
pub use starts::{ReadersFrom, ThreadStart};

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU64;
use std::rc::Rc;

use verbatim_core::{HeldWork, ToChild};
use verbatim_core_shell_logic::child::{Carried, FromChild};
use verbatim_model::{Origin, ReaderGeneration};
use verbatim_recording::ids::{Dir, LogId, PipeId, PipePlace, ReaderRole, ThreadNo};
use verbatim_recording::line::{Kind, StopWhy, Take};
use verbatim_recording::load::start_points;
use verbatim_speech::reducer::{SpeechReducer, ToSpeech};

use crate::core::{Core, Spoken};
use crate::judge::{Judge, same};
use crate::parts::Part;
use crate::reader::{Reader, Written};
use crate::recording::{Process, ReaderThread, Recording, Role, Unloaded};
use crate::speech::{FromSpeech, Speech};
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
    /// What Core said, played and asked of speech, in order.
    pub spoken: Vec<Spoken>,
    /// The number of the line of Core's turn each of `spoken` was made
    /// in, one for each.
    pub spoken_at: Vec<u64>,
    /// What the recording's Core said, as its `Say` hand-offs wrote it.
    pub recorded: Vec<Spoken>,
    /// The misses and departures.
    pub judge: Judge,
    /// The answers Core gave the control plane, each with the number of
    /// the line its turn began at.
    pub answered: Vec<(u64, String)>,
    /// Whether Core ran its start's turn to its end and went on
    /// ([`Core::start_ended`]).
    pub start_ended: bool,
    /// How many times the checkpoint check restored Core
    /// ([`Options::restore_at_quiet`]); 0 where it does not run.
    pub restored: usize,
    /// How many times the checkpoint check restored speech's thread; 0 where it
    /// does not run.
    pub speech_restored: usize,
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
    /// Whether the checkpoint check runs: at each quiet turn, Core, speech's
    /// thread and each reader's root are restored from their own saved forms.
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
    /// Speech's thread, where Core's log holds one.
    speech: Option<Speech>,
    /// What the replayed Core gave speech, by the number of its `send`'s line,
    /// until speech's `take` of it.
    to_speech: BTreeMap<NonZeroU64, ToSpeech>,
    /// The held work the replayed Core asked for, by the number of its `send`'s
    /// line, until its thread's `take` of it.
    held_work: BTreeMap<NonZeroU64, HeldWork>,
    /// What the replayed speech told Core, until Core's `take` of it.
    from_speech: FromSpeech,
    readers: BTreeMap<usize, Reader>,
    /// Core's messages to its children, by their place, until read.
    to_children: BTreeMap<PipePlace, ToChild>,
    /// The readers' messages to Core, by the place of Core's `receive` of
    /// each, until taken.
    to_core: BTreeMap<usize, FromChild>,
    /// What the replayed readers wrote that Core never read, by its place.
    unread: BTreeMap<PipePlace, String>,
    /// The readers of which Core took a message whose `send` their logs do not
    /// hold.
    unheard: BTreeSet<LogId>,
    /// The readers, by their process, whose last message from Core is one whose
    /// `send` Core's log does not hold: they ran on past its end.
    past_core: BTreeSet<usize>,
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
        for process in &processes {
            for unknown in process.unknown_threads() {
                judge.borrow_mut().wrong(&process.id, unknown);
            }
        }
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
        );
        core.break_in(options.drop_pipes_at);
        let speech = processes.get(at).and_then(|process| {
            let restores = options.restore_at_quiet;
            let new: fn() -> SpeechReducer = SpeechReducer::new;
            let from = (options.core_from, new);
            Speech::of(process, core.world(), from, restores)
        });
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
            speech,
            to_speech: BTreeMap::new(),
            held_work: BTreeMap::new(),
            from_speech: BTreeMap::new(),
            readers: BTreeMap::new(),
            to_children: BTreeMap::new(),
            to_core: BTreeMap::new(),
            unread: BTreeMap::new(),
            unheard: BTreeSet::new(),
            past_core: BTreeSet::new(),
            readers_at,
            restores: options.restore_at_quiet,
            answered: Vec::new(),
        };
        replay.restore_readers();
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
        self.leaked_at_the_end();
        self.core.keys_left();
        self.untaken();
        for reader in self.readers.values_mut() {
            reader.end_registrations();
        }
        for (at, world) in self.worlds.iter().enumerate() {
            if !self.unrun(at) {
                world.borrow_mut().every_line_used();
            }
            world.borrow_mut().let_go_of_handlers();
        }
        self.core.broken_nowhere();
        let recorded = recorded_speech(&self.processes, |process, place| {
            self.worlds
                .get(process)
                .is_some_and(|world| world.borrow().runs_line(place))
        });
        let recorded = recorded.into_iter().map(|(_, spoken)| spoken).collect();
        let answered = std::mem::take(&mut self.answered);
        let (spoken_at, spoken) = self.core.spoken().into_iter().unzip();
        let judge = std::mem::take(&mut *self.judge.borrow_mut());
        Replayed {
            start_ended: self.core.start_ended(),
            restored: self.core.restored(),
            speech_restored: self.speech.as_ref().map_or(0, Speech::restored),
            readers_restored: self.readers.values().map(Reader::restored).sum(),
            readers_from_recorded: self.readers.values().map(Reader::from_recorded).sum(),
            spoken,
            spoken_at,
            recorded,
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
            Role::Core => {
                if let Kind::Take(Take::Line(sent)) = line.kind
                    && let Some(place) = process.place(sent.get())
                    && let Some(Kind::Receive(receive)) =
                        process.lines.get(place).map(|line| &line.kind)
                    && !self.to_core.contains_key(&place)
                    && !self.not_given(receive.at)
                {
                    self.unheard.insert(receive.at.pipe.child);
                }
                (self.core).woken(turn.place, &mut self.to_core, &mut self.from_speech);
            }
            Role::Speech => {
                if let Some(speech) = &mut self.speech {
                    speech.turn(turn.place, &mut self.to_speech);
                    self.from_speech.extend(speech.told());
                }
            }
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
            Role::HeldWork => {
                let at = (turn.thread, turn.place);
                held::turn(self.core.world(), at, &mut self.held_work);
            }
            Role::World => {}
        }
    }

    /// A reader's root reads Core's message: the one replayed Core wrote at
    /// the recorded place, where it wrote one, else the recorded one.
    fn receive(&mut self, turn: Turn, receive: &verbatim_recording::line::Receive) {
        let at = receive.at;
        let message = self.to_children.remove(&at);
        if let Some(message) = &message {
            let recorded = receive.item.text();
            let replayed = serde_json::to_string(&Carried(message)).unwrap_or_default();
            if !same(&replayed, recorded) {
                self.world(turn.process).differs(format_args!(
                    "Core's message at place {} differs: replayed {replayed}, recorded {recorded}",
                    at.place
                ));
            }
        }
        // Core's log may lack the turn that sent it: one a dump's window lost,
        // before those it holds, or one after its end.
        if message.is_some() || self.not_given(at) || self.before_core(turn.time) {
            self.past_core.remove(&turn.process);
        } else {
            self.past_core.insert(turn.process);
        }
        let Some(reader) = self.readers.get_mut(&turn.process) else {
            self.world(turn.process)
                .wrong("a message to a reader the replay never started");
            return;
        };
        let read = (turn.thread, turn.place);
        let written = match message {
            Some(message) => reader.message(read, &message),
            None => reader.read(read, receive.item.text().as_bytes()),
        };
        self.written(turn.process, written);
    }

    /// Whether `time` is before the first line of Core's window, where Core's log
    /// lacks lines before it.
    fn before_core(&self, time: u64) -> bool {
        let mut processes = self.processes.iter();
        let core = processes.find(|process| matches!(process.id, LogId::Core { .. }));
        let first = core.and_then(|core| core.lines.get(core.window_start()?));
        first.is_some_and(|first| time < first.t)
    }

    /// Lists the message at `at`, which its receiver takes now and was not given,
    /// where the replay runs the turn that sent it: its replayed sender did not
    /// write it, or wrote it and it was lost on the way ([`World::not_given`]).
    /// Whether its sender's log holds its `send`.
    fn not_given(&self, at: PipePlace) -> bool {
        let sends = |id: LogId| match at.pipe.dir {
            Dir::ToCore => id == at.pipe.child,
            Dir::ToChild => matches!(id, LogId::Core { .. }),
        };
        let mut processes = self.processes.iter().enumerate();
        let Some((sender, process)) = processes.find(|(_, process)| sends(process.id)) else {
            return false;
        };
        let Some(place) = process.sent(at) else {
            return false;
        };
        if !self.unrun(sender) {
            self.shared(sender).borrow_mut().not_given(place);
        }
        true
    }

    /// Lists each object that Core's records hold as the replay ends and its
    /// reader let go of ([`leaks`]), for each reader that still runs and was told
    /// nothing after Core's log ends, by which Core may have let go of it.
    fn leaked_at_the_end(&self) {
        let Some(core) = self.core.reducer() else {
            return;
        };
        let held = core.queue_report().held;
        for (process, reader) in &self.readers {
            let world = self.world(*process);
            let id = self.processes.get(*process).map(|process| process.id);
            let Some(id @ LogId::Reader { peer, .. }) = id else {
                continue;
            };
            let past_core = self.past_core.contains(process);
            if reader.ended() || world.root_stopped() || self.unheard.contains(&id) || past_core {
                continue;
            }
            let of_it = held.iter().filter(|held| held.reader.0.0 == peer);
            let of_it = of_it.flat_map(|held| held.ids.iter().copied()).collect();
            for leak in leaks::at_the_end(&of_it, &reader.dump()) {
                world.wrong(format_args!("as the replay ends, {leak}"));
            }
        }
    }

    /// Notes each message that its receiver never took ([`untaken`]).
    fn untaken(&mut self) {
        let mut made = std::mem::take(&mut self.unread);
        let of_core = self.to_children.iter();
        made.extend(of_core.map(|(at, message)| {
            let content = serde_json::to_string(&Carried(message)).unwrap_or_default();
            (*at, content)
        }));
        let runs = |process, place| !self.unrun(process) && self.world(process).runs_line(place);
        let found = untaken::untaken(&self.processes, runs, &made);
        let mut judge = self.judge.borrow_mut();
        for (of, what) in found {
            judge.untaken(&of, what);
        }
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
    /// `receive` of it, for Core's `take`; one Core never read is kept for its
    /// note ([`untaken`]), since only Core's own log says what it took.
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
                self.unread.insert(at, replayed);
                continue;
            };
            if !same(&replayed, recorded) {
                self.world(process).differs(format_args!(
                    "a message to Core at place {place} differs: replayed {replayed}"
                ));
            }
            self.to_core.insert(line, message);
        }
    }

    /// Moves Core's messages to its children onto their pipes, and what it gave
    /// speech, and the held work it asked for, to where each is taken.
    fn deliver_core(&mut self) {
        for (place, message) in self.core.written() {
            self.to_children.insert(place, message);
        }
        self.to_speech.extend(self.core.to_speech());
        self.held_work.extend(self.core.held_work());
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
                // A key's record, for the hook's stand-in, is no turn of Core's.
                let key = matches!(line.kind, Kind::Key(_));
                if start || key || process.begins_turn_at(*place) {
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
fn receive_of(processes: &[Rc<Process>], at: PipePlace) -> Option<(usize, &str)> {
    let core = processes
        .iter()
        .find(|process| matches!(process.id, LogId::Core { .. }))?;
    let place = core.received(at)?;
    let Kind::Receive(receive) = &core.lines.get(place)?.kind else {
        return None;
    };
    Some((place, receive.item.text()))
}

/// What the recording's Core said and when, as its thread's `Say` hand-offs wrote
/// it, in the turns the replay runs, as `runs` says by a process's index and
/// a line's place: from a root part of Core's, what was said in the turns
/// before it is not the replay's to say again (a dump of a run that spoke,
/// replayed from its checkpoint, was once held to its whole window's speech).
fn recorded_speech(
    processes: &[Rc<Process>],
    runs: impl Fn(usize, usize) -> bool,
) -> Vec<(u64, Spoken)> {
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
            let Some(line) = process.lines.get(*place) else {
                continue;
            };
            let Some(text) = recording::hand_of(&line.kind) else {
                continue;
            };
            let Ok(sent) = serde_json::from_str::<serde_json::Value>(text) else {
                continue;
            };
            let id = sent.pointer(world::SPOKEN);
            if let Some(id) = id.and_then(serde_json::Value::as_u64) {
                spoken.push((line.t, Spoken::Say(id, sent)));
            } else if let Some(sound) = sent.pointer("/Sound/sound")
                && !sound.is_null()
            {
                spoken.push((line.t, Spoken::Sound(sound.clone())));
            }
        }
    }
    spoken
}

/// Lists as a miss each place a log lost lines: a `gap`, a log that
/// stopped short, and a panic whose input line it does not hold
/// ([`Process::unheld_input`]); each message passed over on a pipe
/// ([`passed_over`]), and what of speech is missing that no replayed code makes
/// ([`commands::unlike`]).
/// The recording then lacks what the lost lines held, so the scenario fails
/// whatever the replay of the rest says, and the replay goes on with what it
/// holds.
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
            if let Kind::Panic(panic) = &line.kind
                && let Some(input) = process.unheld_input(panic)
            {
                let what = format_args!("its log lacks line {input}, a panic's input line");
                judge.wrong(&process.id, what);
            }
        }
        for what in passed_over(process) {
            judge.wrong(&process.id, what);
        }
        if matches!(process.id, LogId::Core { .. }) {
            for what in commands::unlike(process) {
                judge.wrong(&process.id, what);
            }
        }
    }
}

/// Each message `process` read out of its place on its pipe, by its own log
/// alone: a pipe keeps its order, so one before it was read, and its `receive`
/// is missing. Past lost lines, the next one read may be any. That Core's thread
/// takes what its pipe threads read in order, the loader holds.
/// And each message a reader read on a pipe that is not its own, as where a log
/// was put with another Core's.
fn passed_over(process: &Process) -> Vec<String> {
    let core = matches!(process.id, LogId::Core { .. });
    let window = process.window_start();
    let mut found = Vec::new();
    // Each pipe's next place; none where lost lines may have held it.
    let mut next: BTreeMap<PipeId, Option<u32>> = BTreeMap::new();
    for (place, line) in process.lines.iter().enumerate() {
        if window == Some(place) || matches!(line.kind, Kind::Gap(_)) {
            for next in next.values_mut() {
                *next = None;
            }
        }
        let Kind::Receive(receive) = &line.kind else {
            continue;
        };
        let at = receive.at;
        if !core && at.pipe.child != process.id {
            found.push(format!("it read a message on {}'s pipe", at.pipe.child));
        }
        let place = at.place.get();
        if let Some(due) = next.insert(at.pipe, place.checked_add(1)).flatten()
            && due != place
        {
            found.push(format!(
                "it read the message at place {place} on {}'s pipe, where the one at place {due} was next",
                at.pipe.child
            ));
        }
    }
    found
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod written_tests;
