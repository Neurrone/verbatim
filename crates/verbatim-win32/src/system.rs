//! Windows' calls of a process that holds no element, as the recorded API names
//! them: its reads of windows and processes, and the run's clock.
//!
//! A program takes them recorded, from [`system`] and [`system_turns`]. [`System`]
//! itself writes no line. It is public for what has a reason to make its calls so:
//! the readers' door, whose own APIs pass these reads on and are recorded themselves;
//! a process before its recorder exists; the recording process, which has none; and
//! the exit of a held child, which its owner's own line holds.

use std::convert::Infallible;

use verbatim_model::{Pid, WindowHandle};
use verbatim_recording::recorder::{Carrier, Recorder, carrier};
use verbatim_recording::utf16::Utf16;
use verbatim_windows_calls::api::{
    Ancestor, ClockApi, GuiThreadOf, LiveTurns, Misses, ProcessApi, ProcessObjects, Recorded,
    ThreadWindows, WindowOwner, WindowsApi,
};

use crate::process::QueryHandle;
use crate::window::GuiOf;

/// Windows' reads of windows and processes, and its clock, recorded.
pub type SystemCalls = Recorded<System>;

/// A thread's turns by the clock of [`SystemCalls`].
pub type SystemTurns = LiveTurns<System>;

/// Windows' reads of windows and processes, each written by `recorder`.
#[must_use]
pub fn system(recorder: &'static Recorder) -> SystemCalls {
    Recorded::new(System, recorder)
}

/// The calling thread's turns, over the recorder of `start`.
///
/// # Errors
///
/// As [`LiveTurns::of_thread`]'s.
pub fn system_turns(
    start: Carrier<carrier::Start>,
) -> Result<SystemTurns, Carrier<carrier::Start>> {
    LiveTurns::of_thread(System, start)
}

/// Windows' reads of windows and processes alone, on any thread, with no
/// apartment and no UI Automation client. Its calls write no line, so a program
/// takes them from [`system`], and a body that the live process and the replay
/// share takes no other:
///
/// ```
/// use verbatim_win32::system::SystemCalls;
/// use verbatim_windows_calls::api::Witnessed;
///
/// fn shared(_: &impl Witnessed) {}
/// fn a_program(recorded: &SystemCalls) {
///     shared(recorded);
/// }
/// ```
///
/// ```compile_fail,E0277
/// use verbatim_win32::system::System;
/// use verbatim_windows_calls::api::Witnessed;
///
/// fn shared(_: &impl Witnessed) {}
/// fn a_program(raw: &System) {
///     shared(raw);
/// }
/// ```
#[derive(Clone, Copy, Debug)]
pub struct System;

impl Misses for System {
    type Miss = Infallible;
}

impl verbatim_windows_calls::api::Live for System {}

impl ProcessObjects for System {
    type Process = QueryHandle;
}

impl WindowsApi for System {
    fn is_window(&mut self, window: &WindowHandle) -> Result<bool, Infallible> {
        Ok(crate::window::window_exists(isize::from(*window)))
    }

    fn class_name(&mut self, window: &WindowHandle) -> Result<Result<Utf16, i32>, Infallible> {
        let class = crate::window::class_name_read(isize::from(*window));
        Ok(class.map(|class| Utf16::from(class.as_str())))
    }

    fn owner(&mut self, window: &WindowHandle) -> Result<Option<WindowOwner>, Infallible> {
        let owner = crate::window::thread_and_process(isize::from(*window));
        Ok(owner.map(|(thread, process)| WindowOwner { thread, process }))
    }

    fn console_host(&mut self, client: &Pid) -> Result<Option<Pid>, Infallible> {
        Ok(crate::provider::console_host_of(*client))
    }

    fn visible(&mut self, window: &WindowHandle) -> Result<bool, Infallible> {
        Ok(crate::window::window_is_visible(isize::from(*window)))
    }

    fn ex_style(&mut self, window: &WindowHandle) -> Result<Result<u32, i32>, Infallible> {
        Ok(crate::window::ex_style_read(isize::from(*window)))
    }

    fn style(&mut self, window: &WindowHandle) -> Result<Result<isize, i32>, Infallible> {
        Ok(crate::window::style_read(isize::from(*window)))
    }

    fn control_id(&mut self, window: &WindowHandle) -> Result<i32, Infallible> {
        Ok(crate::window::control_id(isize::from(*window)))
    }

    fn text(&mut self, window: &WindowHandle) -> Result<Result<Utf16, i32>, Infallible> {
        let text = crate::window::text_read(isize::from(*window));
        Ok(text.map(|text| Utf16::from(text.as_str())))
    }

    fn ancestor(
        &mut self,
        window: &WindowHandle,
        which: &Ancestor,
    ) -> Result<Option<WindowHandle>, Infallible> {
        let ancestor = crate::window::ancestor_by(isize::from(*window), *which);
        Ok(ancestor.and_then(WindowHandle::new))
    }

    fn previous_window(
        &mut self,
        window: &WindowHandle,
    ) -> Result<Option<WindowHandle>, Infallible> {
        let previous = crate::window::previous(isize::from(*window));
        Ok(previous.and_then(WindowHandle::new))
    }

    fn next_window(&mut self, window: &WindowHandle) -> Result<Option<WindowHandle>, Infallible> {
        let next = crate::window::next(isize::from(*window));
        Ok(next.and_then(WindowHandle::new))
    }

    fn top_child(&mut self, window: &WindowHandle) -> Result<Option<WindowHandle>, Infallible> {
        let child = crate::window::top_child(isize::from(*window));
        Ok(child.and_then(WindowHandle::new))
    }

    fn desktop(&mut self) -> Result<Option<WindowHandle>, Infallible> {
        Ok(crate::window::desktop_window().and_then(WindowHandle::new))
    }

    fn foreground(&mut self) -> Result<Option<WindowHandle>, Infallible> {
        Ok(crate::window::foreground_window_handle().and_then(WindowHandle::new))
    }

    fn gui_thread(&mut self, thread: &GuiThreadOf) -> Result<Option<ThreadWindows>, Infallible> {
        let of = match thread {
            GuiThreadOf::Foreground => GuiOf::Foreground,
            GuiThreadOf::Of(thread) => GuiOf::Thread(*thread),
        };
        Ok(crate::window::gui_thread(of).map(|read| ThreadWindows {
            active: read.active.and_then(WindowHandle::new),
            focus: read.focus.and_then(WindowHandle::new),
            blinking_caret: read.blinking_caret.and_then(WindowHandle::new),
        }))
    }

    fn ghost_of(&mut self, window: &WindowHandle) -> Result<Option<WindowHandle>, Infallible> {
        Ok(crate::window::ghost_of(isize::from(*window)).and_then(WindowHandle::new))
    }

    fn hung_of_ghost(&mut self, window: &WindowHandle) -> Result<Option<WindowHandle>, Infallible> {
        let hung = crate::window::hung_window_from_ghost(isize::from(*window));
        Ok(hung.and_then(WindowHandle::new))
    }

    fn hung_app(&mut self, window: &WindowHandle) -> Result<bool, Infallible> {
        Ok(crate::window::hung_app(isize::from(*window)))
    }

    fn input_desktop_opens(&mut self) -> Result<bool, Infallible> {
        Ok(crate::window::input_desktop_opens())
    }
}

impl ProcessApi for System {
    fn open(&mut self, pid: &Pid) -> Result<Result<QueryHandle, i32>, Infallible> {
        Ok(QueryHandle::open(pid.get()))
    }

    fn exit_code(&mut self, process: &QueryHandle) -> Result<Result<u32, i32>, Infallible> {
        Ok(process.exit_code())
    }

    fn created(&mut self, process: &QueryHandle) -> Result<Result<u64, i32>, Infallible> {
        Ok(process.created())
    }

    fn image(&mut self, process: &QueryHandle) -> Result<Result<Utf16, i32>, Infallible> {
        let image = process.image_at_start();
        Ok(image.map(|image| Utf16::from(image.as_str())))
    }

    fn has_exited(&mut self, process: &QueryHandle) -> Result<Result<bool, i32>, Infallible> {
        Ok(process.has_exited())
    }

    fn integrity(&mut self, process: &QueryHandle) -> Result<Option<u32>, Infallible> {
        Ok(process.integrity())
    }
}

/// The run's clock ([`crate::clock`]).
impl ClockApi for System {
    type Unread = Infallible;

    fn now(&mut self) -> Result<u64, Infallible> {
        Ok(crate::clock::now_us())
    }
}
