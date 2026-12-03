//! The tickets a record holds, a request's [`Call`] and a timer's [`Due`],
//! and the [`Wake`] that brings each one's outcome in turn
//! (`docs/design/rewrite/design.md`, "Who owns a request"). Dropping a
//! ticket ends what it stands for.

use std::any::Any;
use std::collections::BTreeMap;
use std::fmt;
use std::marker::PhantomData;
use std::sync::mpsc::Sender;

use verbatim_model::UtteranceId;
use verbatim_model::peer::{
    Id, NamesIds, PeerGeneration, Refusal, RequestNumber, Seen, Time, Unanswered,
};
use verbatim_names_ids::NamesIds;

use super::ids::NotSend;
use super::speech::SpeechItem;
use crate::features::RecordKey;

/// A ticket dropped, which the driver hears of on its own thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dropped {
    /// A request's.
    Call(RequestNumber),
    /// A timer's.
    Due(TimerNumber),
}

/// What may end a record's request besides its answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ends {
    /// Nothing.
    Never,
    /// The foreground leaving its window.
    ForegroundLeft,
}

/// A request a record awaits, held by the variant that awaits it. Dropping
/// it cancels the request.
pub struct Call<A> {
    number: RequestNumber,
    names: Vec<(PeerGeneration, Id)>,
    dropped: Sender<Dropped>,
    answer: PhantomData<*const A>,
}

impl<A: 'static> Call<A> {
    pub(super) fn new(
        number: RequestNumber,
        names: Vec<(PeerGeneration, Id)>,
        dropped: Sender<Dropped>,
    ) -> Self {
        Self {
            number,
            names,
            dropped,
            answer: PhantomData,
        }
    }

    /// Whether `wake` brings this request's outcome.
    #[must_use]
    pub fn woke(&self, wake: &Wake) -> bool {
        matches!(&wake.cause, WakeCause::Answered { request, .. } if *request == self.number)
    }

    /// This request's outcome, from the wake that brings it; `None` from a
    /// wake for anything else.
    #[must_use]
    pub fn take(&self, wake: Wake) -> Option<Result<A, Unanswered>> {
        match wake.cause {
            WakeCause::Answered { request, outcome } if request == self.number => {
                // The driver made the outcome from this call's own answer
                // type; any other is a defect, passed up as one.
                let outcome = outcome.downcast::<Result<A, Unanswered>>();
                Some(outcome.map_or(Err(Unanswered::Refused(Refusal::Malformed)), |it| *it))
            }
            _ => None,
        }
    }
}

impl<A> Drop for Call<A> {
    fn drop(&mut self) {
        // With the driver gone there is nothing left to end.
        let _ = self.dropped.send(Dropped::Call(self.number));
    }
}

impl<A> fmt::Debug for Call<A> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Call({})", self.number.0)
    }
}

impl<A> NamesIds for Call<A> {
    fn names_ids(&self, seen: &mut dyn FnMut(Seen)) {
        for (of, id) in &self.names {
            seen(Seen::Held(*of, *id));
        }
    }
}

/// A timer's number, never used twice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct TimerNumber(u64);

/// A time a record awaits, held by the variant that awaits it. Dropping it
/// cancels its timer.
#[derive(Debug, NamesIds)]
pub struct Due {
    timer: TimerNumber,
    drops: Drops,
    not_send: NotSend,
}

impl Due {
    /// Whether `wake` says this time has come.
    #[must_use]
    pub fn take_fired(&self, wake: &Wake) -> bool {
        matches!(wake.cause, WakeCause::Fired(timer) if timer == self.timer)
    }
}

impl Drop for Due {
    fn drop(&mut self) {
        // With the driver gone there is nothing left to cancel.
        let _ = self.drops.0.send(Dropped::Due(self.timer));
    }
}

/// What a timer does when its time comes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Timed {
    /// Wakes this record.
    Record(RecordKey),
    /// Ends this request.
    Request(RequestNumber),
    /// Probes a silent peer.
    Silent(PeerGeneration),
    /// Sends this held key.
    Key(verbatim_model::KeySeq),
    /// Checks whether the windows of the requests out are hung.
    Hang,
}

/// The timers, each until it fires or its [`Due`] is dropped.
#[derive(Debug, NamesIds)]
pub(crate) struct Timers {
    last: u64,
    waiting: BTreeMap<TimerNumber, (Time, Timed)>,
    drops: Drops,
    not_send: NotSend,
}

/// What every ticket sends its number on as it drops.
#[derive(Debug)]
struct Drops(Sender<Dropped>);

verbatim_model::names_no_ids!(Drops, Timed, TimerNumber);

impl Timers {
    pub(crate) fn new(dropped: Sender<Dropped>) -> Self {
        Self {
            last: 0,
            waiting: BTreeMap::new(),
            drops: Drops(dropped),
            not_send: NotSend::default(),
        }
    }

    /// What every ticket sends its number on as it drops.
    pub(crate) fn drops(&self) -> Sender<Dropped> {
        self.drops.0.clone()
    }

    pub(crate) fn at(&mut self, time: Time, timed: Timed) -> Due {
        self.last = self.last.saturating_add(1);
        let number = TimerNumber(self.last);
        self.waiting.insert(number, (time, timed));
        Due {
            timer: number,
            drops: Drops(self.drops()),
            not_send: NotSend::default(),
        }
    }

    /// The earliest timer due by `now`, which leaves the table.
    pub(crate) fn fire(&mut self, now: Time) -> Option<(TimerNumber, Timed)> {
        let (time, timer) = self.earliest()?;
        if time > now {
            return None;
        }
        self.waiting.remove(&timer).map(|(_, timed)| (timer, timed))
    }

    pub(crate) fn cancel(&mut self, timer: TimerNumber) {
        self.waiting.remove(&timer);
    }

    /// When the earliest is due.
    pub(crate) fn next(&self) -> Option<Time> {
        self.earliest().map(|(time, _)| time)
    }

    fn earliest(&self) -> Option<(Time, TimerNumber)> {
        self.waiting
            .iter()
            .map(|(timer, (time, _))| (*time, *timer))
            .min()
    }
}

/// What woke a record.
pub(crate) enum WakeCause {
    /// Its request ended.
    Answered {
        request: RequestNumber,
        outcome: Box<dyn Any + Send>,
    },
    /// Its timer fired.
    Fired(TimerNumber),
    /// An utterance it awaits reported.
    Spoken {
        utterance: UtteranceId,
        item: SpeechItem,
    },
}

/// The entry that brings a record what it awaited, at its turn. The record
/// takes it while its current variant still holds the ticket it names.
pub struct Wake {
    pub(super) key: RecordKey,
    pub(super) cause: WakeCause,
}

impl Wake {
    /// The record it wakes.
    #[must_use]
    pub const fn key(&self) -> RecordKey {
        self.key
    }

    /// What an utterance reported, when that is what woke the record.
    #[must_use]
    pub const fn spoken(&self) -> Option<(UtteranceId, SpeechItem)> {
        match self.cause {
            WakeCause::Spoken { utterance, item } => Some((utterance, item)),
            _ => None,
        }
    }
}

impl fmt::Debug for Wake {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Wake({:?})", self.key)
    }
}
