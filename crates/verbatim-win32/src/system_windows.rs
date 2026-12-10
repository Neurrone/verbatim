//! The reads of windows alone, for the rewrite's readers and for Core's
//! shell, which reads the facts acceptance judges a window by: calls to
//! Windows on window handles that send no application a message, so a
//! process that may not block on an application can make them
//! (`docs/design/live-focus.md`, section 6.1). Here, apart from any reader,
//! so that Core's shell uses them without the readers' logic.

use verbatim_model::peer::ThreadId;
use verbatim_model::peer::window::ServingProcess;
use verbatim_model::{Pid, WindowHandle};
use verbatim_reader_rules_rewrite::platform::{
    Ancestor, PlainFacts, PlainRead, ThreadWindows, WindowFacts, Windows,
};

use crate::window_facts::{ReadOnce, Serving, SystemReads, WindowReads as _};

/// The reads of windows alone, made on any thread: Core's shell's for
/// acceptance, and every platform's.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemWindows;

/// `WS_SYSMENU`.
const SYSTEM_MENU: isize = 0x0008_0000;
/// `WS_VISIBLE`.
const VISIBLE: isize = 0x1000_0000;
/// `WS_DISABLED`.
const DISABLED: isize = 0x0800_0000;

impl Windows for SystemWindows {
    fn window(&mut self, window: WindowHandle) -> Option<WindowFacts> {
        let handle = isize::from(window);
        if !crate::window::window_exists(handle) {
            return None;
        }
        let reads = ReadOnce::new(&SystemReads);
        // A window whose class Windows does not give has an unnamed class,
        // the empty name `Class::of` reads as `Class::Unnamed`, as NVDA's
        // `getClassName` gives an empty name; one with no owner thread is
        // none.
        let class = crate::window::class_name(handle).unwrap_or_default();
        let owner = reads.owner(handle);
        let thread = ThreadId::new(owner.thread())?;
        let process = match owner.serving(&class, &reads, None) {
            Serving::Process(pid) => ServingProcess::Process(pid),
            Serving::UnreadConsole => ServingProcess::UnreadConsole,
            Serving::NoWindow => return None,
        };
        Some(WindowFacts {
            class,
            process,
            program: Pid(owner.process()),
            thread,
            visible: crate::window::window_is_visible(handle),
            topmost: reads.topmost(handle),
            system_menu: crate::window::style(handle) & SYSTEM_MENU != 0,
        })
    }

    fn plain(&mut self, window: WindowHandle) -> PlainRead {
        let handle = isize::from(window);
        if !crate::window::window_exists(handle) {
            return PlainRead::Gone;
        }
        let style = crate::window::style(handle);
        PlainRead::Found(PlainFacts {
            text: crate::window::window_text(handle).unwrap_or_default(),
            visible: style & VISIBLE != 0,
            disabled: style & DISABLED != 0,
        })
    }

    fn ancestor(&mut self, window: WindowHandle, which: Ancestor) -> Option<WindowHandle> {
        let found = match which {
            Ancestor::Parent => crate::window::parent(isize::from(window)),
            Ancestor::Root => crate::window::top_level_of(isize::from(window)),
            Ancestor::RootOwner => crate::window::root_owner_of(isize::from(window)),
        };
        found.map(WindowHandle::from)
    }

    fn desktop(&mut self) -> Option<WindowHandle> {
        handle(crate::window::desktop_window())
    }

    fn foreground(&mut self) -> Option<WindowHandle> {
        crate::window::foreground_window_handle().map(WindowHandle::from)
    }

    fn foreground_thread(&mut self) -> Option<ThreadWindows> {
        let thread = crate::window::gui_thread(crate::window::GuiOf::Foreground)?;
        Some(ThreadWindows {
            active: thread.active.map(WindowHandle::from),
            focus: thread.focus.map(WindowHandle::from),
        })
    }
}

/// A window handle, `None` for Windows' 0.
fn handle(window: isize) -> Option<WindowHandle> {
    (window != 0).then_some(WindowHandle::from(window))
}
