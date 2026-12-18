//! The UI Automation elements a connection holds of the windows its
//! scenario opened, taken just before the connection's first Verbatim
//! launch ([`Request::LaunchVerbatim`](crate::protocol::Request::LaunchVerbatim)),
//! and released as the connection ends, on its own thread.
//!
//! A process that holds an element of a window is spared, in its later
//! lookups of that window, the Windows fault in which a new connection
//! waits about 3 seconds while another process's remote operation is
//! queued in the application (`books/dev/src/reference/uia-bugs.md`, "A
//! new connection fails while another process's remote operation is
//! queued"). Verbatim's outposts send remote operations into the
//! scenario's applications, and each of the agent's UI Automation requests
//! makes a client of its own, so without the holds the agent's evidence
//! waited 3 seconds in most `notepad_caret` runs.
//!
//! The windows are the scenario's own, looked up by handle: the shown
//! top-level windows not in its baseline
//! ([`scenario_windows::opened`]) whose process is in the job of one of
//! the agent's launches ([`process::in_launched_job`]). No window that was
//! open when the scenario started is touched, nor one another process
//! showed meanwhile, such as a notification or a window of the owner's,
//! which is skipped with a log line and does not fail the launch.
//!
//! The holds are taken only before Verbatim exists: once it runs, a new
//! lookup is itself exposed to the fault, so a later launch on the
//! connection takes none. They use a client of their own,
//! `CUIAutomation8`, whose lookups are bounded by UI Automation's
//! connection timeout, where the older `CUIAutomation` of the agent's
//! requests waits for a hung window until it answers. The timeouts are
//! left at UI Automation's defaults, since they are settings of the whole
//! process (`books/dev/src/reference/uia-bugs.md`, "The connection timeout
//! applies to the whole process"), and setting them would change every
//! request's.

use std::io;
use std::time::Instant;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::UI::Accessibility::{CUIAutomation8, IUIAutomation2, IUIAutomationElement};
use windows::Win32::UI::WindowsAndMessaging::IsWindow;

use crate::{desktop, process, scenario_windows};

/// The elements a connection holds, with the client that holds them. The
/// fields drop in order, the elements before their client.
pub(super) struct Holds {
    /// One element per window held; none when the scenario opened no
    /// window before Verbatim.
    _elements: Vec<IUIAutomationElement>,
    /// The client the elements were looked up with.
    _client: IUIAutomation2,
}

impl Holds {
    /// Looks up and holds the element of every window the scenario
    /// `connection` is running has opened in a process the agent launched.
    /// A window of another process, or one that is gone by the time its
    /// lookup fails, is skipped, since it is not the scenario's.
    ///
    /// # Errors
    ///
    /// Returns an error when `connection` recorded no windows, UI
    /// Automation's client cannot be made, or a window of a launched
    /// process still open cannot be looked up, naming it.
    pub(super) fn take(connection: u64) -> io::Result<Self> {
        let started = Instant::now();
        let windows = scenario_windows::opened(connection)?;
        // SAFETY: initializes COM on this thread; a thread already in
        // another apartment keeps it. The connection's thread keeps it for
        // its life, so the elements are released in it.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        // SAFETY: a plain in-process activation.
        let client: IUIAutomation2 =
            unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }
                .map_err(io::Error::other)?;
        let mut elements = Vec::with_capacity(windows.len());
        for window in windows {
            if let Some(element) = hold(&client, window)? {
                elements.push(element);
            }
        }
        // SAFETY: plain reads of the client's settings.
        let connection_timeout = unsafe { client.ConnectionTimeout() };
        // SAFETY: as above.
        let transaction_timeout = unsafe { client.TransactionTimeout() };
        tracing::info!(
            connection,
            held = elements.len(),
            elapsed_ms = %verbatim_model::Tenths::of(started.elapsed()),
            ?connection_timeout,
            ?transaction_timeout,
            "held the scenario's windows before Verbatim's launch"
        );
        Ok(Self {
            _elements: elements,
            _client: client,
        })
    }
}

/// The element of `window`, looked up by handle, or `None` when its
/// process is not one the agent launched or the lookup failed because the
/// window has gone.
fn hold(client: &IUIAutomation2, window: HWND) -> io::Result<Option<IUIAutomationElement>> {
    let info = desktop::window_info(window);
    if !process::in_launched_job(info.pid) {
        tracing::info!(
            window = format!("{:#x}", info.window),
            title = info.title,
            class = info.class,
            image = info.image,
            "not held: a new window of a process the agent did not launch"
        );
        return Ok(None);
    }
    // SAFETY: a plain COM call; a handle that names no window fails.
    match unsafe { client.ElementFromHandle(window) } {
        Ok(element) => {
            tracing::info!(
                window = format!("{:#x}", info.window),
                title = info.title,
                class = info.class,
                image = info.image,
                "held a window of the scenario"
            );
            Ok(Some(element))
        }
        // SAFETY: tolerates any handle.
        Err(error) if !unsafe { IsWindow(Some(window)) }.as_bool() => {
            tracing::info!(
                window = format!("{:#x}", info.window),
                %error,
                "a window of the scenario closed before it was held"
            );
            Ok(None)
        }
        Err(error) => Err(io::Error::other(format!(
            "window {:#x} ({:?}, class {}, {}) of the scenario could not be held: {error}",
            info.window, info.title, info.class, info.image
        ))),
    }
}
