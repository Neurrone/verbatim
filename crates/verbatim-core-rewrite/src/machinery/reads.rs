//! The simulator's world-change check: what the running job read, and
//! whether it has changed since (`docs/design/rewrite/design.md`, "Core's
//! queue and its async rules", rule 4).

use std::any::Any;
use std::panic::Location;

use crate::core::Core;

/// What a job read and has not read again.
#[derive(Default)]
pub(super) struct Reads(Vec<Read>);

/// One read of Core's records.
pub(crate) struct Read {
    at: &'static Location<'static>,
    fact: Box<dyn Again + Send>,
    /// Whether it changed across a wait.
    changed: bool,
}

/// A read that can be made again.
trait Again {
    /// Makes it again, keeping what it finds; whether that is new.
    fn again(&mut self, core: &Core) -> bool;
    /// Whether it finds what another read found.
    fn finds(&self, core: &Core, found: &dyn Any) -> bool;
    /// What it last found.
    fn found(&self) -> &dyn Any;
}

struct Fact<T, F> {
    read: F,
    found: T,
}

impl<T: PartialEq + 'static, F: Fn(&Core) -> T> Again for Fact<T, F> {
    fn again(&mut self, core: &Core) -> bool {
        let found = (self.read)(core);
        let new = found != self.found;
        self.found = found;
        new
    }

    fn finds(&self, core: &Core, found: &dyn Any) -> bool {
        found.downcast_ref() == Some(&(self.read)(core))
    }

    fn found(&self) -> &dyn Any {
        &self.found
    }
}

impl Read {
    /// The read `read`, made at `at`.
    pub(super) fn new<T: PartialEq + Send + 'static>(
        at: &'static Location<'static>,
        read: impl Fn(&Core) -> T + Send + 'static,
        core: &Core,
    ) -> Self {
        let found = read(core);
        Self {
            at,
            fact: Box::new(Fact { read, found }),
            changed: false,
        }
    }
}

impl Reads {
    /// Adds a read. A changed one that now finds the same is taken as made
    /// again by it.
    pub(super) fn made(&mut self, read: Read, core: &Core) {
        self.0
            .retain(|old| !(old.changed && old.fact.finds(core, read.fact.found())));
        self.0.push(read);
    }

    /// The job goes on: what changed since it stopped, changed across a
    /// wait.
    pub(super) fn resumed(&mut self, core: &Core) {
        for read in &mut self.0 {
            read.changed |= read.fact.again(core);
        }
    }

    /// The job stops, having itself made whatever changed since it went on.
    pub(super) fn stopped(&mut self, core: &Core) {
        for read in &mut self.0 {
            read.fact.again(core);
        }
    }

    /// Takes the calls of the reads that changed across a wait and were not
    /// made again.
    pub(super) fn carried(&mut self) -> Vec<&'static Location<'static>> {
        let changed = self.0.extract_if(.., |read| read.changed);
        changed.map(|read| read.at).collect()
    }
}
