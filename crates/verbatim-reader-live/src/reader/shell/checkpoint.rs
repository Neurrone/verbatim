//! A reader's checkpoints (`books/dev/src/explanation/design/dumps.md`,
//! "Checkpoints"), as Core's shell writes Core's: between two turns, once the
//! recorder's sink took half its window since the last root part, the main
//! thread writes the root part at the first quiet turn, holding the root's saved
//! form and the shell's facts ([`RootPart`]) and naming the part each worker
//! holding its lease and the registration thread write after it. It then posts
//! each of them a `Checkpoint` item with the root part's number, unstamped, so
//! that each part's line is its only trace: a worker's queued after every job
//! sent before it, so it writes its part between jobs. An abandoned worker holds
//! no post and gets none. The count is loaded first, a load of one atomic, so a
//! turn with none due asks the root nothing. A turn that is not quiet puts it
//! off. An attempt that fails, a defect logged once, drops the recorder's token,
//! which starts the count again, so the next attempt comes half a window later
//! and never at the next turn, which the defect's error sound would wake. The
//! replay never decides one.

use crate::reader::worker::Posted;
use verbatim_log::Category;
use verbatim_reader_process::crew::WorkerId;
use verbatim_reader_process::quiet::{NotQuiet, RootPart, Saves, ShellFacts};
use verbatim_recording::line::{Json, PartName};
use verbatim_recording::recorder::{Carrier, Checkpoints, Parts as _, carrier};

use super::{Leased, Served, Shell};

impl<S: Served> Shell<S> {
    /// Writes the reader's root part from `root` when one is due and the
    /// root is quiet, and posts the items its workers' and registration
    /// thread's parts are written at.
    pub(super) fn checkpoint<R: Saves>(&mut self, root: &R) {
        let Checkpoints::Due(due) = Carrier::<carrier::Part>::of(self.recorder).due() else {
            return;
        };
        let saved = match root.saved() {
            // A job is under way, effects wait, it is starting or its hook thread
            // has not taken the newest refusals: the next
            // quiet turn writes it.
            Err(NotQuiet::Job | NotQuiet::Effects | NotQuiet::Starting | NotQuiet::Refusals) => {
                return due.later();
            }
            Ok(Ok(saved)) => saved,
            Ok(Err(unsaved)) => {
                verbatim_log::defect!(Category::Processes, %unsaved, "a reader's root part was not written");
                return;
            }
        };
        let shell = ShellFacts {
            received: self.received,
            sent: self.sent.next(),
        };
        let state = serde_json::value::RawValue::from_string(saved.as_str().to_owned())
            .and_then(|root| Json::of(&RootPart { root: &root, shell }));
        let state = match state {
            Ok(state) => state,
            Err(error) => {
                verbatim_log::defect!(Category::Processes, %error, "a reader's root part was not written");
                return;
            }
        };
        let workers: Vec<WorkerId> = self
            .workers
            .iter()
            .filter(|(_, live)| matches!(live.lease, Leased::Held(_)))
            .map(|(id, _)| id)
            .collect();
        let mut parts: Vec<PartName> = workers
            .iter()
            .map(|id| PartName::Worker { worker: id.get() })
            .collect();
        parts.push(PartName::Registrations);
        // A lost line starts the count again, as any failed attempt does,
        // and asks for no part; a stop is the recorder's to write.
        let Some(root) = due.write(state, parts) else {
            return;
        };
        for id in workers {
            let mut held = self.workers.iter();
            let live = held.find(|(held, _)| *held == id);
            let posted = live.map(|(_, live)| live.jobs.post(Posted::Checkpoint(root)));
            if let Some(Err(unsent)) = posted {
                // Only a worker whose thread ended unasked refuses it: its
                // checkpoint is left not whole, which the loader tells.
                verbatim_log::defect!(
                    Category::Processes,
                    worker = id.get(),
                    "a worker's checkpoint item found its thread ended"
                );
                self.unsent.push(unsent);
            }
        }
        self.process.registering.checkpoint(root);
    }
}

#[cfg(test)]
#[path = "checkpoint_tests.rs"]
mod tests;
