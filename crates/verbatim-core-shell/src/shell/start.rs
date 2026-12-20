//! What Core's shell starts with, and why a start fails.

use verbatim_core_rewrite::Integrity;
use verbatim_gui::MenuHandle;
use verbatim_live::core_shell::door::guardian::GuardianLink;
use verbatim_model::ReaderSettings;
use verbatim_protocol::peer::ProcessRun;
use verbatim_recording::recorder::{Recorder, Stamped};

use crate::harness::{Fault, Keyboard, ReadyEvent};
use crate::keys::KeysStart;
use crate::launch::Launcher;
use crate::speech::SpeechStart;
use crate::windows::IgnoredProcesses;

/// What Core's reducer starts from: the `[reader]` settings, Core's own
/// process and integrity level, and the recording's announcement. It is a hand-off like any
/// other, written in a `send` line by the thread that builds Core's start
/// and named by Core's thread's `take` before the reducer's first step.
#[derive(Debug, serde::Serialize)]
pub struct Reducing {
    /// The `[reader]` settings.
    pub(super) settings: ReaderSettings,
    /// Core's own process, whose outpost the reducer opens.
    pub(super) own: ProcessRun,
    /// Core's own integrity level, read once at its start, against which
    /// the hook's view holds keys.
    pub(super) own_integrity: Integrity,
    /// The words the recording's level is announced with, owed to the
    /// first focus, or none when the generation records nothing.
    pub(super) announcement: Option<verbatim_model::Message>,
}

impl Reducing {
    /// What the reducer starts from, `settings`, `own` with its integrity
    /// level and `announcement`, given to Core's thread through a `send`
    /// line.
    #[must_use]
    pub fn send(
        recorder: &Recorder,
        settings: ReaderSettings,
        (own, own_integrity): (ProcessRun, Integrity),
        announcement: Option<verbatim_model::Message>,
    ) -> Stamped<Self> {
        recorder.send(Self {
            settings,
            own,
            own_integrity,
            announcement,
        })
    }
}

/// Everything Core's run takes at its start, by value.
#[derive(Debug)]
pub struct Start {
    /// What the reducer starts from, stamped by its `send` line.
    pub(super) reducing: Stamped<Reducing>,
    /// What each launch is given.
    pub(super) launcher: Launcher,
    /// The processes Verbatim ignores, held open.
    pub(super) ignored: IgnoredProcesses,
    /// The keyboard hook's settings.
    pub(super) keys: KeysStart,
    /// Whether the keyboard hook is installed.
    pub(super) keyboard: Keyboard,
    /// Speech's settings.
    pub(super) speech: SpeechStart,
    /// The event set at readiness.
    pub(super) ready: ReadyEvent,
    /// The handle on the GUI, which the main thread runs.
    pub(super) menu: MenuHandle,
    /// Core's side of its guardian's link.
    pub(super) link: GuardianLink,
    /// The control pipe Core serves.
    pub(super) pipe: String,
    /// A test's start fault (`harness::Fault`).
    pub(super) fault: Fault,
    /// The process's recorder, as `verbatim_live::Live::start` handed it.
    pub(super) recorder: &'static Recorder,
    /// Where its dumps go.
    pub(super) dumps: super::Dumps,
}

impl Start {
    /// What Core's run takes: the `[reader]` settings, what each launch is
    /// given, the processes Verbatim ignores, Core's own process and its
    /// integrity level, what the
    /// keyboard hook starts with and whether it is installed, what speech
    /// starts with, the event set at readiness, the
    /// handle on the GUI, Core's side of its guardian's link, the control
    /// pipe it serves, a test's fault, where its dumps go and the
    /// process's recorder. The
    /// reducer's part is written in a `send` line here, on the thread that
    /// builds it.
    #[must_use]
    pub fn new(
        recorder: &'static Recorder,
        settings: ReaderSettings,
        launcher: Launcher,
        ignored: IgnoredProcesses,
        own: (ProcessRun, Integrity),
        ((keys, keyboard), speech, ready, menu): (
            (KeysStart, Keyboard),
            SpeechStart,
            ReadyEvent,
            MenuHandle,
        ),
        (link, pipe, fault, dumps): (GuardianLink, String, Fault, super::Dumps),
    ) -> Self {
        let reducing = Reducing::send(recorder, settings, own, launcher.announcement());
        Self {
            reducing,
            launcher,
            ignored,
            keys,
            keyboard,
            speech,
            ready,
            menu,
            link,
            pipe,
            fault,
            recorder,
            dumps,
        }
    }
}

/// Why Core's shell could not start.
#[derive(Debug)]
pub enum Unstarted {
    /// The control pipe is held by another process, or could not be made.
    ControlPipe(std::io::Error),
    /// A port, a thread or a device could not start.
    Other(std::io::Error),
}

impl From<std::io::Error> for Unstarted {
    fn from(error: std::io::Error) -> Self {
        Self::Other(error)
    }
}

impl std::fmt::Display for Unstarted {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ControlPipe(error) => write!(formatter, "the control pipe: {error}"),
            Self::Other(error) => error.fmt(formatter),
        }
    }
}

/// A control pipe's name for a shell started in a test: this process's,
/// and the test's, by the id of the thread the test harness runs it on.
#[cfg(test)]
pub(crate) fn test_pipe() -> String {
    format!(
        r"\\.\pipe\verbatim-core-shell-test-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    )
}
