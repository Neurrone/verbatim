//! What Core's shell starts with, and why a start fails.

use verbatim_config::Settings;
use verbatim_core_rewrite::Integrity;
use verbatim_core_shell_logic::start::Reducing;
use verbatim_gui::MenuHandle;
use verbatim_live::core_shell::door::guardian::GuardianLink;
use verbatim_model::Message;
use verbatim_protocol::peer::ProcessRun;
use verbatim_recording::recorder::{Carrier, Hands as _, Recorder, Stamped, carrier};
use verbatim_speech::Renderer;

use crate::harness::{Fault, Keyboard, ReadyEvent};
use crate::keys::KeysStart;
use crate::launch::Launcher;
use crate::saver::Saver;
use crate::speech::SpeechStart;
use crate::windows::IgnoredProcesses;

/// Everything Core's run takes at its start, by value.
#[derive(Debug)]
pub struct Start {
    /// What the reducer starts from, stamped by its `send` line.
    pub(super) reducing: Stamped<Reducing>,
    /// The settings file's values, the base of Core's.
    pub(super) settings: Settings,
    pub(super) saver: Saver,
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
    /// What Core's words are rendered with.
    pub(super) renderer: Renderer,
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
    /// What Core hands on by until its first turn, over the process's
    /// recorder, as `verbatim_live::Live::start` handed it.
    pub(super) before: Carrier<carrier::Start>,
    /// The process's recorder.
    pub(super) recorder: &'static Recorder,
    /// Where its dumps go.
    pub(super) dumps: super::Dumps,
}

impl Start {
    /// What Core's run takes: the settings file's values and its saver, what each launch is
    /// given, the processes Verbatim ignores, Core's own process and its
    /// integrity level, what it says of its recording at its start, what the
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
        (settings, saver): (Settings, Saver),
        launcher: Launcher,
        ignored: IgnoredProcesses,
        ((own, own_integrity, windows), announcement): (
            (ProcessRun, Integrity, Option<u32>),
            Option<Message>,
        ),
        ((keys, keyboard), (speech, renderer), ready, menu): (
            (KeysStart, Keyboard),
            (SpeechStart, Renderer),
            ReadyEvent,
            MenuHandle,
        ),
        (link, pipe, fault, dumps): (GuardianLink, String, Fault, super::Dumps),
    ) -> Self {
        let before = Carrier::of(recorder);
        let reducing = before.send(Reducing {
            own,
            own_integrity,
            windows,
            announcement,
            recording: dumps.recording.folder().cloned(),
        });
        Self {
            reducing,
            settings,
            saver,
            launcher,
            ignored,
            keys,
            keyboard,
            speech,
            renderer,
            ready,
            menu,
            link,
            pipe,
            fault,
            before,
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
