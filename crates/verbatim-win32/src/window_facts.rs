//! The reads of Windows' own state that decide which process serves a
//! window, every one a call to Windows and none into an application. The
//! rule is pure over [`WindowReads`], so every case is a test here;
//! [`SystemReads`] makes the reads.

use verbatim_model::{Pid, ThreadId};

use crate::window::window_class_name;

/// The class of a console window, which its console host serves on its
/// client's behalf.
pub(crate) const CONSOLE_WINDOW_CLASS: &str = "ConsoleWindowClass";

/// The reads of Windows' own state the window facts are gathered with,
/// every one a call to Windows and none into an application.
pub trait WindowReads {
    /// The window's class name, empty for no window.
    fn class(&self, window: isize) -> String;
    /// The thread and process that own the window by
    /// `GetWindowThreadProcessId`, `None` for no window: the process only
    /// [`Owner::serving`] reads.
    fn owner(&self, window: isize) -> Option<Owner>;
    /// The console host of the console client `client`, the process that
    /// serves its console window, `None` when it cannot be read, as for a
    /// client that runs as another user.
    fn console_host(&self, client: Pid) -> Option<Pid>;
}

/// A window's owner by `GetWindowThreadProcessId`: its thread, and its
/// process, which for a console window is the console's client and not the
/// process that serves the window, so it is read only by the rule of the
/// process that serves a window ([`Owner::serving`]), and nothing outside
/// this crate can take it for that process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Owner {
    thread: ThreadId,
    process: Pid,
}

impl Owner {
    /// The owner by thread `thread` and process `process`, as
    /// `GetWindowThreadProcessId` answers them.
    #[must_use]
    pub const fn new(thread: ThreadId, process: Pid) -> Self {
        Self { thread, process }
    }

    /// The thread that owns the window.
    #[must_use]
    pub const fn thread(self) -> ThreadId {
        self.thread
    }

    /// The process that serves the UI Automation of a window of class
    /// `class` this owns: the owner, except a console window, whose owner
    /// is its client and whose provider its console host, read from the
    /// client through `reads`. A console window whose host cannot be read is
    /// [`Serving::UnreadConsole`], never the client, which would then
    /// connect into the console host. It serves the tools; the readers have
    /// their own rule ([`crate::provider`]).
    #[must_use]
    pub fn serving(self, class: &str, reads: &impl WindowReads) -> Serving {
        if class != CONSOLE_WINDOW_CLASS {
            return Serving::Process(self.process);
        }
        reads
            .console_host(self.process)
            .map_or(Serving::UnreadConsole, Serving::Process)
    }

    /// The process that owns the window, for this crate's questions that
    /// are not which process serves it.
    pub(crate) const fn process(self) -> Pid {
        self.process
    }
}

/// The process serving a window, as far as it can be read. It cannot be
/// compared: [`ServingProcess::same_process`](verbatim_model::window::ServingProcess::same_process)
/// is the rule.
#[derive(Clone, Copy, Debug)]
pub enum Serving {
    /// The process that serves the window's UIA.
    Process(Pid),
    /// A console window whose console host cannot be read from its client.
    UnreadConsole,
    /// No window: Windows names no thread for the handle, so it has gone.
    NoWindow,
}

impl Serving {
    /// The process serving the window when it was read: `None` for a
    /// console window whose host could not be read and for no window.
    #[must_use]
    pub const fn process(self) -> Option<Pid> {
        match self {
            Self::Process(pid) => Some(pid),
            Self::UnreadConsole | Self::NoWindow => None,
        }
    }
}

/// Windows' own state, read with calls to Windows only.
pub struct SystemReads;

impl WindowReads for SystemReads {
    fn class(&self, window: isize) -> String {
        window_class_name(window)
    }

    fn owner(&self, window: isize) -> Option<Owner> {
        crate::window::window_owner(window)
    }

    fn console_host(&self, client: Pid) -> Option<Pid> {
        crate::provider::console_host_of(client)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    /// A made-up desktop: each window's class.
    #[derive(Default)]
    struct Desk {
        windows: BTreeMap<isize, &'static str>,
        /// Whether a console's host cannot be read from its client, as
        /// for a client that runs as another user.
        hosts_unread: bool,
    }

    /// The owner of every window of a [`Desk`].
    const fn owner() -> Owner {
        Owner::new(
            match ThreadId::new(100) {
                Some(thread) => thread,
                None => panic!("a thread"),
            },
            Pid::of::<200>(),
        )
    }

    impl WindowReads for Desk {
        fn class(&self, window: isize) -> String {
            self.windows
                .get(&window)
                .map_or_else(String::new, |class| (*class).to_owned())
        }
        fn owner(&self, window: isize) -> Option<Owner> {
            self.windows.contains_key(&window).then(owner)
        }
        fn console_host(&self, client: Pid) -> Option<Pid> {
            assert_eq!(
                client,
                Pid::of::<200>(),
                "a console's host is read from its client"
            );
            (!self.hosts_unread).then_some(Pid::of::<300>())
        }
    }

    /// A console window is served by its console host, read from its client,
    /// and any other window by its owner; a console window whose host cannot
    /// be read is served by no process, as is no window.
    #[test]
    fn a_console_window_whose_host_cannot_be_read_has_no_provider_process() {
        let mut desk = Desk::default();
        desk.windows.insert(9, CONSOLE_WINDOW_CLASS);
        desk.windows.insert(1, "Notepad");
        assert!(
            matches!(crate::provider::serving(&desk, 9), Serving::Process(pid) if pid == Pid::of::<300>())
        );
        assert!(
            matches!(crate::provider::serving(&desk, 1), Serving::Process(pid) if pid == Pid::of::<200>())
        );
        assert!(matches!(
            crate::provider::serving(&desk, 4),
            Serving::NoWindow
        ));
        desk.hosts_unread = true;
        assert!(matches!(
            crate::provider::serving(&desk, 9),
            Serving::UnreadConsole
        ));
        assert!(matches!(
            owner().serving(CONSOLE_WINDOW_CLASS, &desk),
            Serving::UnreadConsole
        ));
        assert!(
            matches!(crate::provider::serving(&desk, 1), Serving::Process(pid) if pid == Pid::of::<200>())
        );
    }
}
