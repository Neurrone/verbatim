//! The world-change check: what the running job read, and
//! whether it has changed since (ADR 0007, "The rewrite", "How a feature's control flow is written").

use std::any::TypeId;
use std::fmt::Debug;
use std::panic::Location;

use super::cx::Readable;
use crate::core::Core;

/// What a job read and has not read again.
#[derive(Default)]
pub(super) struct Reads(Vec<Read>);

impl Debug for Reads {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Reads")
    }
}

/// One read of Core's records.
pub(crate) struct Read {
    at: &'static Location<'static>,
    /// The fact: the function that reads it, and what that was given.
    key: (TypeId, String),
    /// Makes it again, and gives what it finds as text.
    find: Box<dyn Fn(&Core) -> String>,
    /// What it found as the job last stopped.
    found: String,
    /// Whether it changed across a wait.
    changed: bool,
}

impl Read {
    /// The read `read` of `of`, made at `at`.
    pub(super) fn new<A: Debug + 'static, T: Readable, F: Fn(&Core, &A) -> T + 'static>(
        at: &'static Location<'static>,
        read: F,
        of: A,
    ) -> Self {
        Self {
            at,
            key: (TypeId::of::<F>(), format!("{of:?}")),
            find: Box::new(move |core| format!("{:?}", read(core, &of))),
            found: String::new(),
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
    /// Adds a read, in place of the last one of its fact.
    pub(super) fn made(&mut self, read: Read) {
        self.0.retain(|old| old.key != read.key);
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
