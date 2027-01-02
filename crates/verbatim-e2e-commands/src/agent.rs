//! The end-to-end agent a command starts for itself and ends when it
//! ends: `cargo xtask e2e`, `cargo xtask nvda` and
//! `cargo xtask trace scenario` run their scenarios and captures
//! through one, so no agent started by hand or by a script is left
//! listening. The agent is the command's child, inside its job
//! (`xtask/src/contain.rs`), so ending the command by any means ends it.

use std::fs;
use std::net::TcpStream;
use std::os::windows::io::AsRawHandle as _;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::WaitForSingleObject;
use xtask::target_dir;

/// Where the agent listens: the endpoint the end-to-end suite connects to.
pub const ENDPOINT: &str = "127.0.0.1:44001";

/// [`ENDPOINT`]'s port.
pub const PORT: u16 = 44_001;

/// How long the agent has to start listening: kept above the harness's
/// other hang bounds, since it follows the agent's build, and the first
/// start of a freshly written executable waits for the system to scan it.
const AGENT_START: Duration = Duration::from_secs(30);

/// How long the agent has to end by itself once its input closes, before it is
/// ended by its handle. It only releases the modifier keys and exits.
const AGENT_END: Duration = Duration::from_secs(5);

/// Builds the agent in `root`.
pub fn build(root: &Path) -> Result<(), String> {
    let status = Command::new(env!("CARGO"))
        .args(["build", "-p", "verbatim-agent"])
        .current_dir(root)
        .status()
        .map_err(|error| format!("could not run cargo build -p verbatim-agent: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("cargo build -p verbatim-agent failed ({status})"))
    }
}

/// The agent, started for the command and ended when dropped, by closing its
/// input, so that it releases the modifier keys a test left down first; the command's job
/// ends it on every other path, and the next agent's start releases them then.
pub struct Agent(Child);

impl Agent {
    /// Starts the agent the last [`build`] made, listening on loopback at
    /// `port` and logging to `logs`, and waits until it listens.
    pub fn start(root: &Path, logs: &Path, port: u16) -> Result<Self, String> {
        let endpoint = format!("127.0.0.1:{port}");
        if TcpStream::connect(&endpoint).is_ok() {
            return Err(format!(
                "something already listens on {endpoint}, such as an agent started by hand; end it first"
            ));
        }
        let log = |name: &str| {
            fs::File::create(logs.join(name)).map_or_else(|_| Stdio::null(), Stdio::from)
        };
        let executable = target_dir(root, std::env::var_os("CARGO_TARGET_DIR").as_deref())
            .join(r"debug\verbatim-agent.exe");
        let mut child = Command::new(executable)
            .args(["--bind-address", "127.0.0.1", "--port", &port.to_string()])
            .arg("--until-input-closes")
            .stdin(Stdio::piped())
            .stdout(log("agent.out.log"))
            .stderr(log("agent.err.log"))
            .spawn()
            .map_err(|error| format!("could not start the agent: {error}"))?;
        let deadline = Instant::now() + AGENT_START;
        // Listening is the evidence it is ready; its exit ends the wait.
        while TcpStream::connect(&endpoint).is_err() {
            if let Ok(Some(status)) = child.try_wait() {
                return Err(format!("the agent exited before listening ({status})"));
            }
            if Instant::now() > deadline {
                let _ = child.kill();
                return Err(format!("the agent did not listen within {AGENT_START:?}"));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(Self(child))
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        end(&mut self.0, AGENT_END);
    }
}

/// Closes the input of `child`, which ends it, and ends it by its handle when it
/// still runs after `limit`.
fn end(child: &mut Child, limit: Duration) {
    drop(child.stdin.take());
    let limit = u32::try_from(limit.as_millis()).unwrap_or(u32::MAX - 1);
    // SAFETY: the child's own handle, open while `child` is.
    let ended = unsafe { WaitForSingleObject(HANDLE(child.as_raw_handle()), limit) };
    if ended != WAIT_OBJECT_0 {
        let _ = child.kill();
    }
    let _ = child.wait();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every path out of a command that started the agent, a failed run and a
    /// panic included, drops it, and the drop ends that process: by its closed
    /// input, which leaves it the time to release its keys, and by its handle
    /// when it does not answer that.
    #[test]
    fn the_agent_ends_as_its_input_closes_or_by_its_handle() {
        let ended = |program: &str, arguments: &[&str], limit| {
            let mut child = Command::new(program)
                .args(arguments)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .spawn()
                .expect("a process that waits");
            end(&mut child, limit);
            let status = child.try_wait().expect("reads").expect("it has ended");
            status.success()
        };
        // `sort` reads its input to the end; `ping` never reads any.
        assert!(ended("sort", &[], AGENT_END), "it ended by itself");
        let waits = ["-n", "60", "127.0.0.1"];
        assert!(!ended("ping", &waits, Duration::ZERO), "it was ended");
    }
}
