//! The time limit of a call that an application holds, and when one ended at it.

use std::time::Duration;

use verbatim_uia::Uia;
use windows::Win32::UI::Accessibility::IUIAutomation2;
use windows::core::Interface as _;

/// The transaction timeout the tests of a held read set: the product's own, 10
/// seconds, is as long as a test may take. Shorter than the connection
/// timeout, so that the two are told apart.
pub const SHORT: Duration = Duration::from_secs(1);

/// A tick of the system clock, rounded up. Windows counts a wait in ticks, one of them
/// begun already as the wait starts, so a wait may end up to one short of its limit
/// ("Wait Functions",
/// <https://learn.microsoft.com/en-us/windows/win32/sync/wait-functions>).
const TICK: Duration = Duration::from_millis(16);

/// Checks that what took `took` ended at `limit`: at most a [`TICK`] before it, and
/// before twice it.
///
/// # Panics
///
/// When it did not.
#[track_caller]
pub fn ended_at(limit: Duration, took: Duration) {
    assert!(
        took + TICK >= limit && took < limit * 2,
        "ended after {took:?}, its limit {limit:?}"
    );
}

/// Sets the process's transaction timeout to [`SHORT`], as verbatim-uia's
/// first client set the product's.
///
/// # Panics
///
/// When there is no client, or it refuses.
#[expect(unsafe_code, reason = "the setting is a raw COM call")]
pub fn shorten_the_transaction_timeout() {
    let client = Uia::new().expect("a client");
    let client: IUIAutomation2 = client.client().cast().expect("IUIAutomation2");
    let short = u32::try_from(SHORT.as_millis()).expect("a short time");
    // SAFETY: a live client; the timeout is a plain integer.
    unsafe { client.SetTransactionTimeout(short) }.expect("the timeout is set");
}
