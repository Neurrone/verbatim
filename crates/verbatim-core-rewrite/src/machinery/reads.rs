//! The simulator's world-change check: what the running job read, and
//! whether it has changed since (`docs/design/rewrite/design.md`, "Core's
//! queue and its async rules", rule 4).

use std::any::type_name;
use std::panic::Location;

use super::cx::Readable;
use crate::core::Core;

/// What a job read and has not read again.
#[derive(Default)]
pub(super) struct Reads(Vec<Read>);

/// One read of Core's records.
pub(crate) struct Read {
    at: &'static Location<'static>,
    /// Makes it again, and gives what it finds as text.
    find: Box<dyn Fn(&Core) -> String + Send>,
    /// What it last found.
    found: String,
    /// Whether it changed across a wait.
    changed: bool,
}

impl Read {
    /// The read `read`, made at `at`.
    pub(super) fn new<T: Readable>(
        at: &'static Location<'static>,
        read: impl Fn(&Core) -> T + Send + 'static,
        core: &Core,
    ) -> Self {
        let read = move |core: &Core| format!("{} {:?}", type_name::<T>(), read(core));
        Self {
            at,
            found: read(core),
            find: Box::new(read),
            changed: false,
        }
    }

    /// Makes it again, keeping what it finds; whether that is new.
    fn again(&mut self, core: &Core) -> bool {
        let found = (self.find)(core);
        let new = found != self.found;
        self.found = found;
        new
    }
}

impl Reads {
    /// Adds a read. A changed one that now finds the same is taken as made
    /// again by it.
    pub(super) fn made(&mut self, read: Read, core: &Core) {
        self.0
            .retain(|old| !(old.changed && (old.find)(core) == read.found));
        self.0.push(read);
    }

    /// The job goes on: what changed since it stopped, changed across a
    /// wait.
    pub(super) fn resumed(&mut self, core: &Core) {
        for read in &mut self.0 {
            read.changed |= read.again(core);
        }
    }

    /// The job stops, having itself made whatever changed since it went on.
    pub(super) fn stopped(&mut self, core: &Core) {
        for read in &mut self.0 {
            read.again(core);
        }
    }

    /// Takes the calls of the reads that changed across a wait and were not
    /// made again.
    pub(super) fn carried(&mut self) -> Vec<&'static Location<'static>> {
        let changed = self.0.extract_if(.., |read| read.changed);
        changed.map(|read| read.at).collect()
    }
}
