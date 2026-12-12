//! The reads of Windows' own state that decide which process serves a
//! window, every one a call to Windows and none into an application. The
//! rule is pure over [`WindowReads`], so every case is a test here;
//! [`SystemReads`] makes the reads.

use verbatim_model::Pid;
use verbatim_model::window::{Same, ServingProcess};

use crate::window::window_class_name;

/// The class of a console window, which its console host serves on its
/// client's behalf.
pub(crate) const CONSOLE_WINDOW_CLASS: &str = "ConsoleWindowClass";

/// The reads of Windows' own state the window facts are gathered with,
/// every one a call to Windows and none into an application. A handle of
/// 0 is no window.
pub trait WindowReads {
    /// The window's class name, empty for no window.
    fn class(&self, window: isize) -> String;
    /// The thread and process that own the window by
    /// `GetWindowThreadProcessId`, zeros for no window: the process only
    /// [`Owner::serving`] reads.
    fn owner(&self, window: isize) -> Owner;
    /// The console host of the console client `client`, the process that
    /// serves its console window, `None` when it cannot be read, as for a
    /// client that runs as another user.
    fn console_host(&self, client: u32) -> Option<u32>;
    /// The process `thread` belongs to (`GetProcessIdOfThread`), `None`
    /// when the thread cannot be opened.
    fn process_of_thread(&self, thread: u32) -> Option<u32>;
    /// `GetAncestor` with `GA_PARENT`, 0 for none, as the old protocol's
    /// facts hold it.
    fn parent(&self, window: isize) -> isize;
    /// `GetAncestor` with `GA_ROOT`, 0 for no window.
    fn root(&self, window: isize) -> isize;
    /// `GetAncestor` with `GA_ROOTOWNER`, 0 for no window.
    fn root_owner(&self, window: isize) -> isize;
    /// Whether `child` is a child window of `parent` (`IsChild`).
    fn is_child(&self, parent: isize, child: isize) -> bool;
    /// Whether the window has the topmost extended style.
    fn topmost(&self, window: isize) -> bool;
    /// The desktop window.
    fn desktop(&self) -> isize;
    /// The foreground window, 0 for none.
    fn foreground(&self) -> isize;
    /// The active window of the foreground thread, 0 for none.
    fn active_window(&self) -> isize;
    /// Whether the window is Verbatim's hidden frame.
    fn hidden_frame(&self, window: isize) -> bool;
}

/// A window as the old protocol's facts hold it, 0 for none: only those
/// facts, which go with the old crates, take it.
fn old_handle(window: Option<isize>) -> isize {
    window.unwrap_or(0)
}

/// A window's owner by `GetWindowThreadProcessId`: its thread, and its
/// process, which for a console window is the console's client and not the
/// process that serves the window, so it is read only by the one rule of
/// the process that serves a window ([`Owner::serving`]), and
/// nothing outside this crate can take it for that process.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Owner {
    thread: u32,
    process: u32,
}

impl Owner {
    /// The owner by thread `thread` and process `process`, as
    /// `GetWindowThreadProcessId` answers them, zeros for no window.
    #[must_use]
    pub const fn new(thread: u32, process: u32) -> Self {
        Self { thread, process }
    }

    /// The thread that owns the window, 0 for no window.
    #[must_use]
    pub const fn thread(self) -> u32 {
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
        if self.thread == 0 {
            return Serving::NoWindow;
        }
        if class != CONSOLE_WINDOW_CLASS {
            return Serving::Process(Pid(self.process));
        }
        let host = match raised_by {
            Some(Raised::Thread(thread)) => reads.process_of_thread(thread),
            Some(Raised::Provider(process)) => Some(process.0),
            None => reads.console_host(self.process),
        };
        host.map_or(Serving::UnreadConsole, |host| Serving::Process(Pid(host)))
    }

    /// The process that owns the window, for this crate's questions that
    /// are not which process serves it, such as whether the window is
    /// Verbatim's own.
    pub(crate) const fn process(self) -> u32 {
        self.process
    }
}

/// An event raised on a window, the most direct evidence of the process
/// serving it that a caller can give [`Owner::serving`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Raised {
    /// The thread that raised a `WinEvent` on it, which for a console
    /// window is its console host's own: the host is that thread's process.
    Thread(u32),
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

    fn owner(&self, window: isize) -> Owner {
        crate::window::window_owner(window)
    }

    fn console_host(&self, client: u32) -> Option<u32> {
        crate::provider::console_host_of(client)
    }

    fn process_of_thread(&self, thread: u32) -> Option<u32> {
        crate::provider::process_of_thread(thread)
    }

    fn parent(&self, window: isize) -> isize {
        old_handle(crate::window::parent(window))
    }

    fn root(&self, window: isize) -> isize {
        old_handle(crate::window::top_level_of(window))
    }

    fn root_owner(&self, window: isize) -> isize {
        old_handle(crate::window::root_owner_of(window))
    }

    fn is_child(&self, parent: isize, child: isize) -> bool {
        crate::window::is_child(parent, child)
    }

    fn topmost(&self, window: isize) -> bool {
        crate::window::is_topmost(window)
    }

    fn desktop(&self) -> isize {
        crate::window::desktop_window()
    }

    fn foreground(&self) -> isize {
        old_handle(crate::window::foreground_window_handle())
    }

    fn active_window(&self) -> isize {
        old_handle(crate::window::active_window())
    }

    fn hidden_frame(&self, window: isize) -> bool {
        crate::window::window_is_hidden_frame(window)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    const DESKTOP: isize = 0x10;

    /// A made-up desktop: each window's class, owner, parent, owner and
    /// style.
    #[derive(Default)]
    struct Desk {
        windows: BTreeMap<isize, Made>,
        foreground: isize,
        active: isize,
        frame: isize,
        /// Whether a console's host cannot be read from its client, as
        /// for a client that runs as another user.
        hosts_unread: bool,
    }

    #[derive(Clone)]
    struct Made {
        class: &'static str,
        thread: u32,
        process: u32,
        parent: isize,
        owner: isize,
        topmost: bool,
    }

    impl Desk {
        fn add(&mut self, window: isize, class: &'static str, parent: isize, owner: isize) {
            self.windows.insert(
                window,
                Made {
                    class,
                    thread: 100,
                    process: 200,
                    parent,
                    owner,
                    topmost: false,
                },
            );
        }

        fn made(&self, window: isize) -> Option<&Made> {
            self.windows.get(&window)
        }
    }

    impl WindowReads for Desk {
        fn class(&self, window: isize) -> String {
            self.made(window)
                .map_or_else(String::new, |made| made.class.to_owned())
        }
        fn owner(&self, window: isize) -> Owner {
            self.made(window).map_or(Owner::default(), |made| {
                Owner::new(made.thread, made.process)
            })
        }
        fn console_host(&self, client: u32) -> Option<u32> {
            assert_eq!(client, 200, "a console's host is read from its client");
            (!self.hosts_unread).then_some(300)
        }
        fn process_of_thread(&self, thread: u32) -> Option<u32> {
            (thread == 77).then_some(400)
        }
        fn parent(&self, window: isize) -> isize {
            self.made(window).map_or(0, |made| made.parent)
        }
        fn root(&self, window: isize) -> isize {
            let mut at = window;
            while let Some(made) = self.made(at)
                && made.parent != 0
                && made.parent != DESKTOP
            {
                at = made.parent;
            }
            at
        }
        fn root_owner(&self, window: isize) -> isize {
            let mut at = self.root(window);
            while let Some(made) = self.made(at)
                && made.owner != 0
            {
                at = self.root(made.owner);
            }
            at
        }
        fn is_child(&self, parent: isize, child: isize) -> bool {
            let mut at = child;
            while let Some(made) = self.made(at)
                && made.parent != 0
                && made.parent != DESKTOP
            {
                if made.parent == parent {
                    return true;
                }
                at = made.parent;
            }
            false
        }
        fn topmost(&self, window: isize) -> bool {
            self.made(window).is_some_and(|made| made.topmost)
        }
        fn desktop(&self) -> isize {
            DESKTOP
        }
        fn foreground(&self) -> isize {
            self.foreground
        }
        fn active_window(&self) -> isize {
            self.active
        }
        fn hidden_frame(&self, window: isize) -> bool {
            window != 0 && window == self.frame
        }
    }

    /// The one rule: a console window is served by its console host, read
    /// from its client, and any other window by its owner; a console
    /// window whose host cannot be read is served by no process, as is no
    /// window.
    #[test]
    fn a_console_window_whose_host_cannot_be_read_has_no_provider_process() {
        let mut desk = Desk::default();
        desk.add(9, CONSOLE_WINDOW_CLASS, DESKTOP, 0);
        desk.add(1, "Notepad", DESKTOP, 0);
        assert!(
            matches!(crate::provider::serving(&desk, 9, None), Serving::Process(pid) if pid == Pid(300))
        );
        assert!(
            matches!(crate::provider::serving(&desk, 1, None), Serving::Process(pid) if pid == Pid(200))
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
            Owner::new(100, 200).serving(CONSOLE_WINDOW_CLASS, &desk, None),
            Serving::UnreadConsole
        ));
        assert!(
            matches!(crate::provider::serving(&desk, 1, None), Serving::Process(pid) if pid == Pid(200))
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
        desk.add(9, CONSOLE_WINDOW_CLASS, DESKTOP, 0);
        desk.add(1, "Notepad", DESKTOP, 0);
        desk.hosts_unread = true;
        let thread = |thread| Some(Raised::Thread(thread));
        assert!(
            matches!(crate::provider::serving(&desk, 9, thread(77)), Serving::Process(pid) if pid == Pid(400))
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
            matches!(crate::provider::serving(&desk, 1, thread(77)), Serving::Process(pid) if pid == Pid(200))
        );
        // A UI Automation event's sender names its provider, the console
        // host, for its console window, so the tell's facets name the
        // process the tell does.
        let provider = Some(Raised::Provider(Pid(500)));
        assert!(
            matches!(crate::provider::serving(&desk, 9, provider), Serving::Process(pid) if pid == Pid(500))
        );
        assert!(
            matches!(crate::provider::serving(&desk, 1, provider), Serving::Process(pid) if pid == Pid(200))
        );
    }
}
