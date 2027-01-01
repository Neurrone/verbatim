//! Verbatim's calls into Windows and applications: the API
//! traits at that boundary, recorded and replayed by construction
//! ([`api`]), and the values the calls carry and a recording keeps of them:
//! raw values ([`raw`]), strings from outside ([`utf16`]), an object's
//! recording id ([`object`]), the names of its processes and pipes ([`ids`]), blobs ([`blob`]), counts of calls ([`counts`]), an answer's JSON text
//! ([`json`]), why a call has no answer ([`failure`]), how each property is read plainly by the calls ([`property_rows`]) and a process's start ([`start`]), with the one rule for whether a process has ended ([`ended`]). Split out of
//! `verbatim-protocol` so that a change to the messages does not rebuild
//! what only makes calls. It holds no Windows code: the wrapper crates
//! implement its traits.
//!
//! Tier: vocabulary; among the workspace's crates it depends on `verbatim-model` alone. It has no thread of its own. `verbatim-reader-live`'s `Live` implements its traits over the wrapper crates, and `verbatim-recording-line`'s `line` frames its calls and values in a recording's lines. Start reading at `api.rs`: each API is declared once by the `api!` list there.
//!
//! - `api!` writes each trait, its call enum and its `Recorded` and `Replayed` implementations from one list, so no method can exist unrecorded or unreplayed. A list marked `passed` ([`api::passed`]) has the trait and its `Recorded` implementation alone, so replayed code that asks for it does not compile.
//! - A body that the live process and the replay share takes its API as `Witnessed`, which only `Recorded`, `Replayed` and the gate over one of them are, so Windows' own API does not compile there. Only the rule for a process's end ([`ended`]) is also asked with no recording (`verbatim_win32::run` and `verbatim_process::ExitRead`).
//! - The `api` module lives apart from the recorder because the readers' deciding layer, on a reducer's path, names it, and so it may reach no file, thread or clock.
//! - Each `Writes` method takes an `Only`, which only the `api` module makes, so no other code writes a call's lines.
//! - A thread's loop takes its inputs through its one `Turns` (`api/turn.rs`): a wait gives an `Untaken`, or in a reader also `Frames` or a `FailedWrite`, and opening it writes an input's line and lends the `Turn` whose times the steps are made at.
//! - A hand-off's line is written only by a `Turn`, or by a `Carrier` of the closed list in `api/carrier.rs`, whose kinds each say who holds one and how the replay treats its lines. A `Stamped` is made only by those two and by `ReplayedTurns`.
//! - `Missed`'s field is private, so only `Replayed` and `ReplayedTurns` make one; a caller passes it on into a miss variant of its own result, never a default that looks valid. A handler that takes every error alike can still drop one, so the scenario replay's source lists each miss as it is made.
//! - Only the readers' gate, in their `Platform`, makes a `CallError::Refused`; no wrapper does, so no code is compared to learn that a gate refused. The error type lives here because a logic crate reaches no Windows binding.
//! - `api::desk`, behind `test-support`, is the one desktop that a test scripts in place of Windows' windows and processes: it fails the test that asks it what no test said.
//! - `UiaCacheApi` is apart from `UiaApi`, so code bound by it alone can make no call into an application. `Ia2Api` takes an `I2` only, which only `MsaaApi::ia2_of` gives, as NVDA's `QueryService` does (`nvda/source/IAccessibleHandler/__init__.py`).
//! - Every API's arguments are typed, so no call takes a value Windows would read otherwise. The live implementation holds Windows' numbers for these types, but for what our code names of UI Automation's, MSAA's and the `WinEvent`s, which [`api::uia::numbers`] and [`api::msaa::numbers`] write once, held to Windows' own as the wrapper crates compile.
//! - A handler's id is minted before its registration call, and that call's line holds it, so Windows may invoke it before the call returns: a `delivered` line names what a line before it gave, whether or not the call was answered.

#![forbid(unsafe_code)]
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::todo,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]

pub mod api;
pub mod blob;
pub mod counts;
pub mod ended;
pub mod failure;
pub mod gone;
pub mod ids;
pub mod json;
pub mod object;
pub mod property_rows;
pub mod raw;
pub mod start;
pub mod utf16;
