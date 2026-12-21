//! What the start-at-each-checkpoint check delivers again to show itself
//! failing ([`crate::Options::deliver_again`]): something taken before a start
//! point that, taken twice, always shows in what the log holds after it. It is
//! chosen by what it is, before anything is replayed, so a log that holds none
//! at a start point says so instead of replaying as if unbroken.

use std::collections::BTreeSet;

use serde_json::Value;
use verbatim_recording::ids::{Dir, LogId};
use verbatim_recording::line::{Kind, Receive, Sent, Take};

use crate::core::awaits_idle;
use crate::recording::{Process, Role, hand_of};

/// A `take` of Core's or a `receive` of a reader's, before a start point of
/// its log, that shows when it is delivered again there. Only a search of a
/// log makes one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Again {
    log: LogId,
    place: usize,
}

impl Again {
    /// In Core's log `core`, before its root part at place `root`: the last
    /// `AwaitIdle` its thread took. Most of what Core takes may change nothing
    /// twice, as a dump asked for, which its reducer is never told of; an
    /// `AwaitIdle` mints a number, and so moves the number of each `Ask` Core
    /// makes after it, or the time of the first. None unless one of `readers`,
    /// each with the place it is replayed from, read such an `Ask`, sent after
    /// the root part: what Core does past the log's end shows nowhere.
    pub(crate) fn of_core(
        core: &Process,
        root: usize,
        readers: &[(Process, usize)],
    ) -> Option<Self> {
        let after = core.lines.iter().skip(root);
        let sent: BTreeSet<_> = after
            .filter_map(|line| {
                let Kind::Send(Sent::Pipe(at)) = &line.kind else {
                    return None;
                };
                Some(*at)
            })
            .collect();
        let shows = readers.iter().any(|(reader, from)| {
            let mut read = reader.lines.iter().skip(*from);
            read.any(|line| {
                matches!(&line.kind, Kind::Receive(receive)
                    if sent.contains(&receive.at) && ask_of(receive).is_some())
            })
        });
        let mut threads = core.threads.values();
        let thread = threads.find(|thread| thread.role == Role::Core)?;
        let awaits = |place: &usize| {
            let Some(Kind::Take(Take::Line(sent))) = core.lines.get(*place).map(|line| &line.kind)
            else {
                return false;
            };
            let sent = core.place(sent.get()).and_then(|sent| core.lines.get(sent));
            sent.and_then(|sent| hand_of(&sent.kind))
                .is_some_and(awaits_idle)
        };
        let mut before = thread.lines.iter().copied();
        let place = before.rfind(|place| *place < root && awaits(place))?;
        shows.then_some(Self {
            log: core.id,
            place,
        })
    }

    /// In the log `reader`, before its root part at place `root`: the last
    /// `Barrier` it read and had answered there, which it answers again once it
    /// has no work left. None unless it answered another after the root part,
    /// which the second answer then comes before. Its answers are those that
    /// `core` read, which alone holds what they said.
    pub(crate) fn of_reader(reader: &Process, core: &Process, root: usize) -> Option<Self> {
        let idle = |sent| {
            core.lines.iter().find_map(|line| {
                let Kind::Receive(receive) = &line.kind else {
                    return None;
                };
                (receive.at == sent).then(|| idle_answer(receive))?
            })
        };
        let (mut before, mut after) = (BTreeSet::new(), false);
        for (place, line) in reader.lines.iter().enumerate() {
            if let Kind::Send(Sent::Pipe(at)) = &line.kind
                && at.pipe.dir == Dir::ToCore
                && let Some(number) = idle(*at)
            {
                if place < root {
                    before.insert(number);
                } else {
                    after = true;
                }
            }
        }
        let answered = |place: &usize| {
            let Some(Kind::Receive(receive)) = reader.lines.get(*place).map(|line| &line.kind)
            else {
                return false;
            };
            ask_of(receive).is_some_and(|ask| {
                let number = ask.get("number").and_then(Value::as_u64);
                ask.get("ask").and_then(Value::as_str) == Some("Barrier")
                    && number.is_some_and(|number| before.contains(&number))
            })
        };
        let thread = reader.threads.get(&reader.thread_of(root)?)?;
        let mut lines = thread.lines.iter().copied();
        let place = lines.rfind(|place| *place < root && answered(place))?;
        after.then_some(Self {
            log: reader.id,
            place,
        })
    }

    /// The log that holds it.
    pub(crate) const fn log(self) -> LogId {
        self.log
    }

    /// Its line's place there.
    pub(crate) const fn place(self) -> usize {
        self.place
    }
}

/// The request of Core's that a reader's `receive` holds, if it is one.
fn ask_of(receive: &Receive) -> Option<Value> {
    let message = serde_json::from_str::<Value>(receive.item.text()).ok()?;
    message.get("Ask").cloned()
}

/// The number of the `Barrier` that the reader's message Core's `receive`
/// holds answers, if it answers one.
fn idle_answer(receive: &Receive) -> Option<u64> {
    let message = serde_json::from_str::<Value>(receive.item.text()).ok()?;
    let answer = message.get("Answer")?;
    (answer.get("outcome")?.get("Result")?.as_str()? == "Idle").then_some(())?;
    answer.get("number")?.as_u64()
}

#[cfg(test)]
mod tests;
