//! The table of what becomes of every recorded hand-off, made once as the
//! recording loads: [`deliver`] for each, from where its two lines are and
//! how its receiver ended. The scheduler, Core's shell and each reader's root
//! read it, and decide nothing of a hand-off's delivery themselves.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use verbatim_recording::ids::{Dir, LogId, PipePlace, ThreadNo};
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
        for (at, ends) in pipes(processes) {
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
                    (Some(sender), Some(taken)) if !lost_before(sender, taken) => Seen::Absent,
                    _ => Seen::Lost,
                }
            });
            let receiving = receiver.and_then(|receiver| processes.get(receiver));
            let taken = seen(ends.take).unwrap_or_else(|| match receiving {
                None => Seen::Lost,
                Some(receiving) => unread(receiving, at, time(ends.send)),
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
            table.insert(At::Pipe(at), deliver(route, sent, taken, ended));
        }
        for (index, process) in processes.iter().enumerate() {
            let ended = main_ended(process);
            for (number, ends) in lined(process) {
                let sent = seen(ends.send.map(|place| (index, place)));
                let sent = sent.unwrap_or_else(|| {
                    if process.window_start().is_some() {
                        Seen::Lost
                    } else {
                        Seen::Absent
                    }
                });
                let taken = seen(ends.take.map(|place| (index, place))).unwrap_or(Seen::Absent);
                let route = route_of(process, ends);
                table.insert(
                    At::Line(process.id, number),
                    deliver(route, sent, taken, ended),
                );
            }
        }
        Self(table)
    }
}

/// The two lines of every message on a pipe that a log of `processes`
/// holds a line of. A reader's root takes Core's message at its `receive`;
/// Core's thread takes a reader's at the `take` that names its I/O thread's
/// `receive`.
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
        if let (Some(_), Some(number)) = (hand_of(&line.kind), number) {
            lined.entry(number).or_default().send = Some(place);
        }
        if let Kind::Take(Take::Line(number)) = &line.kind {
            let named = process.place(number.get());
            let named = named.and_then(|named| process.lines.get(named));
            if named.is_none_or(|named| matches!(named.kind, Kind::Send(Sent::Hand(_)))) {
                lined.entry(number.get()).or_default().take = Some(place);
            }
        }
    }
    lined
}

/// The two lines of a hand-off between two threads of one process.
#[derive(Clone, Copy, Debug, Default)]
struct Lined {
    send: Option<usize>,
    take: Option<usize>,
}

/// The route of a hand-off between two of `process`'s threads, by its
/// sender's thread, or its receiver's where its log lost the `send`. The
/// line holds its content, not its type, so this names the route its type's
/// [`HandOff::route`](verbatim_windows_calls::api::HandOff::route) gives
/// only as far as [`deliver`] tells routes apart: none of these is a pipe or
/// sends with no line.
fn route_of(process: &Process, ends: Lined) -> Route {
    let role = |place: Option<usize>| {
        let thread = process.thread_of(place?)?;
        Some(process.threads.get(&thread)?.role)
    };
    match (role(ends.send), role(ends.take)) {
        (
            Some(Role::Reader(ReaderThread::Root)),
            Some(Role::Reader(ReaderThread::Registration)),
        ) => Route::RootToRegistration,
        (Some(Role::Reader(ReaderThread::Root)), _) => Route::RootToWorker,
        (Some(Role::Reader(ReaderThread::Worker(_))), _) => Route::WorkerToRoot,
        (Some(Role::Reader(ReaderThread::Registration)), _) => Route::RegistrationToRoot,
        (Some(Role::Reader(ReaderThread::Callbacks)), _) => Route::CallbackToRoot,
        (Some(Role::Core | Role::World) | None, _) => Route::CoreInbox,
    }
}

/// The process at `child`'s log, if the part holds it.
fn child(processes: &[Rc<Process>], child: LogId) -> Option<usize> {
    processes.iter().position(|process| process.id == child)
}

/// Whether `process`'s log may have lost a line written before the time
/// `taken`: its ring wrapped, or it ends before then, as a dump's copy of
/// it, made earlier than the other log's, does.
fn lost_before(process: &Process, taken: u64) -> bool {
    let ends = process.lines.last().is_none_or(|last| last.t < taken);
    process.window_start().is_some() || ends
}

/// Where the message at `at`, which `receiving` holds no taking of, is in
/// the receiver's log: lost where its ring wrapped after the message was
/// sent at `sent`, read past where it read a later one of the pipe, which it
/// reads in order, and otherwise absent.
fn unread(receiving: &Process, at: PipePlace, sent: Option<u64>) -> Seen {
    let first = receiving
        .window_start()
        .and_then(|place| receiving.lines.get(place));
    if first.is_some_and(|first| sent.is_none_or(|sent| sent < first.t)) {
        return Seen::Lost;
    }
    let past = receiving.lines.iter().any(|line| {
        matches!(&line.kind, Kind::Receive(receive)
            if receive.at.pipe == at.pipe && receive.at.place > at.place)
    });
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
