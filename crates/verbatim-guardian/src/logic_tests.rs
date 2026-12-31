//! Scripted tests of the guardian's pure rules, each step's postcondition
//! exact (ADR 0010, "The guardian").

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::io;
use std::num::NonZeroU64;
use std::time::Duration;

use verbatim_model::{CORE_ACTIVITY_LIMIT, CoreThread};

use verbatim_protocol::peer::end::{
    CoreEnd, CoreExit, FAST_FAIL, SHUTDOWN_LIMIT, TERMINATED_BOUND,
};

use super::{
    After, Asked, BREAKER_WINDOW, Breaker, Extensions, Generation, GenerationEvent, GenerationWait,
    Judgement, Judging, MOST_WATCHED, Opened, Progress, STARTUP_LIMIT, Session, StampWatch, Then,
    Verdict, after_generation, judge_exit, start_within,
};

const fn at(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

const fn stamp(value: u64) -> CoreThread {
    CoreThread::of_stamp(value)
}

fn nz(value: u64) -> NonZeroU64 {
    NonZeroU64::new(value).unwrap()
}

/// A Core whose creation Windows held for longer than its limit is not due when
/// it exists, which is when a restart as the last Core exits is first judged,
/// nor when something else wakes the guardian a second later: it has its whole
/// limit from there. One held for no time has the same.
#[test]
fn a_core_has_its_whole_limit_from_when_it_exists() {
    for held in [at(0), STARTUP_LIMIT + at(6)] {
        let now = Cell::new(at(100));
        let start = || {
            now.set(now.get() + held);
            Ok(((), 7))
        };
        let clock = || Ok(now.get());
        let end = |(): &()| panic!("it is judged");
        let ((), _, due) = start_within(STARTUP_LIMIT, start, clock, end).unwrap();
        let exists = now.get();
        assert!(exists < due, "a restart, held for {held:?}");
        assert!(exists + at(1) < due, "woken since, held for {held:?}");
        assert_eq!(due.checked_sub(exists), Some(STARTUP_LIMIT));
    }
}

/// A process that exists and has no id, or whose limit cannot be told, is ended, and
/// why it could not be is told with the rest; one that was never made is not.
#[test]
fn a_process_that_cannot_be_judged_is_ended() {
    let refused = |why: &str| Err(io::Error::other(why.to_owned()));
    let tried = |made: io::Result<(u8, u32)>, clock, end: io::Result<()>| {
        let ended = Cell::new(None);
        let end = |process: &u8| {
            ended.set(Some(*process));
            end
        };
        let why = start_within(STARTUP_LIMIT, || made, || clock, end).unwrap_err();
        (ended.get(), why.to_string())
    };
    let clock = || refused("no clock");
    assert_eq!(
        tried(Ok((3, 7)), clock(), Ok(())),
        (Some(3), "no clock".to_owned())
    );
    let (ended, why) = tried(Ok((3, 7)), clock(), Err(io::Error::other("held")));
    assert_eq!(ended, Some(3));
    assert!(why.contains("no clock") && why.contains("held"), "{why}");
    assert_eq!(tried(Ok((3, 0)), Ok(at(1)), Ok(())).0, Some(3));
    let unmade = Err(io::Error::other("no process"));
    assert_eq!(
        tried(unmade, Ok(at(1)), Ok(())),
        (None, "no process".to_owned())
    );
}

/// A turn a read saw again is told with its stamp and the reads that have seen it,
/// and a turn is counted from the first read that finds it: after an idle read, at
/// whatever read of another turn it comes, and after a resume. A Core that goes from
/// turn to turn is so never told of, nor ended at the fourth read.
#[test]
fn a_turn_seen_again_is_counted_from_its_first_read() {
    let mut judging = Judging::starting(at(0));
    let mut now = at(0);
    let mut read = |judging: &mut Judging, (value, seen): (u64, Option<u8>), after: &str| {
        now += CORE_ACTIVITY_LIMIT;
        let told = judging.read_if_due(now, || stamp(value)).seen_again();
        assert_eq!(told, seen.map(|seen| (nz(value), seen)), "{value}, {after}");
    };
    for (reads, after) in [
        (&[(0, None), (7, None)][..], "an idle read"),
        (
            &[(8, None), (8, Some(2)), (8, Some(3)), (8, Some(4))],
            "one read of another",
        ),
        (&[(8, None), (8, Some(2))], "its fourth, under a debugger"),
        (&[(9, None), (9, Some(2)), (9, Some(3))], "two of another"),
        (&[(10, None), (10, Some(2))], "three of another"),
        (&[(0, None), (10, None), (10, Some(2))], "an idle read"),
    ] {
        for told in reads {
            read(&mut judging, *told, after);
        }
    }
    judging.resume();
    for told in [(10, None), (10, Some(2))] {
        read(&mut judging, told, "a resume");
    }
}

#[test]
fn a_changed_value_or_a_zero_starts_again() {
    let (watch, _) = StampWatch::Idle.read(stamp(7));
    let (watch, _) = watch.read(stamp(7));
    let (watch, _) = watch.read(stamp(7));
    let (watch, verdict) = watch.read(stamp(8));
    assert_eq!(
        (watch, verdict),
        (StampWatch::Busy { value: nz(8) }, Verdict::Fine)
    );
    let (watch, _) = watch.read(stamp(8));
    let (watch, verdict) = watch.read(stamp(0));
    assert_eq!((watch, verdict), (StampWatch::Idle, Verdict::Fine));
    let (watch, verdict) = watch.read(stamp(8));
    assert_eq!(
        (watch, verdict),
        (StampWatch::Busy { value: nz(8) }, Verdict::Fine)
    );
}

#[test]
fn reads_come_a_core_activity_limit_apart() {
    let mut judging = Judging::starting(at(10));
    assert_eq!(judging.due(), Some(at(10) + CORE_ACTIVITY_LIMIT));
    // A wake before the read is due reads nothing.
    let mut reads = 0;
    let _ = judging.read_if_due(at(10), || {
        reads += 1;
        stamp(5)
    });
    assert_eq!(reads, 0);
    let _ = judging.read_if_due(at(11), || {
        reads += 1;
        stamp(5)
    });
    assert_eq!(reads, 1);
    assert_eq!(judging.due(), Some(at(12)));
}

#[test]
fn judging_off_takes_no_read_and_sets_no_timer() {
    let mut judging = Judging::Off;
    assert_eq!(judging.due(), None);
    for second in 0..10 {
        let verdict = judging.read_if_due(at(second), || panic!("no read while off"));
        assert_eq!(verdict, Verdict::Fine);
    }
}

#[test]
fn the_breaker_restarts_twice_then_exits_within_its_window() {
    let mut breaker = Breaker::default();
    assert_eq!(breaker.extensions(at(0)), Extensions::On);
    assert_eq!(breaker.count(at(0)), Then::Restart);
    assert_eq!(breaker.extensions(at(1)), Extensions::On);
    assert_eq!(breaker.count(at(10)), Then::Restart);
    assert_eq!(breaker.extensions(at(11)), Extensions::Off);
    assert_eq!(breaker.count(at(20)), Then::Exit);
}

#[test]
fn the_breaker_forgets_an_exit_past_its_window() {
    let mut breaker = Breaker::default();
    assert_eq!(breaker.count(at(0)), Then::Restart);
    assert_eq!(breaker.count(at(10)), Then::Restart);
    assert_eq!(breaker.count(at(125)), Then::Restart);
    assert_eq!(breaker.history(), &[at(10), at(125)]);
    assert_eq!(breaker.extensions(at(129)), Extensions::Off);
    assert_eq!(breaker.extensions(at(130)), Extensions::On);
    assert_eq!(breaker.count(at(245)), Then::Restart);
}

#[test]
fn an_exit_is_judged_by_what_was_asked_and_its_code() {
    let mut breaker = Breaker::default();
    let stopped = CoreExit::Ended(CoreEnd::Stopped);
    let failed = CoreExit::Ended(CoreEnd::StartFailed);
    let panicked = CoreExit::Ended(CoreEnd::Panicked);
    let crashed = CoreExit::Crashed(0xC000_0005);
    let going = Session::Going;
    let uncounted = |then| Judgement {
        then,
        counted: None,
    };
    assert_eq!(
        judge_exit(Asked::Unasked, stopped, going, &mut breaker, at(0)),
        uncounted(Then::Exit)
    );
    assert_eq!(
        judge_exit(Asked::Unasked, failed, going, &mut breaker, at(0)),
        uncounted(Then::Exit)
    );
    assert_eq!(breaker.history().len(), 0);
    // A stop's `then` holds whatever the code, and counts nothing.
    for exit in [stopped, panicked, crashed, CoreExit::Unread] {
        assert_eq!(
            judge_exit(Asked::Stop(Then::Restart), exit, going, &mut breaker, at(0)),
            uncounted(Then::Restart)
        );
        assert_eq!(
            judge_exit(Asked::Stop(Then::Exit), exit, going, &mut breaker, at(0)),
            uncounted(Then::Exit)
        );
    }
    assert_eq!(breaker.history().len(), 0);
    // While the session may end, a crash is not counted.
    assert_eq!(
        judge_exit(
            Asked::Unasked,
            crashed,
            Session::MayEnd,
            &mut breaker,
            at(0)
        ),
        uncounted(Then::Restart)
    );
    assert_eq!(breaker.history().len(), 0);
    // An unread code, a guardian's end, a panic's and a fast fail are counted.
    let fast_failed = CoreExit::Crashed(FAST_FAIL);
    for (counted, exit) in [
        CoreExit::Unread,
        CoreExit::EndedByGuardian,
        panicked,
        fast_failed,
    ]
    .into_iter()
    .enumerate()
    {
        let judged = judge_exit(Asked::Unasked, exit, going, &mut breaker, at(1));
        assert_eq!(judged.counted, Some(counted + 1));
    }
    // One past the window is not among them.
    let later = at(1) + BREAKER_WINDOW;
    let judged = judge_exit(Asked::Unasked, crashed, going, &mut breaker, later);
    assert_eq!(judged.counted, Some(1));
}

/// A Core that said it is quitting is never restarted nor counted, however it
/// ended; what the guardian's own stop was to lead to holds, whatever Core said.
#[test]
fn a_core_that_said_it_is_quitting_is_not_restarted() {
    let mut breaker = Breaker::default();
    let mut judge =
        |asked: Asked, exit| judge_exit(asked, exit, Session::Going, &mut breaker, at(0));
    let exits = Judgement {
        then: Then::Exit,
        counted: None,
    };
    let crashed = CoreExit::Crashed(0xC000_0005);
    for exit in [crashed, CoreExit::EndedByGuardian] {
        assert_eq!(judge(Asked::Unasked.or_quitting(true), exit), exits);
    }
    for quitting in [true, false] {
        for then in [Then::Restart, Then::Exit] {
            let asked = Asked::Stop(then).or_quitting(quitting);
            assert_eq!(judge(asked, CoreExit::EndedByGuardian).then, then);
        }
    }
    let unasked = judge(Asked::Unasked.or_quitting(false), crashed);
    assert_eq!((unasked.then, unasked.counted), (Then::Restart, Some(1)));
}

#[test]
fn a_generations_end_exits_while_a_launch_takes_over() {
    for then in [Then::Restart, Then::Exit] {
        for session in [Session::Going, Session::MayEnd] {
            assert_eq!(after_generation(true, then, session), After::Exit);
        }
    }
    assert_eq!(
        after_generation(false, Then::Exit, Session::Going),
        After::Exit
    );
    assert_eq!(
        after_generation(false, Then::Restart, Session::Going),
        After::Start
    );
    assert_eq!(
        after_generation(false, Then::Restart, Session::MayEnd),
        After::AwaitSession
    );
}

/// A scripted job: each list read takes the next script entry, and every
/// call is recorded.
struct Script {
    lists: RefCell<VecDeque<Option<Vec<u32>>>>,
    unopenable: Vec<u32>,
    calls: RefCell<Vec<String>>,
}

impl Script {
    fn new(lists: Vec<Option<Vec<u32>>>) -> Self {
        Self {
            lists: RefCell::new(lists.into()),
            unopenable: Vec::new(),
            calls: RefCell::new(Vec::new()),
        }
    }

    fn calls(&self) -> Vec<String> {
        std::mem::take(&mut *self.calls.borrow_mut())
    }
}

impl Generation for Script {
    type Process = u32;

    fn list(&self) -> Option<Vec<u32>> {
        let next = self.lists.borrow_mut().pop_front();
        let Some(listed) = next else {
            panic!("the script has a list for every read");
        };
        self.calls.borrow_mut().push(format!("list {listed:?}"));
        listed
    }

    fn open(&self, pid: u32) -> Opened<u32> {
        if self.unopenable.contains(&pid) {
            Opened::Passed
        } else {
            Opened::Process(pid)
        }
    }

    fn terminate(&self) {
        self.calls.borrow_mut().push("terminate".to_owned());
    }

    fn exited(&self, pid: u32, _: &u32) {
        self.calls.borrow_mut().push(format!("exited {pid}"));
    }

    fn left(&self, pid: u32, _: &u32) {
        self.calls.borrow_mut().push(format!("left {pid}"));
    }
}

fn waiting(progress: Progress<u32>) -> GenerationWait<u32> {
    match progress {
        Progress::Waiting(wait) => wait,
        Progress::Gone(_) => panic!("the generation is not gone yet"),
    }
}

fn gone(progress: &Progress<u32>) {
    assert!(matches!(progress, Progress::Gone(_)), "gone: {progress:?}");
}

fn index_of(wait: &GenerationWait<u32>, pid: u32) -> usize {
    wait.waited()
        .iter()
        .position(|waited| **waited == pid)
        .expect("waited on")
}

#[test]
fn a_job_that_empties_within_the_clean_wait_is_gone() {
    let script = Script::new(vec![
        Some(vec![11, 12]),
        Some(vec![11, 12]),
        Some(vec![11]),
        Some(vec![]),
    ]);
    let wait = waiting(GenerationWait::after_exit(&script, at(0), SHUTDOWN_LIMIT));
    assert_eq!(wait.due(), SHUTDOWN_LIMIT);
    assert_eq!(wait.waited().len(), 2);
    let index = index_of(&wait, 12);
    let wait = waiting(wait.step(
        &script,
        GenerationEvent::Exited(index),
        at(1),
        SHUTDOWN_LIMIT,
    ));
    assert_eq!(wait.waited(), vec![&11]);
    let index = index_of(&wait, 11);
    gone(&wait.step(
        &script,
        GenerationEvent::Exited(index),
        at(2),
        SHUTDOWN_LIMIT,
    ));
    assert_eq!(
        script.calls(),
        [
            "list Some([11, 12])",
            "list Some([11, 12])",
            "exited 12",
            "list Some([11])",
            "exited 11",
            "list Some([])"
        ]
    );
}

#[test]
fn a_job_still_full_at_the_clean_deadline_is_ended_then_gone() {
    let script = Script::new(vec![Some(vec![11]), Some(vec![11]), Some(vec![11])]);
    let wait = waiting(GenerationWait::after_exit(&script, at(0), SHUTDOWN_LIMIT));
    // A wake before the deadline changes nothing.
    let wait = waiting(wait.step(&script, GenerationEvent::Time, at(5), SHUTDOWN_LIMIT));
    assert!(matches!(wait, GenerationWait::Clean { .. }));
    let wait = waiting(wait.step(
        &script,
        GenerationEvent::Time,
        SHUTDOWN_LIMIT,
        SHUTDOWN_LIMIT,
    ));
    assert!(matches!(wait, GenerationWait::Terminated { .. }));
    assert_eq!(wait.due(), SHUTDOWN_LIMIT + TERMINATED_BOUND);
    let index = index_of(&wait, 11);
    let now = SHUTDOWN_LIMIT + at(1);
    let script_after = Script::new(vec![Some(vec![])]);
    gone(&wait.step(
        &script_after,
        GenerationEvent::Exited(index),
        now,
        SHUTDOWN_LIMIT,
    ));
    assert_eq!(
        script.calls(),
        [
            "list Some([11])",
            "list Some([11])",
            "terminate",
            "list Some([11])"
        ]
    );
    assert_eq!(script_after.calls(), ["exited 11", "list Some([])"]);
}

#[test]
fn a_process_still_there_at_the_bound_is_left_and_logged() {
    let script = Script::new(vec![Some(vec![11]), Some(vec![11]), Some(vec![11])]);
    let wait = waiting(GenerationWait::after_exit(&script, at(0), SHUTDOWN_LIMIT));
    let wait = waiting(wait.step(
        &script,
        GenerationEvent::Time,
        SHUTDOWN_LIMIT,
        SHUTDOWN_LIMIT,
    ));
    let _ = script.calls();
    let before = SHUTDOWN_LIMIT + TERMINATED_BOUND / 2;
    let wait = waiting(wait.step(&script, GenerationEvent::Time, before, SHUTDOWN_LIMIT));
    gone(&wait.step(
        &script,
        GenerationEvent::Time,
        SHUTDOWN_LIMIT + TERMINATED_BOUND,
        SHUTDOWN_LIMIT,
    ));
    assert_eq!(script.calls(), ["left 11"]);
}

/// After the job is ended, a list that cannot be read once a watched
/// process exits leaves the bound to decide, rather than the emptied
/// watch counting as the job gone.
#[test]
fn an_ended_jobs_unread_list_waits_the_bound() {
    let script = Script::new(vec![Some(vec![11]), Some(vec![11]), Some(vec![11])]);
    let wait = waiting(GenerationWait::after_exit(&script, at(0), SHUTDOWN_LIMIT));
    let wait = waiting(wait.step(
        &script,
        GenerationEvent::Time,
        SHUTDOWN_LIMIT,
        SHUTDOWN_LIMIT,
    ));
    let index = index_of(&wait, 11);
    let unread = Script::new(vec![None]);
    let wait = waiting(wait.step(
        &unread,
        GenerationEvent::Exited(index),
        SHUTDOWN_LIMIT + at(1),
        SHUTDOWN_LIMIT,
    ));
    assert_eq!(wait.due(), SHUTDOWN_LIMIT + TERMINATED_BOUND);
    gone(&wait.step(
        &unread,
        GenerationEvent::Time,
        SHUTDOWN_LIMIT + TERMINATED_BOUND,
        SHUTDOWN_LIMIT,
    ));
    assert_eq!(unread.calls(), ["exited 11", "list None"]);
}

#[test]
fn an_unread_list_ends_the_job_and_waits_the_bound() {
    let script = Script::new(vec![None]);
    let wait = waiting(GenerationWait::after_exit(&script, at(0), SHUTDOWN_LIMIT));
    assert_eq!(wait.waited().len(), 0);
    assert_eq!(wait.due(), TERMINATED_BOUND);
    gone(&wait.step(
        &script,
        GenerationEvent::Time,
        TERMINATED_BOUND,
        SHUTDOWN_LIMIT,
    ));
    assert_eq!(script.calls(), ["list None", "terminate"]);
}

#[test]
fn a_hung_cores_own_exit_comes_before_its_generations_wait() {
    let script = Script::new(vec![Some(vec![])]);
    let wait = GenerationWait::after_ending(3, 30, at(0));
    assert_eq!(wait.waited(), vec![&3]);
    assert_eq!(wait.due(), TERMINATED_BOUND);
    gone(&wait.step(&script, GenerationEvent::Exited(0), at(1), SHUTDOWN_LIMIT));
    assert_eq!(script.calls(), ["exited 30", "list Some([])"]);
}

/// A Core that outlives its termination, as with a write its disk does not
/// answer, has its job ended at once, its readers with it; what is still
/// there at the job's own bound is left, and the next Core starts.
#[test]
fn a_core_that_outlives_its_bound_has_its_job_ended_at_once() {
    let there = || Some(vec![30, 31]);
    let script = Script::new(vec![there(), there()]);
    let wait = GenerationWait::after_ending(3, 30, at(0));
    let early = TERMINATED_BOUND / 2;
    let wait = waiting(wait.step(&script, GenerationEvent::Time, early, SHUTDOWN_LIMIT));
    let wait = waiting(wait.step(
        &script,
        GenerationEvent::Time,
        TERMINATED_BOUND,
        SHUTDOWN_LIMIT,
    ));
    let list = "list Some([30, 31])";
    assert_eq!(script.calls(), ["terminate", list, list]);
    let left = TERMINATED_BOUND * 2;
    assert_eq!(wait.due(), left);
    gone(&wait.step(&script, GenerationEvent::Time, left, SHUTDOWN_LIMIT));
    assert_eq!(script.calls(), ["left 31", "left 30"]);
}

#[test]
fn at_most_56_processes_are_waited_and_each_exit_refills_its_place() {
    let pids: Vec<u32> = (100..160).collect();
    let script = Script::new(vec![Some(pids.clone()), Some(pids.clone())]);
    let wait = waiting(GenerationWait::after_exit(&script, at(0), SHUTDOWN_LIMIT));
    assert_eq!(wait.waited().len(), MOST_WATCHED);
    let first: Vec<u32> = wait.waited().into_iter().copied().collect();
    let wait = waiting(wait.step(&script, GenerationEvent::Exited(0), at(1), SHUTDOWN_LIMIT));
    assert_eq!(wait.waited().len(), MOST_WATCHED);
    let second: Vec<u32> = wait.waited().into_iter().copied().collect();
    assert!(
        !second.contains(&first[0]),
        "the exited process left the wait"
    );
    assert_eq!(
        second.iter().filter(|pid| !first.contains(pid)).count(),
        1,
        "one place refilled"
    );
}

#[test]
fn a_process_not_opened_is_not_waited_on() {
    let mut script = Script::new(vec![Some(vec![11, 12]), Some(vec![11, 12])]);
    script.unopenable = vec![12];
    let wait = waiting(GenerationWait::after_exit(&script, at(0), SHUTDOWN_LIMIT));
    assert_eq!(wait.waited(), vec![&11]);
}
