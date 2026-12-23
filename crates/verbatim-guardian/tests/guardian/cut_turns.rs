//! Core replayed from a dump cut in the middle of one of its turns
//! (`docs/design/replay-by-types.md`, "Where a thread's log ends"): the
//! replayed Core stops at the clock read or call the cut took away, and is
//! judged only on what the turn finished before it. Each cut is a real
//! dump's logs, ended at the time of such a line.

use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::num::{NonZeroU64, NonZeroUsize};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use verbatim_control::client::Client;
use verbatim_control::protocol::Request;
use verbatim_process::guardian::job::{Access, ProcessHandle};
use verbatim_recording::ids::{LogId, ReaderRole};
use verbatim_recording::line::{Kind, Take};
use verbatim_scenario_replay::parts::{Part, split};
use verbatim_scenario_replay::recording::{Process, ReaderThread, Role, hand_of, reader_role};
use verbatim_scenario_replay::{Options, Replayed, replay_with};
use verbatim_windows_calls::api::{Asked, Call, ProcessCall, Registration};

use super::dumps::{Loaded, ask, cut, dump, load};
use super::low::launched_after;
use super::recorded::loaded;
use super::{Guardian, Names, quit};

/// How many times Core is asked whether it is idle before each dump.
const ASKS: usize = 20;

/// How long dumps are taken for, until one holds what a test cuts: about
/// five times the second or two it takes, and short enough that the test's
/// replays after it end within its limit (`desktop.rs`).
const DUMPS_FOR: Duration = Duration::from_secs(5);

/// The number of a harness's key that is never sent.
const NEVER: u64 = 1;

/// A cut in the middle of a turn of Core's.
#[derive(Debug)]
struct Cut {
    /// The number of the turn's `take`.
    turn: NonZeroU64,
    /// The time of the turn's clock read or call the cut takes away.
    at: u64,
    /// Whether Core owed an answer to an `AwaitIdle` as the turn began.
    owing: bool,
    /// Whether the turn took a child's exit.
    exit: bool,
    /// Whether the turn finished a step before the cut. One that did not
    /// dropped nothing, however it is broken.
    stepped: bool,
}

/// A turn of Core's, as its log holds it.
struct Turn {
    /// The number of its `take`.
    number: NonZeroU64,
    /// When it began.
    began: u64,
    /// As [`Cut::owing`].
    owing: bool,
    /// As [`Cut::exit`].
    exit: bool,
    /// The places of its clock reads and calls.
    reads: Vec<usize>,
}

impl Turn {
    /// The cut that takes away its first clock read or call later than it
    /// began; none where it makes none.
    fn cut(&self, core: &Process) -> Option<Cut> {
        let mut times = self.reads.iter().map(|read| core.lines[*read].t);
        let at = times.find(|at| *at > self.began)?;
        Some(Cut {
            turn: self.number,
            at,
            owing: self.owing,
            exit: self.exit,
            stepped: !self.exit || self.stepped_by(core, at),
        })
    }

    /// Whether this turn, which took a child's exit, finished a step before
    /// `at`. A turn's first step has the time of its `take`, so in any other
    /// turn these tests make, what comes later than that follows a step; a
    /// menu opened or a fault injected by the control plane calls Windows
    /// with no step, and no test here asks for either. Core's shell reads an
    /// exit's code, by three calls, before it steps the exit, so a cut there
    /// follows a step only where Core's timer was due as the turn began and
    /// its step came first: the exit's step, the turn's second, then reads
    /// the clock as its next line.
    fn stepped_by(&self, core: &Process, at: u64) -> bool {
        let reads_code = |read: &usize| {
            matches!(&core.lines[*read].kind, Kind::Typed(typed)
                if matches!(typed.0, Call::Process(ProcessCall::ExitCode { .. })))
        };
        let last = self.reads.iter().position(reads_code);
        let last = last.expect("the read of the exit's code");
        let answer = answer_of(core, self.reads[last]).expect("the exit's code");
        let next = self.reads.get(last + 1);
        core.lines[answer].t < at
            || last > 2
            || next.is_some_and(|next| matches!(core.lines[*next].kind, Kind::Clock(_)))
    }
}

/// The place of the answer to the call at `place` of `log`, where it has one.
fn answer_of(log: &Process, place: usize) -> Option<usize> {
    let call = log.numbers[place];
    log.lines.iter().position(|line| match &line.kind {
        Kind::Returned(returned) => returned.call.get() == call,
        Kind::Answer(answer) => answer.call.get() == call,
        _ => false,
    })
}

/// Each log of the dump `whole`, indexed.
fn processes(whole: &Loaded) -> Vec<Process> {
    let logs = whole.part.logs().cloned();
    logs.map(Process::of).collect()
}

/// Each cut of a turn of Core's ([`Turn::cut`]) that began with a child
/// launched whose pipe's end and exit Core had not taken, so that Core holds
/// an open pipe to drop. A pipe that ended is an item Core takes, in a turn
/// of its own before the child's exit, and Core closes the pipe there; no
/// line says that Core closed the pipe of a child it judged dead, only that
/// the child exited.
/// The last turn, which the dump itself may have cut, is left out.
/// `answered` are the numbers of the lines of the turns Core answered in.
fn cuts(processes: &[Process], answered: &[u64]) -> Vec<Cut> {
    let mut logs = processes.iter();
    let core = logs.find(|log| matches!(log.id, LogId::Core { .. }));
    let core = core.expect("Core's log");
    let mut found = Vec::new();
    let threads = core.threads.values();
    let mut threads = threads.filter(|thread| thread.role == Role::Core);
    let thread = threads.next().expect("Core's thread");
    let (mut children, mut asked) = (BTreeSet::new(), 0_usize);
    let mut turn: Option<Turn> = None;
    for place in thread.lines.iter().copied() {
        let line = &core.lines[place];
        match &line.kind {
            Kind::Take(take) => {
                found.extend(turn.take().and_then(|turn| turn.cut(core)));
                let number = NonZeroU64::new(core.numbers[place]).expect("a line's number");
                let before = answered.iter().filter(|at| **at < number.get()).count();
                let item = match take {
                    Take::Line(sent) => core
                        .place(sent.get())
                        .and_then(|sent| hand_of(&core.lines[sent].kind)),
                    Take::Key { .. }
                    | Take::Pass { .. }
                    | Take::Off { .. }
                    | Take::Timer { .. } => None,
                };
                let item: serde_json::Value = item.map_or(serde_json::Value::Null, |item| {
                    serde_json::from_str(item).expect("an item's JSON")
                });
                let exited = item["Exited"].as_u64();
                if !children.is_empty() {
                    turn = Some(Turn {
                        number,
                        began: line.t,
                        owing: asked > before,
                        exit: exited.is_some(),
                        reads: Vec::new(),
                    });
                }
                children.extend(item["Launched"][0].as_u64());
                for ended in [item["Ended"].as_u64(), exited].into_iter().flatten() {
                    children.remove(&ended);
                }
                asked += usize::from(!item["Control"]["AwaitIdle"].is_null());
            }
            Kind::Typed(_) | Kind::Clock(_) => {
                if let Some(turn) = &mut turn {
                    turn.reads.push(place);
                }
            }
            _ => {}
        }
    }
    found
}

/// Replays `loaded` as `options` say, from where the loader starts Core.
fn replayed(loaded: Loaded, options: Options) -> Replayed {
    let core_from = loaded.core_from;
    let options = Options {
        core_from,
        ..options
    };
    replay_with(loaded.part, options).expect("the dump replays")
}

/// What `loaded` misses with Core broken on purpose in its turn at the line
/// numbered `turn`: a child's open pipe dropped in the turn's first step.
/// None where the turn began with work of Core's under way, which leaves no
/// copy to drop.
fn broken_in(loaded: Loaded, turn: NonZeroU64) -> Option<Vec<String>> {
    let options = Options {
        drop_pipes_at: Some(turn),
        ..Options::default()
    };
    let misses = replayed(loaded, options).judge.misses;
    let refused = |miss: &String| miss.contains("could not be broken");
    (!misses.iter().any(refused)).then_some(misses)
}

/// A dump of Core as it owes an answer to an `AwaitIdle` for a harness's key
/// that never comes, with what the whole dump replays to and its cuts: among
/// them one with that answer owed, and one after a step of a turn that can
/// be broken ([`broken_in`]).
struct Dumped {
    folder: PathBuf,
    whole: Replayed,
    cuts: Vec<Cut>,
}

/// A client of Core's control pipe, connected as soon as Core serves it,
/// before Core has read the focus its listener reports as it starts.
fn earliest(names: &Names) -> Client {
    let until = Instant::now() + DUMPS_FOR;
    loop {
        match Client::connect_pipe_named(&names.control) {
            Ok(client) => return client,
            // Core has not made it yet.
            Err(error) if error.kind() == ErrorKind::NotFound && Instant::now() < until => {
                std::thread::yield_now();
            }
            Err(error) => panic!("Core's control pipe: {error}"),
        }
    }
}

/// Takes dumps of a Core asked, on another client, to answer once a key
/// never sent was handled, until one holds the cuts [`Dumped`] names, or the
/// bound passes: asked as Core starts, the answer is owed over the turns that
/// read the first focus. Whether a turn can be broken depends only on what
/// came before it, so the whole dump says it of each cut.
fn dumped(guardian: &mut Guardian, names: &Names) -> Dumped {
    let mut owed = earliest(names);
    let until = Instant::now() + DUMPS_FOR;
    std::thread::scope(|scope| {
        // Core's quit ends it, answered or not.
        scope.spawn(move || {
            let _ = owed.request(Request::AwaitIdle {
                after_input: Some(NEVER),
                timeout_us: u64::try_from(DUMPS_FOR.as_micros()).expect("the bound") * 2,
            });
        });
        guardian.expect_once("Core is ready");
        let mut client = earliest(names);
        let dumped = loop {
            ask(&mut client, ASKS, until);
            let folder = dump(&mut client);
            let whole = load(&folder);
            let processes = processes(&whole);
            let whole = replayed(whole, Options::default());
            let answered: Vec<u64> = whole.answered.iter().map(|(at, _)| *at).collect();
            let cuts = cuts(&processes, &answered);
            let breaks = |cut: &Cut| cut.stepped && broken_in(load(&folder), cut.turn).is_some();
            let enough = cuts.iter().any(|cut| cut.owing) && cuts.iter().any(breaks);
            if enough || Instant::now() >= until {
                break Dumped {
                    folder,
                    whole,
                    cuts,
                };
            }
        };
        quit(names);
        dumped
    })
}

/// How many of the cuts [`replay_cut`] made were of a turn it could break.
#[derive(Debug, Default)]
struct Broken {
    /// Of those after a step, each of which listed the pipes it dropped.
    stepped: usize,
    /// Of those before any, none of which listed anything.
    unstepped: usize,
}

/// Replays the dump in `folder`, which replays to `whole`, cut at each of
/// `cuts`: with no miss, no departure and no answer it did not give. What
/// the replayed Core's stop drops, its records with each child's open pipe
/// and each reply it owes, is neither Core's defect nor its answer. A
/// child's open pipe dropped on purpose in the cut turn's first step is a
/// miss where that step finished, and nothing where the turn stopped before
/// it.
fn replay_cut(folder: &Path, whole: &Replayed, cuts: Vec<Cut>) -> Broken {
    let uncut = load(folder);
    let (mut found, mut broken) = (Vec::new(), Broken::default());
    for each in cuts {
        let to_break = cut(&uncut, each.at);
        let cut = replayed(cut(&uncut, each.at), Options::default());
        // What it answered is what it answered uncut, as far as it goes.
        let answered = whole.answered.starts_with(&cut.answered);
        if !answered || !cut.judge.misses.is_empty() || !cut.judge.departures.is_empty() {
            found.push((each, cut.judge, cut.answered.last().cloned()));
            continue;
        }
        let Some(misses) = broken_in(to_break, each.turn) else {
            continue;
        };
        if each.stepped {
            let dropped = |miss: &String| miss.contains("open pipe undischarged");
            assert!(misses.iter().any(dropped), "{each:?}: {misses:?}");
            broken.stepped += 1;
        } else {
            assert_eq!(misses, Vec::<String>::new(), "{each:?}");
            broken.unstepped += 1;
        }
    }
    assert!(found.is_empty(), "{} cuts: {found:#?}", found.len());
    eprintln!("cut turns broken on purpose: {broken:?}");
    broken
}

/// Core, cut in the middle of its turns, one with an answer owed among them,
/// replays ([`replay_cut`]).
#[test]
fn a_dump_cut_in_a_turn_of_cores_replays() {
    on_own_desktop!();
    let names = Names::new("cut-turns");
    let mut guardian = Guardian::start(&names, &[], None);
    guardian.core_started();
    let Dumped {
        folder,
        whole,
        cuts,
    } = dumped(&mut guardian, &names);
    assert_eq!(guardian.exited(), 0);
    assert_eq!(whole.judge.misses, Vec::<String>::new());
    let owing = cuts.iter().filter(|cut| cut.owing).count();
    eprintln!("{} cuts, {owing} with an answer owed", cuts.len());
    assert!(
        owing > 0,
        "in {DUMPS_FOR:?} of dumps, no turn of Core's read its clock or called Windows with an answer owed"
    );
    let broken = replay_cut(&folder, &whole, cuts);
    assert!(
        broken.stepped > 0,
        "in {DUMPS_FOR:?} of dumps, each turn cut after a step began with work of Core's under way, so none could be broken"
    );
}

/// Core, cut as it reads the exit code of a listener that ended at a defect,
/// replays ([`replay_cut`]), one such turn that finished no step before the
/// cut among them, which lists nothing when it is broken. The test ends each
/// listener itself, so that no dump is written, and none deleted to make room
/// for it, while one is read: listeners given a crash as their start fault
/// crash one after another, each leaving a dump.
///
/// A step of Core's timer comes first in an exit's turn only where another
/// reader's ping fell due as Core took it, which nothing here decides. So
/// listeners are ended, each once Core has replaced the one before, and a dump
/// taken after each, until a dump holds a turn it did not come first in.
#[test]
fn a_dump_cut_as_core_takes_an_exit_replays() {
    on_own_desktop!();
    let names = Names::new("cut-exits");
    let mut guardian = Guardian::start(&names, &[], None);
    guardian.core_started();
    let mut client = earliest(&names);
    let until = Instant::now() + DUMPS_FOR;
    let mut dumps = 0;
    let (folder, whole, cuts) = loop {
        let listener = launched_after(&mut guardian, "verbatim-listener-rewrite.exe", dumps);
        ProcessHandle::open(listener, Access::WatchAndEnd)
            .expect("the listener opens")
            .terminate(1)
            .expect("the listener ends");
        guardian.expect("decision=Exited(");
        // Core takes the request in a later turn, so that the exit's is not
        // the last.
        let folder = dump(&mut client);
        dumps += 1;
        let whole = load(&folder);
        let processes = processes(&whole);
        let whole = replayed(whole, Options::default());
        // The ended listener is a child closed before the dump, which holds no
        // section of its.
        assert_eq!(whole.judge.misses, Vec::<String>::new());
        assert_eq!(whole.judge.departures, Vec::<String>::new());
        let answered: Vec<u64> = whole.answered.iter().map(|(at, _)| *at).collect();
        let cuts = cuts(&processes, &answered);
        let unstepped =
            |cut: &Cut| cut.exit && !cut.stepped && broken_in(load(&folder), cut.turn).is_some();
        if cuts.iter().any(unstepped) || Instant::now() >= until {
            break (folder, whole, cuts);
        }
    };
    quit(&names);
    assert_eq!(guardian.exited(), 0);
    let exits = cuts.iter().filter(|cut| cut.exit).count();
    let unstepped = cuts.iter().filter(|cut| cut.exit && !cut.stepped).count();
    eprintln!("{exits} cuts in a turn that took an exit, in dump {dumps}");
    let broken = replay_cut(&folder, &whole, cuts);
    assert!(
        broken.unstepped > 0,
        "the last of {dumps} dumps taken in {DUMPS_FOR:?} {}",
        match (exits, unstepped) {
            (0, _) => "holds no turn cut as Core read an exit's code",
            (_, 0) => "holds only exits' turns that a step of Core's timer came first in",
            _ =>
                "holds exits' turns cut before any step, but each began with work of Core's under way, so none could be broken",
        }
    );
}

/// The main thread's wakes for an item of its own threads' in `reader`'s
/// log, which may hold elements, each cut at the turn's next line, so that
/// the log holds the item taken and nothing the turn did with it.
fn item_cuts(reader: &Process) -> Vec<Cut> {
    let mut found = Vec::new();
    let threads = reader.threads.values();
    for thread in threads.filter(|thread| thread.role == Role::Reader(ReaderThread::Root)) {
        let mut woke = None;
        for place in thread.lines.iter().copied() {
            let line = &reader.lines[place];
            match (&line.kind, woke) {
                (Kind::Take(Take::Line(sent)), _) => {
                    let item = reader
                        .place(sent.get())
                        .and_then(|sent| hand_of(&reader.lines[sent].kind));
                    woke = item
                        .is_some_and(|item| {
                            item.contains("\"Delivered\"") || item.contains("\"Completed\"")
                        })
                        .then_some((reader.numbers[place], line.t));
                }
                (_, Some((number, began))) => {
                    woke = None;
                    // A line that begins the next turn did nothing of this one.
                    if line.t > began && !reader.begins_turn_at(place) {
                        found.push(Cut {
                            turn: NonZeroU64::new(number).expect("a line's number"),
                            at: line.t,
                            owing: false,
                            exit: false,
                            stepped: false,
                        });
                    }
                }
                _ => {}
            }
        }
    }
    found
}

/// The first, the middle and the last call of `reader`'s workers' jobs, each
/// cut at its answer, so that the log holds a job inside a call that never
/// returned.
fn job_cuts(reader: &Process) -> Vec<Cut> {
    let mut answers = Vec::new();
    for thread in reader.threads.values() {
        if matches!(thread.role, Role::Reader(ReaderThread::Worker(_))) {
            answers.extend(
                thread
                    .lines
                    .iter()
                    .filter_map(|place| answer_of(reader, *place)),
            );
        }
    }
    let chosen = [
        answers.first(),
        answers.get(answers.len() / 2),
        answers.last(),
    ];
    let chosen = chosen.into_iter().flatten();
    chosen
        .map(|place| cut_at(reader.numbers[*place], reader.lines[*place].t))
        .collect()
}

/// A reader, cut as it woke for a callback's event or a worker's outcome
/// and before the turn's next line, or inside a call of a worker's job,
/// replays with no miss and no departure: the root is stepped with the item,
/// at its line's time, and what its threads do past the cut is not held
/// against it.
#[test]
fn a_dump_cut_as_a_reader_takes_an_item_replays() {
    on_own_desktop!();
    let names = Names::new("cut-items");
    let mut guardian = Guardian::start(&names, &[], None);
    guardian.core_started();
    guardian.expect_once("Core is ready");
    let mut client = Client::connect_pipe_named(&names.control).expect("Core's control pipe");
    let folder = dump(&mut client);
    quit(&names);
    assert_eq!(guardian.exited(), 0);
    let whole = load(&folder);
    let processes = processes(&whole);
    let mut cuts: Vec<Cut> = processes.iter().flat_map(item_cuts).collect();
    let jobs: Vec<Cut> = processes.iter().flat_map(job_cuts).collect();
    eprintln!(
        "{} cuts as items are taken, {} inside jobs' calls",
        cuts.len(),
        jobs.len()
    );
    assert!(!jobs.is_empty(), "no worker made a call");
    assert!(
        !cuts.is_empty(),
        "no reader wrote a line in a turn that took a callback's event or a worker's outcome"
    );
    cuts.extend(jobs);
    assert_cuts_list_nothing(&folder, cuts);
}

/// A cut of a reader's at `at`, a time of its log's line numbered `number`.
fn cut_at(number: u64, at: u64) -> Cut {
    Cut {
        turn: NonZeroU64::new(number).expect("a line's number"),
        at,
        owing: false,
        exit: false,
        stepped: false,
    }
}

/// The call and the answer of the first, the middle and the last hook the
/// listener's event thread set, each cut away.
fn hook_cuts(listener: &Process) -> Vec<Cut> {
    let hooks = listener.lines.iter().enumerate().filter(|(_, line)| {
        matches!(&line.kind, Kind::Typed(typed)
            if matches!(typed.0, Call::Registration(Registration::Sink { asked: Asked::WinEvent { .. }, .. })))
    });
    let hooks: Vec<usize> = hooks.map(|(place, _)| place).collect();
    let chosen = [hooks.first(), hooks.get(hooks.len() / 2), hooks.last()];
    let lines = chosen.into_iter().flatten();
    let lines = lines.flat_map(|place| [Some(*place), answer_of(listener, *place)]);
    lines
        .flatten()
        .map(|place| cut_at(listener.numbers[place], listener.lines[place].t))
        .collect()
}

/// Each line `reader` wrote inside a registration call that had a callback
/// delivered in it, after the first callback's, and the call's answer, each
/// cut away: the cut log holds a callback inside a call that never returned.
fn delivery_cuts(reader: &Process) -> Vec<Cut> {
    let mut found = Vec::new();
    for thread in reader.threads.values() {
        for place in &thread.lines {
            let number = NonZeroU64::new(reader.numbers[*place]);
            let inside = |line: &&usize| {
                matches!(&reader.lines[**line].kind, Kind::Delivered(delivered)
                    if delivered.inside == number)
            };
            let Some(first) = thread.lines.iter().find(inside) else {
                continue;
            };
            let answer = answer_of(reader, *place).expect("the call's answer");
            let mut inside = thread.lines.iter().copied();
            found.extend(
                inside
                    .by_ref()
                    .filter(|line| first < line && *line <= answer)
                    .map(|line| cut_at(reader.numbers[line], reader.lines[line].t)),
            );
        }
    }
    found
}

/// Each call `outpost` made as it took its program, and each answer, each
/// cut away.
fn start_cuts(outpost: &Process) -> Vec<Cut> {
    let mut found = Vec::new();
    let threads = outpost.threads.values();
    for thread in threads.filter(|thread| thread.role == Role::Reader(ReaderThread::Root)) {
        let mut assigned = None;
        for place in thread.lines.iter().copied() {
            let line = &outpost.lines[place];
            if outpost.begins_turn_at(place) {
                let assigns = matches!(&line.kind, Kind::Receive(receive)
                    if receive.item.text().starts_with("{\"Assign\""));
                assigned = assigns.then_some((outpost.numbers[place], line.t));
            } else if let (Some((number, began)), Kind::Typed(_) | Kind::Returned(_)) =
                (assigned, &line.kind)
                && line.t > began
            {
                found.push(cut_at(number, line.t));
            }
        }
    }
    found
}

/// Readers cut at every line of their starts, to the last of two things: an
/// outpost's calls by which it holds the program it was given, and the
/// listener's setting of its hooks. Each cut replays with no miss and no
/// departure: the replayed thread stops where the cut took a line, and no end of
/// its reader's is made up.
#[test]
fn a_dump_cut_as_its_readers_start_replays() {
    on_own_desktop!();
    let names = Names::new("cut-starts");
    let mut guardian = Guardian::start(&names, &[], None);
    guardian.core_started();
    guardian.expect_once("Core is ready");
    let mut client = Client::connect_pipe_named(&names.control).expect("Core's control pipe");
    let folder = dump(&mut client);
    quit(&names);
    assert_eq!(guardian.exited(), 0);
    let loaded = load(&folder);
    let processes = processes(&loaded);
    let of = |role: ReaderRole| {
        let logs = processes.iter();
        logs.filter(move |log| reader_role(log.id) == Some(role))
    };
    let programs: Vec<Cut> = of(ReaderRole::Outpost).flat_map(start_cuts).collect();
    let hooks: Vec<Cut> = of(ReaderRole::Listener).flat_map(hook_cuts).collect();
    let made = [programs.len(), hooks.len()];
    eprintln!("cuts of programs and hooks: {made:?}");
    assert!(
        made.iter().all(|made| *made > 0),
        "{made:?} cuts of programs and hooks"
    );
    let last = programs.iter().chain(&hooks).map(|cut| cut.at).max();
    let last = last.expect("a cut");
    assert_each_cut_lists_nothing(&loaded, |at| at <= last);
}

/// A reader cut inside a registration call that had a callback delivered in it,
/// as UI Automation tells the focus inside `AddFocusChangedEventHandler`, at every
/// line from the callback to the call's answer: a callback of a call that never
/// returned reaches its sink, inside the call or on another thread.
///
/// It cuts a committed recording, not a run of its own: UI Automation calls back
/// there only where a window has the keyboard focus. A desktop of the test's own
/// has none, and the machine's own desktop has at times a window in front whose
/// thread has no focus, where the listener was not called back (Claude,
/// 2026-12-24).
#[test]
fn a_recording_cut_inside_a_registration_that_called_back_replays() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../verbatim-core-rewrite/src/features/editable_text/scenarios/notepad_caret");
    let parts = split(loaded(&folder)).expect("it splits by its Cores");
    let [part] = <[Part; 1]>::try_from(parts.parts).expect("one Core");
    let whole = Loaded {
        part,
        core_from: None,
        wrapped: Vec::new(),
        not_run: Vec::new(),
        passed_over: Vec::new(),
    };
    let deliveries: Vec<Cut> = processes(&whole).iter().flat_map(delivery_cuts).collect();
    let times = || deliveries.iter().map(|cut| cut.at);
    let first = times().min().expect("a callback inside a registration");
    let last = times().max().expect("a callback inside a registration");
    eprintln!("{} cuts of deliveries", deliveries.len());
    // Each cut copies what it cuts, so what comes after them all goes first.
    let start = cut(&whole, last + 1);
    assert_each_cut_lists_nothing(&start, |at| (first..=last).contains(&at));
}

/// `loaded`, cut at the time of each of its lines that `wanted` picks, replays
/// with no miss and no departure.
fn assert_each_cut_lists_nothing(loaded: &Loaded, wanted: impl Fn(u64) -> bool) {
    let mut times = times_of(loaded);
    times.retain(|at| wanted(*at));
    let (_, found) = cut_at_each(loaded, &times);
    let some: Vec<_> = found.iter().take(20).collect();
    assert!(found.is_empty(), "{} listed: {some:#?}", found.len());
}

/// The dump in `folder`, cut at each of `cuts`, replays with no miss and no
/// departure.
fn assert_cuts_list_nothing(folder: &Path, cuts: Vec<Cut>) {
    let uncut = load(folder);
    let mut found = Vec::new();
    for each in cuts {
        let judge = replayed(cut(&uncut, each.at), Options::default()).judge;
        if !judge.misses.is_empty() || !judge.departures.is_empty() {
            found.push((each, judge));
        }
    }
    assert!(found.is_empty(), "{} cuts: {found:#?}", found.len());
}

/// Every log of a run, cut as each of its lines was written, replays: what a
/// thread's replay asks for past its last line is a note, and nothing is a miss
/// or a departure.
#[test]
fn a_run_cut_at_every_line_replays() {
    on_own_desktop!();
    let names = Names::new("cut-at-every-line");
    let mut guardian = Guardian::start(&names, &[], None);
    guardian.core_started();
    let Dumped { folder, .. } = dumped(&mut guardian, &names);
    assert_eq!(guardian.exited(), 0);
    let loaded = load(&folder);
    let times = times_of(&loaded);
    let ((cuts, notes), found) = cut_at_each(&loaded, &times);
    assert!(cuts > 0 && notes > 0, "no cut inside a turn");
    let some: Vec<_> = found.iter().take(20).collect();
    assert!(found.is_empty(), "{} listed: {some:#?}", found.len());
}

/// The time of each line of `loaded`, a run's logs, after the first thing
/// Core's thread took, before which there is no Core to replay.
fn times_of(loaded: &Loaded) -> Vec<u64> {
    let core = loaded
        .part
        .logs()
        .find(|log| matches!(log.id, LogId::Core { .. }));
    let started =
        |line: &&verbatim_recording::load::Numbered| matches!(line.line.kind, Kind::Take(_));
    let core = core.and_then(|log| log.lines.iter().find(started));
    let first = core.expect("Core's thread took something").line.t;
    let lines = loaded.part.logs().flat_map(|log| &log.lines);
    let times: BTreeSet<u64> = lines
        .map(|line| line.line.t)
        .filter(|at| *at > first)
        .collect();
    times.into_iter().collect()
}

/// Replays `loaded` cut at each of `times`: how many cuts, how many notes they
/// listed, and each miss and departure.
fn cut_at_each(loaded: &Loaded, times: &[u64]) -> ((usize, usize), Vec<String>) {
    let started = Instant::now();
    let workers = std::thread::available_parallelism().map_or(4, NonZeroUsize::get);
    // One in `workers` each, so that each thread has short logs and long ones.
    let ran: Vec<(usize, usize, Vec<String>)> = std::thread::scope(|scope| {
        let each = |first: usize| {
            move || {
                let (mut cuts, mut notes, mut found) = (0, 0, Vec::new());
                for at in times.iter().skip(first).step_by(workers) {
                    let run = replayed(cut(loaded, *at), Options::default());
                    cuts += 1;
                    notes += run.judge.notes.len();
                    let listed = run.judge.misses.into_iter().chain(run.judge.departures);
                    found.extend(listed.map(|each| format!("cut at {at}: {each}")));
                }
                (cuts, notes, found)
            }
        };
        let threads: Vec<_> = (0..workers).map(|first| scope.spawn(each(first))).collect();
        let joined = threads
            .into_iter()
            .map(|thread| thread.join().expect("the replays"));
        joined.collect()
    });
    let cuts: usize = ran.iter().map(|(cuts, ..)| cuts).sum();
    let notes: usize = ran.iter().map(|(_, notes, _)| notes).sum();
    let found: Vec<String> = ran.into_iter().flat_map(|(.., found)| found).collect();
    eprintln!(
        "{} times, {cuts} cuts replayed, {notes} notes, {:?}",
        times.len(),
        started.elapsed()
    );
    ((cuts, notes), found)
}
