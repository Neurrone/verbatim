//! What Core's shell starts with, and why a start fails.

use verbatim_core_live::guardian::GuardianLink;
use verbatim_core_shell_logic::start::Reducing;
use verbatim_gui::MenuHandle;
use verbatim_recording::recorder::{Carrier, Recorder, Stamped, carrier};
use verbatim_settings::Begins;
use verbatim_speech::Renderer;
use verbatim_speech_shell::SpeechStart;

use crate::harness::{Fault, Keyboard, ReadyEvent};
use crate::keys::KeysStart;
use crate::launch::Launcher;
use crate::saver::Saver;
use crate::windows::IgnoredProcesses;

/// Everything Core's run takes at its start, by value: what its shell starts
/// from, and what [`run_core`](super::run_core) gives its reducer, its devices
/// and its guardian.
#[derive(Debug)]
pub struct RunStart {
    /// What the shell starts from.
    pub shell: ShellStart,
    /// What the reducer starts from, stamped by its `send` line, which the
    /// thread that builds this writes by `before`.
    pub reducing: Stamped<Reducing>,
    /// What Core begins with of the settings file, whose values are the base of its
    /// own.
    pub begins: Begins,
    /// The keyboard hook's settings.
    pub keys: KeysStart,
    /// Speech's settings.
    pub speech: SpeechStart,
    /// The handle on the GUI, which the main thread runs.
    pub menu: MenuHandle,
    /// Core's side of its guardian's link.
    pub link: GuardianLink,
    /// What Core hands on by until its first turn, over the process's
    /// recorder, as `verbatim_core_live::start::start` handed it.
    pub before: Carrier<carrier::Start>,
}

/// What Core's shell starts from ([`CoreShell::start`](super::CoreShell::start)),
/// each named where it is made, but for the guardian's watch, which Core's thread
/// makes of its link, and Windows and the devices, whose types a test chooses.
#[derive(Debug)]
pub struct ShellStart {
    /// What each launch is given.
    pub launcher: Launcher,
    /// What reads the built-in modules again.
    pub loader: crate::loader::Loader,
    /// The processes Verbatim ignores, held open.
    pub ignored: IgnoredProcesses,
    /// What Core's words and sounds are rendered with.
    pub renderer: Renderer,
    /// The name of the control pipe Core serves.
    pub pipe: String,
    /// The event set at readiness.
    pub ready: ReadyEvent,
    /// Whether the keyboard hook is installed, which the control plane is told.
    pub keyboard: Keyboard,
    /// A test's start fault (`harness::Fault`).
    pub fault: Fault,
    /// Where its dumps go, and whether it records.
    pub dumps: super::Dumps,
    /// The settings file's one writer.
    pub saver: Saver,
    /// The process's recorder.
    pub recorder: &'static Recorder,
}

#[cfg(test)]
impl ShellStart {
    /// A shell's that runs alone, on a pipe of the test's own: its launcher's
    /// readers and its modules are in no folder of theirs, it ignores no process, sets no event,
    /// has no hook, fault, dumps or recording, and its settings file is in
    /// memory. A test sets the fields it is about.
    pub(crate) fn of_test() -> Self {
        Self {
            launcher: super::tests::launcher(&std::env::temp_dir()),
            loader: crate::loader::Loader::new("no such folder".into()),
            ignored: IgnoredProcesses::none(),
            renderer: Renderer::builtin(),
            pipe: test_pipe(),
            ready: ReadyEvent::Unnamed,
            keyboard: Keyboard::Unhooked,
            fault: Fault::None,
            dumps: super::Dumps::untraced(),
            saver: crate::saver::tests::in_memory(),
            recorder: verbatim_recording::recorder::unrecorded(),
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
