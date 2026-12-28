//! The calls of a process's surroundings beside an application's: its
//! processes, its clock, its worker's charge and its files.

use serde::{Deserialize, Serialize};
use verbatim_model::Pid;
use verbatim_model::stroke::{SentTransition, Stroke};
use verbatim_settings::dialog::ToDialog;

use std::sync::Arc;

use super::{
    Gated, Missed, Misses, Only, P, Recorded, Records, Replayed, Replays, Shape, Source, Wire,
    Writes,
};
use crate::blob::{BlobRef, Hash, Kept};
use crate::object::ObjectId;
use crate::start::FileRead;
use crate::utf16::Utf16;

objects! {
    /// The objects the calls about processes hand out.
    pub trait ProcessObjects {
        /// An open process.
        Pr => Process;
    }
}

api! {
    /// kernel32's process calls. A process opened is closed when its
    /// object is dropped.
    pub trait ProcessApi, calls ProcessCall, kinds ProcessKind, in Process, open, over ProcessObjects {
        /// `OpenProcess` for limited query and to be waited on, since every
        /// rule of whether a run has ended waits on it (`run_state`).
        Open => fn open(pid: P<Pid>) -> Result<Pr, P<i32>>, reads;
        /// `GetExitCodeProcess`.
        ExitCode => fn exit_code(process: Pr) -> Result<P<u32>, P<i32>>, reads;
        /// `GetProcessTimes`' creation time, in 100 ns.
        Created => fn created(process: Pr) -> Result<P<u64>, P<i32>>, reads;
        /// The executable's path as the process started, by its device:
        /// `QueryFullProcessImageNameW` with `PROCESS_NAME_NATIVE`, since every
        /// caller needs the file's name alone, and the other form asks the file
        /// system for it, which can wait for an antivirus.
        Image => fn image(process: Pr) -> Result<P<Utf16>, P<i32>>, reads;
        /// Whether the process is signalled, which is whether it has
        /// exited: `WaitForSingleObject` for no time, so no caller of this
        /// API can block on a process.
        HasExited => fn has_exited(process: Pr) -> Result<P<bool>, P<i32>>, reads;
        /// The integrity level of the process's token, its mandatory
        /// label's relative identifier; none when the token cannot be read.
        Integrity => fn integrity(process: Pr) -> P<Option<u32>>, reads;
    }
}

/// The clock: a read written as the `clock` line every read of the time
/// writes, which the replay answers from the turn it replays.
/// A loop's own reads go through its [`Turn`](super::Turn); these are the
/// reads inside a job or a callback.
pub trait ClockApi {
    /// What a read that cannot be answered gives: nothing live
    /// ([`std::convert::Infallible`]), and the replay's [`Missed`].
    type Unread: Into<Missed> + std::fmt::Debug;

    /// The time, in microseconds on the run's clock.
    ///
    /// # Errors
    ///
    /// Only a replayed read, when its turn holds no `clock` line for it.
    fn now(&mut self) -> Result<u64, Self::Unread>;
}

impl<A: ClockApi> ClockApi for Recorded<A> {
    type Unread = A::Unread;

    fn now(&mut self) -> Result<u64, A::Unread> {
        let (api, recorder) = self.parts();
        let us = api.now()?;
        recorder.clock(us, Only(()));
        Ok(us)
    }
}

impl<S: Source> ClockApi for Replayed<S> {
    type Unread = Missed;

    fn now(&mut self) -> Result<u64, Missed> {
        Self::clock(self)
    }
}

/// The calling thread's link to its shell. Its one read, whether the
/// worker was abandoned, is asked by the gate before each counted call
/// ([`super::Gated`]), and is written only when it refuses, as a `refused`
/// line, so that a call let through writes nothing more.
pub trait LinkApi: Misses {
    /// Whether the calling worker was abandoned, so that it makes no
    /// further call into an application.
    ///
    /// # Errors
    ///
    /// Only a replayed read, when the recording does not answer it.
    fn abandoned(&mut self) -> Result<bool, Self::Miss>;
}

impl<A: LinkApi + super::Live> LinkApi for Recorded<A> {
    fn abandoned(&mut self) -> Result<bool, Self::Miss> {
        let (api, recorder) = self.parts();
        let abandoned = api.abandoned()?;
        if abandoned {
            recorder.refused(super::Refusal::Abandoned, Only(()));
        }
        Ok(abandoned)
    }
}

impl<S: Source> LinkApi for Replayed<S> {
    fn abandoned(&mut self) -> Result<bool, Missed> {
        Ok(self.source_mut().refused())
    }
}

impl<A: ClockApi, C> ClockApi for Gated<A, C> {
    type Unread = A::Unread;

    fn now(&mut self) -> Result<u64, A::Unread> {
        self.api.now()
    }
}

/// What the files' calls hand out: a blob, which a line names by its hash
/// and not by an object's id, so `objects!` does not declare it.
pub trait FilesObjects: Misses {
    /// A blob: a large value the recording keeps once, by its hash, in its
    /// blob store, such as a file's bytes. A live API's is its bytes.
    type Blob: std::fmt::Debug;
}

impl<A: FilesObjects> FilesObjects for Recorded<A> {
    type Blob = Kept;
}

impl<S> FilesObjects for Replayed<S> {
    type Blob = Arc<[u8]>;
}

impl<A: FilesObjects, C> FilesObjects for Gated<A, C> {
    type Blob = A::Blob;
}

api! {
    /// The files a process reads while it runs, beside those its start
    /// reads (`Start`): a file's bytes and a folder's list.
    pub trait FilesApi, calls FilesCall, kinds FilesKind, in Files, open, over FilesObjects, recorded over FilesObjects<Blob = Vec<u8>> {
        /// Reads the file at `path`, whole: its bytes a blob.
        Read => fn read(path: P<Utf16>) -> Rd, reads;
        /// Lists the folder at `folder`.
        List => fn list(folder: P<Utf16>) -> P<FolderRead>, reads;
    }
}

/// A file's read as a shape: its bytes are a blob ([`Bl`]).
pub enum Rd {}

impl Wire for Rd {
    type Line = FileRead;

    fn ids(_: &FileRead, _: &mut Vec<ObjectId>) {}

    fn ids_mut(_: &mut FileRead, _: &mut dyn FnMut(&mut ObjectId)) {}

    fn blobs(at: &FileRead, out: &mut Vec<Hash>) {
        if let FileRead::Blob(hash) = at {
            Bl::blobs(hash, out);
        }
    }
}

impl<O: FilesObjects> Shape<O> for Rd {
    type At = FileRead<O::Blob>;
}

impl<A: FilesObjects<Blob = Vec<u8>>> Records<A> for Rd {
    fn held(at: FileRead<Vec<u8>>, recorder: &'static dyn Writes) -> FileRead<Kept> {
        let Ok(held) = at.try_map(|bytes| {
            Ok::<_, std::convert::Infallible>(<Bl as Records<A>>::held(bytes, recorder))
        });
        held
    }

    fn wire(at: &FileRead<Kept>) -> Option<FileRead> {
        Some(match at {
            FileRead::Blob(kept) => FileRead::Blob(<Bl as Records<A>>::wire(kept)?),
            FileRead::Code(code) => FileRead::Code(*code),
            FileRead::Text(text) => FileRead::Text(text.clone()),
        })
    }
}

impl<S> Replays<S> for Rd {
    fn resolved(
        at: FileRead,
        blob: &mut dyn FnMut(Hash) -> Option<Arc<[u8]>>,
    ) -> Option<FileRead<Arc<[u8]>>> {
        at.try_map(|hash| <Bl as Replays<S>>::resolved(hash, blob).ok_or(()))
            .ok()
    }
}

/// A blob: its bytes in a live API, the bytes with what the
/// recorder made of them in a recorded one, its hash in a line, and the
/// bytes the store gave back in a replay. It is an answer's shape only: no
/// call sends a blob out today.
pub enum Bl {}

impl Wire for Bl {
    type Line = Hash;

    fn ids(_: &Hash, _: &mut Vec<ObjectId>) {}

    fn ids_mut(_: &mut Hash, _: &mut dyn FnMut(&mut ObjectId)) {}

    fn blobs(at: &Hash, out: &mut Vec<Hash>) {
        out.push(*at);
    }
}

impl<O: FilesObjects> Shape<O> for Bl {
    type At = O::Blob;
}

impl<A: FilesObjects<Blob = Vec<u8>>> Records<A> for Bl {
    /// Stored through the recorder, as an object is given its id.
    fn held(at: Vec<u8>, recorder: &'static dyn Writes) -> Kept {
        let stored = recorder.store(&at, Only(()));
        Kept::new(at, stored)
    }

    fn wire(at: &Kept) -> Option<Hash> {
        match at.stored() {
            BlobRef::Stored(hash) => Some(hash),
            BlobRef::Off => None,
        }
    }
}

impl<S> Replays<S> for Bl {
    fn resolved(at: Hash, blob: &mut dyn FnMut(Hash) -> Option<Arc<[u8]>>) -> Option<Arc<[u8]>> {
        blob(at)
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

objects! {
    /// The objects the menu's calls hand out.
    pub trait MenuObjects {
        /// The GUI's end, asked for and not yet waited for: what
        /// [`MenuApi::end`] answers and [`MenuApi::ended`] waits on, so that
        /// no wait can be written without its end.
        En => Ending;
    }
}

api! {
    /// Core's posts to the GUI's thread, which pops Verbatim's menu, has
    /// the settings dialog show what Core says, and ends: each a call whose answer Core's shell acts on, so that the
    /// replay checks it where it is made and answers it from the log. The
    /// GUI's own drawing is not replayed. Its end and the wait for it read,
    /// since they come after Core's last step.
    pub trait MenuApi, calls MenuCall, kinds MenuKind, in Menu, open, over MenuObjects {
        /// Asks the GUI to pop the menu, as `at` says.
        Show => fn show(at: P<MenuAt>) -> P<MenuPosted>, acts;
        /// Tells the settings dialog `told`, boxed so that a line of a loaded
        /// recording stays small.
        Tell => fn tell(told: P<Box<ToDialog>>) -> P<MenuPosted>, acts;
        /// Asks the GUI to end, its end to be waited for up to `within`
        /// from now: the end asked for, which [`MenuApi::ended`] waits on,
        /// so that no wait is made for an end not asked. A GUI already gone
        /// ends at once.
        End => fn end(within: P<std::time::Duration>) -> En, reads;
        /// Waits for `ending`, until its bound.
        Ended => fn ended(ending: En) -> P<MenuEnded>, reads;
    }
}

api! {
    /// Core's shell's acts on its own process and on its harness that no
    /// hand-off line holds, each recorded where it is made.
    /// What Core's link reads and launches
    /// reaches Core's thread as stamped hand-off lines, so it is no call
    /// here, and no fact is written twice.
    pub trait ShellApi, calls ShellCall, kinds ShellKind, in Shell, open, over Misses {
        /// Sets the harness's ready event named `name`.
        Ready => fn ready(name: P<Utf16>) -> P<Signalled>, acts;
        /// Acts a test's fault on the calling thread: its `typed` line is
        /// written before the act, which may end the process, so the log
        /// names why it ended. It reads, since it acts on Core's own process,
        /// whose end its log holds.
        Fault => fn fault(fault: P<TestFault>) -> P<()>, reads;
        /// Sends `keys`, in order, with one `SendInput`: a held stroke as
        /// NVDA's gesture send sends it, each other transition as it is,
        /// each input carrying its place among the hook's unsent keys.
        SendKeys => fn send_keys(keys: P<Vec<SentTransition>>) -> P<Injected>, acts;
        /// Releases each of `strokes` that Windows still has down, in order,
        /// with one `SendInput`, and sends nothing else: Core's exit.
        ReleaseAtExit => fn release_at_exit(strokes: P<Vec<Stroke>>) -> P<Injected>, acts;
    }
}

/// How many inputs a `SendInput` was given, and how many Windows took.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Injected {
    /// Windows took all of them, this many, 0 when there was none to send.
    All(u32),
    /// Windows took fewer: `taken` of `of`, with the Win32 error code
    /// `GetLastError` then gave, 0 for none.
    Short {
        /// How many Windows took.
        taken: u32,
        /// How many it was given.
        of: u32,
        /// `GetLastError`'s code.
        code: i32,
    },
}

/// How the set of a named event ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Signalled {
    /// It was set.
    Set,
    /// The Win32 error code Windows gave.
    Code(i32),
    /// The error's text, for an error with no code.
    Text(Utf16),
}

/// A fault a debug build's Core acts for the tests of each way Core ends
/// (ADR 0010, "The guardian"): raised in a running Core by the control
/// protocol's `InjectFault`, or armed at its start under `core:` in
/// `VERBATIM_TEST_FAULT`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TestFault {
    /// A panic on Core's thread: `InjectFault`'s `PanicCore`.
    PanicCore,
    /// A panic on a new thread of Core's: `InjectFault`'s `PanicThread`.
    PanicThread,
    /// An access violation on Core's thread: `InjectFault`'s `Crash`, and
    /// `core:crash-at-exit` as Core exits.
    Crash,
    /// A fast fail, as a double panic's abort: `InjectFault`'s `FastFail`,
    /// and `core:fast-fail-at-exit` as Core exits.
    FastFail,
    /// The calling thread parked for good: `InjectFault`'s `Hang`, and
    /// `core:hang-start` before Core reports its start.
    Hang,
}

/// Where the menu pops.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MenuAt {
    /// At the desktop's centre, as NVDA's `showGui` pops it for NVDA+N.
    CentreOfDesktop,
    /// At the pointer, as a click on the tray icon pops it.
    Pointer,
}

/// Whether a post reached the GUI.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MenuPosted {
    /// The GUI's channel took it.
    Taken,
    /// The GUI's loop had returned and dropped its channel.
    Ended,
}

/// How the wait for the GUI's end ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MenuEnded {
    /// The GUI has removed its tray icon and ended its loops, or its loop
    /// had already returned.
    Gone,
    /// Its bound came first.
    TimedOut,
}
