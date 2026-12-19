//! What a window that does not respond is waiting for, thread by thread.

use verbatim_agent::protocol::{
    ForegroundInfo, WaitChain, WaitNode, WaitNodeKind, WaitNodeStatus, WindowInfo,
};

use super::dumps::ToDump;
use super::{NOT_RESPONDING_WAIT_CHAINS_FILE_NAME, ScenarioRun};
use crate::agent_client::AgentClient;

impl ScenarioRun {
    /// For a body that failed after Verbatim played the
    /// application-not-responding sound, records at once, while the
    /// application may still hang, the wait chain of the thread of every
    /// window the desktop reports as not responding, and of the foreground
    /// window's (`Request::WaitChains`), so the failure names what the
    /// application waited on; written to the artifacts as
    /// `not-responding-wait-chains.txt`. A wait chain names no function,
    /// and a chain ending in a call into another process, such as a COM
    /// call, names nothing past it, while a minidump holds every thread's
    /// stack; so it also notes which processes [`ScenarioRun::record_dumps`]
    /// dumps once the machine's load is read: Verbatim when one of those
    /// windows is its own, and every other process owning a window
    /// reported as not responding ([`not_responding_processes`]). Returns
    /// a note for the failure's message, or `None` when the sound was not
    /// heard.
    pub fn record_not_responding_wait_chains(&mut self) -> Option<String> {
        if self.is_nvda_run() || !self.speech.not_responding_heard() {
            return None;
        }
        let verbatim = self.verbatim_pid();
        let (chains, verbatim_s, others) = match self.agent.foreground_info() {
            Ok(desktop) => (
                not_responding_wait_chains(&mut self.agent, &desktop),
                verbatim.is_some_and(|pid| owns_a_chain_window(&desktop, pid)),
                not_responding_processes(&desktop, verbatim),
            ),
            Err(error) => (
                vec![format!("the desktop could not be read: {error}")],
                false,
                Vec::new(),
            ),
        };
        let note = format!(
            "Verbatim played the application-not-responding sound; what the windows not responding, and the foreground window, waited on when the body failed ({NOT_RESPONDING_WAIT_CHAINS_FILE_NAME}):\n{}",
            chains.join("\n")
        );
        self.not_responding_chains = Some(chains);
        self.to_dump = ToDump { verbatim_s, others };
        Some(note)
    }
}

/// When a window wait ran out with `desktop` as it ended: the wait chain of
/// the thread owning `window`, the launched window when it opened but did
/// not take the foreground, then of the thread owning each window `desktop`
/// reports as not responding, and of the threads of `pid`, the process
/// launched to open the window (`Request::WaitChains`), each on one line
/// ([`describe_wait_chain`]); one line saying why when they could not be
/// read.
pub(super) fn window_wait_chains(
    agent: &mut AgentClient,
    desktop: &ForegroundInfo,
    window: Option<u64>,
    pid: u32,
) -> Vec<String> {
    let mut windows: Vec<u64> = window.into_iter().collect();
    for window in desktop.foreground.iter().chain(&desktop.windows) {
        if window.hung && !windows.contains(&window.window) {
            windows.push(window.window);
        }
    }
    match agent.wait_chains(windows, vec![pid]) {
        Ok(chains) => chains.iter().map(describe_wait_chain).collect(),
        Err(error) => vec![format!("the wait chains could not be read: {error}")],
    }
}

/// The windows of `desktop` whose threads' wait chains are read after the
/// application-not-responding sound: each window reported as not
/// responding, once, then the foreground window when it is not one of
/// them; and whether any is reported as not responding.
pub(super) fn chain_windows(desktop: &ForegroundInfo) -> (Vec<&WindowInfo>, bool) {
    let mut windows: Vec<&WindowInfo> = Vec::new();
    for window in desktop.foreground.iter().chain(&desktop.windows) {
        if window.hung && windows.iter().all(|listed| listed.window != window.window) {
            windows.push(window);
        }
    }
    let any_hung = !windows.is_empty();
    if let Some(foreground) = &desktop.foreground
        && windows
            .iter()
            .all(|listed| listed.window != foreground.window)
    {
        windows.push(foreground);
    }
    (windows, any_hung)
}

/// Whether process `pid` owns one of [`chain_windows`]' windows of
/// `desktop`: with Verbatim's pid, whether the window Verbatim may have
/// called not responding is its own, so that Verbatim, and never another
/// application, is dumped. The foreground window counts though Windows
/// does not report it as not responding, because Verbatim's own test of a
/// window answers sooner than the five seconds Windows waits.
pub(super) fn owns_a_chain_window(desktop: &ForegroundInfo, pid: u32) -> bool {
    chain_windows(desktop)
        .0
        .iter()
        .any(|window| window.pid == pid)
}

/// The processes, other than `verbatim`, Verbatim's when it runs, that own
/// a window `desktop` reports as not responding, each once, in the order
/// [`chain_windows`] gives their windows: the applications dumped after
/// the application-not-responding sound beside their wait chains. A
/// responding foreground window's process is not one, unlike for
/// Verbatim ([`owns_a_chain_window`]), since nothing says it hung.
pub(super) fn not_responding_processes(
    desktop: &ForegroundInfo,
    verbatim: Option<u32>,
) -> Vec<u32> {
    let mut pids = Vec::new();
    for window in chain_windows(desktop).0 {
        if window.hung && Some(window.pid) != verbatim && !pids.contains(&window.pid) {
            pids.push(window.pid);
        }
    }
    pids
}

/// With `desktop` as the body failed: the wait chain of the thread owning
/// each window `desktop` reports as not responding, then of the
/// foreground window's, when it is not one of them, each on one line
/// ([`describe_wait_chain`]); one line saying why when they could not be
/// read, and one saying so when no window is not responding.
fn not_responding_wait_chains(agent: &mut AgentClient, desktop: &ForegroundInfo) -> Vec<String> {
    let (windows, any_hung) = chain_windows(desktop);
    let mut lines = Vec::new();
    if !any_hung {
        lines.push("no window was reported as not responding".to_owned());
    }
    let windows = windows.iter().map(|window| window.window).collect();
    match agent.wait_chains(windows, Vec::new()) {
        Ok(chains) => lines.extend(chains.iter().map(describe_wait_chain)),
        Err(error) => lines.push(format!("the wait chains could not be read: {error}")),
    }
    lines
}

/// `chain` as one line: whose thread it is, then each node in order, then
/// whether it is a cycle; or why it could not be read.
fn describe_wait_chain(chain: &WaitChain) -> String {
    let subject = match (chain.window, chain.thread) {
        (Some(window), 0) => format!("window {window:#x} (pid {})", chain.pid),
        (Some(window), thread) => {
            format!("window {window:#x} (pid {}), thread {thread}", chain.pid)
        }
        (None, 0) => format!("pid {}", chain.pid),
        (None, thread) => format!("pid {}, thread {thread}", chain.pid),
    };
    if let Some(error) = &chain.error {
        return format!("{subject}: could not be read: {error}");
    }
    let nodes: Vec<String> = chain.nodes.iter().map(describe_wait_node).collect();
    let cycle = if chain.cycle {
        "a cycle, so a deadlock"
    } else {
        "no cycle"
    };
    format!("{subject}: {}; {cycle}", nodes.join("; "))
}

/// One node of a wait chain: its kind, the thread for a thread node, and
/// its state.
fn describe_wait_node(node: &WaitNode) -> String {
    let kind = match (node.kind, &node.thread) {
        (WaitNodeKind::Thread, Some(thread)) if thread.image.is_empty() => {
            format!("thread {} of pid {}", thread.thread, thread.pid)
        }
        (WaitNodeKind::Thread, Some(thread)) => format!(
            "thread {} of {} pid {}",
            thread.thread, thread.image, thread.pid
        ),
        (WaitNodeKind::Thread, None) => "thread".to_owned(),
        (WaitNodeKind::CriticalSection, _) => "critical section".to_owned(),
        (WaitNodeKind::SendMessage, _) => "send message".to_owned(),
        (WaitNodeKind::Mutex, _) => "mutex".to_owned(),
        (WaitNodeKind::Alpc, _) => "ALPC".to_owned(),
        (WaitNodeKind::Com, _) => "COM".to_owned(),
        (WaitNodeKind::ComActivation, _) => "COM activation".to_owned(),
        (WaitNodeKind::ThreadWait, _) => "thread wait".to_owned(),
        (WaitNodeKind::ProcessWait, _) => "process wait".to_owned(),
        (WaitNodeKind::SocketIo, _) => "socket".to_owned(),
        (WaitNodeKind::SmbIo, _) => "SMB".to_owned(),
        (WaitNodeKind::Unknown, _) => "unknown".to_owned(),
        (WaitNodeKind::Other(number), _) => format!("type {number}"),
    };
    let status = match node.status {
        WaitNodeStatus::NoAccess => "no access".to_owned(),
        WaitNodeStatus::Running => "running".to_owned(),
        WaitNodeStatus::Blocked => "blocked".to_owned(),
        WaitNodeStatus::PidOnly => "owner's process only".to_owned(),
        WaitNodeStatus::PidOnlyRpcss => "owner's process only, the RPC subsystem".to_owned(),
        WaitNodeStatus::Owned => "owned".to_owned(),
        WaitNodeStatus::NotOwned => "not owned".to_owned(),
        WaitNodeStatus::Abandoned => "abandoned".to_owned(),
        WaitNodeStatus::Unknown => "unknown".to_owned(),
        WaitNodeStatus::Error => "error".to_owned(),
        WaitNodeStatus::Other(number) => format!("status {number}"),
    };
    format!("{kind} ({status})")
}

#[cfg(test)]
mod tests {
    use verbatim_agent::protocol::WaitThread;

    use super::*;

    /// A window's wait chain is one line naming the window and its thread,
    /// then each node with its state, a thread with its process, and
    /// whether it loops; a process's thread whose chain could not be read
    /// says why.
    #[test]
    fn wait_chains_are_described_node_by_node() {
        let thread = |pid: u32, thread: u32, image: &str| WaitNode {
            kind: WaitNodeKind::Thread,
            status: WaitNodeStatus::Blocked,
            thread: Some(WaitThread {
                pid,
                thread,
                image: image.to_owned(),
            }),
        };
        let object = |kind: WaitNodeKind, status: WaitNodeStatus| WaitNode {
            kind,
            status,
            thread: None,
        };
        let hung = WaitChain {
            window: Some(0x0004_0a2e),
            pid: 14224,
            thread: 5016,
            nodes: vec![
                thread(9120, 5016, "conhost.exe"),
                object(WaitNodeKind::SendMessage, WaitNodeStatus::Blocked),
                thread(4410, 812, "explorer.exe"),
                object(WaitNodeKind::Alpc, WaitNodeStatus::PidOnly),
                thread(6000, 77, ""),
            ],
            cycle: true,
            error: None,
        };
        let denied = WaitChain {
            window: None,
            pid: 14224,
            thread: 7000,
            nodes: Vec::new(),
            cycle: false,
            error: Some("Access is denied. (0x80070005)".to_owned()),
        };
        assert_eq!(
            describe_wait_chain(&hung),
            "window 0x40a2e (pid 14224), thread 5016: thread 5016 of conhost.exe pid 9120 (blocked); send message (blocked); thread 812 of explorer.exe pid 4410 (blocked); ALPC (owner's process only); thread 77 of pid 6000 (blocked); a cycle, so a deadlock"
        );
        assert_eq!(
            describe_wait_chain(&denied),
            "pid 14224, thread 7000: could not be read: Access is denied. (0x80070005)"
        );
    }
}
