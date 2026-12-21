//! A loaded recording, indexed for the replay: each process's lines, its
//! threads' lines in order, each call's answer, and the turns the replay
//! steps its reducers at.

use std::collections::{BTreeMap, HashMap};
use std::num::NonZeroU64;
use std::sync::Arc;

use verbatim_reader_rules_rewrite::job::ToWorkerKind;
use verbatim_recording::blob::Hash;
use verbatim_recording::ids::{Dir, LogId, PipePlace, ReaderRole, ThreadNo};
use verbatim_recording::line::{
    Checkpoint, End, Exit, Kind, Line, Origin, PanicCatch, Part, Sent, StopWhy, Stopped, Take,
    Typed, Unwritten,
};
use verbatim_recording::threads;
use verbatim_windows_calls::api::{Call, UiaCall};

use crate::parts;
use crate::proof::Proof;

/// What one thread of a process is to the replay: one of the threads it
/// runs again, or one whose hand-offs it takes from the recording.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Core's thread, which runs its reducer.
    Core,
    /// One of a reader's.
    Reader(ReaderThread),
    /// Any other: the speech side's, a launch's, an exit wait's, the
    /// control plane's, the GUI's. What it hands Core is taken from the
    /// recording.
    World,
}

/// Which of a reader's threads the replay runs one is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReaderThread {
    /// Its main thread, which runs its root.
    Root,
    /// Its worker of this number.
    Worker(u64),
    /// Its registration thread.
    Registration,
    /// A thread its callbacks run on: the hook thread's, or UI
    /// Automation's.
    Callbacks,
}

/// How one turn of a thread ended, as its log proves it
/// ([`Process::turn_end`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnEnd {
    /// The log proves that it ran to its end.
    Finished,
    /// It is its thread's last, and nothing proves its end: it may have
    /// stopped at any point after its last line, at a dump's cut, a kill, a
    /// crash or a power loss alike.
    Open {
        /// The place of the call it is in, whose answer the log lacks.
        in_call: Option<usize>,
    },
    /// Its thread panicked in it.
    Panicked {
        /// The place of its `panic` line.
        at: usize,
    },
}

/// One thread's lines.
#[derive(Debug)]
pub struct Thread {
    /// Its name, as its `thread` line gives it.
    pub name: Option<String>,
    /// What it is to the replay.
    pub role: Role,
    /// Its lines' places in its process's, in order.
    pub lines: Vec<usize>,
}

/// One process's log.
#[derive(Debug)]
pub struct Process {
    /// The log's id.
    pub id: LogId,
    /// Its lines in order.
    pub lines: Vec<Line>,
    /// Each line's number in the log.
    pub numbers: Vec<u64>,
    /// Each line's place, by its number.
    by_number: HashMap<u64, usize>,
    /// Its threads.
    pub threads: BTreeMap<ThreadNo, Thread>,
    /// Each call's answer's place, by the call's place.
    answers: HashMap<usize, usize>,
    /// The places of the `delivered` lines of the callbacks delivered
    /// inside each call, on the call's thread between its call line and its
    /// answer, by the call's place.
    inside: HashMap<usize, Vec<usize>>,
    /// The place each callback delivered inside a call ends before: the
    /// next callback delivered inside the same call, or the call's answer,
    /// by its `delivered` line's place.
    callback_ends: HashMap<usize, usize>,
    /// The blobs its lines name, by hash, as the loader read them from the
    /// recording's blob store.
    pub blobs: BTreeMap<Hash, Arc<[u8]>>,
    /// The performance counter's frequency, as its header gives it.
    pub frequency: NonZeroU64,
}

impl Process {
    /// What the process read at its start, from its `process` line.
    #[must_use]
    pub fn start(&self) -> Option<&verbatim_recording::start::Start> {
        self.lines.iter().find_map(|line| {
            if let Kind::Process(process) = &line.kind {
                Some(&process.start)
            } else {
                None
            }
        })
    }

    /// The loaded log `log`, indexed.
    #[must_use]
    pub fn of(log: verbatim_recording::load::Log) -> Self {
        let mut process = index(
            (log.id, log.header.frequency),
            log.lines.into_iter().map(|n| (n.n.get(), n.line)),
        );
        process.blobs = log.blobs;
        process
    }

    /// The place of a dump's window's first line: the first line numbered
    /// past numbers its own `gap` does not count, as the loader numbers it
    /// after the numbers the ring overwrote. None for a whole log.
    #[must_use]
    pub fn window_start(&self) -> Option<usize> {
        let mut last = 0_u64;
        for (place, (line, number)) in self.lines.iter().zip(&self.numbers).enumerate() {
            let gapped = if let Kind::Gap(gap) = &line.kind {
                gap.lost.get()
            } else {
                0
            };
            if *number > last.saturating_add(1).saturating_add(gapped) {
                return Some(place);
            }
            last = *number;
        }
        None
    }

    /// The place of the line numbered `number`.
    #[must_use]
    pub fn place(&self, number: u64) -> Option<usize> {
        self.by_number.get(&number).copied()
    }

    /// The place of the answer of the call at `call`; none for a call that
    /// never returned.
    #[must_use]
    pub fn answer_of(&self, call: usize) -> Option<usize> {
        self.answers.get(&call).copied()
    }

    /// The places of the `delivered` lines of the callbacks delivered inside
    /// the call at `call`, in order: Windows ran each on the call's thread
    /// while the call was running, as UI Automation runs the focus handler
    /// inside `AddFocusChangedEventHandler`.
    #[must_use]
    pub fn delivered_inside(&self, call: usize) -> &[usize] {
        self.inside.get(&call).map_or(&[], Vec::as_slice)
    }

    /// How the turn of `thread` ended that its line at index `at` of its lines
    /// begins, the next one's first line at index `limit`: the one answer for
    /// every turn, whatever ended its process.
    ///
    /// A turn followed by another is finished, or panicked where it holds a
    /// `panic` line of its own, which on a reader's main thread only a
    /// caught panic's is: one outside its catch, in its clean end, is no
    /// turn's. A thread's last turn is open unless the log proves its end:
    ///
    /// - It is followed by a line of its own thread that is written only between
    ///   two turns or after the last ([`Proof::Ended`]).
    /// - A worker or the registration thread sent what the turn came to,
    ///   which is the last thing it does, or took its end.
    /// - A callback handed on what it heard, the last thing it does, on UI
    ///   Automation's threads and the hook thread alike.
    /// - Core's thread wrote anything, which its main thread starts only once
    ///   what the replay runs of its start is over.
    /// - The listener's hooks were set, in the first turn of their thread:
    ///   its main thread, which waits for them, sent or took something after.
    /// - Its process ended cleanly after it:
    ///   - The reader's registrations were ended
    ///     ([`Process::registrations_ended`]), by the registration thread after
    ///     its last turn, and only once every worker was waited for. The quit
    ///     of the main thread alone proves neither, since a reader that found a
    ///     defect in itself quits at once.
    ///   - The reader quit after its registrations' end, so its hook thread was
    ///     waited for, a last callback of a hook's too.
    ///
    /// The last turn of a UI Automation callback's thread, one of Windows',
    /// that handed on nothing stays open: a registration's end does not wait
    /// for it, since `RemoveAllEventHandlers` returns while a callback of what
    /// it removes still runs
    /// (`uia-facts/a-client-processs-events-run-on-one-worker`, `removal`).
    #[must_use]
    pub fn turn_end(&self, thread: ThreadNo, (at, limit): (usize, usize)) -> TurnEnd {
        let Some(of) = self.threads.get(&thread) else {
            return TurnEnd::Open { in_call: None };
        };
        let kind = |place: usize| self.lines.get(place).map(|line| &line.kind);
        let end = of.lines.get(limit).copied().unwrap_or(usize::MAX);
        let own = self.own_lines(&of.lines, at, |place| place >= end);
        let root = of.role == Role::Reader(ReaderThread::Root);
        let panicked = own.iter().copied().find(|place| {
            matches!(kind(*place), Some(Kind::Panic(panic))
                if !root || matches!(panic.catch, PanicCatch::Caught { .. }))
        });
        if let Some(at) = panicked {
            return TurnEnd::Panicked { at };
        }
        if limit < of.lines.len() {
            return TurnEnd::Finished;
        }
        let turn = of.lines.get(at..limit).unwrap_or_default();
        let proofs = own.iter().map(|place| self.proof(of.role, turn, *place));
        if proofs.into_iter().any(|proof| proof == Proof::Ended) {
            return TurnEnd::Finished;
        }
        let hands_on = own.iter().any(|at| kind(*at).and_then(hand_of).is_some());
        let first = turn.first().copied().and_then(kind);
        let proven = match of.role {
            Role::Core | Role::Reader(ReaderThread::Root) => false,
            Role::Reader(ReaderThread::Worker(_) | ReaderThread::Registration) => {
                let took_end = first.is_some_and(|first| {
                    let Kind::Take(Take::Line(sent)) = first else {
                        return false;
                    };
                    let sent = self.place(sent.get()).and_then(kind).and_then(hand_of);
                    let sent = sent.map(serde_json::from_str::<ToWorkerKind>);
                    matches!(sent, Some(Ok(ToWorkerKind::End(_))))
                });
                took_end || hands_on || self.registrations_ended().is_some()
            }
            Role::Reader(ReaderThread::Callbacks) | Role::World => {
                let named = |name: &str| of.name.as_deref() == Some(name);
                // A hook's callback comes after the turn that sets the hooks.
                let callback = matches!(first, Some(Kind::Delivered(_)));
                let hooks = named(threads::EVENTS);
                callback && hands_on
                    || hooks && !callback && self.root_went_on()
                    || hooks && self.registrations_ended().is_some() && self.quit()
                    || named(threads::MAIN) && at == 0 && self.core_started()
            }
        };
        if proven {
            return TurnEnd::Finished;
        }
        let in_call = own.into_iter().rev().find(|place| {
            matches!(kind(*place), Some(Kind::Typed(_))) && self.answer_of(*place).is_none()
        });
        TurnEnd::Open { in_call }
    }

    /// Whether `thread` wrote its log's `stopped` line at a quit in the turn
    /// its line at index `at` of its lines begins, the next one's first line at
    /// index `limit`: at a deliberate end, Core's at its exit or once its GUI's
    /// loop ended, a reader's clean end or its end at a defect, each on the
    /// thread that serves the process and after its last turn.
    #[must_use]
    pub fn quits_in(&self, thread: ThreadNo, (at, limit): (usize, usize)) -> bool {
        let lines = self.threads.get(&thread).map(|thread| &thread.lines);
        let turn = lines.and_then(|lines| lines.get(at..limit));
        let mut turn = turn.unwrap_or_default().iter();
        turn.any(|place| self.quits(*place))
    }

    /// Whether the line at `place` is the `stopped` line of a quit.
    pub(crate) fn quits(&self, place: usize) -> bool {
        matches!(
            self.lines.get(place).map(|line| &line.kind),
            Some(Kind::Stopped(Stopped { why: StopWhy::Quit }))
        )
    }

    /// Whether the process quit, on whichever thread.
    fn quit(&self) -> bool {
        (0..self.lines.len()).any(|place| self.quits(place))
    }

    /// The place of the last call of a reader's registrations' end, which its
    /// registration thread makes at a clean end alone, whatever it had
    /// registered: `RemoveAllEventHandlers`. The main thread asks for that end
    /// once it has waited for every worker, and never after a panic of the
    /// registration thread's or at a defect of the reader's.
    #[must_use]
    pub fn registrations_ended(&self) -> Option<usize> {
        let mut threads = self.threads.values();
        let registration = Role::Reader(ReaderThread::Registration);
        let thread = threads.find(|thread| thread.role == registration)?;
        let ends = |place: &usize| {
            matches!(
                self.lines.get(*place).map(|line| &line.kind),
                Some(Kind::Typed(Typed(Call::Uia(
                    UiaCall::RemoveAllEventHandlers { .. }
                ))))
            )
        };
        thread.lines.iter().copied().rfind(ends)
    }

    /// The process's exit code, where finalizing its recording learnt it.
    #[must_use]
    pub fn exit(&self) -> Option<u32> {
        self.lines.iter().find_map(|line| {
            if let Kind::End(End {
                exit: Exit::Code(code),
            }) = &line.kind
            {
                Some(*code)
            } else {
                None
            }
        })
    }

    /// Whether Core's thread wrote anything.
    fn core_started(&self) -> bool {
        let mut threads = self.threads.values();
        threads.any(|thread| thread.role == Role::Core)
    }

    /// Whether a reader's main thread sent or took anything, which it does
    /// only once its root started.
    fn root_went_on(&self) -> bool {
        let mut threads = self.threads.values();
        let root = threads.find(|each| each.role == Role::Reader(ReaderThread::Root));
        root.is_some_and(|root| {
            root.lines.iter().any(|place| {
                self.begins_turn_at(*place)
                    || matches!(
                        self.lines.get(*place).map(|line| &line.kind),
                        Some(Kind::Send(_))
                    )
            })
        })
    }

    /// The place the callback delivered inside a call at its `delivered`
    /// line at `delivered` ends before; none for a callback that is not.
    #[must_use]
    pub fn callback_end(&self, delivered: usize) -> Option<usize> {
        self.callback_ends.get(&delivered).copied()
    }

    /// Whether the line at `place` begins a turn of its thread: a line
    /// [`begins_turn`] names, but a callback delivered inside a call, which
    /// runs inside that call's turn.
    #[must_use]
    pub fn begins_turn_at(&self, place: usize) -> bool {
        !self.callback_ends.contains_key(&place)
            && self
                .lines
                .get(place)
                .is_some_and(|line| begins_turn(&line.kind))
    }

    /// The places of `lines`, a thread's, after its line at `at` that are
    /// `at`'s own: up to the first place `ends` says ends them, without
    /// the lines of a callback delivered inside a call there, which are
    /// that callback's.
    #[must_use]
    pub fn own_lines(
        &self,
        lines: &[usize],
        at: usize,
        ends: impl Fn(usize) -> bool,
    ) -> Vec<usize> {
        let mut own = Vec::new();
        let mut skipping: Option<usize> = None;
        for place in lines.iter().skip(at.saturating_add(1)).copied() {
            if skipping.is_some_and(|end| place < end) {
                continue;
            }
            skipping = None;
            if let Some(end) = self.callback_end(place) {
                skipping = Some(end);
                continue;
            }
            if ends(place) {
                break;
            }
            own.push(place);
        }
        own
    }

    /// The thread of the line at `place`.
    #[must_use]
    pub fn thread_of(&self, place: usize) -> Option<ThreadNo> {
        match self.lines.get(place)?.th {
            Origin::Thread(thread) => Some(thread),
            Origin::Finalizer => None,
        }
    }

    /// The first thread named `name`.
    #[must_use]
    pub fn named(&self, name: &str) -> Option<ThreadNo> {
        let mut threads = self.threads.iter();
        threads
            .find(|(_, thread)| thread.name.as_deref() == Some(name))
            .map(|(number, _)| *number)
    }
}

/// Whether a line of this kind begins a thread's turn: a hand-off it
/// takes, a pipe message it reads, a callback that runs on it, a key Core's
/// thread takes from the hook's records, or a reader's write in flight that
/// failed as it completed, which woke its main thread. A callback delivered
/// inside a call does not ([`Process::begins_turn_at`]).
#[must_use]
pub const fn begins_turn(kind: &Kind) -> bool {
    matches!(
        kind,
        Kind::Take(_)
            | Kind::Receive(_)
            | Kind::Delivered(_)
            | Kind::Key(_)
            | Kind::Unwritten(Unwritten::Completing { .. })
    )
}

/// One Core's part of a recording, indexed.
#[derive(Debug)]
pub struct Recording {
    /// Its processes, the guardian's, its one Core's and its readers'.
    pub processes: Vec<Process>,
}

/// Why a part of a recording cannot be replayed.
#[derive(Debug)]
pub enum Unloaded {
    /// Its Core's log holds no line of Core's thread.
    NoCore,
    /// The keyboard's tables do not parse.
    Gestures(verbatim_model::GestureParseError),
    /// Core's settings could not be read back from its log.
    Settings(String),
    /// Core's log holds no line of the number its start was asked at.
    NoStart(NonZeroU64),
}

impl std::fmt::Display for Unloaded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoCore => f.write_str("Core's log holds no line of Core's thread"),
            Self::Gestures(error) => write!(f, "the keyboard's tables: {error}"),
            Self::Settings(why) => write!(f, "Core's settings: {why}"),
            Self::NoStart(n) => write!(f, "Core's log holds no line {n} to start at"),
        }
    }
}

impl Recording {
    /// The logs of `part`, indexed.
    #[must_use]
    pub fn of(part: parts::Part) -> Self {
        Self {
            processes: part.into_logs().map(Process::of).collect(),
        }
    }

    /// The process of log `id`.
    #[must_use]
    pub fn process(&self, id: LogId) -> Option<usize> {
        self.processes.iter().position(|process| process.id == id)
    }

    /// The `receive` of the message at `place`: its process and its line's
    /// place in it.
    #[must_use]
    pub fn receive_of(&self, place: PipePlace) -> Option<(usize, usize)> {
        let reader = match place.pipe.dir {
            Dir::ToChild => self.process(place.pipe.child)?,
            Dir::ToCore => {
                let generation = place.pipe.child.generation()?;
                self.processes.iter().position(|process| {
                    matches!(process.id, LogId::Core { .. })
                        && process.id.generation() == Some(generation)
                })?
            }
        };
        let process = self.processes.get(reader)?;
        let at = process
            .lines
            .iter()
            .position(|line| matches!(&line.kind, Kind::Receive(receive) if receive.at == place))?;
        Some((reader, at))
    }
}

/// Indexes one log's lines.
fn index(
    (id, frequency): (LogId, NonZeroU64),
    numbered: impl Iterator<Item = (u64, Line)>,
) -> Process {
    let mut lines = Vec::new();
    let mut numbers = Vec::new();
    for (number, line) in numbered {
        numbers.push(number);
        lines.push(line);
    }
    let by_number = numbers
        .iter()
        .enumerate()
        .map(|(place, number)| (*number, place))
        .collect();
    let mut threads: BTreeMap<ThreadNo, Thread> = BTreeMap::new();
    let mut answers = HashMap::new();
    let mut process = Process {
        id,
        lines: Vec::new(),
        numbers,
        by_number,
        threads: BTreeMap::new(),
        answers: HashMap::new(),
        inside: HashMap::new(),
        callback_ends: HashMap::new(),
        blobs: BTreeMap::new(),
        frequency,
    };
    for (place, line) in lines.iter().enumerate() {
        let answered = if let Kind::Answer(answer) = &line.kind {
            Some(answer.call)
        } else if let Kind::Returned(returned) = &line.kind {
            Some(returned.call)
        } else {
            None
        };
        if let Some(call) = answered.and_then(|call| process.place(call.get())) {
            answers.insert(call, place);
        }
        let Origin::Thread(number) = line.th else {
            continue;
        };
        let thread = threads.entry(number).or_insert_with(|| Thread {
            name: None,
            role: Role::World,
            lines: Vec::new(),
        });
        if let Kind::Thread(start) = &line.kind {
            thread.name.clone_from(&start.name);
        }
        thread.lines.push(place);
    }
    // A thread whose `thread` line a dump's window lost is named by the
    // first root part's thread table, which holds every thread numbered
    // before it.
    let table = lines.iter().find_map(|line| {
        let Kind::Checkpoint(Checkpoint {
            part: Part::Root { threads, .. },
            ..
        }) = &line.kind
        else {
            return None;
        };
        Some(threads)
    });
    let reader = matches!(id, LogId::Reader { .. });
    for (number, thread) in &mut threads {
        if thread.name.is_none()
            && let Some(start) = table.and_then(|table| {
                let at = usize::try_from(number.0.get()).ok()?.checked_sub(1)?;
                table.get(at)
            })
        {
            thread.name.clone_from(&start.name);
        }
        let calls_back = thread.lines.iter().any(|place| {
            matches!(
                lines.get(*place).map(|line| &line.kind),
                Some(Kind::Delivered(_))
            )
        });
        thread.role = role(reader, thread.name.as_deref(), calls_back);
    }
    let inside = delivered_inside(&lines, &threads, &answers);
    let mut callback_ends = HashMap::new();
    for (call, delivered) in &inside {
        // One inside a call with no answer runs to its log's end.
        let answer = answers.get(call).copied().unwrap_or(lines.len());
        let mut ends = delivered.iter().skip(1).chain(std::iter::once(&answer));
        for place in delivered {
            if let Some(end) = ends.next() {
                callback_ends.insert(*place, *end);
            }
        }
    }
    process.lines = lines;
    process.threads = threads;
    process.answers = answers;
    process.inside = inside;
    process.callback_ends = callback_ends;
    process
}

/// The `delivered` lines of the callbacks delivered inside each call, by
/// the call's place: those on the call's thread between its call line and
/// its answer, outside any call made inside it. A registration with no answer
/// runs to its thread's last line: the thread wrote nothing after it but what
/// Windows ran inside it. No other call with no answer has any, since only a
/// registration's callbacks name what the replay can deliver them to.
fn delivered_inside(
    lines: &[Line],
    threads: &BTreeMap<ThreadNo, Thread>,
    answers: &HashMap<usize, usize>,
) -> HashMap<usize, Vec<usize>> {
    let mut inside: HashMap<usize, Vec<usize>> = HashMap::new();
    for thread in threads.values() {
        // The calls running at each line, innermost last, each with its
        // answer's place.
        let mut running: Vec<(usize, usize)> = Vec::new();
        for place in thread.lines.iter().copied() {
            while running.last().is_some_and(|(_, answer)| place >= *answer) {
                running.pop();
            }
            match lines.get(place).map(|line| &line.kind) {
                Some(Kind::Typed(_) | Kind::Call(_)) => {
                    let registers = matches!(
                        lines.get(place).map(|line| &line.kind),
                        Some(Kind::Typed(Typed(Call::Registration(_))))
                    );
                    match answers.get(&place) {
                        Some(answer) => running.push((place, *answer)),
                        None if registers => running.push((place, usize::MAX)),
                        None => {}
                    }
                }
                Some(Kind::Delivered(_)) => {
                    if let Some((call, _)) = running.last() {
                        inside.entry(*call).or_default().push(place);
                    }
                }
                Some(_) | None => {}
            }
        }
    }
    inside
}

/// What a thread named `name` is to the replay, in a reader's process or
/// Core's, `calls_back` when callbacks run on it.
fn role(reader: bool, name: Option<&str>, calls_back: bool) -> Role {
    if !reader {
        return if name == Some(threads::CORE) {
            Role::Core
        } else {
            Role::World
        };
    }
    let worker = name.and_then(threads::worker_number);
    Role::Reader(match (name, worker) {
        (Some(threads::MAIN), _) => ReaderThread::Root,
        (Some(threads::REGISTRATIONS), _) => ReaderThread::Registration,
        (_, Some(worker)) => ReaderThread::Worker(worker),
        _ if calls_back => ReaderThread::Callbacks,
        _ => return Role::World,
    })
}

/// The role of a reader's log.
#[must_use]
pub const fn reader_role(id: LogId) -> Option<ReaderRole> {
    match id {
        LogId::Reader { role, .. } => Some(role),
        LogId::Guardian | LogId::Core { .. } => None,
    }
}

/// What a `take` line names.
#[must_use]
pub fn taken(kind: &Kind) -> Option<&Take> {
    if let Kind::Take(take) = kind {
        Some(take)
    } else {
        None
    }
}

/// A `send` line's hand-off content, as JSON text.
#[must_use]
pub fn hand_of(kind: &Kind) -> Option<&str> {
    if let Kind::Send(Sent::Hand { item: json, .. }) = kind {
        Some(json.text())
    } else {
        None
    }
}

#[cfg(test)]
mod tests;
