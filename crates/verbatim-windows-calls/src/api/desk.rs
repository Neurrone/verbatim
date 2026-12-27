//! A desktop a test scripts, in place of Windows' windows and processes: what
//! the rules of a crate that reaches no Windows are tested over
//! (`verbatim-core-shell-logic`'s `Composing`, by the unit tests of that crate
//! and of `verbatim-core-shell`, whose Core's children are the test's own).
//! Windows' own answers to the same questions are tested by the real-API matrix.
//!
//! Each question is answered from what the test said is there, as Windows answers
//! it. One about a window, a process or the window in front that the test said
//! nothing of panics with the question's name, and so does a question that no
//! tested rule asks, so that no test passes on an answer nobody wrote.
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

/// The desktop window, there from the start.
pub const DESKTOP: WindowHandle = WindowHandle::of::<0x10>();

/// The desktop window's thread.
const FIRST_THREAD: ThreadId = match ThreadId::new(1) {
    Some(thread) => thread,
    None => panic!("1 is an id"),
};

/// A window on the desktop: visible, with no text, no extended style
/// and the control id 0.
#[derive(Clone, Debug)]
pub struct Window {
    /// Its class.
    pub class: &'static str,
    /// The thread and the process that own it.
    pub owner: WindowOwner,
    /// Its top-level window.
    pub root: WindowHandle,
    /// The window that owns that one, or itself.
    pub root_owner: WindowHandle,
    /// The ghost Windows shows in its place, when its application is hung.
    pub ghost: Option<WindowHandle>,
    /// Whether Windows says its application is hung.
    pub hung: bool,
}

/// A process.
#[derive(Clone, Copy, Debug)]
pub struct Process {
    /// `OpenProcess`'s failure, when it fails.
    pub refused: Option<i32>,
    /// When it was created.
    pub created: u64,
    /// Whether it has exited.
    pub exited: bool,
    /// Its exit code, or the failure of its read.
    pub code: Result<u32, i32>,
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
/// ones, the window in front, each thread's focus window, and the processes.
#[derive(Debug)]
pub struct Desk {
    /// Each window, or none where it is gone.
    windows: BTreeMap<WindowHandle, Option<Window>>,
    /// Each ghost window and the hung window it stands for.
    ghosts: BTreeMap<WindowHandle, WindowHandle>,
    front: Front,
    focus: BTreeMap<ThreadId, WindowHandle>,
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
        self.focus.insert(on, window);
        self
    }

    /// With the keyboard focus of the thread `on` in no window.
    #[must_use]
    pub fn unfocused(mut self, on: ThreadId) -> Self {
        self.focus.remove(&on);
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
            class,
            owner,
            root: handle,
            root_owner: handle,
            ghost: None,
            hung: false,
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
            exited: false,
            code: Ok(259),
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
            .map_or(Err(NO_WINDOW), |window| Ok(Utf16::from(window.class))))
    }

    fn owner(&mut self, window: &WindowHandle) -> Result<Option<WindowOwner>, Infallible> {
        Ok(self.window("owner", *window).map(|window| window.owner))
    }

    fn console_host(&mut self, _: &Pid) -> Result<Option<Pid>, Infallible> {
        // A console host no client's read can name.
        Ok(None)
    }

    fn visible(&mut self, _: &WindowHandle) -> Result<bool, Infallible> {
        Ok(true)
    }

    fn ex_style(&mut self, _: &WindowHandle) -> Result<Result<u32, i32>, Infallible> {
        Ok(Ok(0))
    }

    fn style(&mut self, _: &WindowHandle) -> Result<Result<isize, i32>, Infallible> {
        Ok(Ok(0x1000_0000))
    }

    fn control_id(&mut self, _: &WindowHandle) -> Result<i32, Infallible> {
        Ok(0)
    }

    fn text(&mut self, _: &WindowHandle) -> Result<Result<Utf16, i32>, Infallible> {
        Ok(Ok(Utf16::from("")))
    }

    fn ancestor(
        &mut self,
        window: &WindowHandle,
        which: &Ancestor,
    ) -> Result<Option<WindowHandle>, Infallible> {
        Ok(self
            .window("ancestor", *window)
            .and_then(|window| match which {
                Ancestor::Parent => (window.root != DESKTOP).then_some(DESKTOP),
                Ancestor::Root => Some(window.root),
                Ancestor::RootOwner => Some(window.root_owner),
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
        let on = match of {
            GuiThreadOf::Of(on) => Some(*on),
            GuiThreadOf::Foreground => front
                .and_then(|front| self.window("gui_thread", front))
                .map(|front| front.owner.thread),
        };
        Ok(on.map(|on| ThreadWindows {
            active: front,
            focus: self.focus.get(&on).copied(),
            blinking_caret: None,
        }))
    }

    fn ghost_of(&mut self, window: &WindowHandle) -> Result<Option<WindowHandle>, Infallible> {
        Ok(self
            .window("ghost_of", *window)
            .and_then(|window| window.ghost))
    }

    fn hung_of_ghost(&mut self, window: &WindowHandle) -> Result<Option<WindowHandle>, Infallible> {
        self.window("hung_of_ghost", *window);
        Ok(self.ghosts.get(window).copied())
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
        Ok(self.process("exit_code", *pid).code)
    }

    fn created(&mut self, pid: &Pid) -> Result<Result<u64, i32>, Infallible> {
        Ok(Ok(self.process("created", *pid).created))
    }

    fn image(&mut self, pid: &Pid) -> Result<Result<Utf16, i32>, Infallible> {
        Ok(Ok(Utf16::from(
            format!("C:\\Programs\\App{}.exe", pid.get()).as_str(),
        )))
    }

    fn has_exited(&mut self, pid: &Pid) -> Result<Result<bool, i32>, Infallible> {
        Ok(Ok(self.process("has_exited", *pid).exited))
    }

    fn integrity(&mut self, pid: &Pid) -> Result<Option<u32>, Infallible> {
        Ok(self.process("integrity", *pid).integrity)
    }
}
