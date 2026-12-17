//! What Core's state is told as: its focus, its requests, its programs and
//! their outposts, and a dumped node.

use serde::{Deserialize, Serialize};
use verbatim_model::{NodeDetails, NodeSnapshot, Pid, Role, StateSet, TreeNode};
use verbatim_protocol::peer::{Id, ProcessRun};

use super::FieldRead;

/// The old app's answer to [`Request::DumpFocus`](super::Request::DumpFocus), in version 5's shape,
/// which it keeps until it is deleted: its focus, ancestors and navigator
/// object as snapshots.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SnapshotFocus {
    /// The focused object, if Core knows one.
    pub focus: Option<NodeSnapshot>,
    /// The focus's ancestors, outermost first.
    pub ancestors: Vec<NodeSnapshot>,
    /// The navigator object, if there is one.
    pub navigator: Option<NodeSnapshot>,
}

/// Core's focus and what it is doing, for [`Request::DumpFocus`](super::Request::DumpFocus). The
/// navigator is the committed focus until object navigation is built.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FocusReport {
    /// The committed focus.
    pub focus: CommittedFocus,
    /// The queue's entries, the front first, then its paused jobs, the
    /// first to resume first, then those waiting.
    pub pending: Vec<PendingEntry>,
    /// The request the front entry awaits, if any.
    pub asked: Option<AskedRequest>,
    /// How many ids Core holds of each reader's objects.
    pub held: Vec<HeldIds>,
}

/// The committed focus.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum CommittedFocus {
    /// None is committed yet.
    None,
    /// One is committed, and its reader runs.
    Live {
        /// The commit's number.
        commit: u64,
        /// The focus and its ancestors.
        ancestry: FocusAncestry,
    },
    /// Its reader ended: what was known of it is kept.
    Detached {
        /// The commit's number.
        commit: u64,
        /// The focus and its ancestors.
        ancestry: FocusAncestry,
    },
}

/// The focus and its ancestors.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FocusAncestry {
    /// The focus.
    pub focus: FocusEntry,
    /// Its ancestors, nearest first, as Core holds them.
    pub ancestors: Vec<AncestryEntry>,
}

/// What Core read of the focus, its value beside the fields every entry
/// has, in one JSON object.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FocusEntry {
    /// What every entry of the ancestry has.
    #[serde(flatten)]
    pub entry: AncestryEntry,
    /// Its value's read.
    pub value: FieldRead<String>,
}

/// What Core read of one control of the focus ancestry. An ancestor is
/// reported without its value, which
/// [`Request::DumpTree`](super::Request::DumpTree) reads.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AncestryEntry {
    /// Its role's read.
    pub role: FieldRead<Role>,
    /// Its name's read.
    pub name: FieldRead<String>,
    /// Its states' read.
    pub states: FieldRead<StateSet>,
    /// Its window's handle.
    pub window: u64,
    /// The process serving its window.
    pub served_by: ServedBy,
    /// Its program's name.
    pub app: App,
}

/// The process serving a window.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ServedBy {
    /// This run of a process.
    Process {
        /// Its process id.
        pid: Pid,
        /// When it was created, as [`Program::created_ms`] gives it.
        created_ms: u64,
    },
    /// A process Windows lets no one open, so its creation time is not
    /// known.
    Unopenable(Pid),
    /// It cannot be read.
    Unreadable,
    /// No program serves it: it is read as NVDA's plain `Window`, as the
    /// desktop window and a ghost are.
    Plain,
}

/// A program's name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum App {
    /// Its executable's name.
    Read(String),
    /// None was read.
    NotRead,
}

/// One entry of Core's queue.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingEntry {
    /// Its job.
    pub job: String,
    /// Where its job waits, once it has started and waited.
    pub waits: Option<WaitsAt>,
}

/// The line of code where a job waits.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitsAt {
    /// The source file.
    pub file: String,
    /// The line, counted from 1.
    pub line: u32,
    /// The column, counted from 1.
    pub column: u32,
}

/// The request the front entry awaits.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskedRequest {
    /// Its number.
    pub number: u64,
    /// The process it is about, if known.
    pub program: Option<Pid>,
    /// When Core stops waiting for it, in milliseconds on the run's clock;
    /// `None` for one that lasts.
    pub due_ms: Option<u64>,
}

/// The ids Core holds of one reader's objects.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldIds {
    /// The reader's generation.
    pub reader: u64,
    /// The ids, in order.
    pub ids: Vec<Id>,
}

/// A status snapshot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StatusInfo {
    /// Core's process id.
    pub pid: Pid,
    /// Verbatim's version string.
    pub version: String,
    /// Active synthesizer id, when speech is up.
    pub active_synth: Option<String>,
    /// One entry per live outpost.
    pub outposts: Vec<OutpostStatus>,
    /// Whether Verbatim is ready for input: its GUI can act on gestures,
    /// the focus listener is running, the outpost reading Verbatim's own
    /// windows and the spare outposts are ready, and Core knows the
    /// current focus, if any window
    /// has the foreground. A client that acts right after connecting
    /// waits for this rather than for a fixed time.
    pub ready: bool,
}

/// Status of one outpost.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutpostStatus {
    /// The program the outpost reads.
    pub program: Program,
    /// Its state, with what is valid in it.
    pub state: OutpostState,
}

/// One run of a program: its process id, and its creation time, which
/// tells it from a later process Windows gives the same id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Program {
    /// Its process id.
    pub pid: Pid,
    /// When it was created, in milliseconds since 1 January 1601, Windows'
    /// own epoch, so that every creation time Windows gives has one.
    pub created_ms: u64,
}

impl Program {
    /// The run `run` names, its creation time turned from Windows' count of
    /// 100-nanosecond intervals to milliseconds.
    #[must_use]
    pub const fn of(run: ProcessRun) -> Self {
        Self {
            pid: run.pid,
            created_ms: run.created / 10_000,
        }
    }
}

/// The state of one outpost.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OutpostState {
    /// Started, not yet ready: its process, once launched.
    Starting {
        /// The outpost's process id, once launched.
        outpost: Option<Pid>,
    },
    /// Ready and reading.
    Ready {
        /// The outpost's process id.
        outpost: Pid,
    },
    /// It ended, and it is being replaced.
    Restarting,
}

/// What kept Core from being idle, for [`ReplyPayload::NotIdle`](super::ReplyPayload::NotIdle), each
/// read from Core's records when it answered.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outstanding {
    /// The numbered input the request waited for, if any.
    pub awaited_input: Option<u64>,
    /// The highest numbered input Core had handled, if any.
    pub handled_input: Option<u64>,
    /// The readers' processes asked whether they are idle that had not
    /// answered.
    pub unanswered: Vec<Pid>,
    /// The entries in the event queue: its front, its paused job and those
    /// waiting.
    pub queue: usize,
    /// The front entry's job, if any.
    pub front: Option<String>,
    /// The requests out to readers that are work, not a watch or a ping.
    pub requests: usize,
    /// The readers starting or ending.
    pub unsettled: usize,
    /// The utterances Core records that have not ended.
    pub utterances: usize,
    /// The timers of a job or a held key.
    pub dues: usize,
}

/// One node of a tree dump: a node's facts, with no reader's id, since a
/// dump's ids name nothing once it is answered.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DumpedNode {
    /// Its role's read.
    pub role: FieldRead<Role>,
    /// Its name's read.
    pub name: FieldRead<String>,
    /// Its value's read.
    pub value: FieldRead<String>,
    /// Its states' read.
    pub states: FieldRead<StateSet>,
    /// Its other facts.
    pub details: NodeDetails,
    /// Its children, in order.
    pub children: Vec<DumpedNode>,
}

impl DumpedNode {
    /// `node`'s tree, its ids and backends left out.
    #[must_use]
    pub fn of(node: TreeNode) -> Self {
        let TreeNode { snapshot, children } = node;
        let NodeSnapshot {
            role,
            name,
            value,
            states,
            details,
            ..
        } = snapshot;
        // The old app's tree holds no failed read.
        Self {
            role: Ok(Some(role)),
            name: Ok(name),
            value: Ok(value),
            states: Ok(Some(states)),
            details,
            children: children.into_iter().map(Self::of).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use verbatim_model::Backend;

    use super::*;

    /// A run's creation time in Windows' count reads as whole milliseconds,
    /// the part of a millisecond left out.
    #[test]
    fn a_programs_creation_time_is_read_from_windows_count() {
        let run = ProcessRun {
            pid: Pid::of::<7>(),
            created: 12_345 * 10_000 + 9_999,
        };
        assert_eq!(
            Program::of(run),
            Program {
                pid: Pid::of::<7>(),
                created_ms: 12_345
            }
        );
    }

    /// A dump's node keeps every fact but its id and backend, and its
    /// children in order.
    #[test]
    fn a_dumped_node_keeps_the_facts_and_drops_the_ids() {
        let snapshot = |name: &str| NodeSnapshot {
            id: verbatim_model::NodeId::new(5),
            backend: Backend::Uia,
            role: Role::Button,
            name: Some(name.into()),
            value: Some("v".into()),
            states: StateSet::default(),
            details: NodeDetails::default(),
        };
        let tree = TreeNode {
            snapshot: snapshot("root"),
            children: vec![
                TreeNode {
                    snapshot: snapshot("first"),
                    children: Vec::new(),
                },
                TreeNode {
                    snapshot: snapshot("second"),
                    children: Vec::new(),
                },
            ],
        };
        let leaf = |name: &str| DumpedNode {
            role: Ok(Some(Role::Button)),
            name: Ok(Some(name.into())),
            value: Ok(Some("v".into())),
            states: Ok(Some(StateSet::default())),
            details: NodeDetails::default(),
            children: Vec::new(),
        };
        assert_eq!(
            DumpedNode::of(tree),
            DumpedNode {
                children: vec![leaf("first"), leaf("second")],
                ..leaf("root")
            }
        );
    }
}
