//! The messages between Core and its readers that their receivers never took: one
//! whose receiver's log holds no `receive` of it, and one that Core's thread for
//! its pipes read and Core's own thread did not take.
//!
//! Each is a note and fails nothing (Claude, 2026-12-27). Whether a message
//! arrives is the pipe's and the receiver's process's to decide, which no replay
//! runs, and an ordinary run leaves some: a reader is ended, dies or hangs with
//! messages on its pipe, and Core ends with some in its port. What the replayed
//! sender does decide is compared: that it wrote a message there. Its content is
//! not, since the receiver writes it and did not, so the note gives what this build
//! wrote. A message lost before a later one that was taken fails already, as the
//! log is loaded (`verbatim_recording::load`) or as a part is (`passed_over`).

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;
use std::rc::Rc;

use verbatim_recording::ids::{Dir, LogId, PipeId, PipePlace};
use verbatim_recording::line::{Kind, Sent, Take};

use crate::recording::Process;

/// Each message no receiver took, with the receiver's log and the message named:
/// of those sent, the ones the replay made again, as `runs` says by a process's index
/// and a line's place, with what of them it wrote, `made`.
pub(crate) fn untaken(
    processes: &[Rc<Process>],
    runs: impl Fn(usize, usize) -> bool,
    made: &BTreeMap<PipePlace, String>,
) -> Vec<(LogId, String)> {
    let mut found = Vec::new();
    let receivers: Vec<_> = processes
        .iter()
        .map(|process| (process, last_read(process)))
        .collect();
    for (index, process) in processes.iter().enumerate() {
        for (place, line) in process.lines.iter().enumerate() {
            let Kind::Send(Sent::Pipe(at)) = &line.kind else {
                continue;
            };
            let mut of_it = receivers.iter().filter(|(to, _)| receives(to.id, *at));
            if let Some((receiver, last_read)) = of_it.next()
                && runs(index, place)
                && never_read(receiver, last_read, *at)
            {
                let wrote = made.get(at).map_or("content unknown", String::as_str);
                found.push((receiver.id, format!("{}, {wrote}", named(*at))));
            }
        }
        if matches!(process.id, LogId::Core { .. }) {
            found.extend(read_only(process).map(|what| (process.id, what)));
        }
    }
    found
}

/// How a message is named.
fn named(at: PipePlace) -> String {
    let from = match at.pipe.dir {
        Dir::ToChild => "Core's message",
        Dir::ToCore => "a message to Core",
    };
    format!("{from} at place {} on {}'s pipe", at.place, at.pipe.child)
}

/// Whether the process whose log is `id` is the receiver of the message at `at`.
fn receives(id: LogId, at: PipePlace) -> bool {
    match at.pipe.dir {
        Dir::ToCore => matches!(id, LogId::Core { .. }),
        Dir::ToChild => id == at.pipe.child,
    }
}

/// The furthest place `receiver`'s log says it read on each pipe it read of.
fn last_read(receiver: &Process) -> BTreeMap<PipeId, NonZeroU32> {
    let mut last = BTreeMap::new();
    for line in &receiver.lines {
        if let Kind::Receive(receive) = &line.kind {
            let PipePlace { pipe, place } = receive.at;
            let furthest = last.entry(pipe).or_insert(place);
            *furthest = place.max(*furthest);
        }
    }
    last
}

/// Whether `receiver`, which read as far as `last_read` on each pipe, never read
/// the message at `at`: its pipe keeps its order, so it is past the last one read.
/// Where the log lacks lines and holds no read of that pipe, nothing says so.
fn never_read(receiver: &Process, last_read: &BTreeMap<PipeId, NonZeroU32>, at: PipePlace) -> bool {
    last_read
        .get(&at.pipe)
        .map_or(receiver.window_start().is_none(), |last| at.place > *last)
}

/// The messages that Core's log, `core`, says were read and not taken.
fn read_only(core: &Process) -> impl Iterator<Item = String> {
    let taken: BTreeSet<u64> = core
        .lines
        .iter()
        .filter_map(|line| {
            let Kind::Take(Take::Line(number)) = &line.kind else {
                return None;
            };
            Some(number.get())
        })
        .collect();
    let numbered = core.numbers.iter().zip(&core.lines);
    numbered.filter_map(move |(number, line)| {
        let Kind::Receive(receive) = &line.kind else {
            return None;
        };
        let content = receive.item.text();
        let what = || format!("{}, read, {content}", named(receive.at));
        (!taken.contains(number)).then(what)
    })
}

#[cfg(test)]
mod tests;
