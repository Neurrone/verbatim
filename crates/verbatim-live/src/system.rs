//! The window, process and clock calls of a process that holds no element,
//! and the win event hook.

use std::convert::Infallible;

use verbatim_model::{Pid, ThreadId, WindowHandle};
use verbatim_recording::utf16::Utf16;
use verbatim_windows_calls::api::{
    Ancestor, ClockApi, GuiThreadOf, HookScope, Objects, ProcessApi, ThreadWindows, WinEventApi,
    WinEventSink, WindowOwner, WindowsApi,
};

use crate::{Hook, Process};

/// Windows' reads of windows and processes alone, on any thread, with no
/// apartment and no UI Automation client: Core's shell's, and [`Live`](crate::Live)'s.
#[derive(Clone, Copy, Debug, Default)]
pub struct System;

impl Objects for System {
    type Element = Infallible;
    type Range = Infallible;
    type Object = Infallible;
    type Ia2 = Infallible;
    type Process = Process;
    type Request = Infallible;
    type Walker = Infallible;
    type Condition = Infallible;
    type Pattern = Infallible;
    type Ending = std::convert::Infallible;
    type Blob = Vec<u8>;
    type Miss = Infallible;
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
        let (thread, process) = verbatim_win32::window::owner_raw(isize::from(*window));
        Ok(ThreadId::new(thread)
            .zip(Pid::known(process))
            .map(|(thread, process)| WindowOwner { thread, process }))
    }

    fn console_host(&mut self, client: &Pid) -> Result<Option<Pid>, Infallible> {
        Ok(verbatim_win32::provider::console_host_of(client.0).and_then(Pid::known))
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

    fn text(&mut self, window: &WindowHandle) -> Result<Result<Utf16, i32>, Infallible> {
        let text = verbatim_win32::window::text_read(isize::from(*window));
        Ok(text.map(|text| Utf16::from(text.as_str())))
    }

    fn ancestor(
        &mut self,
        window: &WindowHandle,
        which: &Ancestor,
    ) -> Result<Option<WindowHandle>, Infallible> {
        let ancestor = verbatim_win32::window::ancestor_raw(isize::from(*window), *which);
        Ok(WindowHandle::new(ancestor))
    }

    fn desktop(&mut self) -> Result<Option<WindowHandle>, Infallible> {
        Ok(WindowHandle::new(verbatim_win32::window::desktop_window()))
    }

    fn foreground(&mut self) -> Result<Option<WindowHandle>, Infallible> {
        Ok(verbatim_win32::window::foreground_window_handle().and_then(WindowHandle::new))
    }

    fn gui_thread(&mut self, thread: &GuiThreadOf) -> Result<Option<ThreadWindows>, Infallible> {
        // Windows reads thread 0 as the foreground thread.
        let thread = match thread {
            GuiThreadOf::Foreground => 0,
            GuiThreadOf::Of(thread) => thread.get(),
        };
        let read = verbatim_win32::window::gui_thread_raw(thread);
        Ok(read.map(|(active, focus)| ThreadWindows {
            active: WindowHandle::new(active),
            focus: WindowHandle::new(focus),
        }))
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

    fn wait(&mut self, process: &Process, timeout: &u32) -> Result<Result<bool, i32>, Infallible> {
        verbatim_win32::process::Live.wait(&process.0, timeout)
    }

    fn integrity(&mut self, process: &Process) -> Result<Option<u32>, Infallible> {
        verbatim_win32::process::Live.integrity(&process.0)
    }
}

/// The run's clock (`verbatim_process::clock`).
impl ClockApi for System {
    fn now(&mut self) -> u64 {
        verbatim_process::clock::now_us()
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
            HookScope::One(process) => process.0,
        };
        Ok(verbatim_ia2::sink_hook::set(event, process, sink).map(|hook| Hook { _hook: hook }))
    }
}
