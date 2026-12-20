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
//! - A panic a reader contained live is an input taken from the recording: the item its catch made, the event dropped, or the reader's end, never decided by whether the replay's own code panics (`reader`'s docs). Any other panic stops the replay there. Limit: a panic on a thread inside the recorder's locked section writes no `panic` line, so a callback's or a main thread's there is not replayed past.
//! - A callback delivered inside a call, its `delivered` line between the call's line and its answer on the call's thread, as UI Automation runs the focus handler inside `AddFocusChangedEventHandler`, is no turn of its own: it is delivered inside that call's turn as the call returns, after a registration's sink is kept, its lines its own (`Process::delivered_inside`, `Turns`'s `called_back`), and what it heard is handed over at the turn's end. Limit: it takes its trace number as its thread's turn runs, so a callback on another thread whose `delivered` line falls between that turn's start and its own takes its number in the other order, a departure of two ids.
//! - A hand-off is compared with its objects named by the reference each was first received as, as a call is (`World::by_origin`): a live thread hands on a cloned reference's own id, which the replay's ids, cloning as themselves, never mint. Limit: a text equal to a cloned reference's id is read as that id.
//! - A departure, such as another order of hand-offs, is listed and fails nothing; `--exact` fails on one.
//! - Each recording is replayed twice, and the two must say and depart alike.
//! - Hand-offs and messages are compared whole, trace ids among them: the replay numbers each callback's event as the live reader did, one count per reader in the order of its recorded `delivered` lines, a dropped event's number included, so an event skipped or handled twice shows as every later id differing. Limit: a live callback takes its number just after its `delivered` line is written, outside the recorder's lock, so two callbacks on two threads entering together could take theirs in the other order, a departure of two ids.
//! - A scenario with no recording is listed in `awaiting-recording.txt`; one with no recording off it, one on it with a recording, and a name on it that is no scenario each fail.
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
pub mod core;
pub mod judge;
mod keys;
pub mod reader;
pub mod recording;
pub mod report;
pub mod world;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::rc::Rc;

use verbatim_core_rewrite::{Input, ToChild};
use verbatim_model::{Origin, ReaderGeneration};
use verbatim_protocol::peer::{PeerGeneration, RequestNumber};
use verbatim_recording::finalize::exit_codes;
use verbatim_recording::ids::{Dir, LogId, PipeId, PipePlace, ReaderRole, ThreadNo};
use verbatim_recording::line::{Kind, StopWhy};
use verbatim_recording::load::Folder;

use crate::core::{Core, Spoken};
use crate::judge::Judge;
use crate::reader::{Reader, RecordedEnd, Written};
use crate::recording::{Process, Recording, Role, Unloaded};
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
    /// What the recording's Core said, as its `Speak` hand-offs wrote it.
    pub recorded: Vec<Spoken>,
    /// Each utterance's words, by its id, as the recording's speech side
    /// queued them.
    pub words: BTreeMap<u64, String>,
    /// The misses and departures.
    pub judge: Judge,
    /// The answers Core gave the control plane.
    pub answered: Vec<String>,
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
    Ok(Replay::new(folder)?.run())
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

impl Replay {
    fn new(folder: Folder) -> Result<Self, Unloaded> {
        let ends = exit_codes(folder.logs.iter());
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
        let core = Core::new(log, thread, world, started).map_err(Unloaded::Gestures)?;
        Ok(Self {
            processes,
            judge,
            worlds,
            core,
            readers: BTreeMap::new(),
            to_children: BTreeMap::new(),
            to_core: BTreeMap::new(),
            unread: Vec::new(),
            ends,
        })
    }

    fn run(mut self) -> Replayed {
        for turn in turns(&self.processes) {
            self.turn(turn);
            self.deliver_core();
        }
        for world in &self.worlds {
            let world = world.borrow();
            world.unmade_deeds();
            world.unreached_failures();
        }
        let unread = std::mem::take(&mut self.unread);
        for each in never_read(unread, |child| self.core.closed(child)) {
            self.world(each.process).departure(format_args!(
                "a message at place {} that Core never read",
                each.at.place
            ));
        }
        let recorded = recorded_speech(&self.processes);
        let words = words(&self.processes);
        let answered = self.core.answered.try_iter().collect();
        let spoken = self.core.spoken();
        let judge = std::mem::take(&mut *self.judge.borrow_mut());
        Replayed {
            spoken,
            recorded,
            words,
            judge,
            answered,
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
        let end = process.lines.iter().find_map(|line| {
            if let Kind::Process(started) = &line.kind {
                self.ends.get(&(started.pid, started.created)).copied()
            } else {
                None
            }
        });
        let Some((reader, written)) = Reader::start(
            start,
            (generation, origin),
            (&world, RecordedEnd::of(end)),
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
