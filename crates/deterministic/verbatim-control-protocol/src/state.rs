//! What Core's state is told as: its focus, its queue and requests, and its
//! programs and their outposts.

use std::num::NonZeroU32;

use serde::{Deserialize, Serialize};
use verbatim_model::class::NonEmptyString;
use verbatim_model::property::Attributes;
use verbatim_model::{Pid, Role, State, StateSet, WindowHandle};
use verbatim_protocol::peer::{
    AppName, Id, NodeApi, PeerGeneration, ProcessRun, RequestNumber, ServedBy, Time,
};
use verbatim_rule_types::{Behaviour, Change, ModuleName, Presentation, RuleId, Transform};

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
    /// Its value's read, raw as [`AncestryEntry::name`] is.
    pub value: FieldRead<String>,
}

/// What Core read of one control of the focus ancestry. An ancestor is
/// reported without its value, which
/// [`Request::DumpTree`](super::Request::DumpTree) reads.
///
/// Its role, name, states and description are raw, as the application said them and as
/// a rule's match sees them. What it is spoken as is those with what Verbatim does for
/// its kind of control, which no report tells, and then `changed_by`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AncestryEntry {
    /// Its role's read, raw.
    pub role: FieldRead<Role>,
    /// Its name's read, raw.
    pub name: FieldRead<String>,
    /// Its states' read, raw.
    pub states: FieldRead<StateSet>,
    /// Its description's read, raw, which Core makes with the others of every entry.
    pub description: FieldRead<String>,
    /// What the rules of extensions changed of it, in the order applied: a later one
    /// changes what an earlier one left. Empty for a control that none changed.
    pub changed_by: Vec<ChangedBy>,
    /// Its window.
    pub window: WindowHandle,
    /// The process serving its window.
    pub served_by: ServedBy,
    /// Its program's name.
    pub app: AppName,
    /// The one read of its nearest window.
    pub window_read: FieldRead<EntryWindow>,
    /// The API Core read it through, with what that one tells it apart by.
    pub identity: ControlIdentity,
}

impl AncestryEntry {
    /// The API Core read it through.
    #[must_use]
    pub const fn api(&self) -> NodeApi {
        match self.identity {
            ControlIdentity::Uia { .. } => NodeApi::Uia,
            ControlIdentity::Msaa => NodeApi::Msaa,
            ControlIdentity::Ia2 { .. } => NodeApi::Ia2,
            ControlIdentity::Window => NodeApi::Window,
        }
    }
}

/// One property of a control that a rule changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangedBy {
    /// The rule's module.
    pub module: ModuleName,
    /// The rule, by its own name.
    pub rule: RuleId,
    /// The property, and what the rule made of it.
    pub change: PropertyChange,
}

/// A property that a rule changed, and what the rule made of it. What the
/// application had said is the entry's own field of that name, or, of a property that
/// not every entry has a field for, is `said` here. Of a presentation, of a
/// behaviour, and of whether a control is announced as a container, an application says
/// nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PropertyChange {
    /// Its name.
    Name(TextMade),
    /// Its description.
    Description(TextMade),
    /// Its value.
    Value {
        /// What the application had said: of the focus, its
        /// [`value`](FocusEntry::value).
        said: FieldRead<String>,
        /// What the rule made of it.
        made: TextMade,
    },
    /// Its role, to this one.
    Role(Role),
    /// This one of its states, added or taken away.
    State(State, Change),
    /// This one of its behaviours, added or taken away. Which it has besides, an entry
    /// does not say.
    Behaviour(Behaviour, Change),
    /// Its level.
    Level {
        /// What the application had said.
        said: LevelSaid,
        /// What the rule made of it.
        made: NonZeroU32,
    },
    /// Its position, "2 of 5", which the rule left out.
    PositionCleared {
        /// Its place, as the application had said it.
        position_in_set: FieldRead<u32>,
        /// Of how many, as the application had said it.
        set_size: FieldRead<u32>,
    },
    /// What it is there for, to this.
    Presentation(Presentation),
    /// Whether it is announced as the focus enters it, to this.
    AnnouncedAsContainer(bool),
}

/// What a rule made of a text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextMade {
    /// This text.
    Is(NonEmptyString),
    /// Nothing to say.
    Cleared,
    /// The text it was, tidied so.
    Tidied(Transform),
}

/// What the application said of a control's level.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LevelSaid {
    /// Core does not ask it of an ancestor, whose level is not spoken.
    NotAsked,
    /// Its read.
    Read(FieldRead<u32>),
}

/// What one read answers of a window.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryWindow {
    /// Its class, none where Windows gives no name.
    #[serde(deserialize_with = "verbatim_model::required::present")]
    pub class: Option<WindowClass>,
    /// Its control id, 0 for a window with none.
    pub control_id: i32,
}

/// The class of a window.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowClass {
    /// As the rules of extensions have it, which the rules that match a class
    /// see: those in force when Core read the control, so a reload since may have
    /// changed it.
    pub seen: String,
    /// As Windows gives it.
    pub real: String,
}

/// The API a control was read through, with what that API alone tells it apart by
/// that a rule can name.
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
    /// MSAA, of an object without `IAccessible2`, which has nothing of the kind.
    Msaa,
    /// `IAccessible2`'s, of an object of MSAA that has that interface.
    Ia2 {
        /// Its attributes.
        attributes: FieldRead<Attributes>,
    },
    /// No API but Windows itself: it is a plain window, which its class tells apart.
    Window,
}

/// Whether two reports say the same, field for field: not whether they are of
/// one control.
impl PartialEq for AncestryEntry {
    fn eq(&self, other: &Self) -> bool {
        let Self {
            role,
            name,
            states,
            description,
            changed_by,
            window,
            served_by,
            app,
            window_read,
            identity,
        } = self;
        *role == other.role
            && *name == other.name
            && *states == other.states
            && *description == other.description
            && *changed_by == other.changed_by
            && *window == other.window
            && says_the_same(*served_by, other.served_by)
            && *app == other.app
            && *window_read == other.window_read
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
