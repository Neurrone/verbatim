//! The readers' platform on Windows: `Platform` over `Recorded<Live>`
//! (`docs/design/recording.md`, "The replay build's amendment"). Every
//! composition, parse and classification is `Platform`'s; `Live` makes each
//! call and `Recorded` writes its lines.

use verbatim_live::{Charge, Leased, Live};
use verbatim_reader_rules_rewrite::platform::{Platform, Runs};
use verbatim_recording::api::{Held, Recorded};
use verbatim_recording::recorder::Recorder;
use verbatim_uia::Uia;
use verbatim_win32::threads::Mta;

/// A UI Automation element as a reader holds it: the live element with its
/// recording id.
pub type Element = Held<verbatim_live::Element>;

/// A UI Automation text range as a reader holds it.
pub type Range = Held<verbatim_live::Range>;

/// The APIs a reader calls on Windows, each call recorded.
pub type WinApis = Recorded<Live>;

/// The calls a reader makes on Windows, each recorded.
pub type WinPlatform = Platform<WinApis>;

/// A worker's platform on this thread, which `mta` says is in the
/// apartment, with a client of its own, running its steps as `runs` says,
/// its counted calls made while `leased`'s lease is held, each recorded to
/// `recorder`.
///
/// # Errors
///
/// The COM error when the client cannot be made.
pub fn worker(
    mta: Mta,
    runs: Runs,
    leased: Leased,
    recorder: &'static Recorder,
) -> windows::core::Result<WinPlatform> {
    let live = Live::new(mta, Charge::Worker(leased))?;
    Ok(Platform::new(Recorded::new(live, recorder), runs))
}

/// A platform on this thread, which `mta` says is in the apartment, on the
/// process's shared client `uia`, with empty call caches, as a callback's
/// and the hook thread's are, so that no client is made per event, its
/// counted calls charged to `charge`. It runs every step by calls and
/// connects to no application anew. Its calls are recorded to `recorder`.
#[must_use]
pub fn shared(mta: Mta, uia: Uia, charge: Charge, recorder: &'static Recorder) -> WinPlatform {
    let live = Live::with_client(mta, uia, charge);
    Platform::new(Recorded::new(live, recorder), Runs::Listener)
}

/// Ends a platform, giving back its thread's proof of the apartment.
#[must_use]
pub fn end(platform: WinPlatform) -> Mta {
    platform.end().into_api().end()
}

/// Ends an API, giving back its thread's proof of the apartment.
#[must_use]
pub fn end_api(api: WinApis) -> Mta {
    api.into_api().end()
}
#[cfg(test)]
mod tests;
