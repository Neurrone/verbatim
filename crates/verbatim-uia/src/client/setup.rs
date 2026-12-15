//! The process's first client: the multithreaded apartment held for it, and the
//! timeouts it sets.

use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, CoalesceEventsOptions_Enabled, ConnectionRecoveryBehaviorOptions_Enabled,
    IUIAutomation, IUIAutomation2, IUIAutomation6,
};
use windows::core::Interface;

use super::{UIA_CONNECTION_TIMEOUT, UIA_TRANSACTION_TIMEOUT};
use crate::com::init_mta;

/// UIA's first-time setup in this process: not done, or done with the
/// process's hold on the multithreaded apartment that keeps it
/// ([`ensure_ready`], [`release_mta_usage`]).
enum Setup {
    /// No thread has finished the setup, or the hold was given back.
    NotDone,
    /// The setup has finished, and the apartment is held by this cookie.
    Done {
        /// The cookie `CoIncrementMTAUsage` returned, as its pointer's
        /// address, given back once by [`release_mta_usage`].
        mta_usage: usize,
    },
}

/// The process's UIA setup; its lock is held while the setup runs, so no
/// other thread uses UIA until it has finished.
static SETUP: verbatim_win32::held_locks::CheckedLock<Setup> =
    verbatim_win32::held_locks::CheckedLock::new(Setup::NotDone);

/// Gives back the process's hold on COM's multithreaded apartment, which
/// the first use of UIA took so the apartment, and UIA's setup with it,
/// outlives whichever thread happens to be in it. For a process that has
/// finished with UIA for good, such as an outpost shutting down: once
/// every thread has left the apartment ([`crate::leave_mta`]), COM tears
/// it down. The process's registering thread, which every
/// [`crate::Registration`] is made on, is ended first, removing what its
/// client registered and leaving the apartment: the effect is
/// process-wide, so every registration still open in the process, whoever
/// holds it, hears nothing more from then on. A later use of UIA sets it
/// up again. Does nothing when UIA was never used.
pub fn release_mta_usage() {
    crate::subscribe::end_registering_thread();
    let mut setup = SETUP.lock();
    if let Setup::Done { mta_usage } = std::mem::replace(&mut *setup, Setup::NotDone) {
        give_back_mta_usage(mta_usage);
    }
}

/// Gives back the hold on the multithreaded apartment whose cookie is
/// `cookie`.
fn give_back_mta_usage(cookie: usize) {
    // SAFETY: a cookie `CoIncrementMTAUsage` returned, given back once:
    // its one holder, a `Setup::Done` or a setup that failed, gives it up
    // here.
    let _ = unsafe {
        windows::Win32::System::Com::CoDecrementMTAUsage(
            windows::Win32::System::Com::CO_MTA_USAGE_COOKIE(
                std::ptr::with_exposed_provenance_mut(cookie),
            ),
        )
    };
}

/// Finishes UIA's first-time setup in this process before this thread uses
/// UIA, doing it if no thread has: a client is created and a cache request
/// built from it while holding [`SETUP`], so no other thread uses UIA
/// until the setup has finished. The setup runs on a thread of its own,
/// which leaves COM when it is done, so a thread that only probes never
/// joins COM's multithreaded apartment: one that did, once the probe called
/// for the setup, made the test process crash on exit on GitHub's runner.
/// The setup lasts only as long as the apartment, so the apartment is kept
/// for the life of the process (`CoIncrementMTAUsage`) rather than by
/// whichever thread happens to be in it. Every use of UIA in the crate
/// calls this first, the provider probe included, because while one
/// thread is still setting UIA up, another thread's `CreateCacheRequest`
/// fails (`books/dev/src/reference/uia-bugs.md`, "A cache request fails while UIA's
/// first-time setup runs on another thread"), and an outpost starts
/// several UIA threads at once.
///
/// # Errors
///
/// Returns the COM error if the apartment, the first client, or its cache
/// request cannot be set up; the hold a failed setup took is given back,
/// and the next call tries again.
#[expect(
    clippy::map_err_ignore,
    reason = "the setup thread's panic payload was already printed by the panic hook; the join's error says only that it panicked"
)]
pub(crate) fn ensure_ready() -> windows::core::Result<()> {
    let mut setup = SETUP.lock();
    if matches!(*setup, Setup::NotDone) {
        let thread = std::thread::Builder::new()
            .name("verbatim-uia-setup".to_owned())
            .spawn(|| -> windows::core::Result<usize> {
                // SAFETY: keeps the apartment alive until the cookie is
                // given back, by `release_mta_usage` or below.
                let cookie = unsafe { windows::Win32::System::Com::CoIncrementMTAUsage() }?;
                let mta_usage = cookie.0.expose_provenance();
                let result = init_mta().and_then(|()| {
                    let result = first_client();
                    // SAFETY: balances this thread's `init_mta`.
                    unsafe { windows::Win32::System::Com::CoUninitialize() };
                    result
                });
                if let Err(error) = result {
                    give_back_mta_usage(mta_usage);
                    return Err(error);
                }
                Ok(mta_usage)
            })
            .map_err(|error| {
                windows::core::Error::new(windows::Win32::Foundation::E_FAIL, error.to_string())
            })?;
        let mta_usage = thread
            .join()
            .map_err(|_| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))??;
        *setup = Setup::Done { mta_usage };
    }
    Ok(())
}

/// The setup's own client, on a thread in the multithreaded apartment:
/// configured as every other client is, though it lives only for the
/// setup; the process's timeouts are set through it, once, before any
/// other client exists; and a cache request built from it, which finishes
/// UIA's setup. The client is released before this returns.
fn first_client() -> windows::core::Result<()> {
    // SAFETY: as in `create_client`.
    let client: IUIAutomation =
        unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)? };
    enable_recovery_and_coalescing(&client.cast::<IUIAutomation6>()?)?;
    // CUIAutomation8 objects implement IUIAutomation2.
    set_process_timeouts(&client.cast::<IUIAutomation2>()?)?;
    // SAFETY: a local call on the client just created.
    unsafe { client.CreateCacheRequest() }.map(drop)
}

/// Creates a UIA client on this thread, in the multithreaded apartment,
/// once UIA's first-time setup has finished ([`ensure_ready`]), which set
/// the process's timeouts ([`UIA_CONNECTION_TIMEOUT`], [`UIA_TRANSACTION_TIMEOUT`]),
/// with its proxies told not to
/// raise the events Verbatim handles from `WinEvent`s
/// ([`crate::proxy::ignore_win_events`]). Nothing here changes the
/// timeouts, which belong to the process: a test that shortens them keeps
/// its setting while other threads create clients.
///
/// # Errors
///
/// Returns the COM error if the setup, the client, or its proxy mapping
/// fails.
pub(crate) fn create_client() -> windows::core::Result<IUIAutomation> {
    ensure_ready()?;
    init_mta()?;
    // SAFETY: CUIAutomation8 is a registered in-process COM server; the
    // requested interface matches the class. CUIAutomation8 rather than
    // the older CUIAutomation coclass because only the former's objects
    // implement the newer client interfaces — IUIAutomation5's
    // notification-event registration in particular, where querying a
    // plain CUIAutomation object fails with E_NOINTERFACE (observed
    // live; NVDA likewise creates CUIAutomation8).
    let client: IUIAutomation =
        unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)? };
    enable_recovery_and_coalescing(&client.cast::<IUIAutomation6>()?)?;
    crate::proxy::ignore_win_events(&client)?;
    Ok(client)
}

/// Turns on the two `IUIAutomation6` behaviors NVDA enables on its client
/// whenever Windows has them (Windows 10 1809 and later, so always on
/// Verbatim's Windows 11 24H2): event coalescing, where UIA drops an event
/// that duplicates one still waiting to be delivered to this client, so a
/// burst of identical events from one element reaches the handler once;
/// and connection recovery, where UIA adjusts its waits for a provider
/// that has stopped responding and reconnects when it answers again.
/// Both are local settings of the client object.
fn enable_recovery_and_coalescing(client: &IUIAutomation6) -> windows::core::Result<()> {
    // SAFETY: `client` is a live IUIAutomation6; the option is a plain
    // value.
    unsafe { client.SetCoalesceEvents(CoalesceEventsOptions_Enabled) }?;
    // SAFETY: as above.
    unsafe { client.SetConnectionRecoveryBehavior(ConnectionRecoveryBehaviorOptions_Enabled) }
}

/// Sets the process's connection and transaction timeouts to
/// [`UIA_CONNECTION_TIMEOUT`] and [`UIA_TRANSACTION_TIMEOUT`] through `client`:
/// process-wide settings, though made
/// through a client (`books/dev/src/reference/uia-bugs.md`, "The connection timeout applies
/// to the whole process").
fn set_process_timeouts(client: &IUIAutomation2) -> windows::core::Result<()> {
    let milliseconds =
        |timeout: std::time::Duration| u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
    // SAFETY: `client` is a live IUIAutomation2; each timeout is a plain
    // integer.
    unsafe { client.SetConnectionTimeout(milliseconds(UIA_CONNECTION_TIMEOUT)) }?;
    // SAFETY: as above.
    unsafe { client.SetTransactionTimeout(milliseconds(UIA_TRANSACTION_TIMEOUT)) }
}
