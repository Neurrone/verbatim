//! Agent protocol v0.
//!
//! Newline-delimited compact JSON over TCP, framed with
//! [`verbatim_control::protocol::write_message`] and
//! [`verbatim_control::protocol::read_message`] — the same wire convention
//! the control plane uses, reused rather than reinvented. The envelope
//! style mirrors the control protocol too: every [`Request`](request::Request) carries a
//! client-chosen correlation id in a [`RequestEnvelope`], and every
//! [`Frame`] answering one echoes that id.
//!
//! This is a deliberately separate vocabulary from
//! [`verbatim_control::protocol`]: the agent's pids are raw OS process ids
//! for test process management (Notepad, `verbatim.exe` itself), not
//! [`verbatim_model::Pid`]s naming an *observed* application in the
//! accessibility domain the control plane speaks about. Keeping the two
//! protocols and their pid types apart avoids conflating "the process this
//! test is driving" with "the process Verbatim is watching".

mod diagnostics;
mod reply;
mod request;
mod window;

pub use diagnostics::{
    DiskQueue, MemoryLoad, ProcessDiagnostics, ProcessLoad, ProcessorLoad, ProcessorTime,
    RunnerLoad, RunningService, WaitChain, WaitNode, WaitNodeKind, WaitNodeStatus, WaitThread,
};
pub use reply::{
    AbandonedWindows, EventOutcome, Frame, KillOutcome, KillReach, LaunchEnd, LaunchedProcessEnd,
    ProcessExit, ProcessInfo, ProcessState, ReplyPayload, SessionInfo,
};
pub use request::{AGENT_PROTOCOL_VERSION, KeysTo, Request, RequestEnvelope};
pub use window::{
    ForegroundInfo, ForegroundOutcome, MinimizeOutcome, NewWindow, TaskbarCommand, WindowCondition,
    WindowInfo,
};

/// How long the agent gives the taskbar to handle its Minimize All command
/// ([`Request::MinimizeAll`](request::Request::MinimizeAll)).
pub const TASKBAR_LIMIT: std::time::Duration = std::time::Duration::from_secs(5);

/// The longest [`Request::MinimizeAll`](request::Request::MinimizeAll) with `timeout` can take on the
/// agent's side: the taskbar's command, then the wait for every window to
/// be minimized and the wait for the desktop to take the foreground, each
/// up to `timeout`; a client reads the reply with a timeout derived from
/// it, so the reply always arrives.
#[must_use]
pub fn minimize_all_limit(timeout: std::time::Duration) -> std::time::Duration {
    TASKBAR_LIMIT.saturating_add(timeout.saturating_mul(2))
}

/// How long each wait of [`Request::SetForeground`](request::Request::SetForeground)
/// may last: for a window minimized to be minimized, for the switch away to end,
/// for one restored to be restored, and for the window to be in front. One that
/// ends unmet ends the request.
pub const SWITCH_WAIT_LIMIT: std::time::Duration = std::time::Duration::from_secs(5);

/// The longest [`Request::SetForeground`](request::Request::SetForeground) can
/// take on the agent's side: its waits, all four of them where the window is
/// first switched away from, `from_minimized`, and the last two otherwise. A
/// client reads the reply with a timeout derived from it.
#[must_use]
pub fn set_foreground_limit(from_minimized: bool) -> std::time::Duration {
    SWITCH_WAIT_LIMIT.saturating_mul(if from_minimized { 4 } else { 2 })
}

/// The default TCP port the agent listens on.
///
/// Deliberately not a port in the 47000s: on a real development machine, a
/// whole band around 47600 (47600, 47601, 47650, 47712, 47800, 47900 all
/// tried) refused every bind attempt with "address already in use", while
/// nothing owned any of those ports per `Get-NetTCPConnection` and none of
/// them appear in `netsh interface ipv4/ipv6 show excludedportrange` — an
/// invisible reservation, almost certainly security software, that
/// standard tooling cannot see or explain. Since this protocol's whole
/// purpose is talking to unpredictable machines and CI runners,
/// picking a default outside that band (44001, empirically clear on the
/// same machine) is cheaper than debugging invisible port policy on every
/// machine this ever runs on. Override with `--port` when even this one is
/// unavailable.
pub const DEFAULT_PORT: u16 = 44001;

#[cfg(test)]
mod tests;
