//! The readers' platform on Windows: `Platform` over `Recorded<Live>`. Every
//! composition, parse and classification is `Platform`'s; `Live` makes each
//! call and `Recorded` writes its lines.

use crate::{Charge, Leased, Live};
use verbatim_reader_rules::platform::{Platform, Runs};
use verbatim_recording::recorder::Recorder;
use verbatim_win32::threads::Sta;
use verbatim_windows_calls::api::{Held, Recorded};

/// A UI Automation element as a reader holds it: the live element with its
/// recording id.
pub type Element = Held<crate::Element>;

/// A UI Automation text range as a reader holds it.
pub type Range = Held<crate::Range>;

/// The APIs a reader calls on Windows, each call recorded.
pub type WinApis = Recorded<Live>;

/// The calls a reader makes on Windows, each recorded.
pub type WinPlatform = Platform<WinApis>;

/// A worker's platform on this thread, which `sta` says is in an apartment
/// of its own, with a client of its own, running its steps as `runs` says,
/// its counted calls made while `leased`'s lease is held, each recorded to
/// `recorder`. The thread's outgoing COM calls may be cancelled from
/// another thread from here on (`crate::reader::worker::cancel`).
///
/// # Errors
///
/// The COM error when cancellation cannot be enabled or the client cannot
/// be made.
pub fn worker(
    sta: Sta,
    runs: Runs,
    leased: Leased,
    recorder: &'static Recorder,
) -> windows::core::Result<WinPlatform> {
    verbatim_win32::cancel::enable_call_cancellation()?;
    let live = Live::new(Charge::Worker(sta, leased))?;
    Ok(Platform::new(Recorded::new(live, recorder), runs))
}

/// Ends a platform, giving back its thread's proof of the apartment.
#[must_use]
pub fn end(platform: WinPlatform) -> Charge {
    platform.end().into_api().end()
}

/// Ends an API, giving back its thread's proof of the apartment.
#[must_use]
pub fn end_api(api: WinApis) -> Charge {
    api.into_api().end()
}
#[cfg(test)]
mod tests;
