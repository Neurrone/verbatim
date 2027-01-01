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
use std::path::PathBuf;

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
    /// The call `name`, taking `args`, for `api!`; none if an argument cannot be written.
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

impl Told for PathBuf {
    fn told(&self) -> Value {
        json!(self.to_string_lossy())
    }
}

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
        /// What is let go of.
        Closing,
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
        /// Closes a stream or the white noise's, or has Windows tell no more of its
        /// devices.
        ///
        /// # Errors
        ///
        /// Windows refuses.
        fn close(closing: Self::Closing) -> Result<(), Self::Refused>;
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

api! {
    /// Verbatim's own windows, which the user and other programs' hooks act in, by the
    /// thread that runs them, and what taking the foreground for them asks of Windows.
    ///
    /// A call lasts until its window or its menu closes where it runs a loop of its own,
    /// and holds the calls made meanwhile.
    pub trait GuiApi, passed gui, live {
        /// What the event loop starts with.
        Shell,
        /// A window of Verbatim's, or none.
        Window,
        /// Where the menu pops.
        PopAt,
        /// What an event's handler does that may move the focus.
        FocusMove,
        /// The settings dialog's content.
        PagesDialog,
        /// Select Synthesizer's content.
        SelectDialog,
        /// A message box's content.
        FailureBox,
        /// The state of the shell and the session.
        ShellState,
    } {
        /// Starts wxWidgets, with the hidden frame, the tray icon and the menu, and runs its
        /// event loop until that ends: its exit code, or -1 where it could not start.
        fn run_event_loop(shell: Self::Shell) -> i32;
        /// The hidden frame's window.
        fn frame_handle() -> Self::Window;
        /// Shows and raises the hidden frame.
        fn show_frame() -> ();
        /// Hides the hidden frame.
        fn hide_frame() -> ();
        /// Pops Verbatim's menu and runs its loop until it closes: whether it was shown.
        fn pop_menu(at: Self::PopAt) -> bool;
        /// Builds and shows the settings dialog.
        fn open_pages_dialog(dialog: Self::PagesDialog) -> ();
        /// Builds and shows Select Synthesizer.
        fn open_select_dialog(dialog: Self::SelectDialog) -> ();
        /// Has the open dialogs show what their state says.
        fn refresh_dialog() -> ();
        /// Makes the controls of the synthesizer's own settings anew.
        fn rebuild_own_controls() -> ();
        /// Focuses the settings dialog's categories.
        fn focus_categories() -> ();
        /// Does what an event's handler asks that may move the focus: another category
        /// shown, or a control that has the focus disabled.
        fn move_focus(act: Self::FocusMove) -> ();
        /// Closes the settings dialog.
        fn close_settings() -> ();
        /// Closes Select Synthesizer.
        fn close_select() -> ();
        /// Shows a message box and runs its loop until it is closed.
        fn show_failure(failure: Self::FailureBox) -> ();
        /// Asks a question and runs its loop until it is answered: whether with Yes.
        fn ask_question(title: String, text: String) -> bool;
        /// The front dialog's window.
        fn front_dialog_handle() -> Self::Window;
        /// Raises the front dialog above other windows.
        fn raise_front_dialog() -> ();
        /// Gives the front dialog the keyboard focus.
        fn focus_front_dialog() -> ();
        /// Raises every message box up: the newest's window.
        fn raise_message_boxes() -> Self::Window;
        /// Destroys the tray icon, the dialogs and the frame, and ends the event loop.
        fn shut_down() -> ();
        /// Brings a window to the foreground, shown first where asked: whether it came.
        fn raise(window: Self::Window, show: bool) -> bool;
        /// Whether the foreground window is there and visible.
        fn foreground_visible() -> bool;
        /// Whether the foreground window is another program's, or none.
        fn foreground_is_another_process() -> bool;
        /// Gives a text field its accessible description.
        fn describe_field(window: Self::Window, text: String) -> ();
        /// Takes a text field's accessible description away.
        fn clear_field_description(window: Self::Window) -> ();
        /// Reads the state of the shell and the session as the tray icon is refused.
        fn tray_refused() -> Self::ShellState;
    }
}

api! {
    /// Windows' screen reader flag, which other programs read.
    pub trait ReaderFlagApi, passed reader_flag {
        /// Sets or clears the flag, saves it in the user's profile and tells every
        /// window.
        ///
        /// # Errors
        ///
        /// Windows' refusal.
        fn set(on: bool) -> Result<(), io::Error>;
    }
}

api! {
    /// What the guardian does with processes: a Core's generation, the recording
    /// process and a launch that asks for something.
    pub trait GenerationApi, passed generation, live {
        /// What a process is launched with, and the generation it is of, if any.
        Launch,
        /// A process launched.
        Launched,
        /// A generation's job.
        Job,
        /// The processes in a job.
        Listed,
        /// What a process is opened for.
        Access,
        /// A process opened.
        Opened,
        /// A process held.
        Process,
        /// Whether a process is in a job.
        InJob,
        /// Whether a process has exited, and with what code.
        Exit,
        /// A process or a generation to end.
        Ended,
    } {
        /// Starts a process, in its generation's job or in none of its own.
        ///
        /// # Errors
        ///
        /// Windows would not make it.
        fn launch(launch: Self::Launch) -> Result<Self::Launched, io::Error>;
        /// Lists the processes in a generation's job.
        fn processes(job: Self::Job) -> Self::Listed;
        /// Opens a process by its id.
        ///
        /// # Errors
        ///
        /// It is gone, or refuses.
        fn open(pid: u32, access: Self::Access) -> Result<Self::Opened, io::Error>;
        /// Whether a generation's job holds a process.
        fn holds(job: Self::Job, process: Self::Process) -> Self::InJob;
        /// Whether a debugger is attached to a process.
        ///
        /// # Errors
        ///
        /// Windows could not say.
        fn debugged(process: Self::Process) -> Result<bool, io::Error>;
        /// When a process was created, in Windows' count of 100 nanoseconds.
        ///
        /// # Errors
        ///
        /// Windows could not say.
        fn created(process: Self::Process) -> Result<u64, io::Error>;
        /// The full path of a process's executable.
        ///
        /// # Errors
        ///
        /// Windows could not say.
        fn image(process: Self::Process) -> Result<String, io::Error>;
        /// Whether a process has exited, and with what code.
        fn exit(process: Self::Process) -> Self::Exit;
        /// Ends a process, or every one of a generation, with a code, without waiting
        /// for it to end.
        ///
        /// # Errors
        ///
        /// Windows' refusal.
        fn end(ended: Self::Ended, code: u32) -> Result<(), io::Error>;
    }
}

api! {
    /// The guardian's end of the instance pipe, which a launch connects to.
    pub trait InstancePipeApi, passed instance_pipe {
        /// The process id of the launch that is connected.
        ///
        /// # Errors
        ///
        /// Windows could not say.
        fn client_pid() -> Result<u32, io::Error>;
    }
}

api! {
    /// A recording's folder, as the guardian makes it and reads what others left there.
    pub trait RecordingFolderApi, passed recording_folder, live {
        /// Why a folder cannot take a recording.
        Refused,
        /// The log a stop is looked for of.
        Log,
        /// The account that the recording process left.
        Account,
    } {
        /// Whether a recording can be made in a folder: one that is empty, or is missing
        /// from a folder that is there. It makes nothing.
        ///
        /// # Errors
        ///
        /// The folder holds something, has no parent, or cannot be read.
        fn check(folder: PathBuf) -> Result<(), Self::Refused>;
        /// Makes a recording's folder, found empty or missing, and in it the logs' folder
        /// new.
        ///
        /// # Errors
        ///
        /// The disk's.
        fn make(folder: PathBuf) -> Result<(), io::Error>;
        /// Whether a log's stop is in the logs' folder.
        ///
        /// # Errors
        ///
        /// The disk's.
        fn stop_saved(logs: PathBuf, log: Self::Log) -> Result<bool, io::Error>;
        /// Reads the account that the recording process left.
        ///
        /// # Errors
        ///
        /// The disk's, or it is no account.
        fn account(folder: PathBuf) -> Result<Self::Account, io::Error>;
    }
}
