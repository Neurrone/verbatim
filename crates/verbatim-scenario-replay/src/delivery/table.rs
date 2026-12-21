//! The table of what becomes of every recorded hand-off, made once as the
//! recording loads: [`deliver`] for each, from where its two lines are and
//! how its receiver ended. The scheduler, Core's shell and each reader's root
//! read it, and decide nothing of a hand-off's delivery themselves.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;
use std::rc::Rc;

use verbatim_recording::ids::{Dir, LogId, PipeId, PipePlace, ThreadNo};
use verbatim_recording::line::{Kind, Sent, Take};
use verbatim_windows_calls::api::route::Route;

use super::{Delivery, Ends, Seen, deliver};
use crate::recording::{Process, ReaderThread, Role, TurnEnd, hand_of};

/// Where a recorded hand-off is: a message by its place on its pipe, any
/// other by its log and the number of its `send` line, which its `take`
/// names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum At {
    /// A message between Core and a reader.
    Pipe(PipePlace),
    /// A hand-off between two threads of one process.
    Line(LogId, u64),
}

/// What becomes of each recorded hand-off.
#[derive(Debug, Default)]
pub struct Deliveries(BTreeMap<At, Delivery>);

/// The two lines of one message: its `send`, and its taking, each with its
/// process and place.
#[derive(Clone, Copy, Debug, Default)]
struct Pair {
    send: Option<(usize, usize)>,
    take: Option<(usize, usize)>,
}

impl FromIterator<(At, Delivery)> for Deliveries {
    fn from_iter<T: IntoIterator<Item = (At, Delivery)>>(each: T) -> Self {
        Self(each.into_iter().collect())
    }
}

impl Deliveries {
    /// What becomes of the hand-off at `at`; none for one no line records.
    #[must_use]
    pub fn of(&self, at: At) -> Option<Delivery> {
        self.0.get(&at).copied()
    }

    /// Each hand-off and what becomes of it.
    pub fn each(&self) -> impl Iterator<Item = (At, Delivery)> + '_ {
        self.0.iter().map(|(at, delivery)| (*at, *delivery))
    }

    /// The table of `processes`, one Core's part, where `runs(process,
    /// place)` says whether the replay runs the turn that holds the line at
    /// `place` of the process at `process`.
    #[must_use]
    pub fn of_part(processes: &[Rc<Process>], runs: impl Fn(usize, usize) -> bool) -> Self {
        let mut table = BTreeMap::new();
        let core = processes
            .iter()
            .position(|process| matches!(process.id, LogId::Core { .. }));
        let closed = core
            .and_then(|core| processes.get(core))
            .map_or_else(BTreeSet::new, |core| closed_children(core));
        let seen = |at: Option<(usize, usize)>| {
            at.map(|(process, place)| {
                if runs(process, place) {
                    Seen::Run
                } else {
                    Seen::Unrun
                }
            })
        };
        let pipes = pipes(processes);
        let read_to = read_to(&pipes);
        for (at, ends) in pipes {
            let (sender, receiver) = match at.pipe.dir {
                Dir::ToChild => (core, child(processes, at.pipe.child)),
                Dir::ToCore => (child(processes, at.pipe.child), core),
            };
            let time = |end: Option<(usize, usize)>| {
                let (process, place) = end?;
                Some(processes.get(process)?.lines.get(place)?.t)
            };
            let sent = seen(ends.send).unwrap_or_else(|| {
                let sender = sender.and_then(|sender| processes.get(sender));
                match (sender, time(ends.take)) {
                    (Some(sender), Some(taken)) if !lost_before(sender, at, taken) => Seen::Absent,
                    _ => Seen::Lost,
                }
            });
            let receiving = receiver.and_then(|receiver| processes.get(receiver));
            let taken = seen(ends.take).unwrap_or_else(|| match receiving {
                None => Seen::Lost,
                Some(receiving) => {
                    let past = read_to.get(&at.pipe).is_some_and(|last| *last > at.place);
                    unread(receiving, time(ends.send), past)
                }
            });
            let peer = match at.pipe.child {
                LogId::Reader { peer, .. } => Some(peer.get()),
                LogId::Guardian | LogId::Core { .. } => None,
            };
            let ended = if peer.is_some_and(|peer| closed.contains(&peer)) {
                Ends::Closed
            } else {
                receiving.map_or(Ends::Open, |receiving| main_ended(receiving))
            };
            let route = match at.pipe.dir {
                Dir::ToChild => Route::CoreToReader,
                Dir::ToCore => Route::ReaderToCore,
            };
            table.insert(At::Pipe(at), deliver(Some(route), sent, taken, ended));
        }
        for (index, process) in processes.iter().enumerate() {
            let ended = main_ended(process);
            for (number, ends) in lined(process) {
                let sent = seen(ends.send.map(|place| (index, place)));
                // A number the log passed and does not hold is a hole its
                // ring or a gap left.
                let passed = process.numbers.last().is_some_and(|last| number < *last);
                let sent = sent.unwrap_or(if passed { Seen::Lost } else { Seen::Absent });
                let taken = seen(ends.take.map(|place| (index, place))).unwrap_or(Seen::Absent);
                table.insert(
                    At::Line(process.id, number),
                    deliver(ends.route, sent, taken, ended),
                );
            }
        }
        Self(table)
    }
}

/// The two lines of every message on a pipe that a log of `processes`
/// holds a line of. A reader's root takes Core's message at its `receive`;
/// Core's thread takes a reader's at the `take` that names its pipe thread's
/// `receive`, which is that thread's read and not the take.
fn pipes(processes: &[Rc<Process>]) -> BTreeMap<PipePlace, Pair> {
    let mut pipes: BTreeMap<PipePlace, Pair> = BTreeMap::new();
    for (index, process) in processes.iter().enumerate() {
        let core = matches!(process.id, LogId::Core { .. });
        let mut takes = BTreeMap::new();
        if core {
            for (place, line) in process.lines.iter().enumerate() {
                if let Kind::Take(Take::Line(number)) = &line.kind
                    && let Some(named) = process.place(number.get())
                {
                    takes.insert(named, place);
                }
            }
        }
        for (place, line) in process.lines.iter().enumerate() {
            if let Kind::Send(Sent::Pipe(at)) = &line.kind {
                pipes.entry(*at).or_default().send = Some((index, place));
            }
            if let Kind::Receive(receive) = &line.kind {
                let taking = if core {
                    takes.get(&place).copied()
                } else {
                    Some(place)
                };
                let ends = pipes.entry(receive.at).or_default();
                ends.take = taking.map(|taking| (index, taking));
            }
        }
    }
    pipes
}

/// The two lines of every hand-off between two threads of `process`, by
/// the number of its `send`, which its `take` names.
fn lined(process: &Process) -> BTreeMap<u64, Lined> {
    let mut lined: BTreeMap<u64, Lined> = BTreeMap::new();
    for (place, line) in process.lines.iter().enumerate() {
        let number = process.numbers.get(place).copied();
        if let (Kind::Send(Sent::Hand { route, .. }), Some(number)) = (&line.kind, number) {
            let ends = lined.entry(number).or_default();
            ends.send = Some(place);
            ends.route = Some(*route);
        }
        if let Kind::Take(Take::Line(number)) = &line.kind {
            let named = process.place(number.get());
            let named = named.and_then(|named| process.lines.get(named));
            if named.is_none_or(|named| matches!(named.kind, Kind::Send(Sent::Hand { .. }))) {
                lined.entry(number.get()).or_default().take = Some(place);
            }
        }
    }
    lined
}

/// The two lines of a hand-off between two threads of one process, and
/// the route its `send` names.
#[derive(Clone, Copy, Debug, Default)]
struct Lined {
    send: Option<usize>,
    take: Option<usize>,
    route: Option<Route>,
}

/// The process at `child`'s log, if the part holds it.
fn child(processes: &[Rc<Process>], child: LogId) -> Option<usize> {
    processes.iter().position(|process| process.id == child)
}

/// The last place of each pipe its receiver took: Core's thread, at the
/// `take` that names its pipe thread's read; a reader's root, at its
/// `receive`.
fn read_to(pipes: &BTreeMap<PipePlace, Pair>) -> BTreeMap<PipeId, NonZeroU32> {
    let mut read_to = BTreeMap::new();
    for (at, ends) in pipes {
        if ends.take.is_some() {
            let last = read_to.entry(at.pipe).or_insert(at.place);
            *last = (*last).max(at.place);
        }
    }
    read_to
}

/// Whether `sender`'s log may have lost the `send` of the message at `at`,
/// which its receiver took at the time `taken`: the log ends before then,
/// as a dump's copy of it, made earlier than the other log's, does; or it
/// lost lines, where its ring wrapped or at a `gap`, after the last `send`
/// of an earlier place on the pipe, which the sender writes in order, so
/// that this one's could have been among them.
fn lost_before(sender: &Process, at: PipePlace, taken: u64) -> bool {
    if sender.lines.last().is_none_or(|last| last.t < taken) {
        return true;
    }
    let earlier = sender.lines.iter().rposition(|line| {
        matches!(&line.kind, Kind::Send(Sent::Pipe(sent))
            if sent.pipe == at.pipe && sent.place < at.place)
    });
    let after = earlier.map_or(0, |place| place.saturating_add(1));
    sender.window_start().is_some_and(|start| start >= after)
        || sender
            .lines
            .iter()
            .skip(after)
            .any(|line| matches!(line.kind, Kind::Gap(_)))
}

/// Where a message that `receiving` holds no taking of is in
/// the receiver's log: lost where its ring wrapped after the message was
/// sent at `sent`, read past where the receiver took a later one of the
/// pipe (`past`), which it takes in order, and otherwise absent.
fn unread(receiving: &Process, sent: Option<u64>, past: bool) -> Seen {
    let first = receiving
        .window_start()
        .and_then(|place| receiving.lines.get(place));
    if first.is_some_and(|first| sent.is_none_or(|sent| sent < first.t)) {
        return Seen::Lost;
    }
    if past { Seen::Skipped } else { Seen::Absent }
}

/// How `process`'s main thread, Core's or a reader's root's, ended: its log
/// proves its last turn's end, or it may have run on.
fn main_ended(process: &Process) -> Ends {
    let main = process
        .threads
        .iter()
        .find(|(_, thread)| matches!(thread.role, Role::Core | Role::Reader(ReaderThread::Root)));
    let Some((number, _)) = main else {
        return Ends::Open;
    };
    match last_turn_end(process, *number) {
        TurnEnd::Finished => Ends::Ended,
        TurnEnd::Open { .. } | TurnEnd::Panicked { .. } => Ends::Open,
    }
}

/// How the last turn of `thread` of `process` ended.
fn last_turn_end(process: &Process, thread: ThreadNo) -> TurnEnd {
    let Some(of) = process.threads.get(&thread) else {
        return TurnEnd::Open { in_call: None };
    };
    let core = of.role == Role::Core;
    let begins = |place: &usize| {
        let kind = process.lines.get(*place).map(|line| &line.kind);
        if core {
            matches!(kind, Some(Kind::Take(_)))
        } else {
            process.begins_turn_at(*place) || matches!(kind, Some(Kind::Thread(_)))
        }
    };
    let at = of.lines.iter().rposition(begins).unwrap_or(0);
    process.turn_end(thread, (at, of.lines.len()))
}

/// The peer generations of the children whose pipes Core closed: those its
/// thread told the exit of, or ended as it could not wait for the exit.
fn closed_children(core: &Process) -> BTreeSet<u64> {
    core.lines
        .iter()
        .filter_map(|line| crate::core::closes(hand_of(&line.kind)?))
        .collect()
}

#[cfg(test)]
mod tests;
