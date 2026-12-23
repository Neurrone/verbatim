//! The removal test of `docs/design/complete-recordings.md` (its fourth
//! step): each line of a real run's logs, taken out as if it had never been
//! written, is noticed. The log is refused, its replay misses, departs or says
//! something else, or it says that the recording ends where it did not say so
//! before. A line that nothing notices is one the replay goes on from by a
//! guess, unless it is of [`MAY_GO`].

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU64;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use serde_json::Value;
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{
    End, Exit, Kind, Line, Origin, Over, Part as Saved, Sent, StopWhy, Take, Unwritten,
};
use verbatim_recording::load::{Ending, Folder, Log, Numbered, load_sealed_log, start_points};
use verbatim_scenario_replay::parts::{Part, split};
use verbatim_scenario_replay::recording::{Process, Role, hand_of};
use verbatim_scenario_replay::report::{Verdict, verdict};
use verbatim_scenario_replay::world::SPOKEN;
use verbatim_scenario_replay::{Options, ReadersFrom, replay_with};

/// A line of a log, by its place, for [`MAY_GO`].
struct Of<'a> {
    log: &'a Log,
    process: &'a Process,
    place: usize,
}

impl Of<'_> {
    const fn kind(&self) -> &Kind {
        &self.numbered().line.kind
    }

    const fn numbered(&self) -> &Numbered {
        &self.log.lines.as_slice()[self.place]
    }

    /// Its thread's later lines, but for objects' references.
    fn later(&self) -> impl Iterator<Item = &Kind> {
        let th = self.numbered().line.th;
        let after = self.log.lines[self.place + 1..].iter();
        after
            .filter(move |line| line.line.th == th)
            .map(|line| &line.line.kind)
            .filter(|kind| !matches!(kind, Kind::Release(_) | Kind::Copy(_)))
    }

    /// Its thread's next line, with anything but objects' references.
    fn next(&self) -> Option<&Kind> {
        self.later().next()
    }

    /// Whether its step made nothing: its thread's next line, but for those
    /// that are no step's, begins another span or ends the thread's loop or log.
    fn made_nothing(&self) -> bool {
        let mut later = self.later().filter(|kind| {
            let outside = matches!(kind, Kind::Send(Sent::Hand { route, .. }) if route.outside());
            let apart = match kind {
                Kind::Key(_) | Kind::Checkpoint(_) => true,
                // What came of a synthesizer's process is written between Core's turns.
                Kind::Speech(speech) => ["host_started", "host_ended"].contains(&&*speech.what),
                _ => false,
            };
            !outside && !apart
        });
        later.next().is_none_or(begins)
    }

    /// Whether the replay runs nothing on its thread.
    fn not_run(&self) -> bool {
        let Origin::Thread(thread) = self.numbered().line.th else {
            return false;
        };
        self.process.threads[&thread].role == Role::World
    }

    /// Whether it opens the first span held whole of a thread that began before its
    /// log did: without it, what it opened is read as begun before the log.
    fn opens_the_first(&self) -> bool {
        let th = self.numbered().line.th;
        let first = self.log.lacks.map(|lacks| lacks.first);
        let opens =
            |kind: &Kind| begins(kind) || matches!(kind, Kind::Checkpoint(_) | Kind::Thread(_));
        first.is_some_and(|first| {
            let own = |line: &&Numbered| line.line.th == th && line.n >= first;
            let mut own = self.log.lines.iter().filter(own);
            let opener = own.find(|line| opens(&line.line.kind));
            begins(self.kind()) && opener.is_some_and(|line| line.n == self.numbered().n)
        })
    }

    /// Whether it ends an utterance after which another is heard, but for one that a log
    /// begun in mid-run has nobody say: what was said before it began is known to no
    /// replay.
    fn ends_before_another(&self) -> bool {
        let Kind::Speech(end) = self.kind() else {
            return false;
        };
        let started = |line: &Numbered| {
            line.n > self.numbered().n
                && matches!(&line.line.kind, Kind::Speech(speech) if speech.what == "start")
        };
        let value = |text: &str| serde_json::from_str::<Value>(text).unwrap_or_default();
        let utterance = value(end.item.text())["utterance"].clone();
        let says = |line: &Numbered| {
            hand_of(&line.line.kind)
                .is_some_and(|hand| value(hand).pointer(SPOKEN) == Some(&utterance))
        };
        let mut before = self.log.lines[..self.place].iter();
        matches!(end.what.as_str(), "end" | "cut" | "failed")
            && (self.log.lacks.is_none() || before.any(says))
            && self.log.lines.iter().any(started)
    }

    /// Whether it takes the last hand-off taken of those its sender made on one
    /// route: what follows it, if anything, waits still.
    fn last_taken(&self) -> bool {
        let Kind::Take(Take::Line(taken)) = self.kind() else {
            return false;
        };
        let queue = |number: NonZeroU64| {
            let sent = self.log.lines.iter().find(|line| line.n == number)?;
            match &sent.line.kind {
                Kind::Send(Sent::Hand { route, .. }) => Some((sent.line.th, Some(*route), None)),
                Kind::Receive(receive) => Some((sent.line.th, None, Some(receive.at.pipe))),
                _ => None,
            }
        };
        let of = queue(*taken);
        let later = |line: &Numbered| match line.line.kind {
            Kind::Take(Take::Line(number)) => number > *taken && queue(number) == of,
            _ => false,
        };
        !self.log.lines.iter().any(later)
    }
}

/// Whether a line of `kind` begins a span, or ends its thread's loop or log.
const fn begins(kind: &Kind) -> bool {
    match kind {
        Kind::Delivered(delivered) => delivered.inside.is_none(),
        _ => matches!(
            kind,
            Kind::Take(_)
                | Kind::Receive(_)
                | Kind::Halt(_)
                | Kind::Unwritten(Unwritten::Completing { .. })
                | Kind::Over(_)
                | Kind::Stopped(_)
        ),
    }
}

/// Whether a line is one of an entry's of [`MAY_GO`].
type Is = fn(&Of) -> bool;

/// The lines that may go unnoticed, each by why nothing depends on it
/// (`docs/design/complete-recordings.md`, "Lines that may go unnoticed").
const MAY_GO: [(&str, Is); 12] = [
    ("a reference's copy or release", |of| {
        matches!(of.kind(), Kind::Copy(_) | Kind::Release(_))
    }),
    (
        "speech's, audio's and the guardian's own, but an utterance's end or a sound",
        |of| {
            let guards = matches!(of.kind(), Kind::Generation(_) | Kind::Exit(_));
            let speaks = matches!(
                of.kind(),
                Kind::Speech(_) | Kind::Synth(_) | Kind::Device(_) | Kind::Pass(_)
            );
            let sounds = matches!(of.kind(), Kind::Speech(speech) if speech.what == "sound");
            guards || speaks && !sounds && !of.ends_before_another()
        },
    ),
    ("the end of a loop that its channel's close ends", |of| {
        matches!(of.kind(), Kind::Over(Over::Ended))
    }),
    ("the end of a thread of Windows' last callback", |of| {
        matches!(of.kind(), Kind::Ended(_)) && of.next().is_none()
    }),
    (
        "a reading, or the last call's answer, on a thread not replayed",
        |of| {
            let holds_it = |kind| begins(kind) || matches!(kind, Kind::Typed(_));
            let last = || !of.later().any(holds_it);
            let reads = matches!(of.kind(), Kind::Clock(_));
            of.not_run() && (reads || matches!(of.kind(), Kind::Returned(_)) && last())
        },
    ),
    (
        "the first opener of a thread begun before its log, in mid-run",
        |of| of.opens_the_first(),
    ),
    (
        "what nobody took, sent from outside a turn or read of a pipe",
        |of| {
            let number = of.numbered().n;
            let takes = |line: &Numbered| matches!(line.line.kind, Kind::Take(Take::Line(taken)) if taken == number);
            let outside = match of.kind() {
                Kind::Send(Sent::Hand { route, .. }) => route.outside() || of.not_run(),
                Kind::Receive(_) => of.not_run(),
                _ => false,
            };
            outside && !of.log.lines.iter().any(takes)
        },
    ),
    (
        "its sender's last hand-off taken, whose step made nothing",
        |of| of.last_taken() && (of.not_run() || of.made_nothing()),
    ),
    ("its pipe's last message, whose step made nothing", |of| {
        let Kind::Receive(read) = of.kind() else {
            return false;
        };
        let number = of.numbered().n;
        let later = |line: &Numbered| {
            line.n > number
                && matches!(&line.line.kind, Kind::Receive(receive) if receive.at.pipe == read.at.pipe)
        };
        of.made_nothing() && !of.log.lines.iter().any(later)
    }),
    ("a failed write, whose step made nothing more", |of| {
        matches!(of.kind(), Kind::Unwritten(Unwritten::Sending { .. }))
            && matches!(of.next(), Some(Kind::Halt(_)))
    }),
    (
        "that a process quit, where its exit code does not say so",
        |of| {
            let clean = Ending::Finalized {
                exit: Exit::Code(0),
            };
            let quits = matches!(of.kind(), Kind::Stopped(stopped) if stopped.why == StopWhy::Quit);
            quits && of.log.ending != clean
        },
    ),
    (
        "a panic with nothing after it, in a process that never quit",
        |of| {
            let quits = |line: &Numbered| matches!(line.line.kind, Kind::Stopped(_));
            matches!(of.kind(), Kind::Panic(_))
                && of.next().is_none()
                && !of.log.lines.iter().any(quits)
        },
    ),
];

/// Moves a reference to a line as the line numbered `gone` goes: one past it is
/// numbered one less, and `gone` itself is no line's.
fn renumber(number: &mut NonZeroU64, gone: NonZeroU64) {
    if *number == gone {
        *number = NonZeroU64::MAX;
    } else if *number > gone {
        *number = NonZeroU64::new(number.get() - 1).expect("one past the first");
    }
}

/// `log`'s lines without the one at `place`, each number that names a line
/// moved with it.
fn without(log: &Log, place: usize) -> Vec<Line> {
    let gone = log.lines[place].n;
    let mut lines: Vec<Line> = log.lines.iter().map(|line| line.line.clone()).collect();
    lines.remove(place);
    for line in &mut lines {
        let named = match &mut line.kind {
            Kind::Take(Take::Line(sent)) => Some(sent),
            Kind::Returned(returned) => Some(&mut returned.call),
            Kind::Answer(answer) => Some(&mut answer.call),
            Kind::Ended(ended) => Some(&mut ended.delivered),
            Kind::Delivered(delivered) => delivered.inside.as_mut(),
            Kind::Panic(panic) => panic.input.as_mut(),
            Kind::Checkpoint(checkpoint) => match &mut checkpoint.part {
                Saved::Worker { root, .. } | Saved::Registrations { root, .. } => Some(root),
                Saved::Root { .. } => None,
            },
            _ => None,
        };
        if let Some(named) = named {
            renumber(named, gone);
        }
    }
    lines
}

/// What the replays of a run's Cores list, once each says what the run said
/// with no miss: the departures, and where a thread's recording ends.
#[derive(Debug, Default)]
struct Listed {
    departures: Vec<String>,
    notes: Vec<String>,
}

/// The replay of every Core of `whole`, from `core_from`, or why one differs.
fn replayed(whole: Folder, core_from: Option<NonZeroU64>) -> Result<Listed, String> {
    let split = split(whole).map_err(|error| error.to_string())?;
    if let Some(coreless) = split.coreless.first() {
        return Err(coreless.to_string());
    }
    let mut listed = Listed::default();
    for part in split.parts {
        let options = Options {
            core_from,
            readers_from: ReadersFrom::Oldest,
            ..Options::default()
        };
        let replayed = replay_with(part, options).map_err(|error| error.to_string())?;
        if let Verdict::Differs(why) = verdict(&replayed) {
            return Err(why);
        }
        listed.departures.extend(replayed.judge.departures);
        let notes = replayed.judge.notes.iter().map(ToString::to_string);
        listed.notes.extend(notes);
    }
    Ok(listed)
}

/// A run, with what its replays list as it is.
struct Run<'a> {
    whole: &'a Folder,
    core_from: Option<NonZeroU64>,
    notes: Vec<String>,
}

impl Run<'_> {
    /// Whether anything notices that the line at `place` of the log at `at` is
    /// gone.
    fn notices(&self, (at, place): (usize, usize)) -> bool {
        let log = &self.whole.logs[at];
        let blobs = log.blobs.iter();
        let blobs: BTreeMap<_, _> = blobs.map(|(hash, bytes)| (*hash, bytes.to_vec())).collect();
        let lines = without(log, place);
        let Ok(log) = load_sealed_log(log.id, log.header.clone(), log.lacks, lines, &blobs) else {
            return true;
        };
        // A part that its root part names is needed where a replay starts there,
        // which refuses one whose checkpoint is not whole.
        if start_points(&log).len() < start_points(&self.whole.logs[at]).len() {
            return true;
        }
        let mut whole = self.whole.clone();
        whole.logs[at] = log;
        replayed(whole, self.core_from).map_or(true, |found| {
            let ends = found.notes.iter().any(|note| !self.notes.contains(note));
            ends || !found.departures.is_empty()
        })
    }

    /// Those of `places` that nothing notices the lack of, tried on every
    /// processor.
    fn unnoticed(&self, places: &[(usize, usize)]) -> BTreeSet<(usize, usize)> {
        let next = AtomicUsize::new(0);
        let one = || {
            let mut unnoticed = Vec::new();
            while let Some(at) = places.get(next.fetch_add(1, Ordering::Relaxed)) {
                if !self.notices(*at) {
                    unnoticed.push(*at);
                }
            }
            unnoticed
        };
        std::thread::scope(|scope| {
            let threads = std::thread::available_parallelism().map_or(1, usize::from);
            let each: Vec<_> = (0..threads).map(|_| scope.spawn(one)).collect();
            let each = each.into_iter();
            each.flat_map(|each| each.join().expect("a replay"))
                .collect()
        })
    }
}

/// The fewest lines a run is tried by, so that one hardly recorded does not
/// pass: the smallest of those here gives 33.
const FEWEST: usize = 20;

/// Holds that each of `places` in `whole`, replayed from `core_from`, is
/// noticed once it is gone, but for [`MAY_GO`]'s.
fn hold(whole: &Folder, core_from: Option<NonZeroU64>, places: &[(usize, usize)]) {
    assert!(places.len() >= FEWEST, "only {} lines", places.len());
    let begins = Instant::now();
    let sound = replayed(whole.clone(), core_from).expect("the run replays");
    assert_eq!(sound.departures, Vec::<String>::new());
    let run = Run {
        whole,
        core_from,
        notes: sound.notes,
    };
    let unnoticed = run.unnoticed(places);
    eprintln!(
        "{} lines gone, one at a time, {} unnoticed, in {:?}",
        places.len(),
        unnoticed.len(),
        begins.elapsed()
    );
    let logs = whole.logs.iter();
    let processes: Vec<Process> = logs.map(|log| Process::of(log.clone())).collect();
    let mut guessed = Vec::new();
    let mut may_go = BTreeMap::<&str, (usize, usize)>::new();
    for (at, place) in places {
        let of = Of {
            log: &whole.logs[*at],
            process: &processes[*at],
            place: *place,
        };
        let gone = unnoticed.contains(&(*at, *place));
        let of_these = MAY_GO.iter().find(|(_, is)| is(&of));
        if let Some((why, _)) = of_these {
            let (goes, all) = may_go.entry(why).or_default();
            *goes += usize::from(gone);
            *all += 1;
        } else if gone {
            guessed.push(format!(
                "{}, line {}: {:?}",
                of.log.id,
                of.numbered().n,
                of.kind()
            ));
        }
    }
    eprintln!("may go, of how many: {may_go:?}");
    assert!(guessed.is_empty(), "nothing notices it gone: {guessed:#?}");
}

/// Each line of the recorded run `whole` is noticed once it is gone.
///
/// # Panics
///
/// At those that are not, or where the run holds no Core's log or no reader's.
pub fn each_line_is_missed(whole: &Folder) {
    let core = |log: &Log| matches!(log.id, LogId::Core { .. });
    let reader = |log: &Log| matches!(log.id, LogId::Reader { .. });
    assert!(whole.logs.iter().any(core) && whole.logs.iter().any(reader));
    let logs = whole.logs.iter().enumerate();
    let places = logs.flat_map(|(at, log)| (0..log.lines.len()).map(move |place| (at, place)));
    hold(whole, None, &places.collect::<Vec<_>>());
}

/// A line's form: its kind, and which of its kind's own: a call's name, a
/// part's, or the first field of its content.
fn form(line: &Line) -> String {
    let text = line.text().expect("a line's text");
    let content: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    let content = &content[line.kind.key()];
    let own = content.get("part").unwrap_or(content);
    let own = match own {
        serde_json::Value::Object(fields) => fields.keys().next().cloned(),
        serde_json::Value::Array(call) => call[0].as_str().map(str::to_owned),
        own => own.as_str().map(str::to_owned),
    };
    format!("{} {}", line.kind.name(), own.unwrap_or_default())
}

/// One line of each form that the dump `part` holds is noticed once it is
/// gone, in the logs whose rings hold their processes' starts, each ended as
/// the finalizing ends one.
///
/// # Panics
///
/// At those that are not.
pub fn each_form_is_missed(part: &Part, core_from: Option<NonZeroU64>) {
    let mut whole = Folder {
        logs: part.logs().cloned().collect(),
    };
    let mut forms = BTreeMap::new();
    for (at, log) in whole.logs.iter_mut().enumerate() {
        let last = log.lines.last().expect("a line");
        let held = usize::try_from(last.n.get()) == Ok(log.lines.len());
        if !held || log.id == LogId::Guardian {
            continue;
        }
        let end = Numbered {
            n: last.n.checked_add(1).expect("a number"),
            line: Line {
                p: log.id,
                th: Origin::Finalizer,
                t: last.line.t,
                kind: Kind::End(End {
                    exit: Exit::Unknown,
                }),
            },
        };
        log.lines.push(end);
        log.ending = Ending::Finalized {
            exit: Exit::Unknown,
        };
        for (place, line) in log.lines.iter().enumerate() {
            forms.entry(form(&line.line)).or_insert((at, place));
        }
    }
    eprintln!("{:?}", forms.keys().collect::<Vec<_>>());
    hold(&whole, core_from, &forms.into_values().collect::<Vec<_>>());
}

/// One line of each form that the recording `whole`, begun in mid-run, holds
/// after its processes' first start points is noticed once it is gone.
///
/// # Panics
///
/// At those that are not, or where a log has no start.
pub fn each_form_is_missed_after_its_start(whole: &Folder) {
    let mut forms = BTreeMap::new();
    let mut core_from = None;
    for (at, log) in whole.logs.iter().enumerate() {
        if log.id == LogId::Guardian {
            continue;
        }
        let first = log.lacks.map(|_| start_points(log)[0]);
        if matches!(log.id, LogId::Core { .. }) {
            core_from = first;
        }
        // Its other threads' parts follow its root's, up to the next root's.
        let root = first.map_or(0, |first| log.lines.partition_point(|line| line.n < first));
        let part = |line: &Numbered| match &line.line.kind {
            Kind::Checkpoint(checkpoint) => Some(matches!(checkpoint.part, Saved::Root { .. })),
            _ => None,
        };
        let after = log.lines.iter().enumerate().skip(root + 1);
        let own = after.take_while(|(_, line)| part(line) != Some(true));
        let last = own.filter(|(_, line)| part(line).is_some()).last();
        let from = last.map_or(root, |(place, _)| place);
        for (place, line) in log.lines.iter().enumerate().skip(from) {
            forms.entry(form(&line.line)).or_insert((at, place));
        }
    }
    hold(whole, core_from, &forms.into_values().collect::<Vec<_>>());
}
