//! The reads of Windows' own state that decide which process serves a
//! window, every one a call to Windows and none into an application. The
//! rule is pure over [`WindowReads`], so every case is a test here;
//! [`SystemReads`] makes the reads.

use verbatim_model::window::{Same, ServingProcess};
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
    /// The process `thread` belongs to (`GetProcessIdOfThread`), `None`
    /// when the thread cannot be opened.
    fn process_of_thread(&self, thread: ThreadId) -> Option<Pid>;
}

/// A window's owner by `GetWindowThreadProcessId`: its thread, and its
/// process, which for a console window is the console's client and not the
/// process that serves the window, so it is read only by the one rule of
/// the process that serves a window ([`Owner::serving`]), and
/// nothing outside this crate can take it for that process.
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
    /// is its client and whose provider its console host: by `raised_by`,
    /// the caller's event on the window, the most direct evidence, when it
    /// has one ([`Raised`]); and only with none, the host read from the
    /// client through `reads`
    /// (`books/dev/src/explanation/design/listener-without-connections.md`,
    /// section 4.3). A console window whose host cannot be read is
    /// [`Serving::UnreadConsole`], never the client, which would then
    /// connect into the console host. The one rule of the process serving
    /// a window, which every reader and the shell decide it by
    /// ([`crate::provider::serving`]).
    #[must_use]
    pub fn serving(
        self,
        class: &str,
        reads: &impl WindowReads,
        raised_by: Option<Raised>,
    ) -> Serving {
        if class != CONSOLE_WINDOW_CLASS {
            return Serving::Process(self.process);
        }
        let host = match raised_by {
            Some(Raised::Thread(thread)) => reads.process_of_thread(thread),
            Some(Raised::Provider(process)) => Some(process),
            None => reads.console_host(self.process),
        };
        host.map_or(Serving::UnreadConsole, Serving::Process)
    }

    /// The process that owns the window, for this crate's questions that
    /// are not which process serves it.
    pub(crate) const fn process(self) -> Pid {
        self.process
    }
}

/// An event raised on a window, the most direct evidence of the process
/// serving it that a caller can give [`Owner::serving`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Raised {
    /// The thread that raised a `WinEvent` on it, which for a console
    /// window is its console host's own: the host is that thread's process.
    Thread(ThreadId),
    /// The process UI Automation names as providing the event's sender,
    /// which for a console window is its console host.
    Provider(Pid),
}

/// The process serving a window, as far as it can be read. It cannot be
/// compared: [`Self::same_process`] is the rule, the model's.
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
    /// Whether `self` and `other` name the same process: unknown when
    /// either is not a process.
    #[must_use]
    pub const fn same_process(self, other: Self) -> Same {
        match (self.window(), other.window()) {
            (Some(one), Some(another)) => one.same_process(another),
            (None, _) | (_, None) => Same::Unknown,
        }
    }

    /// The process serving a window that is there, `None` for no window.
    #[must_use]
    pub const fn window(self) -> Option<ServingProcess> {
        match self {
            Self::Process(pid) => Some(ServingProcess::Process(pid)),
            Self::UnreadConsole => Some(ServingProcess::UnreadConsole),
            Self::NoWindow => None,
        }
    }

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

    fn process_of_thread(&self, thread: ThreadId) -> Option<Pid> {
        crate::provider::process_of_thread(thread)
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
        fn process_of_thread(&self, thread: ThreadId) -> Option<Pid> {
            (thread.get() == 77).then_some(Pid::of::<400>())
        }
    }

    /// The one rule: a console window is served by its console host, read
    /// from its client, and any other window by its owner; a console
    /// window whose host cannot be read is served by no process, as is no
    /// window.
    #[test]
    fn a_console_window_whose_host_cannot_be_read_has_no_provider_process() {
        let mut desk = Desk::default();
        desk.windows.insert(9, CONSOLE_WINDOW_CLASS);
        desk.windows.insert(1, "Notepad");
        assert!(
            matches!(crate::provider::serving(&desk, 9, None), Serving::Process(pid) if pid == Pid::of::<300>())
        );
        assert!(
            matches!(crate::provider::serving(&desk, 1, None), Serving::Process(pid) if pid == Pid::of::<200>())
        );
        assert!(matches!(
            crate::provider::serving(&desk, 4, None),
            Serving::NoWindow
        ));
        desk.hosts_unread = true;
        assert!(matches!(
            crate::provider::serving(&desk, 9, None),
            Serving::UnreadConsole
        ));
        assert!(matches!(
            owner().serving(CONSOLE_WINDOW_CLASS, &desk, None),
            Serving::UnreadConsole
        ));
        assert!(
            matches!(crate::provider::serving(&desk, 1, None), Serving::Process(pid) if pid == Pid::of::<200>())
        );
    }

    /// The most direct evidence first: a console window's event names the
    /// console host's own thread, whose process is the host, read with no
    /// look at the client, so a host that cannot be read through its
    /// client, as when the client is elevated, is still found; with no
    /// thread given the client route is taken. A thread given for any
    /// other window is not read: its owner serves it.
    #[test]
    fn a_console_windows_host_is_its_events_threads_process_first() {
        let mut desk = Desk::default();
        desk.windows.insert(9, CONSOLE_WINDOW_CLASS);
        desk.windows.insert(1, "Notepad");
        desk.hosts_unread = true;
        let thread = |thread| ThreadId::new(thread).map(Raised::Thread);
        assert!(
            matches!(crate::provider::serving(&desk, 9, thread(77)), Serving::Process(pid) if pid == Pid::of::<400>())
        );
        assert!(matches!(
            crate::provider::serving(&desk, 9, None),
            Serving::UnreadConsole
        ));
        assert!(matches!(
            crate::provider::serving(&desk, 9, thread(78)),
            Serving::UnreadConsole
        ));
        assert!(
            matches!(crate::provider::serving(&desk, 1, thread(77)), Serving::Process(pid) if pid == Pid::of::<200>())
        );
        // A UI Automation event's sender names its provider, the console
        // host, for its console window, so the tell's facets name the
        // process the tell does.
        let provider = Some(Raised::Provider(Pid::of::<500>()));
        assert!(
            matches!(crate::provider::serving(&desk, 9, provider), Serving::Process(pid) if pid == Pid::of::<500>())
        );
        assert!(
            matches!(crate::provider::serving(&desk, 1, provider), Serving::Process(pid) if pid == Pid::of::<200>())
        );
    }
}
