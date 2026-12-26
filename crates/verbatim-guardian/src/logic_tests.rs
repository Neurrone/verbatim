//! Scripted tests of the guardian's pure rules, each step's postcondition
//! exact (ADR 0010, "The guardian").

use std::cell::RefCell;
use std::collections::VecDeque;
use std::num::NonZeroU64;
use std::time::Duration;

use verbatim_model::{CORE_ACTIVITY_LIMIT, CoreThread};

use verbatim_protocol::peer::end::{
    CoreEnd, CoreExit, FAST_FAIL, SHUTDOWN_LIMIT, TERMINATED_BOUND,
};

use super::{
    After, Asked, BREAKER_WINDOW, Breaker, Confirm, Extensions, Generation, GenerationEvent,
    GenerationWait, Judgement, Judging, MOST_WATCHED, Opened, Progress, Session, StampWatch, Then,
    Verdict, after_generation, judge_exit,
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

#[test]
fn a_value_is_stuck_only_at_its_fourth_read() {
    let watch = StampWatch::Idle;
    let (watch, verdict) = watch.read(stamp(7));
    assert_eq!(
        (watch, verdict),
        (StampWatch::Busy { value: nz(7) }, Verdict::Fine)
    );
    let (watch, verdict) = watch.read(stamp(7));
    assert_eq!(
        (watch, verdict),
        (
            StampWatch::Confirming {
                value: nz(7),
                read: Confirm::First
            },
            Verdict::Again {
                value: nz(7),
                read: Confirm::First
            }
        )
    );
    let (watch, verdict) = watch.read(stamp(7));
    assert_eq!(
        (watch, verdict),
        (
            StampWatch::Confirming {
                value: nz(7),
                read: Confirm::Second
            },
            Verdict::Again {
                value: nz(7),
                read: Confirm::Second
            }
        )
    );
    let (watch, verdict) = watch.read(stamp(7));
    assert_eq!(
        (watch, verdict),
        (StampWatch::Idle, Verdict::Stuck { value: nz(7) })
    );
}

/// A turn a read saw again is told with its stamp and the reads that have seen
/// it, and starts from the first after an idle read, another turn or a resume.
#[test]
fn a_turn_seen_again_is_counted_from_its_first_read() {
    let mut judging = Judging::starting(at(0));
    let mut second = 0;
    let mut read = |judging: &mut Judging, value| {
        second += 1;
        judging
            .read_if_due(at(second), || stamp(value))
            .seen_again()
    };
    assert_eq!(read(&mut judging, 7), None);
    assert_eq!(read(&mut judging, 7), Some((nz(7), 2)));
    assert_eq!(read(&mut judging, 7), Some((nz(7), 3)));
    assert_eq!(read(&mut judging, 7), Some((nz(7), 4)));
    // One not ended, under a debugger, is counted anew.
    assert_eq!(read(&mut judging, 7), None);
    assert_eq!(read(&mut judging, 7), Some((nz(7), 2)));
    assert_eq!(read(&mut judging, 8), None);
    assert_eq!(read(&mut judging, 8), Some((nz(8), 2)));
    assert_eq!(read(&mut judging, 0), None);
    assert_eq!(read(&mut judging, 8), None);
    assert_eq!(read(&mut judging, 8), Some((nz(8), 2)));
    judging.resume();
    assert_eq!(read(&mut judging, 8), None);
    assert_eq!(read(&mut judging, 8), Some((nz(8), 2)));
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
fn a_resume_discards_the_reads_under_way() {
    let mut judging = Judging::starting(at(0));
    let stuck = Verdict::Stuck { value: nz(5) };
    for second in 1..=3 {
        assert_ne!(judging.read_if_due(at(second), || stamp(5)), stuck);
    }
    judging.resume();
    assert_eq!(
        judging,
        Judging::On {
            watch: StampWatch::Idle,
            next: at(4)
        }
    );
    for second in 4..=6 {
        assert_ne!(judging.read_if_due(at(second), || stamp(5)), stuck);
    }
    assert_eq!(judging.read_if_due(at(7), || stamp(5)), stuck);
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

#[test]
fn a_crash_before_a_sign_out_awaits_the_session() {
    // A crash counted while going, then the query, then the
    // generation's end.
    let mut breaker = Breaker::default();
    let then = judge_exit(
        Asked::Unasked,
        CoreExit::Crashed(0xC000_0005),
        Session::Going,
        &mut breaker,
        at(0),
    )
    .then;
    assert_eq!(then, Then::Restart);
    assert_eq!(
        after_generation(false, then, Session::MayEnd),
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
fn an_empty_job_is_gone_at_once() {
    let script = Script::new(vec![Some(vec![])]);
    gone(&GenerationWait::after_exit(&script, at(0), SHUTDOWN_LIMIT));
    assert_eq!(script.calls(), ["list Some([])"]);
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
