//! The readers' platform on Windows: `Platform` over `Recorded<Live>`
//! (`docs/design/recording.md`, "The replay build's amendment"). Every
//! composition, parse and classification is `Platform`'s; `Live` makes each
//! call and `Recorded` writes its lines.

use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::IUIAutomationElement;

use verbatim_live::Live;
use verbatim_model::peer::AppFailure;
use verbatim_reader_rules_rewrite::answers;
use verbatim_reader_rules_rewrite::platform::{Platform, Runs, Value};
use verbatim_recording::api::{Held, Recorded};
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
/// apartment, with a client of its own, running its steps as `runs` says.
///
/// # Errors
///
/// The COM error when the client cannot be made.
pub fn worker(mta: Mta, runs: Runs) -> windows::core::Result<WinPlatform> {
    let live = Live::new(mta)?;
    Ok(Platform::new(
        Recorded::new(live, verbatim_recording::recorder::get()),
        runs,
    ))
}

/// A platform on this thread, which `mta` says is in the apartment, on the
/// process's shared client `uia`, with empty call caches, as a callback's
/// and the root's are, so that no client is made per event. It runs every
/// step by calls and connects to no application anew.
#[must_use]
pub fn shared(mta: Mta, uia: Uia) -> WinPlatform {
    let live = Live::with_client(mta, uia);
    Platform::new(
        Recorded::new(live, verbatim_recording::recorder::get()),
        Runs::Listener,
    )
}

/// Ends a platform, giving back its thread's proof of the apartment.
#[must_use]
pub fn end(platform: WinPlatform) -> Mta {
    platform.end().into_api().end()
}

/// An event's sender, delivered to this thread, filled by a cache request of
/// `ids`, under the recording id its `callback` line gave it.
pub fn delivered(
    platform: &mut WinPlatform,
    sender: &IUIAutomationElement,
    ids: &[i32],
) -> Element {
    let api = platform.api();
    let live = api
        .live()
        .element(verbatim_uia::ById::delivered(sender.clone(), ids));
    api.delivered(live, verbatim_uia::delivered_sender())
}

/// A property's new value as a change event gives it, parsed from its raw
/// form by the shared parse (`answers::new_value`).
pub(crate) fn new_value(read: &VARIANT) -> Result<Value, AppFailure> {
    answers::new_value(&verbatim_uia::raw_variant(read))
}

#[cfg(test)]
mod tests;
