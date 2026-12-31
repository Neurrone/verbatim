//! Scripted tests of the guardian's pure rules, each step's postcondition
//! exact (ADR 0010, "The guardian").

use std::cell::{Cell, RefCell};
use std::io;
use std::num::NonZeroU64;
use std::time::Duration;

use verbatim_model::{CORE_ACTIVITY_LIMIT, CoreThread};

use verbatim_protocol::peer::end::{
    CoreEnd, CoreExit, FAST_FAIL, SHUTDOWN_LIMIT, TERMINATED_BOUND,
};

use super::{
    After, Asked, BREAKER_WINDOW, Breaker, Extensions, Generation, GenerationEvent, GenerationWait,
    Judgement, Judging, MOST_WATCHED, Opened, Progress, STARTUP_LIMIT, Session, Then,
    after_generation, judge_exit, start_within,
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
fn reads_come_a_core_activity_limit_apart() {
    let mut judging = Judging::starting(at(10));
    let first = at(10) + CORE_ACTIVITY_LIMIT;
    assert_eq!(judging.due(), Some(first));
    let mut reads = 0;
    // A wake before the read is due reads nothing.
    for (now, read) in [(at(10), 0), (first, 1)] {
        let _ = judging.read_if_due(now, || {
            reads += 1;
            stamp(5)
        });
        assert_eq!(reads, read);
    }
    assert_eq!(judging.due(), Some(first + CORE_ACTIVITY_LIMIT));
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
    let third = at(5) + BREAKER_WINDOW;
    assert_eq!(breaker.count(third), Then::Restart);
    assert_eq!(breaker.history(), &[at(10), third]);
    let inside = at(9) + BREAKER_WINDOW;
    assert_eq!(breaker.extensions(inside), Extensions::Off);
    assert_eq!(breaker.extensions(inside + at(1)), Extensions::On);
    assert_eq!(breaker.count(third + BREAKER_WINDOW), Then::Restart);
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

/// A dead Core's job, holding processes until a test has them exit, and what the
/// guardian did of them.
#[derive(Default)]
struct Job {
    /// Its processes; none where they cannot be listed.
    processes: Option<Vec<u32>>,
    /// One of them that cannot be opened.
    unopenable: Option<u32>,
    told: RefCell<Vec<String>>,
}

impl Job {
    fn of(processes: impl Into<Vec<u32>>) -> Self {
        Self {
            processes: Some(processes.into()),
            ..Self::default()
        }
    }

    fn tell(&self, line: String) {
        self.told.borrow_mut().push(line);
    }
}

impl Generation for Job {
    type Process = u32;

    fn list(&self) -> Option<Vec<u32>> {
        self.processes.clone()
    }

    fn open(&self, pid: u32) -> Opened<u32> {
        if self.unopenable == Some(pid) {
            Opened::Passed
        } else {
            Opened::Process(pid)
        }
    }

    fn terminate(&self) {
        self.tell("terminate".to_owned());
    }

    fn exited(&self, pid: u32, _: &u32) {
        self.tell(format!("exited {pid}"));
    }

    fn left(&self, pid: u32, _: &u32) {
        self.tell(format!("left {pid}"));
    }
}

/// The wait for a job's processes, which have [`SHUTDOWN_LIMIT`] to exit cleanly.
struct Waited {
    job: Job,
    /// None once the generation is gone.
    wait: Option<GenerationWait<u32>>,
}

impl Waited {
    /// The wait from Core's own exit, at 0.
    fn after_exit(job: Job) -> Self {
        let progress = GenerationWait::after_exit(&job, at(0), SHUTDOWN_LIMIT);
        let mut waited = Self { job, wait: None };
        waited.moved(progress);
        waited
    }

    /// The wait from the end of `core`, hung, at 0.
    fn after_ending(core: u32, job: Job) -> Self {
        let wait = Some(GenerationWait::after_ending(core, core, at(0)));
        Self { job, wait }
    }

    fn moved(&mut self, progress: Progress<u32>) {
        self.wait = match progress {
            Progress::Waiting(wait) => Some(wait),
            Progress::Gone(_) => None,
        };
    }

    fn step(&mut self, event: GenerationEvent, now: Duration) {
        let wait = self.wait.take().expect("the generation is gone already");
        self.moved(wait.step(&self.job, event, now, SHUTDOWN_LIMIT));
    }

    /// The guardian wakes at `now` for the time alone.
    fn wakes(&mut self, now: Duration) {
        self.step(GenerationEvent::Time, now);
    }

    /// The process `pid`, waited on, exits at `now`.
    fn exits(&mut self, pid: u32, now: Duration) {
        if let Some(processes) = &mut self.job.processes {
            processes.retain(|process| *process != pid);
        }
        let wait = self.wait.as_ref().expect("the generation is gone already");
        let index = (wait.waited().iter()).position(|waited| **waited == pid);
        self.step(GenerationEvent::Exited(index.expect("waited on")), now);
    }

    /// The processes waited on, in their ids' order.
    fn on(&self) -> Vec<u32> {
        let waited = self.wait.as_ref().map(GenerationWait::waited);
        let mut on: Vec<u32> = waited.into_iter().flatten().copied().collect();
        on.sort_unstable();
        on
    }

    /// When the wait must wake; none once the generation is gone.
    fn due(&self) -> Option<Duration> {
        self.wait.as_ref().map(GenerationWait::due)
    }

    /// What the guardian did since this was last asked.
    fn told(&self) -> Vec<String> {
        self.job.told.take()
    }
}

#[test]
fn a_job_that_empties_within_the_clean_wait_is_gone() {
    let mut waited = Waited::after_exit(Job::of([11, 12]));
    assert_eq!(waited.due(), Some(SHUTDOWN_LIMIT));
    assert_eq!(waited.on(), [11, 12]);
    waited.exits(12, at(1));
    assert_eq!(waited.on(), [11]);
    waited.exits(11, at(2));
    assert_eq!(waited.due(), None);
    assert_eq!(waited.told(), ["exited 12", "exited 11"]);
}

#[test]
fn a_job_still_full_at_the_clean_deadline_is_ended_then_gone() {
    let mut waited = Waited::after_exit(Job::of([11]));
    // A wake before the deadline changes nothing.
    waited.wakes(SHUTDOWN_LIMIT / 2);
    assert_eq!(waited.due(), Some(SHUTDOWN_LIMIT));
    assert_eq!(waited.told(), Vec::<String>::new());
    waited.wakes(SHUTDOWN_LIMIT);
    assert_eq!(waited.due(), Some(SHUTDOWN_LIMIT + TERMINATED_BOUND));
    waited.exits(11, SHUTDOWN_LIMIT + at(1));
    assert_eq!(waited.due(), None);
    assert_eq!(waited.told(), ["terminate", "exited 11"]);
}

/// A process that the job gains after its list was first read, as one that a reader was
/// starting, is waited on too, before and after the job is ended.
#[test]
fn a_process_started_after_the_first_list_is_waited_on() {
    for ended in [false, true] {
        let mut waited = Waited::after_exit(Job::of([11]));
        if ended {
            waited.wakes(SHUTDOWN_LIMIT);
        }
        let due = waited.due();
        waited.job.processes = Some(vec![11, 13]);
        let now = if ended { SHUTDOWN_LIMIT } else { at(0) } + at(1);
        waited.exits(11, now);
        assert_eq!((waited.on(), waited.due()), (vec![13], due), "{ended}");
        waited.exits(13, now);
        assert_eq!(waited.due(), None, "{ended}");
    }
    // One that starts while the others are waited on is there as the job is ended.
    let mut waited = Waited::after_exit(Job::of([11]));
    waited.job.processes = Some(vec![11, 13]);
    waited.wakes(SHUTDOWN_LIMIT);
    assert_eq!(waited.on(), [11, 13]);
}

/// A list that cannot be read is no empty job, whose next Core would start beside
/// readers that still run. As Core exits, and as a process does in the clean wait, the
/// job is ended; once it is, the bound is waited, with nothing more to watch.
#[test]
fn an_unread_list_ends_the_job_and_waits_the_bound() {
    let mut waited = Waited::after_exit(Job::default());
    assert_eq!(waited.told(), ["terminate"]);
    assert_eq!(waited.due(), Some(TERMINATED_BOUND));
    waited.wakes(TERMINATED_BOUND);
    assert_eq!(waited.due(), None);

    let mut waited = Waited::after_exit(Job::of([11]));
    waited.job.processes = None;
    waited.exits(11, at(1));
    assert_eq!(waited.told(), ["exited 11", "terminate"]);
    assert_eq!(waited.due(), Some(at(1) + TERMINATED_BOUND));

    let mut waited = Waited::after_exit(Job::of([11]));
    waited.wakes(SHUTDOWN_LIMIT);
    waited.job.processes = None;
    waited.exits(11, SHUTDOWN_LIMIT + at(1));
    assert_eq!(waited.due(), Some(SHUTDOWN_LIMIT + TERMINATED_BOUND));
    waited.wakes(SHUTDOWN_LIMIT + TERMINATED_BOUND);
    assert_eq!(waited.due(), None);
    assert_eq!(waited.told(), ["terminate", "exited 11"]);
}

/// Core's exit is waited for before its readers' clean end; a job with nothing left in
/// it as Core exits is waited for no longer.
#[test]
fn a_hung_cores_own_exit_comes_before_its_generations_wait() {
    let mut waited = Waited::after_ending(30, Job::of([30, 31]));
    assert_eq!(waited.on(), [30]);
    assert_eq!(waited.due(), Some(TERMINATED_BOUND));
    waited.exits(30, at(1));
    assert_eq!(waited.told(), ["exited 30"]);
    assert_eq!(waited.on(), [31]);
    assert_eq!(waited.due(), Some(at(1) + SHUTDOWN_LIMIT));

    assert_eq!(Waited::after_exit(Job::of([])).due(), None);
}

/// A Core that outlives its termination, as with a write its disk does not
/// answer, has its job ended at once, its readers with it; what is still
/// there at the job's own bound is left, and the next Core starts.
#[test]
fn a_core_that_outlives_its_bound_has_its_job_ended_at_once() {
    let mut waited = Waited::after_ending(30, Job::of([30, 31]));
    waited.wakes(TERMINATED_BOUND / 2);
    assert_eq!(waited.told(), Vec::<String>::new());
    waited.wakes(TERMINATED_BOUND);
    assert_eq!(waited.told(), ["terminate"]);
    assert_eq!(waited.on(), [30, 31]);
    let left = TERMINATED_BOUND * 2;
    assert_eq!(waited.due(), Some(left));
    waited.wakes(left);
    assert_eq!(waited.due(), None);
    assert_eq!(waited.told(), ["left 31", "left 30"]);
}

#[test]
fn at_most_56_processes_are_waited_and_each_exit_refills_its_place() {
    let mut waited = Waited::after_exit(Job::of(Vec::from_iter(100..160)));
    let first = waited.on();
    assert_eq!(first.len(), MOST_WATCHED);
    waited.exits(first[0], at(1));
    let second = waited.on();
    assert_eq!(second.len(), MOST_WATCHED);
    assert!(!second.contains(&first[0]), "the exited one left the wait");
    let refilled = second.iter().filter(|pid| !first.contains(pid));
    assert_eq!(refilled.count(), 1, "one place refilled");
}

#[test]
fn a_process_not_opened_is_not_waited_on() {
    let mut job = Job::of([11, 12]);
    job.unopenable = Some(12);
    let mut waited = Waited::after_exit(job);
    assert_eq!(waited.on(), [11]);
    waited.exits(11, at(1));
    assert_eq!(waited.due(), None);
}
