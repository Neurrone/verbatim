//! What Core's state is told as: its focus, its queue and requests, and its
//! programs and their outposts.

use serde::{Deserialize, Serialize};
use verbatim_model::property::Attributes;
use verbatim_model::{Pid, Role, StateSet, WindowHandle};
use verbatim_protocol::peer::{
    AppName, Id, NodeApi, PeerGeneration, ProcessRun, RequestNumber, ServedBy, Time,
};

use super::FieldRead;

/// The committed focus, for [`Request::DumpFocus`](super::Request::DumpFocus).
/// The navigator is the committed focus until object navigation is built.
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
    /// The focus, boxed for its size beside the other replies'.
    pub focus: Box<FocusEntry>,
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
    /// The API Core read it through: UI Automation, MSAA, `IAccessible2`,
    /// or Windows alone for a plain window.
    pub api: NodeApi,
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
    /// The class of its nearest window.
    pub window_class: WindowClass,
    /// The read of the same window's control id, 0 for a window with none.
    pub control_id: FieldRead<i32>,
    /// What the API it was read through tells it apart by.
    pub identity: ControlIdentity,
}

/// The class of a window, each a read of no name where Windows gives none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowClass {
    /// As the rules of extensions have it, which the rules that match a class
    /// see: those in force when Core read the control, so a reload since may have
    /// changed it.
    pub seen: FieldRead<String>,
    /// As Windows gives it.
    pub real: FieldRead<String>,
}

/// What one API alone tells a control apart by, that a rule can name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ControlIdentity {
    /// UI Automation's, of an element.
    Uia {
        /// Its automation id.
        automation_id: FieldRead<String>,
        /// The class name of the element itself, not of its window.
        class_name: FieldRead<String>,
        /// The framework it is made with.
        framework: FieldRead<String>,
        /// UI Automation's number for its control type.
        control_type: FieldRead<i32>,
    },
    /// MSAA's, of an object.
    Msaa {
        /// Its `IAccessible2` attributes, none for an object without that
        /// interface.
        attributes: FieldRead<Attributes>,
    },
    /// None: it is a plain window, which its class tells apart.
    Window,
}

/// Whether two reports say the same, field for field: not whether they are of
/// one control.
impl PartialEq for AncestryEntry {
    fn eq(&self, other: &Self) -> bool {
        let Self {
            api,
            role,
            name,
            states,
            window,
            served_by,
            app,
            window_class,
            control_id,
            identity,
        } = self;
        *api == other.api
            && *role == other.role
            && *name == other.name
            && *states == other.states
            && *window == other.window
            && says_the_same(*served_by, other.served_by)
            && *app == other.app
            && *window_class == other.window_class
            && *control_id == other.control_id
            && *identity == other.identity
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

/// Core's queue, its front's request and the ids it holds, for
/// [`Request::DumpQueue`](super::Request::DumpQueue).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueReport {
    /// The queue's entries, the front first, then its paused jobs, the
    /// first to resume first, then those waiting.
    pub pending: Vec<PendingEntry>,
    /// The request the front entry awaits; `None` when it awaits none, or
    /// the queue is empty.
    #[serde(deserialize_with = "verbatim_model::required::present")]
    pub asked: Option<AskedRequest>,
    /// The ids Core holds of each reader's objects.
    pub held: Vec<HeldIds>,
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AskedRequest {
    /// It is out to a reader, or waits to be sent.
    Out {
        /// Its number.
        number: RequestNumber,
        /// The reader it is asked of.
        of: AskedOf,
        /// When Core stops waiting for it; `None` for one that lasts.
        #[serde(deserialize_with = "verbatim_model::required::present")]
        due: Option<Time>,
    },
    /// The front awaits a number not found among Core's requests.
    NotFound {
        /// Its number.
        number: RequestNumber,
    },
}

/// The reader a request is asked of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AskedOf {
    /// The focus listener.
    Listener,
    /// The outpost of this program's run.
    Outpost(ProcessRun),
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
    /// The requests out to readers that are work, not a watch or a ping, and
    /// a reload of the rules under way.
    pub requests: usize,
    /// The readers starting or ending.
    pub unsettled: usize,
    /// The utterances Core records that have not ended.
    pub utterances: usize,
    /// The timers of a job or a held key.
    pub dues: usize,
}
