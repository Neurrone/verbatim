//! Core replayed from a dump cut in the middle of one of its turns
//! (`docs/design/replay-by-types.md`, "How each last turn ended"): the
//! replayed Core stops at the clock read or call the cut took away, and is
//! judged only on what the turn finished before it. Each cut is a real
//! dump's bound set earlier, to the time of such a line.

use std::io::ErrorKind;
use std::num::NonZeroU64;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use verbatim_control::client::Client;
use verbatim_control::protocol::Request;
use verbatim_recording::line::{Kind, Take};
use verbatim_scenario_replay::recording::{Process, Role, hand_of};
use verbatim_scenario_replay::{Options, Replayed, replay_with};

use super::dumps::{Loaded, ask, cut, dump, load};
use super::{Guardian, Names, quit};

/// How many times Core is asked whether it is idle before each dump.
const ASKS: usize = 20;

/// How long dumps are taken for, until one holds what a test cuts.
const DUMPS_FOR: Duration = Duration::from_secs(60);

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
}

/// In each turn of Core's that makes one later than it began, the cut that
/// takes away its first clock read or call, once Core has launched the listener, whose open
/// pipe it then holds. `answered` are the numbers of the lines of the turns
/// Core answered in.
fn cuts(core: &Process, answered: &[u64]) -> Vec<Cut> {
    let mut found = Vec::new();
    let threads = core.threads.values();
    let mut threads = threads.filter(|thread| thread.role == Role::Core);
    let thread = threads.next().expect("Core's thread");
    let (mut launched, mut asked) = (false, 0_usize);
    let mut turn: Option<(NonZeroU64, u64, bool)> = None;
    for place in thread.lines.iter().copied() {
        let line = &core.lines[place];
        match &line.kind {
            Kind::Take(take) => {
                let number = NonZeroU64::new(core.numbers[place]).expect("a line's number");
                let before = answered.iter().filter(|at| **at < number.get()).count();
                turn = launched.then_some((number, line.t, asked > before));
                let item = match take {
                    Take::Line(sent) => core
                        .place(sent.get())
                        .and_then(|sent| hand_of(&core.lines[sent].kind)),
                    Take::Key { .. } | Take::Pass { .. } | Take::Off { .. } | Take::Timer => None,
                };
                launched |= item.is_some_and(|item| item.contains("\"Launched\""));
                asked += usize::from(item.is_some_and(|item| item.contains("\"AwaitIdle\"")));
            }
            Kind::Typed(_) | Kind::Clock(_) => {
                if let Some((number, began, owing)) = turn
                    && line.t > began
                {
                    let (turn_at, at) = (number, line.t);
                    found.push(Cut {
                        turn: turn_at,
                        at,
                        owing,
                    });
                    turn = None;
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
    replay_with(loaded.folder, options).expect("the dump replays")
}

/// A dump of Core as it owes an answer to an `AwaitIdle` for a harness's key
/// that never comes, its folder's cuts among them one with that answer owed,
/// with what the whole dump replays to.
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
/// never sent was handled, until one holds a cut with that answer owed: asked
/// as Core starts, it is owed over the turns that read the first focus.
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
            let core = Process::of(whole.core().clone());
            let whole = replayed(whole, Options::default());
            let answered: Vec<u64> = whole.answered.iter().map(|(at, _)| *at).collect();
            let cuts = cuts(&core, &answered);
            if cuts.iter().any(|cut| cut.owing) || Instant::now() >= until {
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

/// Core, cut in the middle of its turns after the listener's launch, replays
/// with no miss, no departure and no answer it did not give: what the
/// replayed Core's stop drops, its records with each child's open pipe and
/// each reply it owes, is neither Core's defect nor its answer. A child's
/// open pipe dropped on purpose in a step the cut turn finished is a miss.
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
    let (mut found, mut strayed) = (Vec::new(), 0);
    for each in cuts {
        cut(&folder, each.at);
        let loaded = load(&folder);
        let broken = Loaded {
            folder: loaded.folder.clone(),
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
        let options = Options {
            drop_pipes_at: Some(each.turn),
            ..Options::default()
        };
        let misses = replayed(broken, options).judge.misses;
        let lists = |what: &str| misses.iter().any(|miss| miss.contains(what));
        // A turn with work under way as it began has no copy to drop.
        if !lists("could not be broken") {
            assert!(lists("open pipe undischarged"), "{each:?}: {misses:?}");
            strayed += 1;
        }
    }
    assert!(found.is_empty(), "{} cuts: {found:#?}", found.len());
    eprintln!("{strayed} cut turns broken on purpose listed the pipes they dropped");
    assert!(
        strayed > 0,
        "each cut turn began with work of Core's under way, so none could be broken"
    );
}

/// The main thread's wakes for an item of its own threads' in `reader`'s
/// log, which may hold elements, each cut at its clock read, before it
/// stepped the root. Not one inside a call that had callbacks delivered in
/// it, as a registration's is: what a dump cut there replays to is the
/// step "How each last turn ended" of the design's.
fn item_cuts(reader: &Process) -> Vec<Cut> {
    let time = |place: usize| reader.lines[place].t;
    let calls = (0..reader.lines.len()).filter(|call| !reader.delivered_inside(*call).is_empty());
    let delivering: Vec<(u64, Option<u64>)> = calls
        .map(|call| (time(call), reader.answer_of(call).map(time)))
        .collect();
    let inside = |at: u64| {
        delivering
            .iter()
            .any(|(call, answer)| *call < at && answer.is_none_or(|answer| at <= answer))
    };
    let mut found = Vec::new();
    let threads = reader.threads.values();
    for thread in threads.filter(|thread| thread.role == Role::Root) {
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
                (Kind::Clock(_), Some((number, began))) => {
                    woke = None;
                    if line.t > began && !inside(line.t) {
                        found.push(Cut {
                            turn: NonZeroU64::new(number).expect("a line's number"),
                            at: line.t,
                            owing: false,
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
/// and before it read its clock, replays with no miss and no departure: the
/// element the item holds, which its root never took, is no element dropped
/// on the main thread.
#[test]
fn a_dump_cut_as_a_reader_takes_an_item_replays() {
    let names = Names::new("cut-items");
    let mut guardian = Guardian::start(&names, &[], None);
    guardian.core_started();
    guardian.expect_once("Core is ready");
    let mut client = Client::connect_pipe_named(&names.control).expect("Core's control pipe");
    ask(&mut client, 1, Instant::now() + DUMPS_FOR);
    let folder = dump(&mut client);
    quit(&names);
    assert_eq!(guardian.exited(), 0);
    let whole = load(&folder);
    let logs = whole.folder.logs.iter().cloned();
    let cuts: Vec<Cut> = logs.flat_map(|log| item_cuts(&Process::of(log))).collect();
    eprintln!("{} cuts", cuts.len());
    assert!(
        !cuts.is_empty(),
        "no reader read its clock for a callback's event or a worker's outcome: was a window in front as Core started?"
    );
    let mut found = Vec::new();
    for each in cuts {
        cut(&folder, each.at);
        let loaded = load(&folder);
        let judge = replayed(loaded, Options::default()).judge;
        if !judge.misses.is_empty() || !judge.departures.is_empty() {
            found.push((each, judge));
        }
    }
    assert!(found.is_empty(), "{} cuts: {found:#?}", found.len());
}
