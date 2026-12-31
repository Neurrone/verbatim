//! The calls that a replay passes over: no replayed code makes them, so they are
//! recorded to tell how long each took and what it came to, and answer nothing.
//!
//! A list of `api!` that says `passed` declares them. Its lines are written as any
//! call's, but every one is a [`Passed`], which names no list, so that such a list is
//! added, changed, renamed or removed with no recording touched. No replay has its
//! trait, so replayed code that asks for one does not compile.
//!
//! Its methods take their arguments by value and name the live API's own types, each
//! of which is [`Told`]. No recorded object or blob is one, since the loader takes
//! neither from these lines.

use std::borrow::Cow;
use std::io;

use serde_json::{Value, json};

use crate::json::Json;

/// A call that the replay passes over, as its line holds it: nothing says which list
/// declared it, nor whether one still does.
#[derive(Clone, Debug, PartialEq)]
pub struct Passed {
    /// What its line's kind says after `outside`: its list and its method.
    name: Cow<'static, str>,
    args: Vec<Json>,
}

impl Passed {
    /// The call `name`, taking `args`, for this module's macro and
    /// [`OutsideCall`](super::OutsideCall); none if an argument cannot be written.
    pub(super) fn of<const N: usize>(name: &'static str, args: &[Value; N]) -> Option<Self> {
        let args = args.iter().map(Json::of).collect::<Result<_, _>>().ok()?;
        Some(Self {
            name: Cow::Borrowed(name),
            args,
        })
    }

    /// The call `name`, taking `args`, as a line held it.
    pub(super) const fn read(name: String, args: Vec<Json>) -> Self {
        Self {
            name: Cow::Owned(name),
            args,
        }
    }

    pub(super) fn name(&self) -> &str {
        &self.name
    }

    pub(super) fn args(&self) -> &[Json] {
        &self.args
    }
}

/// What a passed call takes or gives, which says what its line holds of it. A live
/// value, such as a child's process, says what tells it from another.
pub trait Told {
    /// What its line holds.
    fn told(&self) -> Value;
}

/// Declares the plain values, each written as it is.
macro_rules! plain {
    ($($plain:ty),+ $(,)?) => {$(
        impl Told for $plain {
            fn told(&self) -> Value {
                json!(self)
            }
        }
    )+};
}

plain! { (), bool, u32, u64, i32, String }

impl Told for io::Error {
    fn told(&self) -> Value {
        json!({ "text": self.to_string(), "code": self.raw_os_error() })
    }
}

impl<T: Told> Told for Option<T> {
    fn told(&self) -> Value {
        self.as_ref().map_or(Value::Null, Told::told)
    }
}

impl<T: Told, E: Told> Told for Result<T, E> {
    fn told(&self) -> Value {
        match self {
            Ok(at) => json!({ "Ok": at.told() }),
            Err(error) => json!({ "Err": error.told() }),
        }
    }
}

api! {
    /// A thread's place in COM, which it takes and leaves by itself.
    pub trait ApartmentApi, passed apartment {
        /// Joins the thread to a single-threaded apartment of its own.
        ///
        /// # Errors
        ///
        /// COM refuses, as on a thread in the other kind of apartment.
        fn join_sta() -> Result<(), io::Error>;
        /// Joins the thread to the process's multithreaded apartment.
        ///
        /// # Errors
        ///
        /// COM refuses, as on a thread in the other kind of apartment.
        fn join_mta() -> Result<(), io::Error>;
        /// Has the thread leave the apartment it joined last.
        fn leave() -> ();
    }
}

api! {
    /// UI Automation's client of a thread, which has joined an apartment.
    pub trait ClientApi, passed client, live {
        /// The client.
        Client,
    } {
        /// Makes the thread's client, once UI Automation is set up in the process.
        ///
        /// # Errors
        ///
        /// UI Automation cannot be set up, or its client not made.
        fn make() -> Result<Self::Client, io::Error>;
        /// Lets go of the client.
        fn end(client: Self::Client) -> ();
    }
}

api! {
    /// Verbatim's children: the readers and the synthesizers' hosts.
    pub trait ChildrenApi, passed children, live {
        /// What a reader is launched with, the pipes it inherits among it.
        ReaderLaunch,
        /// What a synthesizer's host is launched with.
        HostLaunch,
        /// A reader that runs.
        Reader,
        /// A synthesizer's host that runs.
        Host,
        /// The job that a child runs in.
        Job,
    } {
        /// Starts a reader's process in a job of its own.
        ///
        /// # Errors
        ///
        /// The job or the process that Windows would not make.
        fn launch_reader(launch: Self::ReaderLaunch) -> Result<Self::Reader, io::Error>;
        /// Starts a host's process in a job that ends it with Core.
        ///
        /// # Errors
        ///
        /// As [`ChildrenApi::launch_reader`].
        fn launch_host(launch: Self::HostLaunch) -> Result<Self::Host, io::Error>;
        /// Ends every process of a job with a code, without waiting for them to end.
        ///
        /// # Errors
        ///
        /// Windows' refusal.
        fn end(job: Self::Job, code: u32) -> Result<(), io::Error>;
    }
}

api! {
    /// The named pipe that Verbatim's clients open.
    pub trait ControlPipeApi, passed control_pipe, live {
        /// The pipe's first instance.
        Pipe,
    } {
        /// Makes the first instance of the pipe of a name, which another process may
        /// hold.
        ///
        /// # Errors
        ///
        /// The pipe is held, or could not be made.
        fn create(name: String) -> Result<Self::Pipe, io::Error>;
    }
}

api! {
    /// Windows' audio devices, and Verbatim's streams on them.
    pub trait DeviceApi, passed device, live {
        /// The output devices there are.
        Outputs,
        /// The device to open a stream on.
        Opening,
        /// What an open stream holds.
        Opened,
        /// An open stream.
        Stream,
        /// Why a device did not do as asked.
        Refused,
    } {
        /// Lists the output devices that can be played on now.
        ///
        /// # Errors
        ///
        /// Windows gives no list.
        fn list() -> Result<Self::Outputs, Self::Refused>;
        /// Opens a stream, stopped, and with it the white noise's where there is any.
        ///
        /// # Errors
        ///
        /// The device is not there, or refuses.
        fn open(output: Self::Opening) -> Result<Self::Opened, Self::Refused>;
        /// Starts a stopped stream.
        ///
        /// # Errors
        ///
        /// The device refuses.
        fn start(stream: Self::Stream) -> Result<(), Self::Refused>;
        /// Stops a stream and discards what it holds.
        fn stop(stream: Self::Stream) -> ();
        /// Starts the white noise's stream, or stops it and discards what it holds.
        ///
        /// # Errors
        ///
        /// The device refuses the start.
        fn noise(stream: Self::Stream, on: bool) -> Result<(), Self::Refused>;
    }
}

api! {
    /// The keyboard hook, by the thread that asks for it, since the hook's own writes
    /// no line.
    pub trait HookApi, passed hook, live {
        /// What the hook starts with.
        Start,
        /// The hook, installed.
        Hook,
        /// What its thread gives back.
        Records,
    } {
        /// Starts the hook's thread, and waits until it has installed the hook.
        ///
        /// # Errors
        ///
        /// The thread did not start, or Windows refused the hook.
        fn start(start: Self::Start) -> Result<Self::Hook, io::Error>;
        /// Has the hook's thread unhook, and waits until it has ended.
        ///
        /// # Errors
        ///
        /// The thread panicked.
        fn stop(hook: Self::Hook) -> Result<Self::Records, io::Error>;
    }
}

api! {
    /// Windows' multimedia scheduler.
    pub trait SchedulerApi, passed scheduler {
        /// Registers the calling thread, for its life, with the task of a name.
        ///
        /// # Errors
        ///
        /// The scheduler refuses, or does not run.
        fn join(task: String) -> Result<(), io::Error>;
    }
}

api! {
    /// A dump of a process: its snapshot, and what is written of it to the disk.
    pub trait DumpApi, passed dump, live {
        /// The process to snapshot.
        Process,
        /// A process's snapshot.
        Snapshot,
        /// The snapshot to free.
        Freed,
        /// What is written, and where.
        Content,
        /// The dumps folder, by the kind of dump it makes room for.
        Folder,
    } {
        /// Snapshots a process, whose memory is cloned as a process of its own.
        ///
        /// # Errors
        ///
        /// Windows' code.
        fn snapshot(process: Self::Process) -> Result<Self::Snapshot, u32>;
        /// Ends a snapshot's clone and frees the snapshot.
        ///
        /// # Errors
        ///
        /// Why the clone could not be ended.
        fn free(snapshot: Self::Freed) -> Result<(), String>;
        /// Writes a minidump, or the sections of a dump, whole or as a part that stays.
        ///
        /// # Errors
        ///
        /// What could not be written.
        fn write(content: Self::Content) -> Result<(), io::Error>;
        /// Makes the dumps folder where it is not there, and deletes from it what the
        /// next dump leaves no room for.
        ///
        /// # Errors
        ///
        /// The folder could not be made.
        fn prune(folder: Self::Folder) -> Result<(), io::Error>;
    }
}

api! {
    /// The settings' files, and the user's themes, as they are written.
    pub trait SettingsApi, passed settings, live {
        /// A file or a folder, by its path.
        Place,
        /// A file being written.
        File,
        /// What is written to a file.
        Contents,
        /// The file to flush.
        Flushed,
    } {
        /// Makes a file, empty, in place of any there.
        ///
        /// # Errors
        ///
        /// The disk's.
        fn create(path: Self::Place) -> Result<Self::File, io::Error>;
        /// Writes to a file.
        ///
        /// # Errors
        ///
        /// The disk's.
        fn write(contents: Self::Contents) -> Result<(), io::Error>;
        /// Has the disk hold what was written to a file.
        ///
        /// # Errors
        ///
        /// The disk's.
        fn flush(file: Self::Flushed) -> Result<(), io::Error>;
        /// Renames a file, in place of any that has its new name.
        ///
        /// # Errors
        ///
        /// The disk's.
        fn rename(from: Self::Place, to: Self::Place) -> Result<(), io::Error>;
        /// Makes a folder and those it is in, and nothing where there is one.
        ///
        /// # Errors
        ///
        /// The disk's.
        fn make_folder(path: Self::Place) -> Result<(), io::Error>;
    }
}
