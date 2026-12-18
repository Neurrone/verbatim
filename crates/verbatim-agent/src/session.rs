//! Session diagnostics for [`crate::protocol::Request::SessionInfo`]: the
//! agent's own session, read by [`verbatim_process::session`], so a test
//! driven from a non-interactive session (the "session 0" problem) fails
//! with a diagnosis at the source; and whether NVDA runs in it, for
//! [`crate::protocol::Request::NvdaRunning`].

use crate::protocol::SessionInfo;
use verbatim_process::session::Station;

/// Gathers [`SessionInfo`] for the calling process.
///
/// # Errors
///
/// As [`verbatim_process::session::current`].
pub fn current() -> windows::core::Result<SessionInfo> {
    let session = verbatim_process::session::current()?;
    Ok(SessionInfo {
        session_id: session.id,
        // Not known to be a service's: the agent starts, and says why.
        interactive_window_station: match session.station {
            Station::Interactive => true,
            Station::NotInteractive => false,
            Station::Unread(error) => {
                eprintln!("verbatim-agent: the window station could not be read: {error}");
                true
            }
        },
        input_desktop_name: session.input_desktop_name,
    })
}

/// Whether NVDA runs in this session, found as NVDA finds a running copy
/// of itself: its window of class `wxWindowClassNR` titled `NVDA`
/// (`nvda/source/nvda.pyw`, where a failed lookup is a copy not found, as
/// it is here).
#[must_use]
pub fn nvda_running() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    use windows::core::w;
    // SAFETY: both names are static wide strings.
    unsafe { FindWindowW(w!("wxWindowClassNR"), w!("NVDA")) }
        .is_ok_and(|window| !window.is_invalid())
}
