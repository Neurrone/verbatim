//! A reader's workers in the replay: the one that could not start, and
//! what the root says of one its shell does not hold.

use super::*;
use verbatim_windows_calls::api::route::Route;

use verbatim_protocol::peer::batch::{Batch, BatchStep, Op, Read, ReadSet};
use verbatim_reader_rules_rewrite::bench::Uncaught;
use verbatim_reader_rules_rewrite::job::{Taken, ToWorker};
use verbatim_reader_rules_rewrite::run::Run;
use verbatim_reader_rules_rewrite::shell::Ending;
use verbatim_reader_rules_rewrite::worker::Outcome;

/// A worker the reader could not start tells the root so before its first
/// turn, by Windows' own failure, which the replay takes from the
/// recording: the reader ends there with nothing listed, as the live one
/// did, whether or not the root had already sent it its end, as it does a
/// closing slot's next worker's in the step that starts it. The same word of
/// a worker the replayed root never started, or of one that took its end, is
/// a miss.
#[test]
fn a_worker_that_could_not_start_ends_the_reader_as_recorded() {
    let id = WorkerId::mint(40);
    let started = || Effect::Start(id);
    let ended = || Effect::End(id, Outcome::Done);
    // What the root did of it, whether it took its end, and what that lists.
    for (effects, took, listed) in [
        (vec![started()], false, 0),
        (vec![started(), ended()], false, 0),
        (vec![started(), ended()], true, 1),
        (Vec::new(), false, 1),
    ] {
        let Logged {
            world,
            judge,
            thread,
            lines,
        } = world_of(|memory| {
            if effects.len() > 1 {
                let end: ToWorker<Element, FromListener> = ToWorker::end(id, Outcome::Done);
                let _ = memory.recorder.send(Route::RootToWorker(id.get()), end);
            }
            let recorder = memory.recorder;
            let told = std::thread::spawn(move || {
                let item: Item<Element, FromListener> =
                    Item::Unstarted(id, "no apartment".to_owned());
                recorder.send(Route::UnstartedWorker, item)
            });
            memory.recorder.take(told.join().unwrap());
        });
        let (mut reader, _) = Reader::start(
            &Start::Listener {
                windows_crash_dumps: false,
                ignored: Vec::new(),
            },
            TRACE.origin(),
            (&world, false),
            (thread, lines[0]),
        )
        .unwrap();
        let Reader::Listener(reading, _) = &mut reader else {
            unreachable!("a listener");
        };
        let start = reading.bench.before();
        shell::make(&mut reading.bench, effects, &start, &mut Left::default()).unwrap();
        if took {
            let ended = reading.bench.serve(id, Uncaught);
            assert!(matches!(ended, Some(Ok(Taken::Ended))), "{ended:?}");
        }
        judge.borrow_mut().misses.clear();
        let taken = *lines.last().unwrap();
        let kind = world.borrow().process().lines[taken].kind.clone();
        let written = reader.main((thread, taken), &kind);
        assert!(written.is_empty(), "{written:?}");
        assert_eq!(reader.ended(), listed == 0);
        let judge = judge.borrow();
        assert_eq!(judge.misses.len(), listed, "{:?}", judge.misses);
        assert!(judge.departures.is_empty(), "{:?}", judge.departures);
    }
}

/// A job, the end or the abandonment of a worker the shell does not hold is
/// a defect that ends the reader, in the replay as live.
#[test]
fn a_worker_the_shell_does_not_hold_ends_the_reader_at_a_defect() {
    let Logged { world, .. } = world_of(|memory| memory.recorder.input());
    let Some(job @ Effect::Job(..)) = super::starts::plain_read(2).pop() else {
        panic!("the plain worker is given the read");
    };
    for effect in [
        job,
        Effect::End(WorkerId::mint(9), Outcome::Done),
        Effect::Abandon(WorkerId::mint(9)),
    ] {
        let mut bench = bench(&world);
        let start = bench.before();
        let made = shell::make(&mut bench, vec![effect], &start, &mut Left::default());
        assert!(
            matches!(made, Err(Stopped::Ends(Ending::Defect(_)))),
            "{made:?}"
        );
    }
}

/// Worker 40's end is held against the one its root sent: the same one takes
/// it with nothing listed, a worker the restored root held abandoned among
/// them; another's content is a departure, and one the root never sent a
/// miss.
#[test]
fn a_workers_end_is_the_one_its_root_sent() {
    let id = WorkerId::mint(40);
    let own = || {
        let read = Op::Read(BatchStep::boxed(Read {
            subject: fixtures::focus_subject(),
            set: ReadSet::new(),
        }));
        Outcome::<Element, FromListener>::Ran(Run::new(
            RequestNumber(NonZeroU64::MIN),
            None,
            Batch::new(vec![read], Vec::new()).unwrap(),
            TRACE,
        ))
    };
    // What the root sent it, and how many misses and departures that lists:
    // another's content differs as it is sent, and as it is taken.
    for (sent, abandoned, listed) in [
        (Some(Outcome::Done), false, (0, 0)),
        (Some(Outcome::Done), true, (0, 0)),
        (Some(own()), false, (0, 2)),
        (None, false, (1, 0)),
    ] {
        let Logged {
            world,
            judge,
            thread,
            lines,
        } = world_of(|memory| {
            let end: ToWorker<Element, FromListener> = ToWorker::end(id, Outcome::Done);
            let end = memory.recorder.send(Route::RootToWorker(id.get()), end);
            memory.recorder.take(end);
        });
        let (mut reader, _) = Reader::start(
            &Start::Listener {
                windows_crash_dumps: false,
                ignored: Vec::new(),
            },
            TRACE.origin(),
            (&world, false),
            (thread, lines[0]),
        )
        .unwrap();
        let Reader::Listener(reading, _) = &mut reader else {
            unreachable!("a listener");
        };
        let mut effects = Vec::new();
        if abandoned {
            reading.bench.restore_abandoned(id);
        } else {
            effects.push(Effect::Start(id));
        }
        effects.extend(sent.map(|sent| Effect::End(id, sent)));
        let start = reading.bench.before();
        shell::make(&mut reading.bench, effects, &start, &mut Left::default()).unwrap();
        judge.borrow_mut().misses.clear();
        reader.work((thread, *lines.last().unwrap()), id.get());
        let judge = judge.borrow();
        assert_eq!(
            (judge.misses.len(), judge.departures.len()),
            listed,
            "{:?} {:?}",
            judge.misses,
            judge.departures
        );
    }
}

/// A job sent to a worker whose job panicked, which the live shell logs as a
/// defect, is a miss, and does not run.
#[test]
fn a_job_sent_after_a_panic_is_a_miss() {
    let read = || {
        let mut read = super::starts::plain_read(2);
        let Some(Effect::Job(posted, job, names)) = read.pop() else {
            panic!("the plain worker is given the read");
        };
        let to = posted.worker();
        (
            posted,
            ToWorker::<Element, FromListener>::job(to, job, names),
        )
    };
    let id = read().0.worker();
    let Logged {
        world,
        judge,
        thread,
        lines,
    } = world_of(|memory| {
        let recorder = memory.recorder;
        let jobs = [read(), read()].map(|(_, job)| {
            let job = serde_json::to_value(job).unwrap();
            recorder.send(Route::RootToWorker(id.get()), job)
        });
        let works = std::thread::Builder::new().name(verbatim_recording::threads::worker(id.get()));
        let works = works.spawn(move || {
            let [first, second] = jobs;
            recorder.take(first);
            recorder.clock(7);
            let told: Item<Element, FromListener> = Item::Panicked(id);
            let _ = recorder.send(Route::WorkerToRoot, told);
            recorder.take(second);
        });
        works.unwrap().join().unwrap();
    });
    let (mut reader, _) = Reader::start(
        &Start::Listener {
            windows_crash_dumps: false,
            ignored: Vec::new(),
        },
        TRACE.origin(),
        (&world, false),
        (thread, lines[0]),
    )
    .unwrap();
    let Reader::Listener(reading, _) = &mut reader else {
        unreachable!("a listener");
    };
    let start = reading.bench.before();
    let mut effects = vec![Effect::Start(id)];
    effects.extend(super::starts::plain_read(2));
    effects.extend(super::starts::plain_read(2));
    shell::make(&mut reading.bench, effects, &start, &mut Left::default()).unwrap();
    let takes: Vec<(ThreadNo, usize)> = {
        let world = world.borrow();
        let process = world.process();
        let takes = process.lines.iter().enumerate();
        let takes = takes.filter(|(_, line)| matches!(line.kind, Kind::Take(_)));
        takes
            .map(|(place, _)| (process.thread_of(place).unwrap(), place))
            .collect()
    };
    let [first, second] = takes.as_slice() else {
        panic!("two takes: {takes:?}");
    };
    reader.work(*first, id.get());
    judge.borrow_mut().misses.clear();
    reader.work(*second, id.get());
    let after = &judge.borrow().misses;
    assert!(
        matches!(after.as_slice(), [miss] if miss.contains("whose job panicked")),
        "{after:?}"
    );
}

/// A worker's abandonment is held against its line: the one recorded lists
/// nothing, another worker's is a departure, and one that is lost or
/// added is a miss.
#[test]
fn a_worker_is_abandoned_as_recorded() {
    let of = |worker: u64| serde_json::json!({ "worker": worker });
    for (recorded, abandoned, listed) in [
        (&[1][..], &[1][..], (0, 0)),
        (&[1, 2], &[1, 2], (0, 0)),
        (&[1], &[2], (0, 1)),
        (&[1], &[], (1, 0)),
        (&[], &[1], (1, 0)),
        (&[], &[], (0, 0)),
    ] {
        let Logged {
            world,
            judge,
            thread,
            lines,
        } = world_started(|memory| {
            for worker in recorded {
                let _ = memory.recorder.send(Route::WorkerAbandoned, of(*worker));
            }
            // The thread goes on to another turn.
            memory.recorder.input();
        });
        let next = *lines.last().unwrap();
        let mut bench = bench(&world);
        let by = bench.before();
        let started = [1, 2].map(|id| Effect::Start(WorkerId::mint(id)));
        let abandons = abandoned
            .iter()
            .map(|id| Effect::Abandon(WorkerId::mint(*id)));
        let effects = started.into_iter().chain(abandons).collect();
        shell::make(&mut bench, effects, &by, &mut Left::default()).unwrap();
        // That turn finds a line of the one before left.
        world.borrow_mut().enter(thread, next);
        let judge = judge.borrow();
        assert_eq!(
            (judge.misses.len(), judge.departures.len()),
            listed,
            "{recorded:?}, {abandoned:?}: {judge:?}"
        );
    }
}
