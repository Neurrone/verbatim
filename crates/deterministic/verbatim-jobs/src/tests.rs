//! The order of work by itself: each job is a word, waiting and started, and
//! what one waits for is a word too.

use std::sync::mpsc::channel;

use verbatim_protocol::peer::Time;

use super::{Jobs, Next, Queue, Stands, Timers, Urgency};

type Word = &'static str;

/// The jobs, their queue, and how many timers a delayed pump asked for.
#[derive(Default)]
struct User {
    queue: Queue<Vec<Word>, u32>,
    jobs: Jobs<Word, Word, Word, Word>,
    timers: u32,
}

/// What ran next, by its word.
#[derive(Debug, PartialEq, Eq)]
enum Ran {
    Started(Word),
    Ahead(Word),
    Resumed(Word),
    /// The pump's job, with what it sorts.
    Pumped(Vec<Word>),
    Nothing,
}

impl User {
    /// What is next, which is then out with its user.
    fn next(&mut self) -> Ran {
        let timers = &mut self.timers;
        let timer = || {
            *timers = timers.saturating_add(1);
            *timers
        };
        match self.jobs.next(&mut self.queue, timer) {
            Next::Starts(_, word) => Ran::Started(word),
            Next::StartsAhead(_, word) => Ran::Ahead(word),
            Next::Resumes { front, .. } | Next::GoesOn(front) => Ran::Resumed(front),
            Next::Pumps(_) => Ran::Pumped(self.queue.take_unsorted().unwrap_or_default()),
            Next::Waits | Next::Nothing => Ran::Nothing,
        }
    }

    /// Runs what is next, which ends at once.
    fn runs(&mut self) -> Ran {
        let ran = self.next();
        if ran != Ran::Nothing {
            self.jobs.ended(&mut self.queue);
        }
        ran
    }

    /// The job that runs stops, as `front`.
    fn stops(&mut self, front: Word) -> Option<Word> {
        self.jobs.stopped(&mut self.queue, front, Time(0))
    }

    fn joins(&mut self, word: Word) {
        self.jobs.join(&mut self.queue, word);
    }

    fn asks(&mut self, asks: Urgency) {
        let timers = &mut self.timers;
        let timer = || {
            *timers = timers.saturating_add(1);
            *timers
        };
        self.jobs.ask_pump(&mut self.queue, asks, timer);
    }

    /// `word` is heard, for a pump at once.
    fn hears(&mut self, word: Word) {
        let add = |heard: Option<Vec<Word>>| {
            let mut heard = heard.unwrap_or_default();
            heard.push(word);
            (heard, ())
        };
        self.jobs
            .ask_pump_for(&mut self.queue, Urgency::Now, || 0, add);
    }

    /// What `newer` replaced, standing as `stands` says.
    fn replaces(&mut self, newer: Word, older: Word, stands: Stands) -> Vec<Word> {
        let replaces = |waiting: &Word| *waiting == older;
        self.jobs
            .join_over(&mut self.queue, newer, stands, replaces)
    }

    fn waiting(&self) -> Vec<Word> {
        self.jobs.waiting().copied().collect()
    }
}

/// Nor is what joined before it replaced until it resumes, though it runs none
/// of it.
#[test]
fn a_pause_for_some_runs_those_alone_and_gives_the_round_back() {
    let mut user = User::default();
    user.joins("pauses");
    user.asks(Urgency::Now);
    assert_eq!(user.next(), Ran::Started("pauses"));
    user.joins("first");
    user.joins("named");
    // Each joins with no job standing, and is claimed: a pause opens a round
    // in its place, and that is set back.
    let (resume, resumed) = channel();
    user.jobs.pause_for(resume, |word| *word == "named");
    assert_eq!(user.stops("pauses"), None);
    user.joins("later");
    let behind = Stands::Behind;
    assert_eq!(user.replaces("newer", "first", behind), Vec::<Word>::new());
    assert_eq!(user.replaces("newest", "later", behind), ["later"]);
    assert_eq!(user.runs(), Ran::Started("named"));
    assert!(resumed.try_recv().is_err());
    assert_eq!(user.runs(), Ran::Resumed("pauses"));
    assert_eq!(resumed.try_recv(), Ok(()));
    assert_eq!(user.runs(), Ran::Nothing, "the rest waits for a pump");
}

/// What joined first runs inside a pause for a round, and not inside one for
/// some of what waits.
#[test]
fn one_that_joins_first_runs_in_the_round_that_runs() {
    for some in [false, true] {
        let mut user = User::default();
        user.joins("pauses");
        user.asks(Urgency::Now);
        assert_eq!(user.next(), Ran::Started("pauses"));
        user.joins("waited");
        let (resume, _resumed) = channel();
        if some {
            user.jobs.pause_for(resume, |word| *word == "waited");
        } else {
            user.jobs.pause(resume);
        }
        assert_eq!(user.stops("pauses"), None);
        user.jobs.join_first(&mut user.queue, "first");
        let ran = [user.runs(), user.runs(), user.runs()];
        let (waited, pauses) = (Ran::Started("waited"), Ran::Resumed("pauses"));
        if some {
            assert_eq!(ran, [waited, pauses, Ran::Started("first")]);
        } else {
            assert_eq!(ran, [Ran::Started("first"), waited, pauses]);
        }
    }
}

#[test]
fn a_job_that_runs_ahead_and_a_pump_run_in_the_order_they_were_asked() {
    for pump_first in [false, true] {
        let mut user = User::default();
        if pump_first {
            user.hears("heard");
        }
        user.jobs.ready_ahead(&mut user.queue, "ahead");
        if !pump_first {
            user.hears("heard");
        }
        let (ahead, pumped) = (Ran::Ahead("ahead"), Ran::Pumped(vec!["heard"]));
        let asked = if pump_first {
            [pumped, ahead]
        } else {
            [ahead, pumped]
        };
        assert_eq!([user.runs(), user.runs()], asked);
    }
}

#[test]
fn a_job_that_asks_for_nothing_is_given_back_and_one_that_waits_blocks_the_rest() {
    let mut user = User::default();
    user.joins("one");
    user.joins("two");
    user.asks(Urgency::Now);
    assert_eq!(user.next(), Ran::Started("one"));
    user.jobs.waits("an answer", Time(0));
    assert_eq!(user.stops("one"), None);
    user.jobs.ready_ahead(&mut user.queue, "ahead");
    assert_eq!(user.next(), Ran::Nothing);
    let other = user.jobs.end_wait(|on, _| *on == "another", |_| true);
    assert_eq!(other, None);
    assert_eq!(user.next(), Ran::Nothing);
    let ended = user.jobs.end_wait(|on, _| *on == "an answer", |_| true);
    assert_eq!(ended, Some(("an answer", Time(0))));
    assert_eq!(user.next(), Ran::Resumed("one"));
    assert_eq!(user.stops("one"), Some("one"));
    assert_eq!(user.runs(), Ran::Ahead("ahead"));
    assert_eq!(user.runs(), Ran::Started("two"));
}

#[test]
fn a_wait_goes_on_with_the_chain_of_one_that_kept_it_alone() {
    for (kept, began) in [(true, Time(1)), (false, Time(5))] {
        let mut user = User::default();
        user.joins("asks");
        user.asks(Urgency::Now);
        assert_eq!(user.next(), Ran::Started("asks"));
        assert_eq!(user.jobs.waits_on("first", Time(1)), Time(1));
        assert_eq!(user.stops("asks"), None);
        assert!(user.jobs.end_wait(|_, _| true, |_| kept).is_some());
        assert_eq!(user.next(), Ran::Resumed("asks"));
        assert_eq!(user.jobs.waits_on("second", Time(5)), began);
    }
}

/// A delayed request starts its timer at once with nothing running, and as the
/// round runs out otherwise; a later one starts none.
#[test]
fn a_delayed_pump_is_timed_from_the_end_of_the_round_that_runs() {
    let mut user = User::default();
    user.joins("runs");
    user.asks(Urgency::Delayed);
    user.asks(Urgency::Delayed);
    assert_eq!(user.timers, 1);
    assert_eq!(user.runs(), Ran::Nothing);
    user.queue.pump_due(|timer| *timer == 9);
    assert_eq!(user.runs(), Ran::Nothing, "another's timer");
    user.queue.pump_due(|timer| *timer == 1);
    assert_eq!(user.next(), Ran::Started("runs"));
    user.jobs.waits("an answer", Time(0));
    assert_eq!(user.stops("runs"), None);
    user.asks(Urgency::Delayed);
    assert_eq!(user.timers, 1);
    user.jobs.end_wait(|_, _| true, |_| true);
    assert_eq!(user.runs(), Ran::Resumed("runs"));
    assert_eq!(user.timers, 1);
    assert_eq!(user.runs(), Ran::Nothing);
    assert_eq!(user.timers, 2);
}

/// What the pump's job queued and what joined while it ran is its round, which
/// opens as it ends, and none of it is replaced meanwhile.
#[test]
fn the_pumps_round_opens_as_its_job_ends() {
    let mut user = User::default();
    user.hears("heard");
    assert_eq!(user.next(), Ran::Pumped(vec!["heard"]));
    user.joins("queued");
    let none = user.replaces("newer", "queued", Stands::Behind);
    assert_eq!(none, Vec::<Word>::new());
    user.jobs.ended(&mut user.queue);
    assert_eq!(user.runs(), Ran::Started("queued"));
    assert_eq!(user.runs(), Ran::Started("newer"));
}

#[test]
fn what_is_heard_while_a_pump_runs_waits_for_the_next() {
    let mut user = User::default();
    user.hears("one");
    assert_eq!(user.next(), Ran::Pumped(vec!["one"]));
    user.hears("two");
    user.jobs.ended(&mut user.queue);
    assert_eq!(user.runs(), Ran::Pumped(vec!["two"]));
    user.hears("three");
    assert_eq!(user.queue.drop_unsorted(|_| false), None);
    assert!(user.queue.drop_unsorted(|_| true).is_some());
    assert_eq!(user.runs(), Ran::Nothing);
}

#[test]
fn a_newer_job_stands_in_the_olders_place_or_behind_every_entry() {
    for (stands, left) in [
        (Stands::InItsPlace, ["newer", "other"]),
        (Stands::Behind, ["other", "newer"]),
    ] {
        let mut user = User::default();
        user.joins("runs");
        user.asks(Urgency::Now);
        assert_eq!(user.next(), Ran::Started("runs"));
        user.jobs.waits("an answer", Time(0));
        assert_eq!(user.stops("runs"), None);
        user.joins("older");
        user.joins("other");
        user.joins("older");
        let gone = user.replaces("newer", "older", stands);
        assert_eq!(gone, ["older", "older"]);
        assert_eq!(user.waiting(), left);
    }
}

#[test]
fn timers_fire_by_their_time_and_then_by_their_number() {
    let mut timers = Timers::default();
    timers.add(Time(5), "later");
    timers.add(Time(3), "first");
    let cancelled = timers.add(Time(3), "cancelled");
    timers.add(Time(3), "second");
    timers.cancel(cancelled);
    assert_eq!(timers.earliest(), Some((Time(3), &"first")));
    let mut fire = |now| timers.fire(Time(now)).map(|(_, what)| what);
    assert_eq!(fire(2), None);
    assert_eq!(fire(5), Some("first"));
    assert_eq!(fire(5), Some("second"));
    assert_eq!(fire(5), Some("later"));
    assert_eq!(fire(5), None);
}
