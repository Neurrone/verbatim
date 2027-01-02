//! `verbatim-agent.exe` — the end-to-end suite's test agent (see the
//! crate root doc for its role: process management plus a control-plane
//! tunnel, reachable over TCP).
//!
//! At startup, checks that its own window station is interactive and
//! exits with a one-line diagnosis if not: a screen reader test driven
//! from a non-interactive session (the classic "session 0" problem, the
//! way `WinRM` and PowerShell Direct start a process) can never work, so
//! failing fast with a clear reason beats a downstream timeout with no
//! explanation.
//!
//! A test, a capture or the command that runs them can end with a modifier key
//! still held, which then stays down for the whole desktop. So the agent
//! releases those it finds down as it starts, and, started by a command, as the
//! command ends it by closing its input.
//!
//! Output is plain text, one fact per line, matching `verbatim-inspect`'s
//! convention.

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

use std::net::TcpListener;
use std::process::ExitCode;

use clap::Parser;
use verbatim_agent::protocol::DEFAULT_PORT;
use verbatim_win32::keyboard::{KeyInput, is_down, send_all};

/// The end-to-end suite's test agent.
#[derive(Parser)]
#[command(
    name = "verbatim-agent",
    about = "The end-to-end suite's test agent: process management and a control-plane tunnel, reachable over TCP"
)]
struct Cli {
    /// TCP port to listen on.
    #[arg(long, default_value_t = DEFAULT_PORT)]
    port: u16,
    /// Address to bind, loopback by default. Another address exposes an
    /// agent with no authentication, which injects real input and launches
    /// programs, to that network, so it is given only on a network no one
    /// else shares.
    #[arg(long, default_value = "127.0.0.1")]
    bind_address: String,
    /// Overrides the control-plane pipe name this agent tunnels
    /// `OpenControlTunnel` requests to; tests point this at a pipe name
    /// distinct from the well-known one a real, already-running Verbatim
    /// instance uses.
    #[arg(long, default_value_t = verbatim_control::protocol::PIPE_NAME.to_owned())]
    pipe_name: String,
    /// Ends the agent once its standard input closes, which a command that
    /// started it closes to end it, the modifier keys released first.
    #[arg(long)]
    until_input_closes: bool,
}

/// The keys held with others, by virtual-key code and whether each is an
/// extended key: Shift, Control and Alt of each side, both Windows keys, and the
/// screen readers' own, Insert of each place and Caps Lock.
const MODIFIERS: [(u16, bool); 11] = [
    (0xA0, false),
    (0xA1, true),
    (0xA2, false),
    (0xA3, true),
    (0xA4, false),
    (0xA5, true),
    (0x5B, true),
    (0x5C, true),
    (0x2D, true),
    (0x2D, false),
    (0x14, false),
];

/// The releases of the [`MODIFIERS`] that `is_down` says are down.
fn releases(is_down: impl Fn(u16) -> bool) -> Vec<KeyInput> {
    let down = MODIFIERS.iter().filter(|(vk, _)| is_down(*vk));
    down.map(|&(vk, extended)| KeyInput::key(vk, Some(extended), true, 0))
        .collect()
}

/// Releases every modifier key that is down, whoever pressed it.
fn release_modifiers() {
    if let Err(error) = send_all(&releases(is_down)) {
        eprintln!("verbatim-agent: a modifier key may still be down: {error}");
    }
}

/// Ends the agent, its modifier keys released, once its standard input closes,
/// whatever its connections are waiting for meanwhile.
fn end_as_input_closes() {
    std::thread::spawn(|| {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
        release_modifiers();
        std::process::exit(0);
    });
}

fn main() -> ExitCode {
    init_tracing();
    let cli = Cli::parse();

    let info = match verbatim_agent::session::current() {
        Ok(info) => info,
        Err(error) => {
            eprintln!("verbatim-agent: could not determine session info: {error}");
            return ExitCode::FAILURE;
        }
    };
    if !info.interactive_window_station {
        eprintln!(
            "verbatim-agent: this process's window station is not interactive (session {}): a screen reader test can never work here. This usually means the agent was started from a non-interactive context such as WinRM or PowerShell Direct (the \"session 0\" problem) rather than the machine's interactive logon session.",
            info.session_id
        );
        return ExitCode::FAILURE;
    }

    let bind = format!("{}:{}", cli.bind_address, cli.port);
    let listener = match TcpListener::bind(&bind) {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!(
                "verbatim-agent: failed to bind {bind}: {error}. If nothing else on this machine is actually using port {}, some other policy (security software, a port reservation invisible to netstat and netsh's excluded-range queries) may be blocking it; retry with --port set to a different value.",
                cli.port
            );
            return ExitCode::FAILURE;
        }
    };

    release_modifiers();
    if cli.until_input_closes {
        end_as_input_closes();
    }

    println!("verbatim-agent: listening on {bind}");
    println!("verbatim-agent: session id {}", info.session_id);
    println!(
        "verbatim-agent: input desktop {}",
        info.input_desktop_name.as_deref().unwrap_or("(none)")
    );
    println!(
        "verbatim-agent: tunneling to control pipe {}",
        cli.pipe_name
    );

    verbatim_agent::server::serve(&listener, &cli.pipe_name);
    ExitCode::SUCCESS
}

/// Installs a tracing subscriber writing to standard error, so the agent's
/// own diagnostics (a window the taskbar's Minimize All left restored, a
/// failed request) are kept wherever its standard error goes. Respects
/// `RUST_LOG`, defaulting to `info`. A failed write is dropped rather than
/// reported, which would panic when standard error fails too.
fn init_tracing() {
    use tracing_subscriber::EnvFilter;

    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .log_internal_errors(false)
        .with_writer(std::io::stderr)
        .try_init();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only the modifiers that are down are released.
    #[test]
    fn a_modifier_left_down_is_released() {
        let released = |down: &[u16]| -> Vec<(u16, bool)> {
            let releases = releases(|vk| down.contains(&vk));
            releases.iter().map(|key| (key.vk, key.up)).collect()
        };
        assert_eq!(released(&[]), []);
        assert_eq!(released(&[0x41, 0xA4]), [(0xA4, true)]);
    }
}
