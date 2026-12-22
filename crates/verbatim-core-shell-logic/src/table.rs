//! The resource table: Core's thread's record of each launched child's
//! handles, by its generation, which Core's thread alone writes.
//! It holds no fact about the child:
//! its lifecycle, pid, run and level are the reducer's.
//!
//! An entry is one value: `Launched` from the launch's hand-over until
//! `ClosePipe`, then `Closing`, which keeps its writer until the writer has
//! settled, since a write in flight keeps its buffer until its completion
//! reaches Core's port, and waits for the exit. The exit's post and the
//! write's completion come by different paths in either order; the entry
//! leaves once both have come, whichever is second.
//!
//! The table is generic over the writer, the child and the exit wait, so
//! that its rules are tested without processes and the replay runs them over
//! its own: the places of a pipe, a log's name and no wait. A replayed writer
//! never settles, so its child's entry stays while its log is replayed.

use std::collections::BTreeMap;

use verbatim_protocol::peer::PeerGeneration;

/// A writer as the table judges it.
pub trait Settles {
    /// Closes it: at once when nothing is in flight, else once what it
    /// holds is written.
    fn close(&mut self);
    /// Whether it has closed or failed, so that no completion of its can
    /// come.
    fn settled(&self) -> bool;
}

/// The table.
#[derive(Debug)]
pub struct Table<W, C, X> {
    entries: BTreeMap<PeerGeneration, Entry<W, C, X>>,
}

/// A launched child's resources.
#[derive(Debug)]
enum Entry<W, C, X> {
    /// Its pipe open.
    Launched { writer: W, child: C },
    /// Its pipe closed: its writer kept until it settles, and its exit
    /// awaited or come.
    Closing {
        writer: W,
        child: C,
        ending: Ending<X>,
    },
}

/// A closing child's exit.
#[derive(Debug)]
enum Ending<X> {
    /// Awaited by this wait.
    Waiting(X),
    /// Come, and stepped.
    Exited,
}

/// What closing a child's pipe came to.
#[derive(Debug, PartialEq, Eq)]
pub enum Closed {
    /// Its exit is awaited.
    Waiting,
    /// No wait could start: the child was ended, and its exit is to be
    /// stepped now as ended by Core.
    Ended,
    /// No child of the generation has an open pipe.
    NotOpen,
}

impl<W, C, X> Default for Table<W, C, X> {
    fn default() -> Self {
        Self {
            entries: BTreeMap::new(),
        }
    }
}

impl<W: Settles, C, X> Table<W, C, X> {
    /// Holds a launched child's resources. A generation is launched once,
    /// since its launch's ticket comes back once.
    pub fn insert(&mut self, generation: PeerGeneration, writer: W, child: C) {
        self.entries
            .insert(generation, Entry::Launched { writer, child });
    }

    /// The writer of a child whose pipe is open.
    pub fn writer(&mut self, generation: PeerGeneration) -> Option<&mut W> {
        match self.entries.get_mut(&generation)? {
            Entry::Launched { writer, .. } => Some(writer),
            Entry::Closing { .. } => None,
        }
    }

    /// The child of `generation`, its pipe open or closed.
    #[must_use]
    pub fn child(&self, generation: PeerGeneration) -> Option<&C> {
        match self.entries.get(&generation)? {
            Entry::Launched { child, .. } | Entry::Closing { child, .. } => Some(child),
        }
    }

    /// Closes a child's pipe and starts the wait for its exit with `wait`,
    /// which answers `None` when it cannot start, having ended the child.
    pub fn close(
        &mut self,
        generation: PeerGeneration,
        wait: impl FnOnce(&mut C) -> Option<X>,
    ) -> Closed {
        let Some(entry) = self.entries.remove(&generation) else {
            return Closed::NotOpen;
        };
        let (mut writer, mut child) = match entry {
            Entry::Launched { writer, child } => (writer, child),
            closing @ Entry::Closing { .. } => {
                self.entries.insert(generation, closing);
                return Closed::NotOpen;
            }
        };
        writer.close();
        let (ending, closed) = match wait(&mut child) {
            Some(wait) => (Ending::Waiting(wait), Closed::Waiting),
            None => (Ending::Exited, Closed::Ended),
        };
        self.entries.insert(
            generation,
            Entry::Closing {
                writer,
                child,
                ending,
            },
        );
        self.settle(generation);
        closed
    }

    /// The closing child of `generation` whose exit has not been taken,
    /// held until [`Self::exited`] takes it.
    #[must_use]
    pub fn exiting(&self, generation: PeerGeneration) -> Option<&C> {
        match self.entries.get(&generation)? {
            Entry::Closing {
                child,
                ending: Ending::Waiting(_),
                ..
            } => Some(child),
            Entry::Launched { .. } | Entry::Closing { .. } => None,
        }
    }

    /// Takes a closing child's exit: drops its wait and reads what `read`
    /// reads of the child. `None` when no child of the generation awaits
    /// its exit.
    pub fn exited<R>(
        &mut self,
        generation: PeerGeneration,
        read: impl FnOnce(&mut C) -> R,
    ) -> Option<R> {
        let Some(Entry::Closing { child, ending, .. }) = self.entries.get_mut(&generation) else {
            return None;
        };
        if matches!(ending, Ending::Exited) {
            return None;
        }
        *ending = Ending::Exited;
        let read = read(child);
        self.settle(generation);
        Some(read)
    }

    /// The generation and writer for which `owns` is true, if one is.
    pub fn owner(&mut self, owns: impl Fn(&W) -> bool) -> Option<(PeerGeneration, &mut W)> {
        self.entries.iter_mut().find_map(|(generation, entry)| {
            let (Entry::Launched { writer, .. } | Entry::Closing { writer, .. }) = entry;
            owns(writer).then_some((*generation, writer))
        })
    }

    /// Removes a closing child's entry once its writer has settled and its
    /// exit has come.
    pub fn settle(&mut self, generation: PeerGeneration) {
        let done = matches!(
            self.entries.get(&generation),
            Some(Entry::Closing { writer, ending: Ending::Exited, .. }) if writer.settled()
        );
        if done {
            self.entries.remove(&generation);
        }
    }

    /// Whether a closing child's exit is still awaited.
    #[must_use]
    pub fn awaiting(&self) -> bool {
        self.entries.values().any(|entry| {
            matches!(
                entry,
                Entry::Closing {
                    ending: Ending::Waiting(_),
                    ..
                }
            )
        })
    }

    /// Each held child's, but `except`'s, as `of` reads it, in the order
    /// of their generations.
    pub fn each<R>(&self, except: Option<PeerGeneration>, of: impl Fn(&C) -> Option<R>) -> Vec<R> {
        self.entries
            .iter()
            .filter(|(generation, _)| Some(**generation) != except)
            .filter_map(|(_, entry)| {
                let (Entry::Launched { child, .. } | Entry::Closing { child, .. }) = entry;
                of(child)
            })
            .collect()
    }

    /// Each held child's writer, in the order of their generations, with
    /// whether its pipe was closed.
    pub fn writers(&self) -> impl Iterator<Item = (PeerGeneration, &W, bool)> {
        self.entries.iter().map(|(generation, entry)| match entry {
            Entry::Launched { writer, .. } => (*generation, writer, false),
            Entry::Closing { writer, .. } => (*generation, writer, true),
        })
    }

    /// The generations whose pipes are open, in order.
    #[must_use]
    pub fn open(&self) -> Vec<PeerGeneration> {
        self.writers()
            .filter_map(|(generation, _, closed)| (!closed).then_some(generation))
            .collect()
    }

    /// Whether the generation is held.
    #[must_use]
    pub fn holds(&self, generation: PeerGeneration) -> bool {
        self.entries.contains_key(&generation)
    }
}

#[cfg(test)]
mod tests {
    use super::{Closed, Settles, Table};
    use verbatim_protocol::peer::PeerGeneration;

    /// A writer whose state the test sets: in flight until it is told its
    /// write completed.
    #[derive(Debug, Default)]
    struct Writer {
        in_flight: bool,
        closing: bool,
        closed: bool,
    }

    impl Settles for Writer {
        fn close(&mut self) {
            self.closing = true;
            self.closed = !self.in_flight;
        }

        fn settled(&self) -> bool {
            self.closed
        }
    }

    impl Writer {
        fn complete(&mut self) {
            self.in_flight = false;
            self.closed = self.closing;
        }
    }

    fn generation(number: u64) -> PeerGeneration {
        PeerGeneration(verbatim_protocol::peer::fixtures::request(number))
    }

    type Test = Table<Writer, &'static str, ()>;

    fn launched(in_flight: bool) -> Test {
        let mut table = Test::default();
        let writer = Writer {
            in_flight,
            ..Writer::default()
        };
        table.insert(generation(1), writer, "child");
        table
    }

    /// With a write in flight at the close, the entry stays until the
    /// write's completion and the exit have both come, the exit first.
    #[test]
    fn an_entry_stays_until_its_write_completes_after_its_exit() {
        let mut table = launched(true);
        assert_eq!(table.close(generation(1), |_| Some(())), Closed::Waiting);
        assert_eq!(table.exited(generation(1), |child| *child), Some("child"));
        assert!(table.holds(generation(1)), "the write is still in flight");
        let (owner, writer) = table.owner(|writer| writer.in_flight).expect("an owner");
        assert_eq!(owner, generation(1));
        writer.complete();
        table.settle(owner);
        assert!(!table.holds(generation(1)));
    }

    /// Core's exit waits while a closing child's exit is awaited: not for a
    /// child still running unclosed, nor once the exit has come, though
    /// the entry stays for its write.
    #[test]
    fn only_a_closed_child_whose_exit_has_not_come_is_awaited() {
        let mut table = launched(true);
        assert!(!table.awaiting(), "a launched child is not closing");
        assert_eq!(table.close(generation(1), |_| Some(())), Closed::Waiting);
        assert!(table.awaiting());
        assert_eq!(table.exited(generation(1), |child| *child), Some("child"));
        assert!(table.holds(generation(1)), "the write is still in flight");
        assert!(!table.awaiting());
    }

    /// The same, the write's completion first.
    #[test]
    fn an_entry_stays_until_its_exit_after_its_write_completes() {
        let mut table = launched(true);
        assert_eq!(table.close(generation(1), |_| Some(())), Closed::Waiting);
        let (owner, writer) = table.owner(|writer| writer.in_flight).expect("an owner");
        writer.complete();
        table.settle(owner);
        assert!(table.holds(generation(1)), "the exit has not come");
        assert_eq!(table.exited(generation(1), |child| *child), Some("child"));
        assert!(!table.holds(generation(1)));
    }

    /// A close whose wait cannot start is ended, and its entry leaves at
    /// once when nothing was in flight; a second exit, or one of a child
    /// never closed, finds nothing.
    #[test]
    fn a_close_whose_wait_fails_ends_the_child() {
        let mut table = launched(false);
        assert_eq!(table.exited(generation(1), |_| ()), None, "not closed");
        assert_eq!(table.close(generation(1), |_| None), Closed::Ended);
        assert!(!table.holds(generation(1)));
        assert_eq!(table.close(generation(1), |_| Some(())), Closed::NotOpen);
        assert_eq!(table.exited(generation(1), |_| ()), None);
    }

    /// A closing child has no writer to send to, but keeps its child for
    /// an end.
    #[test]
    fn a_closing_child_takes_no_frame_but_can_be_ended() {
        let mut table = launched(true);
        assert!(table.writer(generation(1)).is_some());
        assert_eq!(table.close(generation(1), |_| Some(())), Closed::Waiting);
        assert!(table.writer(generation(1)).is_none());
        assert_eq!(table.child(generation(1)), Some(&"child"));
        assert_eq!(table.close(generation(1), |_| Some(())), Closed::NotOpen);
    }

    /// The writers a root part names: each held child's, launched or
    /// closing, closing told as closed, until its entry leaves.
    #[test]
    fn writers_name_each_held_child_and_whether_it_is_closing() {
        let mut table = launched(true);
        table.insert(generation(2), Writer::default(), "other");
        let closed = |table: &Test| -> Vec<(PeerGeneration, bool)> {
            table
                .writers()
                .map(|(generation, _, closed)| (generation, closed))
                .collect()
        };
        assert_eq!(
            closed(&table),
            [(generation(1), false), (generation(2), false)]
        );
        assert_eq!(table.close(generation(1), |_| Some(())), Closed::Waiting);
        assert_eq!(
            closed(&table),
            [(generation(1), true), (generation(2), false)]
        );
        assert_eq!(table.exited(generation(1), |child| *child), Some("child"));
        assert_eq!(
            closed(&table),
            [(generation(1), true), (generation(2), false)],
            "kept for its write"
        );
    }
}
