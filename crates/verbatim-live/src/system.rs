//! The window, process and clock calls of a process that holds no element,
//! and the win event hook.

use std::convert::Infallible;

use verbatim_model::{Pid, WindowHandle};
use verbatim_recording::utf16::Utf16;
use verbatim_windows_calls::api::{
    Ancestor, ClockApi, GuiThreadOf, HookScope, Misses, ProcessApi, ProcessObjects, ThreadWindows,
    WinEventApi, WinEventSink, WindowOwner, WindowsApi,
};

use verbatim_win32::window::GuiOf;

use crate::{Hook, Process};

/// Windows' reads of windows and processes alone, on any thread, with no
/// apartment and no UI Automation client: Core's shell's, and [`Live`](crate::Live)'s.
/// Another crate is given it recorded alone ([`crate::system`]).
#[derive(Clone, Copy, Debug)]
pub struct System;

impl Misses for System {
    type Miss = Infallible;
}

impl verbatim_windows_calls::api::Live for System {}

impl ProcessObjects for System {
    type Process = Process;
}

impl WindowsApi for System {
    fn is_window(&mut self, window: &WindowHandle) -> Result<bool, Infallible> {
        Ok(verbatim_win32::window::window_exists(isize::from(*window)))
    }

    fn class_name(&mut self, window: &WindowHandle) -> Result<Result<Utf16, i32>, Infallible> {
        let class = verbatim_win32::window::class_name_read(isize::from(*window));
        Ok(class.map(|class| Utf16::from(class.as_str())))
    }

    fn owner(&mut self, window: &WindowHandle) -> Result<Option<WindowOwner>, Infallible> {
        let owner = verbatim_win32::window::thread_and_process(isize::from(*window));
        Ok(owner.map(|(thread, process)| WindowOwner { thread, process }))
    }

    fn console_host(&mut self, client: &Pid) -> Result<Option<Pid>, Infallible> {
        Ok(verbatim_win32::provider::console_host_of(*client))
    }

    fn visible(&mut self, window: &WindowHandle) -> Result<bool, Infallible> {
        Ok(verbatim_win32::window::window_is_visible(isize::from(
            *window,
        )))
    }

    fn ex_style(&mut self, window: &WindowHandle) -> Result<Result<u32, i32>, Infallible> {
        Ok(verbatim_win32::window::ex_style_read(isize::from(*window)))
    }

    fn style(&mut self, window: &WindowHandle) -> Result<Result<isize, i32>, Infallible> {
        Ok(verbatim_win32::window::style_read(isize::from(*window)))
    }

    fn control_id(&mut self, window: &WindowHandle) -> Result<i32, Infallible> {
        Ok(verbatim_win32::window::control_id(isize::from(*window)))
    }

    fn text(&mut self, window: &WindowHandle) -> Result<Result<Utf16, i32>, Infallible> {
        let text = verbatim_win32::window::text_read(isize::from(*window));
        Ok(text.map(|text| Utf16::from(text.as_str())))
    }

    fn ancestor(
        &mut self,
        window: &WindowHandle,
        which: &Ancestor,
    ) -> Result<Option<WindowHandle>, Infallible> {
        let ancestor = verbatim_win32::window::ancestor_by(isize::from(*window), *which);
        Ok(ancestor.and_then(WindowHandle::new))
    }

    fn previous_window(
        &mut self,
        window: &WindowHandle,
    ) -> Result<Option<WindowHandle>, Infallible> {
        let previous = verbatim_win32::window::previous(isize::from(*window));
        Ok(previous.and_then(WindowHandle::new))
    }

    fn next_window(&mut self, window: &WindowHandle) -> Result<Option<WindowHandle>, Infallible> {
        let next = verbatim_win32::window::next(isize::from(*window));
        Ok(next.and_then(WindowHandle::new))
    }

    fn top_child(&mut self, window: &WindowHandle) -> Result<Option<WindowHandle>, Infallible> {
        let child = verbatim_win32::window::top_child(isize::from(*window));
        Ok(child.and_then(WindowHandle::new))
    }

    fn desktop(&mut self) -> Result<Option<WindowHandle>, Infallible> {
        Ok(verbatim_win32::window::desktop_window().and_then(WindowHandle::new))
    }

    fn foreground(&mut self) -> Result<Option<WindowHandle>, Infallible> {
        Ok(verbatim_win32::window::foreground_window_handle().and_then(WindowHandle::new))
    }

    fn gui_thread(&mut self, thread: &GuiThreadOf) -> Result<Option<ThreadWindows>, Infallible> {
        let of = match thread {
            GuiThreadOf::Foreground => GuiOf::Foreground,
            GuiThreadOf::Of(thread) => GuiOf::Thread(*thread),
        };
        Ok(
            verbatim_win32::window::gui_thread(of).map(|read| ThreadWindows {
                active: read.active.and_then(WindowHandle::new),
                focus: read.focus.and_then(WindowHandle::new),
                blinking_caret: read.blinking_caret.and_then(WindowHandle::new),
            }),
        )
    }

    fn ghost_of(&mut self, window: &WindowHandle) -> Result<Option<WindowHandle>, Infallible> {
        Ok(verbatim_win32::window::ghost_of(isize::from(*window)).and_then(WindowHandle::new))
    }

    fn hung_of_ghost(&mut self, window: &WindowHandle) -> Result<Option<WindowHandle>, Infallible> {
        let hung = verbatim_win32::window::hung_window_from_ghost(isize::from(*window));
        Ok(hung.and_then(WindowHandle::new))
    }

    fn hung_app(&mut self, window: &WindowHandle) -> Result<bool, Infallible> {
        Ok(verbatim_win32::window::hung_app(isize::from(*window)))
    }

    fn input_desktop_opens(&mut self) -> Result<bool, Infallible> {
        Ok(verbatim_win32::window::input_desktop_opens())
    }
}

impl ProcessApi for System {
    fn open(&mut self, pid: &Pid) -> Result<Result<Process, i32>, Infallible> {
        Ok(verbatim_win32::process::Live.open(pid)?.map(Process))
    }

    fn exit_code(&mut self, process: &Process) -> Result<Result<u32, i32>, Infallible> {
        verbatim_win32::process::Live.exit_code(&process.0)
    }

    fn created(&mut self, process: &Process) -> Result<Result<u64, i32>, Infallible> {
        verbatim_win32::process::Live.created(&process.0)
    }

    fn image(&mut self, process: &Process) -> Result<Result<Utf16, i32>, Infallible> {
        verbatim_win32::process::Live.image(&process.0)
    }

    fn has_exited(&mut self, process: &Process) -> Result<Result<bool, i32>, Infallible> {
        verbatim_win32::process::Live.has_exited(&process.0)
    }

    fn integrity(&mut self, process: &Process) -> Result<Option<u32>, Infallible> {
        verbatim_win32::process::Live.integrity(&process.0)
    }
}

/// The run's clock (`verbatim_process::clock`).
impl ClockApi for System {
    type Unread = Infallible;

    fn now(&mut self) -> Result<u64, Infallible> {
        Ok(verbatim_process::clock::now_us())
    }
}

impl WinEventApi for System {
    type Hook = Hook;

    fn set_win_event_hook(
        &mut self,
        event: u32,
        process: HookScope,
        sink: WinEventSink,
    ) -> Result<Option<Hook>, Infallible> {
        // Windows reads process 0 as every process.
        let process = match process {
            HookScope::AllProcesses => 0,
            HookScope::One(process) => process.get(),
        };
        Ok(verbatim_ia2::sink_hook::set(event, process, sink).map(|hook| Hook { _hook: hook }))
    }
}
