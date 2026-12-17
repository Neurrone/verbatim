//! What Core's state is told as: its focus, its requests, its programs and
//! their outposts, and a dumped node.

use serde::{Deserialize, Serialize};
use verbatim_model::{NodeDetails, Pid, Role, StateSet, WindowHandle};
use verbatim_protocol::peer::{
    AppName, Id, PeerGeneration, ProcessRun, RequestNumber, ServedBy, Time,
};

use super::FieldRead;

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
    #[serde(deserialize_with = "verbatim_model::required::present")]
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
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AncestryEntry {
    /// Its role's read.
    pub role: FieldRead<Role>,
    /// Its name's read.
    pub name: FieldRead<String>,
    /// Its states' read.
    pub states: FieldRead<StateSet>,
    /// Its window.
    pub window: WindowHandle,
    /// The process serving its window.
    pub served_by: ServedBy,
    /// Its program's name.
    pub app: AppName,
}

/// Whether two reports say the same, field for field: not whether they are of
/// one control.
impl PartialEq for AncestryEntry {
    fn eq(&self, other: &Self) -> bool {
        let Self {
            role,
            name,
            states,
            window,
            served_by,
            app,
        } = self;
        *role == other.role
            && *name == other.name
            && *states == other.states
            && *window == other.window
            && says_the_same(*served_by, other.served_by)
            && *app == other.app
    }
}

/// Whether two reports name the window's server alike. [`ServedBy`] has no
/// equality of its own, since two processes not read may be two
/// ([`ServedBy::same_process`]); two reports that each say so say the same.
pub(super) fn says_the_same(one: ServedBy, other: ServedBy) -> bool {
    match (one, other) {
        (ServedBy::Process(one), ServedBy::Process(other)) => one == other,
        (ServedBy::Unreadable, ServedBy::Unreadable) | (ServedBy::Plain, ServedBy::Plain) => true,
        (ServedBy::Process(_) | ServedBy::Unreadable | ServedBy::Plain, _) => false,
    }
}

/// One entry of Core's queue.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingEntry {
    /// Its job.
    pub job: String,
    /// Where its job waits, once it has started and waited.
    #[serde(deserialize_with = "verbatim_model::required::present")]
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
    pub number: RequestNumber,
    /// The process it is about, if known.
    #[serde(deserialize_with = "verbatim_model::required::present")]
    pub program: Option<Pid>,
    /// When Core stops waiting for it; `None` for one that lasts.
    #[serde(deserialize_with = "verbatim_model::required::present")]
    pub due: Option<Time>,
}

/// The ids Core holds of one reader's objects.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldIds {
    /// The reader's generation.
    pub reader: PeerGeneration,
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
    #[serde(deserialize_with = "verbatim_model::required::present")]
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
    pub program: ProcessRun,
    /// Its state, with what is valid in it.
    pub state: OutpostState,
}

/// The state of one outpost.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OutpostState {
    /// Started, not yet ready: its process, once launched.
    Starting {
        /// The outpost's process id, once launched.
        #[serde(deserialize_with = "verbatim_model::required::present")]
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
    #[serde(deserialize_with = "verbatim_model::required::present")]
    pub awaited_input: Option<u64>,
    /// The highest numbered input Core had handled, if any.
    #[serde(deserialize_with = "verbatim_model::required::present")]
    pub handled_input: Option<u64>,
    /// The readers' processes asked whether they are idle that had not
    /// answered.
    pub unanswered: Vec<Pid>,
    /// The entries in the event queue: its front, its paused job and those
    /// waiting.
    pub queue: usize,
    /// The front entry's job, if any.
    #[serde(deserialize_with = "verbatim_model::required::present")]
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

#[cfg(test)]
mod tests {
    use verbatim_protocol::peer::ProcessKey;

    use super::*;

    /// Two reports of one control are equal, whatever serves its window, and
    /// a report that differs in any field is not.
    #[test]
    fn two_reports_of_a_control_are_equal_when_every_field_is() {
        let entry = |served_by| AncestryEntry {
            role: Ok(Some(Role::Button)),
            name: Ok(Some("OK".into())),
            states: Ok(None),
            window: WindowHandle::of::<3>(),
            served_by,
            app: AppName::NotRead,
        };
        let served = [
            ServedBy::Process(ProcessKey::Unopenable(Pid::of::<5>())),
            ServedBy::Process(ProcessKey::Unopenable(Pid::of::<6>())),
            ServedBy::Unreadable,
            ServedBy::Plain,
        ];
        for (index, one) in served.into_iter().enumerate() {
            for (other_index, other) in served.into_iter().enumerate() {
                assert_eq!(
                    entry(one) == entry(other),
                    index == other_index,
                    "{one:?}, {other:?}"
                );
            }
        }
        let whole = entry(ServedBy::Plain);
        for differs in [
            AncestryEntry {
                role: Ok(None),
                ..whole.clone()
            },
            AncestryEntry {
                name: Ok(None),
                ..whole.clone()
            },
            AncestryEntry {
                states: Ok(Some(StateSet::default())),
                ..whole.clone()
            },
            AncestryEntry {
                window: WindowHandle::of::<4>(),
                ..whole.clone()
            },
            AncestryEntry {
                app: AppName::of("notepad"),
                ..whole.clone()
            },
        ] {
            assert_ne!(differs, whole);
        }
    }
}
