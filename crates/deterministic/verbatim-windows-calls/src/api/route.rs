//! The routes a hand-off between threads travels
//! (`books/dev/src/explanation/design/replay.md`, "Hand-offs"): every item
//! handed on in a `send` line, stamped by the hook or read from a pipe is a
//! [`HandOff`], which names its route, so a type with none is not handed on.

use serde::{Deserialize, Serialize};

/// The way one hand-off travels, from its sender's thread to its receiver's.
/// A hand-off between threads of one process writes it on its `send` line,
/// which the replay holds its own hand-off's against.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Route {
    /// Core's start values, handed on by the thread that starts Core.
    CoreStart,
    /// A message of Core's to a reader, on its pipe.
    CoreToReader,
    /// A reader's message to Core, on its pipe.
    ReaderToCore,
    /// What the keyboard hook posts Core, which writes no line.
    HookToCore,
    /// What any other thread posts Core's inbox from outside a turn: a
    /// launch's answer, an exit, a control request, a pipe's end, a defect.
    CoreInbox,
    /// What a turn of Core's posts to Core's own inbox, by what its recorded calls
    /// answered: that a program to watch was gone.
    CoreToItself,
    /// Speech's word to Core of its progress, and Core's shell's own in its
    /// place where speech's port refused what Core asked.
    SpeechToCore,
    /// A launch Core asks its launcher for, which no line takes: its answer is
    /// an item of Core's inbox.
    CoreToLauncher,
    /// The read of the built-in modules a reload has Core's loader make, which no
    /// line takes: what was read is an item of Core's inbox.
    CoreToLoader,
    /// Held work, which another program can hold, that Core has a thread of its own do,
    /// which no line takes: its answer is an item of Core's inbox.
    CoreToHeldWork,
    /// Core's close of a child's pipe, or its end of the child's process, which
    /// no line takes: the child's exit is an item of Core's inbox.
    CoreEndsChild,
    /// How many keys the keyboard hook answered with no record of their own, which no
    /// line takes: it is there for whoever reads the recording.
    KeysUnrecorded,
    /// That Windows would not end a child of Core's, which no line takes and Core
    /// decides nothing by: it is there for whoever reads the recording.
    ChildNotEnded,
    /// The view or the table of keys Core gives the keyboard hook, or its stop,
    /// which no line takes: the hook reads the newest of each at each key, and
    /// the key's line holds the view.
    CoreToHook,
    /// A program whose exit Core has watched for, or watches for no more, which no
    /// line takes: the exit is an item of Core's inbox.
    CoreWatches,
    /// What Core tells the GUI's thread, which no line takes: what the user then does in
    /// the GUI's windows is an item of Core's inbox.
    CoreToGui,
    /// The settings file Core has its saver write, which no line takes.
    CoreToSaver,
    /// What Core has the audio thread do, which no line takes: the answer to a device
    /// it chooses is an item of Core's inbox.
    CoreToAudio,
    /// What a file act of the settings' saver came to, which no line takes and
    /// Core decides nothing by: it is there for whoever reads the recording.
    SaverDid,
    /// Core's word to its guardian that it is quitting, which no line takes. It
    /// is given after Core's last turn, which no replay steps, so its line is for
    /// debugging: without it, a Verbatim that starts again after Exit cannot be
    /// explained.
    CoreToGuardian,
    /// What Core's turns give speech.
    ToSpeech,
    /// What anything else gives speech: the keyboard hook, whose posts write
    /// no line, a host's launch and exit, what the audio thread did, that Core
    /// quits, and what speech's own thread reads of a host's pipe.
    SpeechInbox,
    /// What speech writes to a synthesizer's host, or that it reads on, which
    /// no line takes: what the host answers is an item of speech's inbox.
    SpeechToHost,
    /// What speech gives the audio thread, which no line takes: what became of
    /// it is an item of speech's inbox.
    SpeechToAudio,
    /// What speech asks of Core's shell, which no line takes: a host's process
    /// started or ended, and an end that Core's exit waits for.
    SpeechToShell,
    /// An event Core reports, with the sound played for it, which no line takes.
    CoreSound,
    /// A reader's root's message to its worker of this number.
    RootToWorker(u64),
    /// A reader's root's abandonment of a worker to the call it is in, which no line
    /// takes: the worker learns of it at its next call, which is refused.
    WorkerAbandoned,
    /// A worker's item for its root.
    WorkerToRoot,
    /// A worker's word that Windows refused its start, which only a live thread
    /// learns: its first and last, before any turn.
    UnstartedWorker,
    /// A reader's root's request of its registration thread.
    RootToRegistration,
    /// The registration thread's answer to its root.
    RegistrationToRoot,
    /// The refusals the listener's root sends its hook thread, for its events to be
    /// judged by.
    RootToHooks,
    /// What a callback heard, for its reader's root, or the hook thread's word that it
    /// judges by the refusals it was sent.
    CallbackToRoot,
    /// What a reader's root posts itself as its copying begins in mid-run, which
    /// only a live one does.
    ReaderRecording,
}

impl Route {
    /// Whether an item on it is posted from outside its thread's turns, by
    /// something only the live run meets: Windows, another thread or the log's
    /// callback. The replay makes none of these, whichever thread
    /// posts one, and takes each from its line; nor what Core tells its guardian
    /// once its turns are over. Any other is a turn's or a
    /// callback's own, which the replay makes and holds against its line.
    #[must_use]
    pub const fn outside(self) -> bool {
        match self {
            Self::CoreStart
            | Self::HookToCore
            | Self::CoreInbox
            | Self::SpeechInbox
            | Self::UnstartedWorker
            | Self::SaverDid
            | Self::ChildNotEnded
            | Self::KeysUnrecorded
            | Self::ReaderRecording
            | Self::CoreToGuardian => true,
            Self::CoreToItself
            | Self::SpeechToCore
            | Self::CoreToReader
            | Self::ReaderToCore
            | Self::CoreToLauncher
            | Self::CoreToLoader
            | Self::CoreToHeldWork
            | Self::CoreEndsChild
            | Self::CoreToHook
            | Self::CoreWatches
            | Self::CoreToGui
            | Self::CoreToSaver
            | Self::CoreToAudio
            | Self::ToSpeech
            | Self::SpeechToHost
            | Self::SpeechToAudio
            | Self::SpeechToShell
            | Self::CoreSound
            | Self::RootToWorker(_)
            | Self::WorkerAbandoned
            | Self::WorkerToRoot
            | Self::RootToRegistration
            | Self::RegistrationToRoot
            | Self::RootToHooks
            | Self::CallbackToRoot => false,
        }
    }
}

/// An item handed between threads, which names the route it travels: a
/// type carried by one channel names that channel's route, and one that
/// travels several matches its variants exhaustively, as a reader's item
/// does, which comes from a worker, the registration thread or a callback.
pub trait HandOff: Serialize {
    /// The route it travels.
    fn route(&self) -> Route;
}

impl<T: HandOff> HandOff for &T {
    fn route(&self) -> Route {
        (**self).route()
    }
}
