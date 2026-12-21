//! Core replayed from a dump cut in the middle of one of its turns
//! (`docs/design/replay-by-types.md`, "How each last turn ended"): the
//! replayed Core stops at the clock read or call the cut took away, and is
//! judged only on what the turn finished before it. Each cut is a real
//! dump's bound set earlier, to the time of such a line.

use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use verbatim_control::client::Client;
use verbatim_control::protocol::Request;
use verbatim_process::guardian::job::{Access, ProcessHandle};
use verbatim_recording::ids::{LogId, ReaderRole};
use verbatim_recording::line::{Kind, Take};
use verbatim_scenario_replay::recording::{Process, ReaderThread, Role, hand_of, reader_role};
use verbatim_scenario_replay::{Options, Replayed, replay_with};
use verbatim_windows_calls::api::{Call, ProcessCall, Registration};

use super::dumps::{Loaded, ask, cut, dump, load};
use super::low::launched_after;
use super::{Guardian, Names, quit};

/// How many times Core is asked whether it is idle before each dump.
const ASKS: usize = 20;

/// How long dumps are taken for, until one holds what a test cuts.
const DUMPS_FOR: Duration = Duration::from_secs(10);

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
        let answer = core.answer_of(self.reads[last]).expect("the exit's code");
        let next = self.reads.get(last + 1);
        core.lines[answer].t < at
            || last > 2
            || next.is_some_and(|next| matches!(core.lines[*next].kind, Kind::Clock(_)))
    }
}

/// Each log of the dump `whole`, indexed.
fn processes(whole: &Loaded) -> Vec<Process> {
    let logs = whole.part.logs().cloned();
    logs.map(Process::of).collect()
}

/// `cuts` without each that falls inside a registration call, of any of the
/// readers' among `processes`, that had a callback delivered in it: later
/// than the first callback's line and no later than the call's answer, so
/// that the cut log holds a callback inside a call that never returned. The
/// replay delivers such a callback only as its call returns, so it misses
/// it. The step "How each last turn ended" of the design's covers such a
/// dump, and removes this rule.
fn outside_deliveries(mut cuts: Vec<Cut>, processes: &[Process]) -> Vec<Cut> {
    let mut inside = Vec::new();
    let readers = processes.iter().filter(|log| reader_role(log.id).is_some());
    for reader in readers {
        for (place, line) in reader.lines.iter().enumerate() {
            let registers = matches!(&line.kind, Kind::Typed(typed)
                if matches!(typed.0, Call::Registration(_)));
            let delivered = reader.delivered_inside(place).first();
            if let (true, Some(first)) = (registers, delivered) {
                let answer = reader.answer_of(place);
                let answer = answer.expect("the answer callbacks came before");
                inside.push((reader.lines[*first].t, reader.lines[answer].t));
            }
        }
    }
    let made = cuts.len();
    cuts.retain(|cut| {
        let mut inside = inside.iter();
        !inside.any(|(first, answer)| *first < cut.at && cut.at <= *answer)
    });
    eprintln!(
        "{} of {made} cuts left out, inside a registration call with a callback delivered in it",
        made - cuts.len()
    );
    cuts
}

/// Whether a reader of `processes` ended inside a registration call that had
/// a callback delivered in it: the log [`outside_deliveries`] leaves out as a
/// cut's, made by the reader's end. The same step covers it, and removes this.
fn ended_in_a_delivery(processes: &[Process]) -> bool {
    let mut readers = processes.iter().filter(|log| reader_role(log.id).is_some());
    readers.any(|reader| {
        reader.threads.values().any(|thread| {
            // Nothing the thread did follows a call that never returned but
            // the callbacks delivered in it.
            let open = thread.lines.iter().position(|place| {
                matches!(&reader.lines[*place].kind, Kind::Typed(typed)
                    if matches!(typed.0, Call::Registration(_)))
                    && reader.answer_of(*place).is_none()
            });
            open.is_some_and(|open| {
                let mut later = thread.lines[open..].iter();
                later.any(|place| matches!(reader.lines[*place].kind, Kind::Delivered(_)))
            })
        })
    })
}

/// Each cut of a turn of Core's ([`Turn::cut`]) that began with a child
/// launched whose pipe's end and exit Core had not taken, so that Core holds
/// an open pipe to drop. A pipe that ended is an item Core takes, in a turn
/// of its own before the child's exit, and Core closes the pipe there; no
/// line says that Core closed the pipe of a child it judged dead, only that
/// the child exited.
/// The last turn, which the dump itself may have cut, is left out, and so is
/// each cut [`outside_deliveries`] leaves out of the dump's `processes`.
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
                    Take::Key { .. } | Take::Pass { .. } | Take::Off { .. } | Take::Timer => None,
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
    outside_deliveries(found, processes)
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
    let (mut found, mut broken) = (Vec::new(), Broken::default());
    for each in cuts {
        cut(folder, each.at);
        let loaded = load(folder);
        let to_break = Loaded {
            part: loaded.part.clone(),
            core_from: loaded.core_from,
            wrapped: Vec::new(),
        };
        let cut = replayed(loaded, Options::default());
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
        "in {DUMPS_FOR:?} of dumps, no turn of Core's read its clock or called Windows with an answer owed: was a window in front as Core started?"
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
/// taken after each, until a dump holds a turn it did not come first in. A
/// dump of a listener that ended as [`ended_in_a_delivery`] says is passed
/// over.
#[test]
fn a_dump_cut_as_core_takes_an_exit_replays() {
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
        if ended_in_a_delivery(&processes) && Instant::now() < until {
            continue;
        }
        let whole = replayed(whole, Options::default());
        assert_eq!(whole.judge.misses, Vec::<String>::new());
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

/// A reader, cut as it woke for a callback's event or a worker's outcome
/// and before the turn's next line, replays with no miss and no departure:
/// the root is stepped with the item, at its line's time, and the calls the
/// registration thread makes past the cut are not held against it.
#[test]
fn a_dump_cut_as_a_reader_takes_an_item_replays() {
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
    let cuts = processes.iter().flat_map(item_cuts).collect();
    let cuts = outside_deliveries(cuts, &processes);
    eprintln!("{} cuts", cuts.len());
    assert!(
        !cuts.is_empty(),
        "no reader wrote a line in a turn that took a callback's event or a worker's outcome: was a window in front as Core started?"
    );
    assert_cuts_list_nothing(&folder, cuts);
}

/// When the listener among `processes` had set its hooks: the time of the
/// answer to the last call that set one.
fn hooks_set(processes: &[Process]) -> u64 {
    let mut logs = processes.iter();
    let listener = logs.find(|log| reader_role(log.id) == Some(ReaderRole::Listener));
    let listener = listener.expect("the listener's log");
    let mut set = listener.lines.iter().enumerate().filter(|(_, line)| {
        matches!(&line.kind, Kind::Typed(typed)
            if matches!(typed.0, Call::Registration(Registration::WinEvent { .. })))
    });
    let (last, _) = set.next_back().expect("a hook set");
    let answer = listener.answer_of(last).expect("the hook's answer");
    listener.lines[answer].t
}

/// Each call `outpost` made as it took its program, and each answer, each
/// cut away; none for an outpost given no program after `hooked`, when the
/// listener's hooks were set.
fn start_cuts(outpost: &Process, hooked: u64) -> Vec<Cut> {
    let mut found = Vec::new();
    let threads = outpost.threads.values();
    for thread in threads.filter(|thread| thread.role == Role::Reader(ReaderThread::Root)) {
        let mut assigned = None;
        for place in thread.lines.iter().copied() {
            let line = &outpost.lines[place];
            if outpost.begins_turn_at(place) {
                let assigns = matches!(&line.kind, Kind::Receive(receive)
                    if receive.item.text().starts_with("{\"Assign\""));
                assigned = (assigns && line.t > hooked).then_some((outpost.numbers[place], line.t));
            } else if let (Some((number, began)), Kind::Typed(_) | Kind::Returned(_)) =
                (assigned, &line.kind)
                && line.t > began
            {
                found.push(Cut {
                    turn: NonZeroU64::new(number).expect("a line's number"),
                    at: line.t,
                    owing: false,
                    exit: false,
                    stepped: false,
                });
            }
        }
    }
    found
}

/// An outpost, cut in the calls by which it holds the program it was given,
/// replays with no miss and no departure: the cut took the answer, so its
/// replayed root stops there, and no end of the outpost's is made up. Core is
/// ready only once it has read the focus through an outpost given the
/// focus's program, which it gives after its listener has registered or told
/// it of a focus, so after the listener's hooks were set. Only such an
/// outpost is cut, not Core's own, given its program at Core's start: a dump
/// cut before the hooks were set says that they were not, which the step
/// "How each last turn ended" of the design's covers.
#[test]
fn a_dump_cut_as_an_outpost_takes_its_program_replays() {
    let names = Names::new("cut-starts");
    let mut guardian = Guardian::start(&names, &[], None);
    guardian.core_started();
    guardian.expect_once("Core is ready");
    let mut client = Client::connect_pipe_named(&names.control).expect("Core's control pipe");
    let folder = dump(&mut client);
    quit(&names);
    assert_eq!(guardian.exited(), 0);
    let processes = processes(&load(&folder));
    let hooked = hooks_set(&processes);
    let logs = processes.iter();
    let outposts = logs.filter(|log| reader_role(log.id) == Some(ReaderRole::Outpost));
    let cuts: Vec<Cut> = outposts
        .flat_map(|outpost| start_cuts(outpost, hooked))
        .collect();
    let cuts = outside_deliveries(cuts, &processes);
    eprintln!("{} cuts", cuts.len());
    assert!(
        !cuts.is_empty(),
        "no outpost was given its program after the listener's hooks were set: was a window in front as Core started?"
    );
    assert_cuts_list_nothing(&folder, cuts);
}

/// The dump in `folder`, cut at each of `cuts`, replays with no miss and no
/// departure.
fn assert_cuts_list_nothing(folder: &Path, cuts: Vec<Cut>) {
    let mut found = Vec::new();
    for each in cuts {
        cut(folder, each.at);
        let judge = replayed(load(folder), Options::default()).judge;
        if !judge.misses.is_empty() || !judge.departures.is_empty() {
            found.push((each, judge));
        }
    }
    assert!(found.is_empty(), "{} cuts: {found:#?}", found.len());
}
