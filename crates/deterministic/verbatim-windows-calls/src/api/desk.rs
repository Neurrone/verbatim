//! A desktop a test scripts, in place of Windows' windows and processes: what
//! the rules of a crate that reaches no Windows are tested over
//! (`verbatim-core-shell-logic` and `verbatim-window-facts`, by their unit tests).
//! Windows' own answers about windows are tested by the real-API matrix, and
//! those about processes by `verbatim-core-shell`'s tests of real children.
//!
//! Each question is answered from what the test said is there, as Windows answers
//! it. One about a window, a process, a thread's windows or the window in front
//! that the test said nothing of panics with the question's name, and so does a
//! question that no tested rule asks, so that no test passes on an answer nobody
//! wrote.
//! Behind the `test-support` feature.
#![expect(
    clippy::panic,
    reason = "a question no test scripted fails the test that asks it"
)]

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::fmt::Debug;

use verbatim_model::{Pid, ThreadId, WindowHandle};

use super::{
    Ancestor, GuiThreadOf, Misses, ProcessApi, ProcessObjects, ThreadWindows, WindowOwner,
    WindowsApi,
};
use crate::utf16::Utf16;

/// `ERROR_INVALID_PARAMETER` as an `HRESULT`: no process has the id.
pub const NO_PROCESS: i32 = 0x8007_0057_u32.cast_signed();
/// `ERROR_INVALID_WINDOW_HANDLE` as an `HRESULT`.
const NO_WINDOW: i32 = 0x8007_0578_u32.cast_signed();
/// `STILL_ACTIVE`: the exit code of a process that runs.
const STILL_ACTIVE: u32 = 259;

/// The desktop window, there from the start.
pub const DESKTOP: WindowHandle = WindowHandle::of::<0x10>();

/// The desktop window's thread.
const FIRST_THREAD: ThreadId = match ThreadId::new(1) {
    Some(thread) => thread,
    None => panic!("1 is an id"),
};

/// A window on the desktop, or in another: visible, with the control id 0. What
/// Windows may fail to read though the window is there is held as it answers,
/// the value or its failure's code.
#[derive(Clone, Debug)]
pub struct Window {
    /// Its class.
    pub class: Result<&'static str, i32>,
    /// The thread and the process that own it.
    pub owner: WindowOwner,
    /// The window it is a child of: the desktop window for a top-level one.
    pub parent: WindowHandle,
    /// The window that owns it, or itself.
    pub root_owner: WindowHandle,
    /// The ghost Windows shows in its place, when its application is hung.
    pub ghost: Option<WindowHandle>,
    /// Whether Windows says its application is hung.
    pub hung: bool,
    /// Its style word.
    pub style: Result<isize, i32>,
    /// Its extended style.
    pub ex_style: Result<u32, i32>,
    /// Its text.
    pub text: Result<&'static str, i32>,
}

/// A process.
#[derive(Clone, Copy, Debug)]
pub struct Process {
    /// `OpenProcess`'s failure, when it fails.
    pub refused: Option<i32>,
    /// When it was created.
    pub created: u64,
    /// Its exit code, or the failure of its read; none while it runs.
    pub exit: Option<Result<u32, i32>>,
    /// Its integrity level, none when its token cannot be read.
    pub integrity: Option<u32>,
}

/// The window in front, as the test said.
#[derive(Clone, Copy, Debug)]
enum Front {
    Window(WindowHandle),
    Nothing,
    /// The test said neither.
    Unsaid,
}

/// Told each process that is opened.
struct Told(Box<dyn Fn(Pid)>);

impl Debug for Told {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Told")
    }
}

/// The desktop: its windows, those that are gone, the ghosts standing for hung
/// ones, the window in front, each thread's focus window, and the processes. The
/// window in front is its own thread's active window, and no other thread has one.
#[derive(Debug)]
pub struct Desk {
    /// Each window, or none where it is gone.
    windows: BTreeMap<WindowHandle, Option<Window>>,
    /// Each ghost window and the hung window it stands for.
    ghosts: BTreeMap<WindowHandle, WindowHandle>,
    front: Front,
    /// Each thread's focus window, or none where it has none.
    focus: BTreeMap<ThreadId, Option<WindowHandle>>,
    processes: BTreeMap<Pid, Process>,
    opened: Option<Told>,
}

/// Fails the test that asks `question` of `about`.
#[track_caller]
fn unscripted(question: &str, about: impl Debug) -> ! {
    panic!("no test scripted `{question}` of {about:?}")
}

impl Desk {
    /// A desktop whose desktop window exists, owned by thread 1 of
    /// process 1.
    #[must_use]
    pub fn new() -> Self {
        let desk = Self {
            windows: BTreeMap::new(),
            ghosts: BTreeMap::new(),
            front: Front::Unsaid,
            focus: BTreeMap::new(),
            processes: BTreeMap::new(),
            opened: None,
        };
        let owner = WindowOwner {
            thread: FIRST_THREAD,
            process: Pid::of::<1>(),
        };
        desk.with(DESKTOP, Window::top("#32769", owner, DESKTOP))
    }

    /// With `window` as `handle`.
    #[must_use]
    pub fn with(mut self, handle: WindowHandle, window: Window) -> Self {
        self.windows.insert(handle, Some(window));
        self
    }

    /// With the window `handle` gone.
    #[must_use]
    pub fn gone(mut self, handle: WindowHandle) -> Self {
        self.windows.insert(handle, None);
        self
    }

    /// With `window` in front, or with none.
    #[must_use]
    pub fn in_front(mut self, window: Option<WindowHandle>) -> Self {
        self.front = window.map_or(Front::Nothing, Front::Window);
        self
    }

    /// With the keyboard focus of the thread `on` in `window`.
    #[must_use]
    pub fn focused(mut self, on: ThreadId, window: WindowHandle) -> Self {
        self.focus.insert(on, Some(window));
        self
    }

    /// With the keyboard focus of the thread `on` in no window.
    #[must_use]
    pub fn unfocused(mut self, on: ThreadId) -> Self {
        self.focus.insert(on, None);
        self
    }

    /// With the application of `window` hung.
    #[must_use]
    pub fn hanging(mut self, window: WindowHandle) -> Self {
        self.there(window).hung = true;
        self
    }

    /// With `ghost` standing for the hung window `hung`.
    #[must_use]
    pub fn ghosted(mut self, ghost: WindowHandle, hung: WindowHandle) -> Self {
        self.there(hung).ghost = Some(ghost);
        self.ghosts.insert(ghost, hung);
        self
    }

    /// With `process` as `pid`.
    #[must_use]
    pub fn running(mut self, pid: Pid, process: Process) -> Self {
        self.processes.insert(pid, process);
        self
    }

    /// With each process told to `told` as it is opened.
    #[must_use]
    pub fn telling_opened(mut self, told: impl Fn(Pid) + 'static) -> Self {
        self.opened = Some(Told(Box::new(told)));
        self
    }

    /// The window `window`, which the test said is there.
    #[track_caller]
    fn there(&mut self, window: WindowHandle) -> &mut Window {
        match self.windows.get_mut(&window) {
            Some(Some(there)) => there,
            Some(None) | None => unscripted("a window there", window),
        }
    }

    /// The window `question` asks about, none where it is gone.
    #[track_caller]
    fn window(&self, question: &str, window: WindowHandle) -> Option<&Window> {
        match self.windows.get(&window) {
            Some(there) => there.as_ref(),
            None => unscripted(question, window),
        }
    }

    /// The top-level window that `window` is, or is in.
    #[track_caller]
    fn root(&self, window: WindowHandle) -> WindowHandle {
        let mut root = window;
        while let Some(there) = self.window("ancestor", root)
            && there.parent != DESKTOP
        {
            root = there.parent;
        }
        root
    }

    /// The window in front, as `question` asks for it.
    #[track_caller]
    fn front(&self, question: &str) -> Option<WindowHandle> {
        match self.front {
            Front::Window(front) => Some(front),
            Front::Nothing => None,
            Front::Unsaid => unscripted(question, "the window in front"),
        }
    }

    /// The process `question` asks about.
    #[track_caller]
    fn process(&self, question: &str, pid: Pid) -> &Process {
        match self.processes.get(&pid) {
            Some(process) => process,
            None => unscripted(question, pid),
        }
    }
}

impl Default for Desk {
    fn default() -> Self {
        Self::new()
    }
}

impl Window {
    /// A top-level window of class `class`, owned by `owner`, itself `handle`.
    #[must_use]
    pub const fn top(class: &'static str, owner: WindowOwner, handle: WindowHandle) -> Self {
        Self {
            class: Ok(class),
            owner,
            parent: DESKTOP,
            root_owner: handle,
            ghost: None,
            hung: false,
            style: Ok(0x1000_0000),
            ex_style: Ok(0),
            text: Ok(""),
        }
    }
}

impl Process {
    /// One created at `created` that runs, at the level most programs run at.
    #[must_use]
    pub const fn runs(created: u64) -> Self {
        Self {
            refused: None,
            created,
            exit: None,
            integrity: Some(0x2000),
        }
    }

    /// One that `OpenProcess` fails on with `code`.
    #[must_use]
    pub const fn refused(code: i32) -> Self {
        Self {
            refused: Some(code),
            ..Self::runs(0)
        }
    }
}

impl Misses for Desk {
    type Miss = Infallible;
}

impl super::Live for Desk {}

impl ProcessObjects for Desk {
    type Process = Pid;
}

impl WindowsApi for Desk {
    fn is_window(&mut self, window: &WindowHandle) -> Result<bool, Infallible> {
        Ok(self.window("is_window", *window).is_some())
    }

    fn class_name(&mut self, window: &WindowHandle) -> Result<Result<Utf16, i32>, Infallible> {
        // `GetClassNameW`'s answer for a window that is gone.
        Ok(self
            .window("class_name", *window)
            .map_or(Err(NO_WINDOW), |window| window.class.map(Utf16::from)))
    }

    fn owner(&mut self, window: &WindowHandle) -> Result<Option<WindowOwner>, Infallible> {
        Ok(self.window("owner", *window).map(|window| window.owner))
    }

    fn console_host(&mut self, client: &Pid) -> Result<Option<Pid>, Infallible> {
        self.process("console_host", *client);
        // A console host no client's read can name.
        Ok(None)
    }

    fn visible(&mut self, window: &WindowHandle) -> Result<bool, Infallible> {
        Ok(self.window("visible", *window).is_some())
    }

    fn ex_style(&mut self, window: &WindowHandle) -> Result<Result<u32, i32>, Infallible> {
        Ok(self
            .window("ex_style", *window)
            .map_or(Err(NO_WINDOW), |window| window.ex_style))
    }

    fn style(&mut self, window: &WindowHandle) -> Result<Result<isize, i32>, Infallible> {
        Ok(self
            .window("style", *window)
            .map_or(Err(NO_WINDOW), |window| window.style))
    }

    fn control_id(&mut self, window: &WindowHandle) -> Result<i32, Infallible> {
        self.window("control_id", *window);
        // Windows' answer for a window that is gone, too.
        Ok(0)
    }

    fn text(&mut self, window: &WindowHandle) -> Result<Result<Utf16, i32>, Infallible> {
        Ok(self
            .window("text", *window)
            .map_or(Err(NO_WINDOW), |window| window.text.map(Utf16::from)))
    }

    fn ancestor(
        &mut self,
        window: &WindowHandle,
        which: &Ancestor,
    ) -> Result<Option<WindowHandle>, Infallible> {
        Ok(self
            .window("ancestor", *window)
            // The desktop window has none, not even itself.
            .filter(|_| *window != DESKTOP)
            .map(|there| match which {
                Ancestor::Parent => there.parent,
                Ancestor::Root => self.root(*window),
                Ancestor::RootOwner => there.root_owner,
            }))
    }

    fn previous_window(
        &mut self,
        window: &WindowHandle,
    ) -> Result<Option<WindowHandle>, Infallible> {
        unscripted("previous_window", window)
    }

    fn next_window(&mut self, window: &WindowHandle) -> Result<Option<WindowHandle>, Infallible> {
        unscripted("next_window", window)
    }

    fn top_child(&mut self, window: &WindowHandle) -> Result<Option<WindowHandle>, Infallible> {
        unscripted("top_child", window)
    }

    fn desktop(&mut self) -> Result<Option<WindowHandle>, Infallible> {
        Ok(Some(DESKTOP))
    }

    fn foreground(&mut self) -> Result<Option<WindowHandle>, Infallible> {
        Ok(self.front("foreground"))
    }

    fn gui_thread(&mut self, of: &GuiThreadOf) -> Result<Option<ThreadWindows>, Infallible> {
        let front = self.front("gui_thread");
        let of_front = front
            .and_then(|front| self.window("gui_thread", front))
            .map(|front| front.owner.thread);
        let on = match of {
            GuiThreadOf::Of(on) => *on,
            GuiThreadOf::Foreground => match of_front {
                Some(on) => on,
                None => return Ok(None),
            },
        };
        let Some(focus) = self.focus.get(&on) else {
            unscripted("gui_thread", on)
        };
        Ok(Some(ThreadWindows {
            active: front.filter(|_| of_front == Some(on)),
            focus: *focus,
            blinking_caret: None,
        }))
    }

    fn ghost_of(&mut self, window: &WindowHandle) -> Result<Option<WindowHandle>, Infallible> {
        Ok(self
            .window("ghost_of", *window)
            .and_then(|window| window.ghost))
    }

    fn hung_of_ghost(&mut self, window: &WindowHandle) -> Result<Option<WindowHandle>, Infallible> {
        Ok(self
            .window("hung_of_ghost", *window)
            .and_then(|_| self.ghosts.get(window).copied()))
    }

    fn hung_app(&mut self, window: &WindowHandle) -> Result<bool, Infallible> {
        Ok(self
            .window("hung_app", *window)
            .is_some_and(|window| window.hung))
    }

    fn input_desktop_opens(&mut self) -> Result<bool, Infallible> {
        unscripted("input_desktop_opens", ())
    }
}

impl ProcessApi for Desk {
    fn open(&mut self, pid: &Pid) -> Result<Result<Pid, i32>, Infallible> {
        if let Some(Told(told)) = &self.opened {
            told(*pid);
        }
        let process = self.process("open", *pid);
        Ok(process.refused.map_or(Ok(*pid), Err))
    }

    fn exit_code(&mut self, pid: &Pid) -> Result<Result<u32, i32>, Infallible> {
        Ok(self
            .process("exit_code", *pid)
            .exit
            .unwrap_or(Ok(STILL_ACTIVE)))
    }

    fn created(&mut self, pid: &Pid) -> Result<Result<u64, i32>, Infallible> {
        Ok(Ok(self.process("created", *pid).created))
    }

    fn image(&mut self, pid: &Pid) -> Result<Result<Utf16, i32>, Infallible> {
        // Windows still names an exited process's file, in the format asked for.
        self.process("image", *pid);
        Ok(Ok(Utf16::from(
            format!("C:\\Programs\\App{}.exe", pid.get()).as_str(),
        )))
    }

    fn has_exited(&mut self, pid: &Pid) -> Result<Result<bool, i32>, Infallible> {
        Ok(Ok(self.process("has_exited", *pid).exit.is_some()))
    }

    fn integrity(&mut self, pid: &Pid) -> Result<Option<u32>, Infallible> {
        Ok(self.process("integrity", *pid).integrity)
    }
}
