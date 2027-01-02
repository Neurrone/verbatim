//! `verbatim-agent`: the end-to-end suite's test agent.
//!
//! The suite drives the machine Verbatim runs on, this one over loopback
//! or another one, only through this agent. It runs inside the interactive user
//! session and does jobs a host-side E2E test cannot do any other way:
//!
//! - Manages processes on the suite's behalf — launching and killing
//!   Verbatim and target applications such as Notepad — which must happen
//!   inside the interactive session. `WinRM` and PowerShell Direct hand a
//!   process a non-interactive window station (the "session 0" problem),
//!   which can never host a screen reader test.
//! - Lets a launched application take the foreground as a user's launch
//!   would, without injecting anything, and waits for evidence on the
//!   desktop (windows appearing, closing, taking the foreground; processes
//!   exiting; files appearing; events set) rather than for time.
//! - Numbers every key it injects, so Verbatim can say when it has handled
//!   it (`verbatim_input::harness`).
//! - Tunnels a connection through to Verbatim's own control-plane named
//!   pipe, which deliberately never listens on the network itself:
//!   a Verbatim on another
//!   machine is driven by a client on that machine, and this agent is that
//!   client's only way in from the suite.
//!
//! [`protocol`] is the wire vocabulary; [`server::serve`] runs the TCP
//! accept loop. The crate is a lib, so tests (here and in the end-to-end
//! suite) can drive an agent in-process, plus a thin `verbatim-agent.exe`
//! binary that the suite's runs start.
//!
//! Tier: tool. The agent runs in the interactive session of the machine Verbatim runs on, and is the only externally reachable doorway into it. It has no authentication: whoever reaches its port can launch, crash and kill processes, read files and drive Verbatim as the signed-in user. It binds to loopback by default, and another bind address is given only on a network no one else shares, such as a VM's private virtual switch, an accepted risk. Stop it when the suite is done. Start reading at `protocol` and `server::serve`.
//!
//! - The agent's protocol is versioned apart from the control plane's, and `Hello` must come first and is refused on any version mismatch.
//! - A pid in the agent's protocol is a raw OS process id naming a process a test drives, not a `verbatim_model::Pid`.
//! - A process is killed, crashed or suspended only once a handle to it has shown it to be in the job of a program the agent launched (`process/launched.rs`), and through that handle or the one kept from its launch, never by image name. Any other is refused, since a pid may name another process by then. A process a connection holds still is resumed as the connection ends.

#![cfg_attr(test, allow(clippy::wildcard_enum_match_arm))]
// A test-only crate, which may panic as test code does.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::exit,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::map_err_ignore,
    clippy::panic,
    clippy::panic_in_result_fn,
    clippy::string_slice,
    clippy::unreachable,
    clippy::unwrap_in_result,
    clippy::unwrap_used,
    unsafe_code
)]
#![expect(
    clippy::disallowed_macros,
    reason = "a test tool on the agent's machine, whose log is its console and no process of Verbatim's"
)]

pub mod desktop;
mod diagnostics;
mod events;
mod evidence;
mod files;
mod focus;
mod jobs;
pub mod keys;
pub mod low;
mod notepad;
mod pace;
mod process;
pub mod protocol;
mod runner_load;
mod scenario_windows;
pub mod server;
pub mod session;
mod terminals;
#[cfg(test)]
mod test_window;
mod tunnel;
mod typing;
mod wait;
mod wait_chain;
