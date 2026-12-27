//! The readers started at their checkpoints in the replay
//! (`books/dev/src/explanation/design/dumps.md`, "Start points and the one
//! rule"): each restored before any turn runs, its threads' turns before their
//! start points not run, and the one rule broken on purpose for the
//! start-at-each-checkpoint check ([`crate::Options::deliver_again`]).

use std::rc::Rc;

use verbatim_recording::line::Kind;

use crate::reader::Reader;
use crate::starts::ReaderFrom;
use crate::{Again, Replay, origin_of};

impl Replay {
    /// Whether the replay does not run the reader `process` at all, so that
    /// nothing its log holds is held against the replay but the reason, which
    /// is listed.
    pub(crate) fn unrun(&self, process: usize) -> bool {
        matches!(self.readers_at.get(&process), Some(ReaderFrom::Unrun(_)))
    }

    /// Restores each reader that starts at a checkpoint, and lists as a
    /// miss each the replay does not run, and each that does not restore.
    pub(crate) fn restore_readers(&mut self) {
        let at: Vec<usize> = self.readers_at.keys().copied().collect();
        for at in at {
            let (Some(process), Some(world)) = (
                self.processes.get(at).map(Rc::clone),
                self.worlds.get(at).map(Rc::clone),
            ) else {
                continue;
            };
            let start = match self.readers_at.get(&at) {
                Some(ReaderFrom::Checkpoint(start)) => start,
                Some(ReaderFrom::Unrun(why)) => {
                    self.judge.borrow_mut().wrong(&process.id, why);
                    continue;
                }
                None => continue,
            };
            world
                .borrow_mut()
                .start_threads(start.process, start.threads());
            let restored = match (process.start(), origin_of(process.id)) {
                (Some(started), Some(origin)) => {
                    Reader::restore((&process, started), origin, (&world, self.restores), start)
                }
                (None, _) => Err("its log holds no process line".to_owned()),
                (_, None) => Err("its log is no reader's".to_owned()),
            };
            match restored {
                Ok(reader) => {
                    self.readers.insert(at, reader);
                }
                Err(why) => {
                    let why = format!("it does not restore: {why}");
                    self.judge.borrow_mut().wrong(&process.id, &why);
                    self.readers_at.insert(at, ReaderFrom::Unrun(why));
                }
            }
        }
    }

    /// Breaks the one rule on purpose: the restored reader reads `again`, a
    /// message of Core's it read before its root part, in the turn that part
    /// begins, as [`crate::core::Core::take_again`] has Core. A reader that did
    /// not restore, which is listed, reads nothing.
    pub(crate) fn read_again(&mut self, again: Again) {
        let (log, place) = (again.log(), again.place());
        let Some(at) = self.processes.iter().position(|process| process.id == log) else {
            return;
        };
        let Some(process) = self.processes.get(at).map(Rc::clone) else {
            return;
        };
        let (Some(ReaderFrom::Checkpoint(start)), Some(world), Some(Kind::Receive(receive))) = (
            self.readers_at.get(&at),
            self.worlds.get(at),
            process.lines.get(place).map(|line| &line.kind),
        ) else {
            return;
        };
        let (Some(reader), Some(thread)) =
            (self.readers.get_mut(&at), process.thread_of(start.root))
        else {
            return;
        };
        world.borrow_mut().enter(thread, start.root);
        let written = reader.read_again(receive.item.text().as_bytes());
        self.written(at, written);
    }
}
