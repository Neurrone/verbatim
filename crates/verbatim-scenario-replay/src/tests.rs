//! The replay's whole-recording checks.

use std::num::{NonZeroU32, NonZeroU64};
use std::rc::Rc;
use verbatim_recording::recorder::testing::TestLines;
use verbatim_recording::recorder::{Carrier, Parts as _, carrier};

use verbatim_recording::ids::{Dir, LogId, PipeId, PipePlace, ReaderRole};
use verbatim_recording::line::{Gap, Kind, Line, Sent, Take};
use verbatim_recording::load::Lacks;
use verbatim_recording::memory::Memory;

use super::{Options, Replay, Turn, lost, turns};
use crate::judge::Judge;
use crate::parts::split;
use crate::recording::Process;
use crate::testing::Threads;

/// A process whose log a recorder wrote one clock read into.
fn written() -> Process {
    let memory = Memory::start(LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    })
    .unwrap();
    memory.recorder.clock(5);
    Process::of(memory.log().unwrap())
}

/// A log that lost lines in a `gap` fails the scenario, and one that lost
/// none does not.
#[test]
fn a_gap_is_a_miss() {
    let whole = written();
    let mut judge = Judge::default();
    lost(&[Rc::new(whole)], &mut judge);
    assert!(judge.misses.is_empty(), "{:?}", judge.misses);

    let mut gapped = written();
    let last = gapped.lines.last().unwrap().clone();
    gapped.lines.push(Line {
        kind: Kind::Gap(Gap {
            lost: NonZeroU64::new(3).unwrap(),
        }),
        ..last
    });
    lost(&[Rc::new(gapped)], &mut judge);
    assert_eq!(judge.misses.len(), 1, "{:?}", judge.misses);
    assert!(
        judge.misses[0].contains("lost 3 lines"),
        "{:?}",
        judge.misses
    );
}

/// A panic whose input line the log neither holds nor lacks is a miss: whether that
/// line is a callback's, whose lines the replay does not run, cannot be told.
#[test]
fn a_panic_whose_input_line_is_not_held_is_a_miss() {
    use verbatim_recording::line::{Backtrace, PanicCatch};
    use verbatim_recording::recorder::Waits;
    let memory = Memory::start(from_listener(1).pipe.child).unwrap();
    memory.recorder.input();
    memory.recorder.panic(
        ("a defect", "a.rs:1:1"),
        PanicCatch::Uncaught,
        || Backtrace::NotCaptured,
        Waits::ForTheLock,
    );
    let log = memory.log().unwrap();
    let is_input =
        |line: &verbatim_recording::load::Numbered| matches!(line.line.kind, Kind::Take(_));
    let input = log.lines.iter().find(|line| is_input(line)).unwrap().n;
    let first = input;
    for (held, lacks, listed) in [
        (true, None, 0),
        (false, None, 1),
        (false, Some(Lacks { first, count: 1 }), 0),
    ] {
        let mut log = log.clone();
        log.lines.retain(|line| held || line.n != input);
        log.lacks = lacks;
        let mut judge = Judge::default();
        lost(&[Rc::new(Process::of(log))], &mut judge);
        assert_eq!(judge.misses.len(), listed, "{:?}", judge.misses);
    }
}

/// A thread whose `thread` line a dump's window lost is named by the root
/// part's thread table, which holds every thread numbered before it.
#[test]
fn a_thread_whose_thread_line_was_lost_is_named_by_the_root_parts_table() {
    use verbatim_recording::line::{Apartment, Json, Origin};
    use verbatim_recording::recorder::{Checkpoints, Window};
    let id = LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    };
    let memory = Memory::windowed(id, Window::Bytes(NonZeroU64::new(400).unwrap())).unwrap();
    let recorder = memory.recorder;
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let _ = recorder.thread("worker", "worker", Apartment::None);
            recorder.clock(1);
        });
    });
    loop {
        match Carrier::<carrier::Part>::of(recorder).due() {
            Checkpoints::Counting(_) => recorder.clock(7),
            Checkpoints::Due(due) => {
                let state = Json::of(&serde_json::json!({})).unwrap();
                assert!(due.write(state, Vec::new()).is_some());
                break;
            }
            Checkpoints::Never => panic!("no checkpoint will be due"),
        }
    }
    let mut log = memory.log().unwrap();
    let lost = log
        .lines
        .iter()
        .position(|line| {
            matches!(&line.line.kind, Kind::Thread(start) if start.name.as_deref() == Some("worker"))
        })
        .unwrap();
    let Origin::Thread(worker) = log.lines[lost].line.th else {
        panic!("a thread's line");
    };
    log.lines.remove(lost);
    let process = Process::of(log);
    assert_eq!(process.threads[&worker].name.as_deref(), Some("worker"));
}

/// A thread that is known only by the root part's table is replayed, and no miss; one
/// the replay does not know is, but for what it wrote of a span whose start was lost.
#[test]
fn a_dumps_thread_is_unknown_by_its_name_alone() {
    use verbatim_recording::line::Checkpoint;
    use verbatim_recording::recorder::Window;
    use verbatim_recording::threads::{MAIN, worker};
    let window = Window::Bytes(NonZeroU64::new(1 << 16).unwrap());
    let memory = Memory::windowed(from_listener(1).pipe.child, window).unwrap();
    let mut threads = Threads::new(memory.recorder);
    let known = worker(1);
    for name in [MAIN, &known, "another"] {
        threads.on(name, |recorder| recorder.clock(1));
    }
    threads.root_part("{}".to_owned(), &[]);
    let unknown = |log| Process::of(log).unknown_threads().collect::<Vec<_>>();

    let whole = memory.log().unwrap();
    let found = unknown(whole.clone());
    assert!(
        matches!(&found[..], [one] if one.contains(r#"its thread "another" was not"#)),
        "{found:?}"
    );

    let mut window = whole;
    window
        .lines
        .retain(|line| !matches!(line.line.kind, Kind::Thread(_)));
    let table = |line: &verbatim_recording::load::Numbered| {
        matches!(line.line.kind, Kind::Checkpoint(Checkpoint { .. }))
    };
    assert!(window.lines.iter().any(table));
    assert_eq!(unknown(window.clone()), Vec::<String>::new());

    threads.on("another", TestLines::input);
    let after = memory.log().unwrap().lines.into_iter();
    window
        .lines
        .extend(after.skip_while(|line| !matches!(line.line.kind, Kind::Take(_))));
    assert_eq!(unknown(window).len(), 1);
}

/// The place `place` on the pipe from the listener to Core.
fn from_listener(place: u32) -> PipePlace {
    let one = NonZeroU32::MIN;
    PipePlace {
        pipe: PipeId {
            child: LogId::Reader {
                role: ReaderRole::Listener,
                pid: one,
                generation: one,
                peer: NonZeroU64::MIN,
            },
            dir: Dir::ToCore,
        },
        place: NonZeroU32::new(place).unwrap(),
    }
}

/// A reader's root takes a message as it reads it, so one place it never read
/// is passed over; past lost lines, which may have held it, none is.
#[test]
fn a_message_a_readers_root_never_read_is_a_miss_unless_lines_were_lost() {
    let mut at = from_listener(5);
    at.pipe.dir = Dir::ToChild;
    let read = |place| PipePlace {
        place: NonZeroU32::new(place).unwrap(),
        ..at
    };
    let found = |places: &[u32], lost: bool| {
        let memory = Memory::start(at.pipe.child).unwrap();
        for place in places {
            let _ = memory.recorder.receive(read(*place), ());
        }
        let mut process = Process::of(memory.log().unwrap());
        if lost {
            let last = process.lines.pop().unwrap();
            let gap = Kind::Gap(Gap {
                lost: NonZeroU64::MIN,
            });
            process.lines.push(Line {
                kind: gap,
                ..last.clone()
            });
            process.lines.push(last);
        }
        super::passed_over(&process)
    };
    assert_eq!(found(&[5, 6, 7], false), Vec::<String>::new());
    let passed = found(&[5, 7], false);
    assert_eq!(passed.len(), 1, "{passed:?}");
    assert_eq!(found(&[5, 7], true), Vec::<String>::new());
}

/// A reader's message that Core's log does not hold is past its end where the log
/// ends before it, and not where a window begins after it: the reader is then held
/// to what Core holds as the replay ends.
#[test]
fn a_message_from_before_cores_window_is_not_past_its_end() {
    let Some(path) = crate::keep::committed("editable_text/scenarios/text_box_keys") else {
        return;
    };
    let folder = verbatim_recording_db::load(&path).unwrap();
    let part = split(folder).unwrap().parts.remove(0);
    let core = part.core().clone();
    let mut replay = Replay::new(part, Options::default()).unwrap();
    let of_core = |process: &Rc<Process>| process.id == core.id;
    let at_core = replay.processes.iter().position(of_core).unwrap();
    let is_receive = |line: &Line| matches!(line.kind, Kind::Receive(_));
    let (process, place) = replay
        .processes
        .iter()
        .enumerate()
        .filter(|(process, _)| *process != at_core)
        .find_map(|(process, log)| Some((process, log.lines.iter().position(is_receive)?)))
        .unwrap();
    let line = replay.processes[process].lines[place].clone();
    let Kind::Receive(receive) = &line.kind else {
        unreachable!("found as one");
    };
    let verbatim_recording::line::Origin::Thread(thread) = line.th else {
        panic!("a thread's line");
    };
    let turn = Turn {
        time: line.t,
        process,
        place,
        thread,
    };
    let sends = |line: &&verbatim_recording::load::Numbered| matches!(&line.line.kind, Kind::Send(Sent::Pipe(at)) if *at == receive.at);
    let sent = core.lines.iter().find(sends).unwrap().n;
    let mut leaves_out = |ends: bool| {
        let mut log = core.clone();
        if ends {
            log.lines.retain(|line| line.n < sent);
        } else {
            log.lines.retain(|each| each.line.t > line.t);
            let count = log.lines[0].n.get() - 1;
            let first = NonZeroU64::MIN;
            log.lacks = Some(Lacks { first, count });
        }
        replay.processes[at_core] = Rc::new(Process::of(log));
        replay.receive(turn, receive);
        replay.past_core.contains(&process)
    };
    assert!(leaves_out(true), "Core's log ends before the message");
    assert!(!leaves_out(false), "Core's window begins after the message");
}

/// A message or hand-off that a replayed sender made, and that is not there when its
/// receiver takes it, is a miss that names it: each way between Core and a reader, and
/// from Core to speech.
#[test]
fn a_message_made_and_lost_on_the_way_is_a_miss() {
    let Some(path) = crate::keep::committed("focus/scenarios/notepad_keys") else {
        return;
    };
    let folder = verbatim_recording_db::load(&path).unwrap();
    let part = split(folder).unwrap().parts.remove(0);
    for route in ["to a reader", "to Core", "to speech"] {
        let mut replay = Replay::new(part.clone(), Options::default()).unwrap();
        let lost = turns(&replay.processes).into_iter().find_map(|turn| {
            let process = &replay.processes[turn.process];
            // A `take` names a line of its own log, and each reader's has takes too.
            let of_core = matches!(process.id, LogId::Core { .. });
            let lost = match &process.lines[turn.place].kind {
                Kind::Receive(receive) if route == "to a reader" => {
                    let at = receive.at;
                    let lost = replay.to_children.remove(&at);
                    lost.map(|_| Kind::Send(Sent::Pipe(at)))
                }
                Kind::Take(Take::Line(sent)) if of_core && route == "to speech" => {
                    let lost = replay.to_speech.remove(sent);
                    lost.map(|_| {
                        process.lines[process.place(sent.get()).unwrap()]
                            .kind
                            .clone()
                    })
                }
                Kind::Take(Take::Line(sent)) if of_core && route == "to Core" => {
                    let place = process.place(sent.get()).unwrap();
                    match &process.lines[place].kind {
                        Kind::Receive(receive) => {
                            let lost = replay.to_core.remove(&place);
                            lost.map(|_| Kind::Send(Sent::Pipe(receive.at)))
                        }
                        _ => None,
                    }
                }
                _ => None,
            };
            assert_eq!(replay.judge.borrow().misses, Vec::<String>::new());
            replay.turn(turn);
            replay.deliver_core();
            lost
        });
        let lost = lost.unwrap_or_else(|| panic!("nothing {route} to lose"));
        let judge = replay.judge.borrow();
        let [miss] = judge.misses.as_slice() else {
            panic!("one miss {route}: {:?}", judge.misses);
        };
        let named = format!("{lost:?}");
        assert!(miss.contains("its receiver was not given it"), "{miss}");
        assert!(miss.contains(&named), "{miss}");
    }
}

/// A finished replay gives its memory back: nothing it made is left alive, its
/// logs' lines, its worlds and its judge, though a reader of it added handlers,
/// whose sinks hold their world, and ended its registrations.
#[test]
fn nothing_of_a_finished_replay_is_left_alive() {
    let Some(path) = crate::keep::committed("focus/scenarios/notepad_keys") else {
        return;
    };
    let folder = verbatim_recording_db::load(&path).unwrap();
    let mut alive: Vec<Box<dyn Fn() -> usize>> = Vec::new();
    for part in split(folder).unwrap().parts {
        let replay = Replay::new(part, Options::default()).unwrap();
        for process in &replay.processes {
            let process = Rc::downgrade(process);
            alive.push(Box::new(move || process.strong_count()));
        }
        for world in &replay.worlds {
            let world = Rc::downgrade(world);
            alive.push(Box::new(move || world.strong_count()));
        }
        let judge = Rc::downgrade(&replay.judge);
        alive.push(Box::new(move || judge.strong_count()));
        assert!(alive.iter().any(|alive| alive() > 0));
        let replayed = replay.run();
        assert_eq!(replayed.judge.misses, Vec::<String>::new());
    }
    let alive: Vec<usize> = alive.iter().map(|alive| alive()).collect();
    assert_eq!(alive, vec![0; alive.len()]);
}
