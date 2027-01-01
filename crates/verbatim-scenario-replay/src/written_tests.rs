//! A small run's two logs, Core's and its listener's, replayed whole, and then
//! with one line broken at a time: each break fails the check for its own reason,
//! so that what judges every recording is seen to fail where none is committed.
//!
//! The lines are written by the recorder. Each message between the two is the one its
//! sender's replay makes over the lines before it. What reaches Core from elsewhere, its
//! start, its keys and its inbox's items, the tests put together, and so they do what
//! Core's first step hands on, which the whole replay holds against Core. Not here: an
//! event's sound that was never played, which the tests of [`crate::commands`] hold
//! over a written log; and, since no line changed was found to make it, an object that
//! Core's records hold as the replay ends and its reader let go of ([`crate::leaks`]).

use std::collections::BTreeMap;
use std::num::{NonZeroU32, NonZeroU64};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use verbatim_core::{ChildKind, Integrity, Posted};
use verbatim_core_shell_logic::inbox::LaunchedChild;
use verbatim_core_shell_logic::modules::LoadedModules;
use verbatim_core_shell_logic::start::{KeysStart, Reducing};
use verbatim_core_shell_logic::{Composing, Windows as _};
use verbatim_input::FromHook;
use verbatim_model::{CoreReading, KeySeq, Pid};
use verbatim_protocol::peer::ProcessRun;
use verbatim_recording::files::Disk;
use verbatim_recording::finalize::{Recorded, finalize};
use verbatim_recording::ids::{Dir, LogId, PipeId, PipePlace, ReaderRole};
use verbatim_recording::line::{Exit, Gap, Kind, Line, Sent, StopWhy, Stopped, Take};
use verbatim_recording::load::{Folder, Lacks, Log, Numbered, load_sealed_log};
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::recorder::{Carrier, Recorder, Stamp, Stamped, carrier};
use verbatim_recording::start::{CoreStart, FileRead, Start};
use verbatim_recording::threads::{CORE, MAIN, SPEECH};
use verbatim_settings::Settings;
use verbatim_speech::Renderer;
use verbatim_speech::reducer::ToSpeech;
use verbatim_windows_calls::api::route::Route;
use verbatim_windows_calls::api::{self, Over};
use verbatim_windows_calls::utf16::Utf16;

use crate::core::stop_tests::{CHILD, launches, starts, watches};
use crate::keys::tests::{insert, keys_counted};
use crate::parts::split;
use crate::reader::tests::takes_its_rules;
use crate::testing::Threads;
use crate::whole::{Checks, Of, check};
use crate::world::tests::Fake;
use crate::{Options, Replay, turns};

const ONE: NonZeroU32 = NonZeroU32::MIN;

const THE_CORE: LogId = LogId::Core {
    pid: ONE,
    generation: ONE,
};

const LISTENER: LogId = LogId::Reader {
    role: ReaderRole::Listener,
    pid: NonZeroU32::new(7).unwrap(),
    generation: ONE,
    peer: NonZeroU64::new(2).unwrap(),
};

/// The folder of the run's Core, which holds nothing.
const FOLDER: &str = "C:\\verbatim";

/// Core's own run, as [`Fake`] opens it first.
const OWN: ProcessRun = ProcessRun {
    pid: Pid::of::<40>(),
    created: 1,
};

/// The place of the message `place` between Core and its listener.
fn at(dir: Dir, place: u32) -> PipePlace {
    PipePlace {
        pipe: PipeId {
            child: LISTENER,
            dir,
        },
        place: NonZeroU32::new(place).unwrap(),
    }
}

/// A process of the run, whose log is written a thread at a time.
struct Written {
    memory: Memory,
    threads: Threads,
    start: Start,
}

impl Written {
    /// The process of log `id`, which started as `start` says, its lines timed by
    /// `clock`, the run's one.
    fn new(id: LogId, start: Start, clock: &Arc<AtomicU64>) -> Self {
        let clock = Arc::clone(clock);
        let read = move || clock.fetch_add(1, Ordering::Relaxed);
        let memory = Memory::clocked(id, Box::new(read)).unwrap();
        Self {
            threads: Threads::new(memory.recorder),
            memory,
            start,
        }
    }

    /// Its log so far.
    fn log(&self) -> Log {
        let mut log = self.memory.log().unwrap();
        for line in &mut log.lines {
            if let Kind::Process(process) = &mut line.line.kind {
                process.start = self.start.clone();
            }
        }
        log
    }
}

/// The message at `at` as its sender writes it in the replay of `logs`, whose
/// receiver has not read it yet.
fn message(logs: Vec<Log>, at: PipePlace) -> serde_json::Value {
    let part = split(Folder { logs }).unwrap().parts.remove(0);
    let mut replay = Replay::new(part, Options::default()).unwrap();
    for turn in turns(&replay.processes) {
        replay.turn(turn);
        replay.deliver_core();
    }
    match at.pipe.dir {
        Dir::ToChild => serde_json::to_value(crate::Carried(&replay.to_children[&at])).unwrap(),
        Dir::ToCore => serde_json::from_str(&replay.unread[&at]).unwrap(),
    }
}

/// Core's thread starts, launches its listener and an outpost, and has the
/// listener's launch, by which it writes it its rules and a ping.
fn core_starts(recorder: &'static Recorder) {
    let _ = KeysStart::new(&Settings::default()).tell(&Carrier::<carrier::Start>::of(recorder));
    let reducing = Reducing {
        own: OWN,
        own_integrity: Integrity::Unreadable,
        windows: Some(26100),
        announcement: None,
        modules: LoadedModules::Code(2),
        recording: None,
    };
    recorder.take(recorder.send(Route::CoreStart, reducing));
    recorder.clock(1);
    starts(recorder);
    let mut windows = Composing::new(api::Recorded::new(Fake::default(), recorder));
    let _ = windows.open_run(OWN);
    watches(recorder, OWN);
    recorder.clock(2);
    launches(recorder, 3, ChildKind::Outpost);
    let child = LaunchedChild {
        pid: Pid::of::<7>(),
        kind: ChildKind::Listener,
        recording: None,
    };
    let launched = serde_json::json!({"Launched": [2, child]});
    recorder.take(recorder.send(Route::CoreInbox, launched));
    recorder.pipe_send(at(Dir::ToChild, 1));
    recorder.pipe_send(at(Dir::ToChild, 2));
}

/// Speech and then Core take what the hook posted of Insert pressed twice, which cuts
/// speech each time.
fn keys(threads: &mut Threads) {
    let mut hook = keys_counted(&Settings::default(), NonZeroU64::MIN);
    let swallowed = serde_json::json!({"decision": "swallow", "act": "swallowed"});
    for seq in [1, 2] {
        let record = insert(seq, CoreReading::Waiting, &swallowed);
        hook.decide(&record).unwrap();
        let key = FromHook::Key(hook.take().unwrap());
        threads.on(SPEECH, move |recorder| {
            let cut = ToSpeech::KeyPressed(KeySeq::new(seq));
            drop(recorder.take(Stamped::made(Stamp::Key { seq, place: 0 }, cut)));
        });
        threads.on(CORE, move |recorder| {
            let _ = recorder.line(&Kind::Key(Box::new(record)));
            drop(recorder.take(Stamped::made(Stamp::Key { seq, place: 1 }, key)));
        });
    }
}

/// The run: Core starts and launches its listener, which takes its rules and
/// answers a ping; Insert is pressed twice; and Core takes one item more.
fn run() -> Vec<Log> {
    // Past the times of the run's keys.
    let clock = Arc::new(AtomicU64::new(3_000_000));
    let core = Start::Core(CoreStart {
        arguments: Vec::new(),
        folder: Utf16::from(FOLDER),
        settings: FileRead::Code(2),
        variables: Vec::new(),
    });
    let mut core = Written::new(THE_CORE, core, &clock);
    let listener = Start::Listener {
        windows_crash_dumps: false,
        ignored: Vec::new(),
    };
    let mut listener = Written::new(LISTENER, listener, &clock);
    core.threads.on(MAIN, |recorder| {
        let mut files = api::Recorded::new(Disk, recorder);
        drop(Renderer::read(
            &mut files,
            Path::new(FOLDER),
            &Settings::default(),
        ));
    });
    core.threads.on(CORE, core_starts);
    let [rules, ping] = [1, 2].map(|place| message(vec![core.log()], at(Dir::ToChild, place)));
    listener.threads.on(MAIN, |recorder| {
        takes_its_rules(recorder, at(Dir::ToChild, 1), rules);
        drop(recorder.receive(at(Dir::ToChild, 2), ping));
        recorder.pipe_send(at(Dir::ToCore, 1));
    });
    let answer = message(vec![core.log(), listener.log()], at(Dir::ToCore, 1));
    let read = |recorder: &'static Recorder| recorder.receive(at(Dir::ToCore, 1), answer);
    let answer = core.threads.on("port", read);
    core.threads.on(CORE, |recorder| {
        drop(recorder.take(answer));
        recorder.pipe_send(at(Dir::ToChild, 3));
    });
    keys(&mut core.threads);
    core.threads.on(CORE, |recorder| {
        let posted = serde_json::json!({"Posted": Posted::Hooked});
        drop(recorder.take(recorder.send(Route::CoreStart, posted)));
    });
    core.threads.on(SPEECH, |recorder| {
        let _ = recorder.line(&Kind::Over(Over::Ended));
    });
    let ended = [core, listener].map(|mut process| {
        process.threads.on(MAIN, Recorder::quits);
        let (log, short) = (process.log(), None);
        let now = clock.fetch_add(1, Ordering::Relaxed);
        finalize(Recorded { log, short }, Exit::Code(0), now).log
    });
    ended.into()
}

/// What fails the check of `logs`: each reader not run, and why its Core's part failed.
fn failures(logs: Vec<Log>) -> Vec<String> {
    let checked = check(Folder { logs }, Of::Scenario, Checks::Plain).unwrap();
    let failures = checked.into_iter().flat_map(|part| {
        let not_run = part.not_run.iter().map(ToString::to_string);
        not_run.chain(part.outcome.err()).collect::<Vec<_>>()
    });
    failures.collect()
}

/// Has `log` hold what `to` makes of each of its lines for which it makes any.
fn broken(log: &mut Log, to: Break) {
    let mut any = false;
    let lines = log.lines.iter().flat_map(|line| {
        let made = to(&line.line);
        any |= made.is_some();
        made.unwrap_or_else(|| vec![line.line.clone()])
    });
    let lines = lines.collect();
    assert!(any, "no line to break");
    let blobs = log.blobs.iter();
    let blobs: BTreeMap<_, _> = blobs.map(|(hash, bytes)| (*hash, bytes.to_vec())).collect();
    *log = load_sealed_log(log.id, log.header.clone(), log.lacks, lines, &blobs)
        .expect("the broken log loads");
}

/// `line` with `from` in it made `to`; none where it holds none.
fn instead(line: &Line, from: &str, to: &str) -> Option<Vec<Line>> {
    let text = line.text().unwrap();
    let changed = text.contains(from).then(|| text.replacen(from, to, 1))?;
    Some(vec![serde_json::from_str(&changed).unwrap()])
}

/// `line`, and after it one of `kind`.
fn and(line: &Line, kind: Kind) -> Vec<Line> {
    vec![
        line.clone(),
        Line {
            kind,
            ..line.clone()
        },
    ]
}

/// What a line of a broken log is made; none where it stays.
type Break = fn(&Line) -> Option<Vec<Line>>;

/// Each break: of the listener's log or else of Core's, and what the check then says.
const BREAKS: [(&str, bool, Break, &str); 9] = [
    (
        "a reader's message to Core as Core read it",
        false,
        |line| instead(line, r#""abandoned":0"#, r#""abandoned":1"#),
        "a message to Core at place 1 differs",
    ),
    (
        "Core's message as its reader read it",
        true,
        |line| instead(line, r#""handled":"NoneYet""#, r#""handled":{"Through":1}"#),
        "Core's message at place 2 differs",
    ),
    (
        "two keys Core never took",
        false,
        |line| {
            let Kind::Take(Take::Key { place: 1, item, .. }) = &line.kind else {
                return None;
            };
            instead(line, item.text(), r#"{"wake_refused":{"os_error":null}}"#)
        },
        "key 1, kb:verbatim, which the hook gave Core, was never taken",
    ),
    (
        "a cut speech never took",
        false,
        |line| instead(line, r#"{"KeyPressed":1}"#, r#"{"KeyPressed":0}"#),
        "speech never took the Cancel of key 1",
    ),
    (
        "other words said",
        false,
        |line| instead(line, "Verbatim started", "Verbatim stopped"),
        "recorded the utterance \"Verbatim stopped\"",
    ),
    (
        "a line the replay never used",
        true,
        |line| {
            let sent = matches!(line.kind, Kind::Send(Sent::Pipe(_)));
            sent.then(|| and(line, Kind::Send(Sent::Pipe(at(Dir::ToCore, 2)))))
        },
        "a recorded line the replay never used",
    ),
    (
        "lost lines",
        false,
        |line| {
            let lost = NonZeroU64::new(3).unwrap();
            let quits = matches!(line.kind, Kind::Stopped(_));
            quits.then(|| {
                [Kind::Gap(Gap { lost }), line.kind.clone()]
                    .map(|kind| Line {
                        kind,
                        ..line.clone()
                    })
                    .into()
            })
        },
        "its log lost 3 lines",
    ),
    (
        "a log that stopped short",
        true,
        |line| {
            let why = StopWhy::Failed("the disk is full".to_owned());
            let kind = Kind::Stopped(Stopped { why });
            matches!(line.kind, Kind::Stopped(_)).then(|| {
                vec![Line {
                    kind,
                    ..line.clone()
                }]
            })
        },
        "its log stopped short: the disk is full",
    ),
    (
        "a message on another reader's pipe",
        true,
        |line| {
            let Kind::Receive(mut receive) = line.kind.clone() else {
                return None;
            };
            receive.at.pipe.child = CHILD;
            let kind = Kind::Receive(receive);
            Some(vec![Line {
                kind,
                ..line.clone()
            }])
        },
        "it read a message on",
    ),
];

/// The run as it was written replays with nothing listed that fails it, restored from
/// its own saved states too; and each break of one line fails it, for its own reason.
#[test]
fn each_line_broken_fails_the_check_for_its_own_reason() {
    let logs = run();
    let whole = Folder { logs: logs.clone() };
    let whole = check(whole, Of::Scenario, Checks::Restores).unwrap();
    let [whole] = whole.as_slice() else {
        panic!("one Core's: {whole:?}");
    };
    let listed = whole.outcome.as_ref().unwrap();
    assert_eq!((listed.utterances, whole.not_run.len()), (1, 0));
    let restores = listed.restores.unwrap();
    assert!(restores.core > 0 && restores.speech > 0 && restores.readers > 0);
    for (what, of_reader, to, says) in BREAKS {
        let mut logs = logs.clone();
        broken(&mut logs[usize::from(of_reader)], to);
        let failures = failures(logs).join("\n");
        // A line that goes on from the one before is of its reason, and a note is none.
        let reasons = failures.replace("\n  ", " ");
        let mut reasons = reasons.lines().filter(|line| !line.starts_with("note "));
        assert!(!failures.is_empty(), "{what}");
        assert!(reasons.all(|why| why.contains(says)), "{what}: {failures}");
    }
}

/// A Core that ended as its start's turn did is restored there, once; and one that
/// ended inside that turn, nowhere, which fails nothing.
#[test]
fn a_core_is_restored_as_its_starts_turn_ends_and_not_inside_it() {
    let core = run().remove(0);
    let takes = |line: &Numbered| matches!(line.line.kind, Kind::Take(_));
    let start = core.lines.iter().position(takes).unwrap();
    let next = core.lines.iter().skip(start + 1).position(takes).unwrap();
    for (lines, ended) in [(start + 1, false), (start + 1 + next, true)] {
        let mut core = core.clone();
        core.lines.truncate(lines);
        let folder = Folder { logs: vec![core] };
        let part = split(folder.clone()).unwrap().parts.remove(0);
        assert_eq!(crate::replay(part).unwrap().start_ended, ended);
        let checked = check(folder, Of::Scenario, Checks::Restores).unwrap();
        let restores = checked[0].outcome.as_ref().unwrap().restores.unwrap();
        assert_eq!(restores.core, usize::from(ended));
    }
}

/// The lines that are only told for debugging ([`crate::debugging`]) fail nothing.
#[test]
fn what_is_told_for_debugging_fails_nothing() {
    let mut logs = run();
    broken(&mut logs[0], |line| {
        matches!(line.kind, Kind::Stopped(_)).then(|| {
            let kinds = crate::debugging::tests::kinds();
            let kinds = kinds.into_iter().chain([line.kind.clone()]);
            kinds
                .map(|kind| Line {
                    kind,
                    ..line.clone()
                })
                .collect()
        })
    });
    assert_eq!(failures(logs), Vec::<String>::new());
}

/// A reader whose log lacks its start is not run, and fails the check of a run the
/// rest of which replays the same.
#[test]
fn a_reader_that_did_not_run_fails_the_check() {
    let mut logs = run();
    let listener = &mut logs[1];
    let first = listener.lines[0].n;
    let start = |line: &Numbered| matches!(line.line.kind, Kind::Process(_) | Kind::Thread(_));
    let count = listener.lines.iter().take_while(|line| start(line)).count();
    listener.lines.drain(..count);
    listener.lacks = Some(Lacks {
        first,
        count: u64::try_from(count).unwrap(),
    });
    assert_eq!(
        failures(logs),
        ["listener-7-1-2 was not run: its log lacks its start and holds no whole checkpoint"]
    );
}
