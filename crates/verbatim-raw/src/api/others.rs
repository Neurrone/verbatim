//! The calls of a process's surroundings beside an application's: its
//! processes, its clock, its worker's charge and its files
//! (`docs/design/recording.md`, "The replay build's amendment").

use serde::{Deserialize, Serialize};

use super::{Only, P, Pr, Recorded, Replayed, Source};
use crate::start::FileRead;
use crate::utf16::Utf16;

api! {
    /// kernel32's process calls. A process opened is closed when its
    /// object is dropped.
    pub trait ProcessApi, calls ProcessCall, in Process {
        /// `OpenProcess` for limited query and to be waited on, since every
        /// rule of whether a run has ended waits on it (`run_state`).
        Open => fn open(pid: P<u32>) -> Result<Pr, P<i32>>;
        /// `GetExitCodeProcess`.
        ExitCode => fn exit_code(process: Pr) -> Result<P<u32>, P<i32>>;
        /// `GetProcessTimes`' creation time, in 100 ns.
        Created => fn created(process: Pr) -> Result<P<u64>, P<i32>>;
        /// `QueryFullProcessImageNameW`.
        Image => fn image(process: Pr) -> Result<P<Utf16>, P<i32>>;
        /// `WaitForSingleObject` for `timeout` milliseconds: whether the
        /// process is signalled, which is whether it has exited.
        Wait => fn wait(process: Pr, timeout: P<u32>) -> Result<P<bool>, P<i32>>;
        /// The integrity level of the process's token, its mandatory
        /// label's relative identifier; none when the token cannot be read.
        Integrity => fn integrity(process: Pr) -> P<Option<u32>>;
    }
}

/// The clock: a read written as the `clock` line every read of the time
/// writes (section 3.5), which the replay answers from the turn it replays
/// and so never misses.
pub trait ClockApi {
    /// The time, in microseconds on the run's clock.
    fn now(&mut self) -> u64;
}

impl<A: ClockApi> ClockApi for Recorded<A> {
    fn now(&mut self) -> u64 {
        let (api, recorder) = self.parts();
        let us = api.now();
        recorder.clock(us, Only(()));
        us
    }
}

impl<S: Source> ClockApi for Replayed<S> {
    fn now(&mut self) -> u64 {
        self.source_mut().now()
    }
}

api! {
    /// The calling thread's link to its shell.
    pub trait LinkApi, calls LinkCall, in Link {
        /// Whether the calling worker was abandoned, so that it makes no
        /// further call into an application.
        Abandoned => fn abandoned() -> P<bool>;
    }
}

api! {
    /// The files a process reads while it runs, beside those its start
    /// reads (`Start`): a file's bytes and a folder's list.
    pub trait FilesApi, calls FilesCall, in Files {
        /// Reads the file at `path`, whole.
        Read => fn read(path: P<Utf16>) -> P<FileRead>;
        /// Lists the folder at `folder`.
        List => fn list(folder: P<Utf16>) -> P<FolderRead>;
    }
}

/// A folder's list, or the list's error.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum FolderRead {
    /// Its entries, in the order Windows gave them.
    Entries(Vec<FolderEntry>),
    /// The Win32 error code Windows gave.
    Code(i32),
    /// The error's text, for an error with no code.
    Text(Utf16),
}

/// An entry of a folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FolderEntry {
    /// Its name.
    pub name: Utf16,
    /// What it is.
    pub kind: EntryKind,
}

/// What a folder's entry is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    /// A file.
    File,
    /// A folder.
    Folder,
    /// Something else, such as a link.
    Other,
}
