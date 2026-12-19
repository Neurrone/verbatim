//! `verbatim-agent`: the end-to-end suite's test agent.
//!
//! The suite drives the machine Verbatim runs on, this one over loopback
//! or another one (`books/dev/src/how-to/e2e.md`, "Running against another machine"), only through this agent. It runs inside the interactive user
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
//! - Records the desktop for the scenarios' videos, as `verbatim-agent
//!   capture-desktop` ([`capture`]), which the agent launches as it launches
//!   any program.
//! - Numbers every key it injects, so Verbatim can say when it has handled
//!   it (`verbatim_input::harness`).
//! - Tunnels a connection through to Verbatim's own control-plane named
//!   pipe, which deliberately never listens on the network itself
//!   (decision D8; `books/dev/src/explanation/architecture.md`, "Standing rules without a number"): a Verbatim on another
//!   machine is driven by a client on that machine, and this agent is that
//!   client's only way in from the suite.
//!
//! [`protocol`] is the wire vocabulary; [`server::serve`] runs the TCP
//! accept loop. The crate is a lib, so tests (here and in the M2 E2E
//! suite) can drive an agent in-process, plus a thin `verbatim-agent.exe`
//! binary that the suite's runs start.
//!
//! Tier: tool. The agent runs in the interactive session of the machine Verbatim runs on, and is the only externally reachable doorway into it. It has no authentication: whoever reaches its port can launch and kill processes, read files and drive Verbatim as the signed-in user. It binds to loopback by default, and another bind address is given only on a network no one else shares, such as a VM's private virtual switch, an accepted risk. Stop it when the suite is done. Start reading at `protocol` and `server::serve`.
//!
//! - The agent's protocol is versioned apart from the control plane's, and `Hello` must come first and is refused on any version mismatch.
//! - A pid in the agent's protocol is a raw OS process id naming a process a test drives, not a `verbatim_model::Pid`.
//! - A process is ended only through the handles kept from its launch, never by image name, and a pid the agent holds no launch for is reported exited and never opened, since it may name another process by then.

// A test-only crate, which may panic as test code does
// (`docs/design/lints-and-unsafe.md`, section 1).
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

pub mod capture;
mod clock;
pub mod desktop;
mod diagnostics;
mod events;
mod evidence;
mod files;
mod focus;
mod jobs;
mod keys;
mod notepad;
mod pace;
mod process;
pub mod protocol;
mod runner_load;
mod scenario_windows;
pub mod server;
pub mod session;
mod terminals;
mod tunnel;
mod typing;
mod wait;
mod wait_chain;
