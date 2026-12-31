//! The built-in modules read again for a reload, on a thread of its own, since
//! Core's never reads the disk. The thread is started for one read, parses what
//! it read, hands it to Core's inbox and ends. A disk that never answers holds
//! the thread and the reload: every later reload is refused, and Core is neither
//! idle nor saved in a checkpoint. All else goes on: nobody waits for the
//! thread, and the process's end ends it.
//!
//! Its one answer is its reply token: what was read, or, when the token is
//! dropped unanswered, as by a thread that could not start, a folder that could
//! not be read. A panic of the thread ends Core, as any does, and answers nothing.

use std::convert::Infallible;
use std::path::PathBuf;

use verbatim_core::ModulesTicket;
use verbatim_core_shell_logic::modules::LoadedModules;
use verbatim_recording::files::Disk;
use verbatim_recording::recorder::{Carrier, carrier};
use verbatim_windows_calls::api::{FilesApi, OutsideCall};

use crate::shell::{Item, OutsideInbox};
use crate::short_lived;

/// Why a read that gave nothing failed, as Core says it; the log says more.
pub(crate) const UNFINISHED: &str = "the reading of the modules stopped before its end";

/// What reads the built-in modules again.
#[derive(Clone, Debug)]
pub struct Loader {
    /// Core's own folder, which holds theirs.
    folder: PathBuf,
}

impl Loader {
    /// Reads the modules of the Core whose own folder is `folder`.
    #[must_use]
    pub const fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    /// Reads them on a thread of its own, which answers on `inbox` with
    /// `ticket`.
    pub fn read(&self, ticket: ModulesTicket, inbox: OutsideInbox) {
        self.read_from(Disk, ticket, inbox);
    }

    /// [`Loader::read`], from `files`.
    pub(crate) fn read_from<F>(&self, mut files: F, ticket: ModulesTicket, inbox: OutsideInbox)
    where
        F: FilesApi<Miss = Infallible, Blob: AsRef<[u8]>> + Send + 'static,
    {
        let outside = Carrier::<carrier::Outside>::of(inbox.recorder());
        let reply = Reply::new(inbox, ticket);
        let folder = self.folder.clone();
        short_lived::start("verbatim-loader", move || {
            let Ok(modules) = outside.act(OutsideCall::ReadModules, || {
                LoadedModules::read(&mut files, &folder).inspect(LoadedModules::log)
            });
            reply.read(modules);
        });
    }
}

/// A read's one answer: what was read, or a failure when it is dropped
/// unanswered.
pub(crate) struct Reply {
    /// Where it answers, and the read's ticket: taken by the answer, so that the
    /// drop answers only an unanswered reply.
    answer: Option<(OutsideInbox, ModulesTicket)>,
}

impl Reply {
    pub(crate) const fn new(inbox: OutsideInbox, ticket: ModulesTicket) -> Self {
        Self {
            answer: Some((inbox, ticket)),
        }
    }

    fn read(mut self, modules: LoadedModules) {
        self.give(modules);
    }

    fn give(&mut self, modules: LoadedModules) {
        if let Some((inbox, ticket)) = self.answer.take() {
            inbox.send(Item::ModulesRead { ticket, modules });
        }
    }
}

impl Drop for Reply {
    fn drop(&mut self) {
        self.give(LoadedModules::Text(UNFINISHED.into()));
    }
}
