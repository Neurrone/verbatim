//! A launch by a test: each part of [`launch`] it does not name is left out.

use std::ops::Deref;
use std::path::Path;
use std::sync::{PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use super::launching::launch;

/// Held for reading by every test that launches a child, and for writing by
/// the test that ends every launched child, so that it ends no other test's,
/// and by the test that spawns through the standard library, whose child
/// would inherit another test's inheritable handle.
static LAUNCHING: RwLock<()> = RwLock::new(());

/// Held by a test while a child it launched may run. A thread takes it once:
/// taken again, it waits for good where a test asked meanwhile for the lock
/// alone. A test's later launches are by [`TestLaunch::start_holding`].
pub(crate) type Launching = RwLockReadGuard<'static, ()>;

/// Holds [`LAUNCHING`] with the other tests that launch.
pub(crate) fn launching() -> Launching {
    LAUNCHING.read().unwrap_or_else(PoisonError::into_inner)
}

/// Holds [`LAUNCHING`] alone.
pub(crate) fn launching_alone() -> RwLockWriteGuard<'static, ()> {
    LAUNCHING.write().unwrap_or_else(PoisonError::into_inner)
}

/// What a test launches.
#[must_use]
pub(crate) struct TestLaunch {
    command: String,
    arguments: Vec<String>,
    folder: Option<String>,
    variables: Vec<(String, String)>,
    capture: Option<String>,
    stdin_piped: bool,
}

impl TestLaunch {
    /// `command`, with `arguments`.
    pub(crate) fn of(command: &str, arguments: &[&str]) -> Self {
        Self {
            command: command.to_owned(),
            arguments: arguments.iter().map(|&argument| argument.into()).collect(),
            folder: None,
            variables: Vec::new(),
            capture: None,
            stdin_piped: false,
        }
    }

    /// A child that runs until it is ended: PowerShell waiting for an event
    /// that never comes.
    pub(crate) fn long_running() -> Self {
        Self::of("powershell", &["-NoProfile", "-Command", "Wait-Event"])
    }

    /// Started in `folder`.
    pub(crate) fn in_folder(mut self, folder: &Path) -> Self {
        self.folder = Some(folder.to_str().expect("a UTF-8 path").to_owned());
        self
    }

    /// Given each of `variables` too, by name and value.
    pub(crate) fn variables(
        mut self,
        variables: impl IntoIterator<Item = (String, String)>,
    ) -> Self {
        self.variables.extend(variables);
        self
    }

    /// Its output and errors written to the file `path`.
    pub(crate) fn captured_to(mut self, path: &Path) -> Self {
        self.capture = Some(path.to_str().expect("a UTF-8 path").to_owned());
        self
    }

    /// Its standard input a pipe the agent holds.
    pub(crate) fn stdin_piped(mut self) -> Self {
        self.stdin_piped = true;
        self
    }

    /// Launches it; returns its pid, and what the test holds until it is done
    /// with the child.
    pub(crate) fn start(self) -> (u32, Launching) {
        let launching = launching();
        (self.launched(), launching)
    }

    /// Launches it in a test that holds [`LAUNCHING`] already, `held`; returns
    /// its pid.
    pub(crate) fn start_holding(self, _held: &impl Deref<Target = ()>) -> u32 {
        self.launched()
    }

    fn launched(self) -> u32 {
        launch(
            &self.command,
            &self.arguments,
            self.folder.as_deref(),
            &self.variables,
            self.capture.as_deref(),
            None,
            (false, false, self.stdin_piped),
        )
        .unwrap_or_else(|error| panic!("{} is not launched: {error}", self.command))
        .0
    }
}
