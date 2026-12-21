//! A reader's workers in the replay: the one that could not start, and
//! what the root says of one its shell does not hold.

use super::*;

use verbatim_protocol::peer::batch::{Batch, BatchStep, Op, Read, ReadSet};
use verbatim_reader_rules_rewrite::job::ToWorker;
use verbatim_reader_rules_rewrite::run::Run;
use verbatim_reader_rules_rewrite::shell::Ending;
use verbatim_reader_rules_rewrite::worker::Outcome;

/// A worker the reader could not start tells the root so before its first
/// turn, by Windows' own failure, which the replay takes from the
/// recording: the reader ends there with nothing listed, as the live one
/// did. The same word of a worker the replayed root never started is a
/// departure.
#[test]
fn a_worker_that_could_not_start_ends_the_reader_as_recorded() {
    for (started, listed) in [(true, 0), (false, 1)] {
        let Logged {
            world,
            judge,
            thread,
            lines,
        } = world_of(|memory| {
            memory.recorder.input();
            let recorder = memory.recorder;
            let told = std::thread::spawn(move || {
                let item: Item<Element, FromListener> =
                    Item::Unstarted(WorkerId::mint(40), "no apartment".to_owned());
                recorder.send(item)
            });
            memory.recorder.take(told.join().unwrap());
        });
        let (mut reader, _) = Reader::start(
            &Start::Listener {
                ignored: Vec::new(),
            },
            TRACE.origin(),
            (&world, super::super::RecordedEnd::Otherwise, false),
            (thread, lines[0]),
        )
        .unwrap();
        let Reader::Listener(reading, _) = &mut reader else {
            unreachable!("a listener");
        };
        if started {
            let effects = vec![Effect::Start(WorkerId::mint(40))];
            let start = reading.bench.before();
            shell::make(&mut reading.bench, effects, &start, &mut Left::default()).unwrap();
        }
        judge.borrow_mut().misses.clear();
        let taken = *lines.last().unwrap();
        let kind = world.borrow().process().lines[taken].kind.clone();
        let written = reader.main((thread, taken), &kind);
        assert!(written.is_empty(), "{written:?}");
        assert_eq!(reader.ended(), started);
        let judge = judge.borrow();
        assert!(judge.misses.is_empty(), "{:?}", judge.misses);
        assert_eq!(judge.departures.len(), listed, "{:?}", judge.departures);
    }
}

/// The end or the abandonment of a worker the shell does not hold is a
/// defect that ends the reader, in the replay as live.
#[test]
fn a_worker_the_shell_does_not_hold_ends_the_reader_at_a_defect() {
    let Logged { world, .. } = world_of(|memory| memory.recorder.input());
    for effect in [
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
    // What the root sent it, and how many misses and departures that lists.
    for (sent, abandoned, listed) in [
        (Some(Outcome::Done), false, (0, 0)),
        (Some(Outcome::Done), true, (0, 0)),
        (Some(own()), false, (0, 1)),
        (None, false, (1, 0)),
    ] {
        let Logged {
            world,
            judge,
            thread,
            lines,
        } = world_of(|memory| {
            let end: ToWorker<Element, FromListener> = ToWorker::End(Outcome::Done);
            memory.recorder.input();
            let end = memory.recorder.send(end);
            memory.recorder.take(end);
        });
        let (mut reader, _) = Reader::start(
            &Start::Listener {
                ignored: Vec::new(),
            },
            TRACE.origin(),
            (&world, super::super::RecordedEnd::Otherwise, false),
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
