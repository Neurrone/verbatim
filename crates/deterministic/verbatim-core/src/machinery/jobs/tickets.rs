//! The [`Ticket`] a record holds for a result that is to come
//! (ADR 0007, "The rewrite", "How a feature's control flow is written"), and the timers.
//! Dropping a ticket ends what it stands for.

use std::fmt;
use std::sync::mpsc::Sender;
use std::time::Duration;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use verbatim_model::{KeySeq, TraceId, UtteranceId};
use verbatim_protocol::peer::{PeerGeneration, RequestNumber, Time};

use crate::core::NotSend;
use crate::features::Job;
use verbatim_jobs::TimerNumber;

/// What the reducer hears of on its own thread: a ticket, a timer's [`Due`], a
/// held key or a request in its backlog dropped, or an answer misread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Notice {
    /// A record's ticket was dropped.
    Ticket(Awaited),
    /// The ticket of a timer of the reducer's own was dropped.
    Due(TimerNumber),
    /// The job of this held key ended.
    Key(KeySeq),
    /// A job read this request's answers through another plan's handle.
    Misread(RequestNumber),
    /// This request, not sent yet, was dropped with the backlog it waited in.
    Lost(RequestNumber),
}

/// What a result comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Awaited {
    /// This question or watch.
    Request(RequestNumber),
    /// This time.
    Timer(TimerNumber),
    /// This utterance's marks.
    Utterance(UtteranceId),
}

/// A result that is to come as a job, held by the record that wants it.
/// Dropping it cancels the result, even if its job waits in the queue.
#[must_use]
#[derive(Serialize, Deserialize)]
pub struct Ticket {
    of: Awaited,
    #[serde(with = "crate::machinery::saved::notices")]
    drops: Sender<Notice>,
    _not_send: NotSend,
}

impl Ticket {
    pub(in crate::machinery) fn new(of: Awaited, drops: Sender<Notice>) -> Self {
        Self {
            of,
            drops,
            _not_send: NotSend::default(),
        }
    }

    /// What it stands for.
    pub(crate) const fn of(&self) -> Awaited {
        self.of
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        // With the reducer gone there is nothing left to end.
        let _ = self.drops.send(Notice::Ticket(self.of));
    }
}

impl fmt::Debug for Ticket {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.of.fmt(formatter)
    }
}

/// A time the reducer awaits, with the timer that fires then, made together by
/// [`Timers::at`]. Dropping it cancels the timer.
#[derive(Debug, Serialize, Deserialize)]
#[must_use]
pub(crate) struct Due {
    at: Time,
    timer: TimerNumber,
    #[serde(with = "crate::machinery::saved::notices")]
    drops: Sender<Notice>,
}

impl Due {
    /// When it comes.
    pub(crate) const fn at(&self) -> Time {
        self.at
    }

    /// Its timer.
    pub(crate) const fn timer(&self) -> TimerNumber {
        self.timer
    }
}

impl Drop for Due {
    fn drop(&mut self) {
        // With the reducer gone there is nothing left to cancel.
        let _ = self.drops.send(Notice::Due(self.timer));
    }
}

/// The time `delay` after `now`.
pub(crate) fn after(now: Time, delay: Duration) -> Time {
    Time(
        now.0
            .saturating_add(u64::try_from(delay.as_micros()).unwrap_or(u64::MAX)),
    )
}

/// What a timer does when its time comes.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) enum Timed {
    /// Queues this job, for the trace that asked for it.
    Job(Job, TraceId),
    /// Ends this request.
    Request(RequestNumber),
    /// Probes a silent peer.
    Silent(PeerGeneration),
    /// Gives up a child not up by its deadline.
    Start(PeerGeneration),
    /// Ends an ending child that has not exited, or drops one ended.
    Ending(PeerGeneration),
    /// Sends this held key.
    Key(KeySeq),
    /// Has the next check made.
    Check,
    /// Answers the idle waiter of this key, its time run out.
    Idle(RequestNumber),
    /// Ends the front job's sleep ([`Cx::sleep`](crate::machinery::cx::Cx::sleep)).
    Sleep,
    /// Makes this direct job ready
    /// ([`Cx::run_ahead_after`](crate::machinery::cx::Cx::run_ahead_after)).
    Direct,
    /// Makes a delayed pump due.
    Pump,
    /// Reminds Core's shell, as it asked.
    Reminder,
}

/// The reducer's next wake, and whether it ends a job's sleep, which Core's
/// shell times on a high-resolution timer of its own, where every other
/// wake keeps the port's whole milliseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wake {
    /// A sleep ends at this time.
    Sleep(Time),
    /// Another timer is due at this time.
    Timer(Time),
}

impl Wake {
    /// When it comes.
    #[must_use]
    pub const fn at(self) -> Time {
        match self {
            Self::Sleep(at) | Self::Timer(at) => at,
        }
    }
}

/// The timers, and where what is dropped says so: a [`Due`] of a timer, a
/// ticket, a held key or a backlog; and an answer misread.
#[derive(Debug)]
pub(crate) struct Timers {
    timers: verbatim_jobs::Timers<Timed>,
    drops: Sender<Notice>,
    _not_send: NotSend,
}

/// The saved form of [`Timers`]: what waits is borrowed as it is saved and owned
/// as it is restored.
#[derive(Serialize, Deserialize)]
struct Form<Waiting> {
    last: u64,
    waiting: Waiting,
    #[serde(with = "crate::machinery::saved::notices")]
    drops: Sender<Notice>,
    _not_send: NotSend,
}

impl Serialize for Timers {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let (last, waiting) = self.timers.parts();
        let form = Form {
            last,
            waiting,
            drops: self.drops(),
            _not_send: NotSend::default(),
        };
        form.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Timers {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let form = Form::deserialize(deserializer)?;
        Ok(Self {
            timers: verbatim_jobs::Timers::from_parts(form.last, form.waiting),
            drops: form.drops,
            _not_send: NotSend::default(),
        })
    }
}

impl Timers {
    pub(crate) fn new(dropped: Sender<Notice>) -> Self {
        Self {
            timers: verbatim_jobs::Timers::default(),
            drops: dropped,
            _not_send: NotSend::default(),
        }
    }

    /// Where tickets, answers and backlogs send the reducer what they notice.
    pub(crate) fn drops(&self) -> Sender<Notice> {
        self.drops.clone()
    }

    /// A timer of the reducer's own.
    pub(crate) fn at(&mut self, time: Time, timed: Timed) -> Due {
        Due {
            at: time,
            timer: self.timers.add(time, timed),
            drops: self.drops(),
        }
    }

    /// The ticket of `job`, queued at `time` for the trace `asked`.
    pub(in crate::machinery) fn job(&mut self, time: Time, job: Job, asked: TraceId) -> Ticket {
        let timer = self.timers.add(time, Timed::Job(job, asked));
        Ticket::new(Awaited::Timer(timer), self.drops())
    }

    /// Reminds Core's shell at `time`, and not when it asked before.
    pub(in crate::machinery) fn remind(&mut self, time: Time) {
        self.timers
            .cancel_each(|timed| matches!(timed, Timed::Reminder));
        self.timers.add(time, Timed::Reminder);
    }

    /// The earliest timer due by `now`, which leaves the table.
    pub(crate) fn fire(&mut self, now: Time) -> Option<(TimerNumber, Timed)> {
        self.timers.fire(now)
    }

    /// Cancels `timer`, whose due or ticket was dropped.
    pub(crate) fn cancel(&mut self, timer: TimerNumber) {
        self.timers.cancel(timer);
    }

    /// How many timers of a job, a direct job, a held key or a pump wait: a
    /// pump's holds the MSAA events heard and not yet sorted.
    pub(crate) fn work(&self) -> usize {
        let works = |timed: &&Timed| {
            matches!(
                timed,
                Timed::Job(..) | Timed::Key(_) | Timed::Direct | Timed::Pump
            )
        };
        self.timers.waiting().filter(works).count()
    }

    /// When the earliest is due, and whether it ends a sleep.
    pub(crate) fn next(&self) -> Option<Wake> {
        let (time, timed) = self.timers.earliest()?;
        Some(if matches!(timed, Timed::Sleep) {
            Wake::Sleep(time)
        } else {
            Wake::Timer(time)
        })
    }
}
