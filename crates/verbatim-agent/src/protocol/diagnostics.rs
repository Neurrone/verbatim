//! What a failure's evidence is made of: a process's threads and what they wait
//! for, and the machine's load.

use serde::{Deserialize, Serialize};

use super::reply::ProcessState;

/// One thread's wait chain, as [`Request::WaitChains`](super::request::Request::WaitChains) reports it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitChain {
    /// The window whose thread this is, when the chain was asked for a
    /// window; `None` for a process's thread.
    pub window: Option<u64>,
    /// The process the window belongs to, as Windows reports it, or the
    /// process asked for.
    pub pid: u32,
    /// The thread the chain starts at; 0 when none was found.
    pub thread: u32,
    /// The chain's nodes, starting at the thread itself: each thread waits
    /// on the object after it, and each object is owned by the thread
    /// after it. Windows reports at most 16.
    pub nodes: Vec<WaitNode>,
    /// Whether the chain loops back on itself: a deadlock.
    pub cycle: bool,
    /// Why the chain could not be read, such as access being denied to an
    /// elevated process's thread; `nodes` is then empty.
    pub error: Option<String>,
}

/// One node of a [`WaitChain`] (`WAITCHAIN_NODE_INFO`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitNode {
    /// What the node is.
    pub kind: WaitNodeKind,
    /// Its state.
    pub status: WaitNodeStatus,
    /// For a thread node, the thread.
    pub thread: Option<WaitThread>,
}

/// A thread in a [`WaitChain`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitThread {
    /// The OS process id of its process.
    pub pid: u32,
    /// Its OS thread id.
    pub thread: u32,
    /// Its process's executable file name; empty when it could not be read.
    pub image: String,
}

/// The kind of a [`WaitNode`] (`WCT_OBJECT_TYPE`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WaitNodeKind {
    /// A thread.
    Thread,
    /// A critical section.
    CriticalSection,
    /// A message sent to another thread's window (`SendMessage`).
    SendMessage,
    /// A mutex.
    Mutex,
    /// An ALPC call, a local RPC.
    Alpc,
    /// A COM call.
    Com,
    /// A COM activation.
    ComActivation,
    /// A wait on another thread's exit.
    ThreadWait,
    /// A wait on a process's exit.
    ProcessWait,
    /// Socket input or output.
    SocketIo,
    /// SMB input or output.
    SmbIo,
    /// An object Windows reports as of unknown kind.
    Unknown,
    /// A kind this vocabulary does not name, by its number.
    Other(i32),
}

/// The state of a [`WaitNode`] (`WCT_OBJECT_STATUS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WaitNodeStatus {
    /// Access to the object was denied.
    NoAccess,
    /// A thread that is running.
    Running,
    /// A thread that is blocked.
    Blocked,
    /// Only the owning process is known.
    PidOnly,
    /// Only the owning process is known, and it is the RPC subsystem.
    PidOnlyRpcss,
    /// A lock held by a thread.
    Owned,
    /// A lock no thread holds.
    NotOwned,
    /// A lock abandoned by a thread that ended holding it.
    Abandoned,
    /// Windows reports the state as unknown.
    Unknown,
    /// Windows reports an error for the object.
    Error,
    /// A state this vocabulary does not name, by its number.
    Other(i32),
}

/// What a launched process was doing, for
/// [`Request::ProcessDiagnostics`](super::request::Request::ProcessDiagnostics):
/// each part, or why it was not read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessDiagnostics {
    /// Whether it still runs, or its exit code.
    pub state: Result<ProcessState, String>,
    /// The processor time it has spent.
    pub processor: Result<ProcessorTime, String>,
    /// The full path of each module it has loaded, in load order.
    pub modules: Result<Vec<String>, String>,
    /// That the minidump was written, or why it was not.
    pub dump: Result<(), String>,
    /// How long the reading took, the minidump's writing included, in
    /// microseconds.
    pub elapsed_us: u64,
}

/// The processor time a process has spent, for [`ProcessDiagnostics`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessorTime {
    /// In user mode, in microseconds.
    pub user_us: u64,
    /// In kernel mode, in microseconds.
    pub kernel_us: u64,
}

/// The machine's load, for [`Request::RunnerLoad`]: each part, or why it
/// was not read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunnerLoad {
    /// The physical memory and commit in use.
    pub memory: Result<MemoryLoad, String>,
    /// Processor use over the interval, system-wide and by process.
    pub processor: Result<ProcessorLoad, String>,
    /// The disks' queue.
    pub disk: Result<DiskQueue, String>,
    /// Every running Windows service and the process it runs in, so a
    /// busy `svchost.exe` among [`ProcessorLoad::top`] is named by its
    /// services.
    pub services: Result<Vec<RunningService>, String>,
    /// How long the reading took, in microseconds.
    pub elapsed_us: u64,
}

/// A running Windows service, for [`RunnerLoad::services`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunningService {
    /// Its service name, such as `wuauserv`.
    pub name: String,
    /// The id of the process it runs in.
    pub pid: u32,
}

/// The machine's memory use, for [`RunnerLoad`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryLoad {
    /// The share of physical memory in use, in percent.
    pub load_percent: u32,
    /// Physical memory in all, in megabytes.
    pub total_mb: u64,
    /// Physical memory available, in megabytes.
    pub available_mb: u64,
    /// The commit limit, in megabytes.
    pub commit_limit_mb: u64,
    /// The commit available, in megabytes.
    pub commit_available_mb: u64,
}

/// Processor use over an interval, for [`RunnerLoad`]. Shares are of the
/// whole machine, every logical processor together, in tenths of a
/// percent, as Task Manager gives them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessorLoad {
    /// How long the interval was, in microseconds.
    pub interval_us: u64,
    /// The share of the machine's processor time spent busy.
    pub busy_tenths: u32,
    /// How many processes there were at the interval's end.
    pub processes: u32,
    /// The processes that spent the most processor time over the
    /// interval, the most first; the idle process left out.
    pub top: Vec<ProcessLoad>,
    /// Every `dwm.exe`, the Desktop Window Manager, one per session.
    pub dwm: Vec<ProcessLoad>,
}

/// One process's use, for [`ProcessorLoad`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessLoad {
    /// Its image name, such as `MsMpEng.exe`.
    pub name: String,
    /// Its process id.
    pub pid: u32,
    /// Its share of the machine's processor time over the interval.
    pub processor_tenths: u32,
    /// The processor time it has spent since it started, user and kernel
    /// together, in microseconds.
    pub processor_us: u64,
    /// Its working set, in kilobytes.
    pub working_set_kb: u64,
    /// How many threads it has.
    pub threads: u32,
}

/// The disks' queue over an interval, all physical disks together, for
/// [`RunnerLoad`], in hundredths of a request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskQueue {
    /// The requests waiting or in service at the interval's end.
    pub current_hundredths: u32,
    /// The average of the requests waiting or in service over the
    /// interval.
    pub average_hundredths: u32,
}
