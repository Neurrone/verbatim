//! Core's checkpoints (`docs/design/trace.md`, "3. Checkpoints"): between
//! two turns, once the recorder's sink took half its window since the last
//! root part, Core's thread writes Core's root part at the first quiet
//! turn: Core's saved form and the shell's facts
//! (`verbatim_core_shell_logic::checkpoint`), to which the recorder adds
//! the thread table and this thread's minted ids. The count is loaded
//! first, a load of one atomic, so that a turn with none due asks the
//! reducer nothing (Claude, 2026-12-21). A turn that is not quiet puts it
//! off, and the count stays due, so the next quiet turn writes it. An
//! attempt that fails, a defect logged once, drops the recorder's token,
//! which starts the count again, so the next attempt comes half a window
//! later and never at the next turn, which the defect's error sound wakes
//! ([`verbatim_recording::recorder::DueCheckpoint`]). The replay never
//! decides one.

use std::convert::Infallible;

use verbatim_core_shell_logic::checkpoint::{ChildFacts, Pipe, ShellFacts, root_state};
use verbatim_log::Category;
use verbatim_protocol::peer::PeerGeneration;
use verbatim_recording::recorder::Checkpoints;

use super::to_core::Writer;
use super::{CoreShell, Devices};
use crate::windows::Windows;

impl<W: Windows<Miss = Infallible>, D: Devices> CoreShell<W, D> {
    /// Writes Core's root part from `reducer` when one is due and Core is
    /// quiet.
    pub(super) fn checkpoint<S: crate::Steps>(&self, reducer: &S) {
        let Checkpoints::Due(due) = self.recorder.checkpoint_due() else {
            return;
        };
        let saved = match reducer.saved() {
            // A job or a closure's request is under way: the next quiet
            // turn writes it.
            None => return due.later(),
            Some(Ok(saved)) => saved,
            Some(Err(unsaved)) => {
                verbatim_log::defect!(Category::Processes, %unsaved, "Core's root part was not written");
                return;
            }
        };
        let mut children = Vec::new();
        for (generation, writer, closed) in self.table.writers() {
            let Some(facts) = child_facts(generation, writer, closed) else {
                // A child's log is kept whenever Core records, and a
                // checkpoint is due only then.
                verbatim_log::defect!(
                    Category::Processes,
                    ?generation,
                    "a child's writer holds no log while Core records; no root part is written"
                );
                return;
            };
            children.push(facts);
        }
        let shell = ShellFacts {
            children,
            ignored: &self.ignored,
        };
        match root_state(&saved, shell) {
            // A lost line starts the count again, as any failed attempt
            // does; a stop is the recorder's to write.
            Ok(state) => {
                let _written = due.write(state, Vec::new());
            }
            Err(unwritten) => {
                verbatim_log::defect!(Category::Processes, %unwritten, "Core's root part was not written");
            }
        }
    }
}

/// The facts of the child of `generation` with `writer`, closed or not;
/// none when its writer holds no log, as while Core does not record.
fn child_facts(generation: PeerGeneration, writer: &Writer, closed: bool) -> Option<ChildFacts> {
    let (log, pipe) = match writer {
        Writer::Pipe(_, Some(places)) => (
            places.pipe().child,
            Pipe::Writing {
                next: places.next(),
            },
        ),
        Writer::Broken(Some(log)) => (*log, Pipe::Broken),
        Writer::Pipe(_, None) | Writer::Broken(None) => return None,
    };
    Some(ChildFacts {
        generation,
        log,
        pipe,
        closed,
    })
}

#[cfg(test)]
#[path = "checkpoint_tests.rs"]
mod tests;
