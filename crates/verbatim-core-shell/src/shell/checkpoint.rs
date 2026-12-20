//! Core's checkpoints (`docs/design/trace.md`, "3. Checkpoints"): between
//! two turns, once the recorder's sink took half its window since the last
//! root part, Core's thread writes Core's root part at the first quiet
//! turn: Core's saved form and the shell's facts
//! (`verbatim_core_shell_logic::checkpoint`), to which the recorder adds
//! the thread table and this thread's minted ids. The count is loaded
//! first, a load of one atomic, so that a turn with none due asks the
//! reducer nothing (Claude, 2026-12-21). A turn that is not quiet writes
//! none, and the count stays, so the next quiet turn writes it. The replay
//! never decides one.

use std::convert::Infallible;

use verbatim_core_shell_logic::checkpoint::{ChildFacts, Pipe, ShellFacts, root_state};
use verbatim_log::Category;

use super::to_core::Writer;
use super::{CoreShell, Devices};
use crate::windows::Windows;

impl<W: Windows<Miss = Infallible>, D: Devices> CoreShell<W, D> {
    /// Writes Core's root part from `reducer` when one is due and Core is
    /// quiet.
    pub(super) fn checkpoint<S: crate::Steps>(&self, reducer: &S) {
        if !self.recorder.checkpoint_due() {
            return;
        }
        let saved = match reducer.saved() {
            // A job or a closure's request is under way: the next quiet
            // turn writes it.
            None => return,
            Some(Ok(saved)) => saved,
            Some(Err(unsaved)) => {
                verbatim_log::defect!(Category::Processes, %unsaved, "Core's root part was not written");
                return;
            }
        };
        let mut children = Vec::new();
        for (generation, writer, closed) in self.table.writers() {
            let pipe = match writer {
                Writer::Pipe(_, Some(places)) => Pipe::Writing(places),
                Writer::Broken => Pipe::Broken,
                // A pipe's places are kept whenever Core records, and a
                // checkpoint is due only then.
                Writer::Pipe(_, None) => {
                    verbatim_log::defect!(
                        Category::Processes,
                        ?generation,
                        "a child's pipe holds no places while Core records; no root part is written"
                    );
                    return;
                }
            };
            children.push(ChildFacts {
                generation,
                pipe,
                closed,
            });
        }
        let shell = ShellFacts {
            children,
            ignored: &self.ignored,
        };
        match root_state(&saved, shell) {
            Ok(state) => {
                // A lost line leaves the count, so the next quiet turn
                // writes it again; a stop is the recorder's to write.
                let _written = self.recorder.root_part(state);
            }
            Err(unwritten) => {
                verbatim_log::defect!(Category::Processes, %unwritten, "Core's root part was not written");
            }
        }
    }
}

#[cfg(test)]
#[path = "checkpoint_tests.rs"]
mod tests;
