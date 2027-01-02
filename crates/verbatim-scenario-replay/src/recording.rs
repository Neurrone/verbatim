//! A loaded recording, indexed for the replay: each process's lines, its
//! threads' lines in order, and the turns the replay steps its reducers at.

use std::collections::{BTreeMap, HashMap};
use std::num::NonZeroU64;
use std::sync::Arc;

use verbatim_recording::blob::Hash;
use verbatim_recording::ids::{LogId, PipePlace, ReaderRole, ThreadNo};
use verbatim_recording::line::{
    Checkpoint, Kind, Line, Origin, Panic, Part, Profile, Sent, Take, Typed,
};
use verbatim_recording::load::Lacks;
use verbatim_recording::threads;
use verbatim_speech::SpeechSequence;

use crate::parts;

/// What one thread of a process is to the replay: one of the threads it
/// runs again, or one whose hand-offs it takes from the recording.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Core's thread, which runs its reducer.
    Core,
    /// Speech's thread, which runs the speech reducer.
    Speech,
    /// The thread of a piece of held work.
    HeldWork,
    /// One of a reader's.
    Reader(ReaderThread),
    /// Any other: the audio side's, a launch's, an exit wait's, the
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

/// One thread's lines.
#[derive(Debug)]
pub struct Thread {
    /// Its name, as its `thread` line gives it.
    pub name: Option<String>,
    /// What it is to the replay. One that is [`Role::World`] and yet wrote what only a
    /// replayed thread writes is a miss ([`Process::unknown_threads`]).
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
    /// The place of its `receive` of each message, by the message's place on its pipe.
    received: HashMap<PipePlace, usize>,
    /// The place of its `send` of each message.
    sent: HashMap<PipePlace, usize>,
    /// Of each line, the place of the line that begins the span holding it
    /// ([`Process::began`]).
    began: Vec<Option<usize>>,
    /// Its threads.
    pub threads: BTreeMap<ThreadNo, Thread>,
    /// The place of the `panic` line of each callback that panicked, by its
    /// `delivered` line's place.
    dropped: HashMap<usize, usize>,
    /// The blobs its lines name, by hash, as the loader read them from the
    /// recording's blob store.
    pub blobs: BTreeMap<Hash, Arc<[u8]>>,
    /// The performance counter's frequency, as its header gives it.
    pub frequency: NonZeroU64,
    /// The profile of the build that wrote it, from the same.
    pub profile: Profile,
    /// What the log lacks after its process's first lines.
    lacks: Option<Lacks>,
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
            (
                log.id,
                (log.header.frequency, log.header.profile),
                log.lacks,
            ),
            log.lines.into_iter().map(|n| (n.n.get(), n.line)),
        );
        process.blobs = log.blobs;
        process
    }

    /// The place of the first line after what the log lacks, where it does not
    /// hold every line from its process's start: a dump's window, or a
    /// recording begun in mid-run.
    #[must_use]
    pub fn window_start(&self) -> Option<usize> {
        let first = self.lacks?.first.get();
        Some(self.numbers.partition_point(|number| *number < first))
    }

    /// The place of the line numbered `number`.
    #[must_use]
    pub fn place(&self, number: u64) -> Option<usize> {
        self.by_number.get(&number).copied()
    }

    /// Whether a line of `kind` is of a call that no replayed code makes, or its
    /// answer.
    #[must_use]
    pub fn is_outside(&self, kind: &Kind) -> bool {
        let call = if let Kind::Returned(returned) = kind {
            let place = self.place(returned.call.get());
            place.and_then(|place| Some(&self.lines.get(place)?.kind))
        } else {
            Some(kind)
        };
        matches!(call, Some(Kind::Typed(Typed(call))) if call.is_outside())
    }

    /// The place of its `receive` of the message at `at`.
    #[must_use]
    pub fn received(&self, at: PipePlace) -> Option<usize> {
        self.received.get(&at).copied()
    }

    /// The place of its `send` of the message at `at`.
    #[must_use]
    pub fn sent(&self, at: PipePlace) -> Option<usize> {
        self.sent.get(&at).copied()
    }

    /// The place of the line that begins the turn holding the line at
    /// `place`: its thread's last at or before it that begins one, or the
    /// thread's own first line, its `thread` line; none when the log lost it,
    /// as a dump's window does. A line on no thread is its own. A part ends
    /// its thread's turn before it, since it is written between two turns:
    /// what the thread writes after it, before its next input, as a shell's
    /// wait may, is of no turn before a start point there, so it is checked
    /// as a replayed turn's lines are (Claude, 2026-12-21).
    #[must_use]
    pub fn began(&self, place: usize) -> Option<usize> {
        self.began.get(place).copied().unwrap_or(Some(place))
    }

    /// The place of the panic that dropped the event of the callback whose
    /// `delivered` line is at `delivered`, if one did.
    #[must_use]
    pub fn dropped(&self, delivered: usize) -> Option<usize> {
        self.dropped.get(&delivered).copied()
    }

    /// The number of the input line of `panic`, where the log neither holds that line
    /// nor lacks it before its window: whether it is a callback's cannot be told.
    #[must_use]
    pub fn unheld_input(&self, panic: &Panic) -> Option<NonZeroU64> {
        let input = panic.input?;
        let lacked = self.lacks.is_some_and(|lacks| {
            let since = input.get().checked_sub(lacks.first.get());
            since.is_some_and(|since| since < lacks.count)
        });
        (self.place(input.get()).is_none() && !lacked).then_some(input)
    }

    /// Whether the line at `place` is one of a callback whose event a panic dropped
    /// ([`Process::dropped`]). A turn that panicked otherwise is none: the replay runs
    /// it up to its panic.
    #[must_use]
    pub fn in_dropped(&self, place: usize) -> bool {
        let thread = self.thread_of(place);
        let mut dropped = self.dropped.iter();
        dropped.any(|(delivered, panic)| {
            (*delivered..*panic).contains(&place) && self.thread_of(*delivered) == thread
        })
    }

    /// Whether the line at `place` begins a turn of its thread
    /// ([`Kind::opens_a_turn`]).
    #[must_use]
    pub fn begins_turn_at(&self, place: usize) -> bool {
        let line = self.lines.get(place);
        line.is_some_and(|line| line.kind.opens_a_turn())
    }

    /// Whether the line at `place` begins a span ([`begins_span`]).
    #[must_use]
    pub fn begins_span(&self, place: usize) -> bool {
        let line = self.lines.get(place);
        line.is_some_and(|line| begins_span(&line.kind))
    }

    /// The line at `place`, by its number in its log and its kind.
    #[must_use]
    pub fn describe(&self, place: usize) -> String {
        let number = self.numbers.get(place);
        let number = number.map_or_else(|| format!("place {place}"), |n| format!("line {n}"));
        let kind = self.lines.get(place).map(|line| &line.kind);
        format!("{number}, {kind:?}")
    }

    /// The thread of the line at `place`.
    #[must_use]
    pub fn thread_of(&self, place: usize) -> Option<ThreadNo> {
        match self.lines.get(place)?.th {
            Origin::Thread(thread) => Some(thread),
            Origin::Finalizer => None,
        }
    }

    /// The first thread whose role is `role`.
    #[must_use]
    pub fn thread_as(&self, role: Role) -> Option<ThreadNo> {
        let mut threads = self.threads.iter();
        let found = threads.find(|(_, thread)| thread.role == role);
        found.map(|(number, _)| *number)
    }

    /// Each thread that the replay does not run, by its name, though it wrote a line
    /// that only the threads it runs write: a `take`, a `clock` or an `over`. A line of
    /// a span that began before the log tells nothing, since the line that says the
    /// thread is one callbacks run on may be lost.
    pub(crate) fn unknown_threads(&self) -> impl Iterator<Item = String> {
        let world = self.threads.values().filter(|it| it.role == Role::World);
        world.filter_map(|thread| {
            let replayed = |place: &&usize| {
                let kind = self.lines.get(**place).map(|line| &line.kind);
                matches!(kind, Some(Kind::Take(_) | Kind::Clock(_) | Kind::Over(_)))
                    && self.began(**place).is_some()
            };
            let place = thread.lines.iter().find(replayed)?;
            let name = thread.name.as_ref();
            let name = name.map_or_else(|| "with no name".to_owned(), |name| format!("{name:?}"));
            Some(format!(
                "its thread {name} was not replayed, since the replay does not know it, though it \
                 wrote what only a replayed thread writes: {}",
                self.describe(*place)
            ))
        })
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

/// Whether a line of this kind begins what its thread does up to its next such
/// line: a turn, its start, or a part of its state, which is written only between
/// two turns.
const fn begins_span(kind: &Kind) -> bool {
    kind.opens_a_turn() || matches!(kind, Kind::Thread(_) | Kind::Checkpoint(_))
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
    /// Core's settings could not be read back from its log.
    Settings(String),
    /// Core's log holds no line of the number its start was asked at.
    NoStart(NonZeroU64),
}

impl std::fmt::Display for Unloaded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoCore => f.write_str("Core's log holds no line of Core's thread"),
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
}

/// Indexes one log's lines.
fn index(
    (id, (frequency, profile), lacks): (LogId, (NonZeroU64, Profile), Option<Lacks>),
    numbered: impl Iterator<Item = (u64, Line)>,
) -> Process {
    let held = numbered.size_hint().0;
    let mut lines = Vec::with_capacity(held);
    let mut numbers = Vec::with_capacity(held);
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
    let mut dropped = HashMap::new();
    let mut process = Process {
        id,
        lines: Vec::new(),
        numbers,
        by_number,
        received: HashMap::new(),
        sent: HashMap::new(),
        began: Vec::with_capacity(lines.len()),
        threads: BTreeMap::new(),
        dropped: HashMap::new(),
        blobs: BTreeMap::new(),
        frequency,
        profile,
        lacks,
    };
    // Where the span each thread is in began.
    let mut spans: HashMap<ThreadNo, usize> = HashMap::new();
    for (place, line) in lines.iter().enumerate() {
        if let Kind::Receive(receive) = &line.kind {
            process.received.entry(receive.at).or_insert(place);
        }
        if let Kind::Send(Sent::Pipe(at)) = &line.kind {
            process.sent.entry(*at).or_insert(place);
        }
        process.began.push(match line.th {
            Origin::Thread(thread) if begins_span(&line.kind) => {
                spans.insert(thread, place);
                Some(place)
            }
            Origin::Thread(thread) => spans.get(&thread).copied(),
            Origin::Finalizer => Some(place),
        });
        // Its input line may be a turn's too, which the replay runs. One not held is
        // `Process::unheld_input`'s to tell.
        if let Kind::Panic(panic) = &line.kind
            && let Some(input) = panic.input.and_then(|input| process.place(input.get()))
            && matches!(
                lines.get(input).map(|line| &line.kind),
                Some(Kind::Delivered(_))
            )
        {
            dropped.insert(input, place);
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
    process.lines = lines;
    process.threads = threads;
    process.dropped = dropped;
    process
}

/// What a thread named `name` is to the replay, in a reader's process or
/// Core's, `calls_back` when callbacks run on it, as on a thread of Windows'
/// own, which has none of these names.
fn role(reader: bool, name: Option<&str>, calls_back: bool) -> Role {
    if !reader {
        return match name {
            Some(threads::CORE) => Role::Core,
            Some(threads::SPEECH) => Role::Speech,
            Some(threads::HELD_WORK) => Role::HeldWork,
            Some(_) | None => Role::World,
        };
    }
    let worker = name.and_then(threads::worker_number);
    Role::Reader(match (name, worker) {
        (Some(threads::MAIN), _) => ReaderThread::Root,
        (Some(threads::REGISTRATIONS), _) => ReaderThread::Registration,
        (Some(threads::EVENTS), _) => ReaderThread::Callbacks,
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

/// How a hand-off to speech that says an utterance begins, by the name
/// [`FromCore`](verbatim_speech::reducer::FromCore) gives it.
const SAY: &str = r#"{"Say":"#;

/// The utterance that a line hands speech, as speech's own type reads it back; none
/// for a line that hands on anything else.
///
/// # Errors
///
/// What it hands on does not read back as an utterance.
pub(crate) fn utterance_of(kind: &Kind) -> Option<serde_json::Result<SpeechSequence>> {
    /// Of an utterance, its sequence alone is read.
    #[derive(serde::Deserialize)]
    enum Handed {
        Say { sequence: SpeechSequence },
    }
    let hand = hand_of(kind).filter(|hand| hand.starts_with(SAY))?;
    Some(serde_json::from_str(hand).map(|Handed::Say { sequence }| sequence))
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
