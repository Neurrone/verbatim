//! One constructor per message a test sends, so that a field added to one
//! changes one place.

use std::collections::{BTreeMap, BTreeSet};
use std::num::{NonZeroU32, NonZeroU64};

use super::batch::{Done, Results, StepOutcome};
use super::ids::{Id, Keeper, NamesIds, PeerGeneration};
use super::message::{
    Answer, FromListener, FromOutpost, Handled, HeldView, ListenerResult, Outcome, OutpostResult,
    RequestNumber, Spent, Time, Worked,
};
use super::position::{Counted, Position, WINDOW};
use super::program::{AppName, NodeWindow, ProcessKey, ProcessRun, Program, ProgramOf, ServedBy};
use super::properties::{NodeApi, ReadSet};
use super::read::{Cached, PropertyRead, PropertyReads};
use super::reference::{
    CoreRef, HeldObjects, IntoCore, NodeRef, ReaderMsaaNodeRef, ReaderNodeRef, ReaderRef, UiaNode,
};
use super::subject::{Slot, Subject, SubjectSeal};
use super::tell::{
    EventKind, EventThread, HungTell, ListenerTell, ReaderChecked, ReaderOutpostTell, ReaderTold,
    ReaderUiaFocusTell, ReaderUiaTell, UiaEvent, WinEvent, WinEventTell,
};
use super::walk_answers::{ReaderNodeAnswer, ReaderPathAnswer, SubtreeAnswer};
use super::window::{Active, Facet, InFront, Topmost, WindowFacts};
use verbatim_model::ThreadId;
use verbatim_model::class::Class;
use verbatim_model::objects::{ElementKey, MsaaIds, WindowRelation, objid};
use verbatim_model::property::PropertyId;
use verbatim_model::window::ServingProcess;
use verbatim_model::{Origin, Pid, ReaderGeneration, TraceId, WindowHandle};

/// A message as text, which tests compare: references cannot be compared.
#[must_use]
pub fn text(message: &impl std::fmt::Debug) -> String {
    format!("{message:?}")
}

/// The request `number`, 1 for 0.
#[must_use]
pub fn request(number: u64) -> RequestNumber {
    RequestNumber(NonZeroU64::new(number).unwrap_or(NonZeroU64::MIN))
}

/// The run of process 40 the fixtures are of.
pub const RUN: ProcessRun = ProcessRun {
    pid: Pid::of::<40>(),
    created: 1,
};

/// The program of `run`, whose name was not read.
#[must_use]
pub const fn program(run: ProcessRun) -> Program {
    Program {
        key: ProcessKey::Run(run),
        name: AppName::NotRead,
    }
}

/// The window `handle` names.
#[expect(clippy::expect_used, reason = "a test names a window")]
fn named(handle: u64) -> WindowHandle {
    WindowHandle::try_from(handle).expect("a window")
}

/// A top-level window of process 40, on a thread of its own.
#[must_use]
pub fn window(handle: u64) -> NodeWindow {
    NodeWindow {
        handle: named(handle),
        top_level: named(handle),
        root_owner: named(handle),
        process: ServedBy::Process(ProcessKey::Run(RUN)),
        program: ProgramOf::Owner(program(RUN)),
        thread: thread(handle),
    }
}

/// Thread `id`, the last thread for 0 or an id past a thread's.
#[must_use]
pub fn thread(id: u64) -> ThreadId {
    let id = u32::try_from(id).ok().and_then(NonZeroU32::new);
    ThreadId::from(id.unwrap_or(NonZeroU32::MAX))
}

/// The key of an element with runtime id `ids`, which is not empty.
///
/// # Panics
///
/// When `ids` is empty.
#[must_use]
#[expect(clippy::expect_used, reason = "a test names a non-empty runtime id")]
pub fn element_key(ids: &[i32]) -> ElementKey {
    ElementKey::of(verbatim_model::objects::RuntimeId(ids.to_vec())).expect("a runtime id")
}

/// A reference a reader sends, to its object `number` in window `handle`.
#[must_use]
pub fn sent<T>(number: u64, handle: u64) -> ReaderRef<T> {
    ReaderRef::sent(Id::mint(Keeper::Root, number), Some(window(handle)))
}

/// `message` as Core holds it, sent by the run `run` of no program it says.
#[must_use]
pub fn held<M: IntoCore>(run: PeerGeneration, message: M) -> M::Core {
    message.into_core(&mut HeldObjects::of(run).holding(None))
}

/// A reference a reader sends to its UI Automation element `number` in
/// window `handle`.
#[must_use]
pub fn node(number: u64, handle: u64) -> ReaderNodeRef {
    ReaderNodeRef::Uia(sent(number, handle))
}

/// A reference a reader sends to its plain MSAA object `number` in window
/// `handle`.
#[must_use]
pub fn msaa_node(number: u64, handle: u64) -> ReaderNodeRef {
    ReaderNodeRef::Msaa(ReaderMsaaNodeRef::Plain(sent(number, handle)))
}

/// The read of UI Automation node `number` in window `handle`, which has no
/// identity: its runtime id, the one identity property its API is asked,
/// was read as none.
#[must_use]
pub fn node_read(number: u64, handle: u64, mut values: PropertyReads) -> ReaderNodeAnswer<NodeRef> {
    values.0.push(PropertyRead {
        id: PropertyId::RuntimeId,
        value: Ok(None),
    });
    ReaderNodeAnswer {
        node: node(number, handle),
        values,
    }
}

/// The read of plain MSAA object `number` in window `handle`, which has no
/// identity: its address, the one identity property its API is asked, was
/// read as none.
#[must_use]
pub fn msaa_read(number: u64, handle: u64, mut values: PropertyReads) -> ReaderNodeAnswer<NodeRef> {
    values.0.push(PropertyRead {
        id: PropertyId::MsaaAddress,
        value: Ok(None),
    });
    ReaderNodeAnswer {
        node: msaa_node(number, handle),
        values,
    }
}

/// `read` as a reader answers it: of the values a test gave, only those
/// asked of a node of its reference's API, with its identity's property,
/// so that a test may give a set's values once whichever API it answers.
#[must_use]
pub fn as_answered(mut read: ReaderNodeAnswer<NodeRef>) -> ReaderNodeAnswer<NodeRef> {
    keep_asked(&mut read);
    read
}

/// Keeps of `read`'s values those a reader answers ([`as_answered`]).
fn keep_asked<R: Slot>(read: &mut ReaderNodeAnswer<R>) {
    let api = NodeApi::of(&read.node.clone().into());
    let identity = match api {
        NodeApi::Uia => Some(PropertyId::RuntimeId),
        NodeApi::Msaa | NodeApi::Ia2 => Some(PropertyId::MsaaAddress),
        NodeApi::Window => None,
    };
    read.values.0.retain(|answer| {
        Some(answer.id) == identity
            || ReadSet::<NodeRef>::of(&[answer.id]).asked_of(api) == [answer.id]
    });
}

/// `outcome` with each node read as a reader answers it ([`as_answered`]).
#[must_use]
pub fn answered_as_read(mut outcome: Outcome<Results>) -> Outcome<Results> {
    if let Outcome::Result(Results { steps }) = &mut outcome {
        for step in steps {
            match step {
                StepOutcome::Done(done) => done_as_read(done),
                StepOutcome::Refused(_)
                | StepOutcome::NotThere(_)
                | StepOutcome::Failed(_)
                | StepOutcome::Skipped => {}
            }
        }
    }
    outcome
}

/// Keeps of each node read `done` holds the values a reader answers.
fn done_as_read(done: &mut Done) {
    match done {
        Done::Read(read) | Done::PathFrom(ReaderPathAnswer::Node(read)) => keep_asked(read),
        Done::Test(tested) => keep_asked(&mut tested.node),
        Done::UiaControllerFor(reads) => reads.iter_mut().for_each(keep_asked),
        Done::Ancestors(walked) => walked.nodes.iter_mut().for_each(keep_asked),
        Done::Subtree(SubtreeAnswer::Tree(tree)) | Done::Resume(SubtreeAnswer::Tree(tree)) => {
            let nodes = tree.nodes.iter_mut();
            nodes.for_each(|each| keep_asked(&mut each.node));
        }
        Done::Subtree(SubtreeAnswer::Uia(tree)) | Done::Resume(SubtreeAnswer::Uia(tree)) => {
            let nodes = tree.nodes.iter_mut();
            nodes.for_each(|each| keep_asked(&mut each.node));
        }
        Done::PathFrom(ReaderPathAnswer::Missed { .. })
        | Done::IsOneOf(_)
        | Done::Activate(_)
        | Done::TakeFocus(())
        | Done::Caret(_)
        | Done::ReadText(_)
        | Done::ReadRange(_)
        | Done::CompareSelection(_)
        | Done::Select(_)
        | Done::Locate(_)
        | Done::MoveBySentence(_)
        | Done::Visible(_)
        | Done::Move(_)
        | Done::FindText(_)
        | Done::ReadColours(_)
        | Done::ComparePoints(_) => {}
    }
}

/// The program's focus, as the subject of a slot of type `R`.
#[must_use]
pub fn focus_subject<R: Slot>() -> Subject<R>
where
    Subject<CoreRef<UiaNode>>: Into<Subject<R>>,
{
    Subject::<CoreRef<UiaNode>>::focus(SubjectSeal::fixture()).into()
}

/// The result of `number`: one step's outcome.
#[must_use]
pub fn result(number: RequestNumber, step: StepOutcome) -> Answer<Results> {
    ended(number, Outcome::Result(Results { steps: vec![step] }))
}

/// One worker job's figures: begun at `began`, run for `took_us`, with
/// `calls` calls.
///
/// # Panics
///
/// When its end passes the clock's last value, which no test gives.
#[must_use]
#[expect(
    clippy::expect_used,
    reason = "a test's figures end within the clock's range"
)]
pub fn worked(began: u64, took_us: u64, calls: u32) -> Worked {
    Worked::new(Time(began), took_us, calls).expect("a test's job ends within the clock's range")
}

/// The ending of `number`.
#[must_use]
pub const fn ended(number: RequestNumber, outcome: Outcome<Results>) -> Answer<Results> {
    Answer {
        number,
        outcome,
        spent: Spent::NoWorker,
    }
}

/// A steps answer, as an outpost writes it.
#[must_use]
pub fn outpost(answer: Answer<Results>) -> FromOutpost {
    FromOutpost::Answer(Answer {
        number: answer.number,
        outcome: answer.outcome.map(OutpostResult::Steps),
        spent: answer.spent,
    })
}

/// A steps answer, as the listener writes it.
#[must_use]
pub fn listener(answer: Answer<Results>) -> FromListener {
    FromListener::Answer(Answer {
        number: answer.number,
        outcome: answer.outcome.map(ListenerResult::Steps),
        spent: answer.spent,
    })
}

/// The element the reader keeps as token `token`, of runtime id 42, 1.
#[must_use]
pub fn told(token: u64) -> ReaderTold {
    ReaderTold::Element {
        token: sent(token, 1),
        runtime_id: element_key(&[42, 1]),
    }
}

/// Every property `kind` is cached with, each read as absent.
///
/// # Panics
///
/// Never: an absent value is of every kind.
#[must_use]
#[expect(clippy::expect_used, reason = "an absent value is of every kind")]
pub fn cached(kind: EventKind) -> Cached {
    let absent = PropertyReads(
        (kind.entry().cached.iter())
            .map(|id| PropertyRead {
                id: id.id(),
                value: Ok(None),
            })
            .collect(),
    );
    Cached::new(absent).expect("no value is of another kind")
}

/// What the listener found at an event's delivery: nothing, by a job that
/// made no call.
#[must_use]
pub fn checked() -> ReaderChecked {
    ReaderChecked {
        probe: None,
        keyboard_focus: None,
        kept: std::iter::empty().collect(),
        worked: worked(0, 0, 0),
    }
}

/// The trace of a fixture's tell: the first of listener 1.1.
pub const TRACE: TraceId = TraceId::new(
    Origin::Listener(ReaderGeneration {
        core: NonZeroU32::MIN,
        peer: NonZeroU64::MIN,
    }),
    NonZeroU64::MIN,
);

/// A UI Automation event of process 40, on an element the reader keeps as
/// token `token`, in no window.
#[must_use]
pub fn uia(event: UiaEvent, token: u64) -> ReaderUiaTell {
    ReaderUiaTell {
        cached: cached(event.kind()),
        event,
        element: told(token),
        window: Ok(None),
        process: ProcessKey::Run(RUN),
        at: Time(0),
        trace: TRACE,
    }
}

/// A UI Automation focus of process 40, on an element the reader keeps as
/// token `token`: native, since its window's class is on NVDA's good list.
#[must_use]
pub fn focus(token: u64) -> ReaderUiaFocusTell {
    ReaderUiaFocusTell {
        element: told(token),
        cached: cached(EventKind::UiaFocus),
        window: window_of_class(1, "RAIL_WINDOW"),
        checked: checked(),
        process: ProcessKey::Run(RUN),
        at: Time(0),
        trace: TRACE,
    }
}

/// A `WinEvent` on `ids`, of no thread Windows named.
#[must_use]
pub const fn win(event: WinEvent, ids: MsaaIds) -> WinEventTell {
    WinEventTell {
        event,
        ids,
        thread: EventThread::NotReported,
        at: Time(0),
        trace: TRACE,
    }
}

/// The client object of window `handle`.
#[must_use]
pub fn client(handle: u64) -> MsaaIds {
    MsaaIds {
        window: named(handle),
        object: objid::CLIENT,
        child: 0,
    }
}

/// The `WinEvent` of `kind`, a desktop switch to the user's desktop;
/// `None` for a kind no hook hears.
#[must_use]
pub const fn win_event(kind: EventKind) -> Option<WinEvent> {
    Some(match kind {
        EventKind::MsaaFocus => WinEvent::Focus,
        EventKind::Foreground => WinEvent::Foreground,
        EventKind::MenuStart => WinEvent::MenuStart,
        EventKind::MenuEnd => WinEvent::MenuEnd,
        EventKind::PopupStart => WinEvent::PopupStart,
        EventKind::PopupEnd => WinEvent::PopupEnd,
        EventKind::SwitchEnd => WinEvent::SwitchEnd,
        EventKind::ScrollingStart => WinEvent::ScrollingStart,
        EventKind::DesktopSwitch => WinEvent::DesktopSwitch {
            input_desktop_open: true,
        },
        EventKind::Alert => WinEvent::Alert,
        EventKind::NameChange => WinEvent::NameChange,
        EventKind::ValueChange => WinEvent::ValueChange,
        EventKind::StateChange => WinEvent::StateChange,
        EventKind::DescriptionChange => WinEvent::DescriptionChange,
        EventKind::Selection => WinEvent::Selection,
        EventKind::SelectionAdd => WinEvent::SelectionAdd,
        EventKind::SelectionRemove => WinEvent::SelectionRemove,
        EventKind::SelectionWithin => WinEvent::SelectionWithin,
        EventKind::Show => WinEvent::Show,
        EventKind::Hide => WinEvent::Hide,
        EventKind::Destroy => WinEvent::Destroy,
        EventKind::SystemCaret => WinEvent::SystemCaret,
        EventKind::LiveRegionChange => WinEvent::LiveRegionChange,
        EventKind::Ia2CaretMoved => WinEvent::Ia2CaretMoved,
        EventKind::Ia2DocumentLoadComplete => WinEvent::Ia2DocumentLoadComplete,
        EventKind::Ia2AttributeChanged => WinEvent::Ia2AttributeChanged,
        EventKind::Ia2PageChanged => WinEvent::Ia2PageChanged,
        EventKind::ConsoleCaret => WinEvent::ConsoleCaret,
        EventKind::ConsoleUpdateRegion => WinEvent::ConsoleUpdateRegion,
        EventKind::ConsoleUpdateSimple => WinEvent::ConsoleUpdateSimple,
        EventKind::ConsoleUpdateScroll => WinEvent::ConsoleUpdateScroll,
        EventKind::ConsoleLayout => WinEvent::ConsoleLayout,
        EventKind::UiaFocus
        | EventKind::UiaMenuOpened
        | EventKind::UiaElementSelected
        | EventKind::UiaWindowOpened
        | EventKind::UiaNotification
        | EventKind::UiaProgress
        | EventKind::UiaPropertyChanged
        | EventKind::UiaTextChanged
        | EventKind::UiaTextSelectionChanged
        | EventKind::HungWindow
        | EventKind::TerminalChanged => return None,
    })
}

/// A UI Automation change of `property` to `value`.
///
/// # Panics
///
/// For a property UI Automation does not tell, or a value of another kind.
#[must_use]
#[expect(
    clippy::expect_used,
    reason = "a test names a told property and a value of its kind"
)]
pub fn changed(
    property: PropertyId,
    value: Result<Option<verbatim_model::property::PropertyValue>, super::AppFailure>,
) -> UiaEvent {
    let property = super::UiaProperty::of(property).expect("UI Automation tells its change");
    UiaEvent::PropertyChanged(super::PropertyChange::new(property, value).expect("of its kind"))
}

/// The UI Automation event of `kind`: an empty notification, a progress of
/// 0 and a name changed to none; `None` for a focus and a kind no UI
/// Automation event is.
///
/// # Panics
///
/// Never: 0 is a percentage.
#[must_use]
#[expect(clippy::expect_used, reason = "0 is a percentage")]
pub fn uia_event(kind: EventKind) -> Option<UiaEvent> {
    Some(match kind {
        EventKind::UiaMenuOpened => UiaEvent::MenuOpened,
        EventKind::UiaElementSelected => UiaEvent::ElementSelected,
        EventKind::UiaWindowOpened => UiaEvent::WindowOpened,
        EventKind::UiaNotification => UiaEvent::Notification {
            text: String::new(),
            kind: verbatim_model::NotificationKind::Other,
            processing: verbatim_model::NotificationProcessing::All,
            activity: String::new(),
        },
        EventKind::UiaProgress => UiaEvent::Progress {
            percent: verbatim_model::Percent::try_from(0).expect("0 is a percentage"),
            place: None,
        },
        EventKind::UiaPropertyChanged => changed(PropertyId::Name, Ok(None)),
        EventKind::UiaTextChanged => UiaEvent::TextChanged,
        EventKind::UiaTextSelectionChanged => UiaEvent::TextSelectionChanged,
        EventKind::MsaaFocus
        | EventKind::Foreground
        | EventKind::MenuStart
        | EventKind::MenuEnd
        | EventKind::PopupStart
        | EventKind::PopupEnd
        | EventKind::SwitchEnd
        | EventKind::ScrollingStart
        | EventKind::DesktopSwitch
        | EventKind::Alert
        | EventKind::NameChange
        | EventKind::ValueChange
        | EventKind::StateChange
        | EventKind::DescriptionChange
        | EventKind::Selection
        | EventKind::SelectionAdd
        | EventKind::SelectionRemove
        | EventKind::SelectionWithin
        | EventKind::Show
        | EventKind::Hide
        | EventKind::Destroy
        | EventKind::SystemCaret
        | EventKind::LiveRegionChange
        | EventKind::Ia2CaretMoved
        | EventKind::Ia2DocumentLoadComplete
        | EventKind::Ia2AttributeChanged
        | EventKind::Ia2PageChanged
        | EventKind::ConsoleCaret
        | EventKind::ConsoleUpdateRegion
        | EventKind::ConsoleUpdateSimple
        | EventKind::ConsoleUpdateScroll
        | EventKind::ConsoleLayout
        | EventKind::UiaFocus
        | EventKind::HungWindow
        | EventKind::TerminalChanged => return None,
    })
}

/// The listener's tell of an event of `kind`: a `WinEvent` on window 1's
/// client object, as [`win_event`] makes it; a UI Automation event on the
/// element kept as token `token`, as [`uia_event`] makes it; a hung window
/// 1.
///
/// # Panics
///
/// For a terminal's change, which only an outpost tells.
#[must_use]
#[expect(clippy::panic, reason = "a test names a kind the listener tells")]
pub fn tell(kind: EventKind, token: u64) -> ListenerTell {
    match (win_event(kind), uia_event(kind)) {
        (Some(event), _) => ListenerTell::WinEvent(win(event, client(1))),
        (None, Some(event)) => ListenerTell::Uia {
            tell: uia(event, token),
            checked: checked(),
        },
        (None, None) if kind == EventKind::UiaFocus => ListenerTell::UiaFocus(focus(token)),
        (None, None) if kind == EventKind::HungWindow => ListenerTell::Hung(HungTell {
            window: window_of_class(1, "Window"),
            process: ProcessKey::Run(RUN),
            at: Time(0),
            trace: TRACE,
        }),
        (None, None) => panic!("no listener tells {kind:?}"),
    }
}

/// An outpost's tell, on a follow, of the UI Automation event `event` on
/// the element it keeps as token `token`.
#[must_use]
pub fn followed(event: UiaEvent, token: u64) -> ReaderOutpostTell {
    ReaderOutpostTell::Uia(uia(event, token))
}

/// A foreground event of window `handle`'s own object, as the hook tells
/// it: of its client.
#[must_use]
pub fn foreground(handle: u64) -> WinEventTell {
    win(WinEvent::Foreground, client(handle))
}

/// The facts of window `handle` of class `class`, its own root and the
/// foreground, in process 40.
#[must_use]
pub fn window_of_class(handle: u64, class: &str) -> Box<WindowFacts> {
    let facet = || Facet {
        handle: named(handle),
        class: Class::of(class),
        process: ServingProcess::Process(Pid::of::<40>()),
        thread: thread(41),
    };
    let handle = named(handle);
    let facts = WindowFacts {
        window: facet(),
        parent_class: None,
        root: facet(),
        root_owner: facet(),
        topmost: Topmost::Neither,
        foreground: Some(InFront {
            window: handle,
            class: Class::of(class),
            process: ServingProcess::Process(Pid::of::<40>()),
            window_is: WindowRelation::Equal,
            root_owner_is: WindowRelation::Equal,
            same_root_owner: true,
        }),
        active: Some(Active {
            window: handle,
            window_is: WindowRelation::Equal,
        }),
        desktop: false,
    };
    Box::new(facts)
}

/// A peer's side of its pipe, kept by the protocol's rules, for what stands
/// in for a peer.
#[derive(Debug)]
pub struct Side {
    /// The requests it has yet to end.
    pub open: BTreeSet<RequestNumber>,
    /// The ids it keeps, each with the message that sent it.
    pub kept: BTreeMap<Id, Position>,
    /// Its count of its own messages.
    pub counted: Counted,
    /// The last held view it received.
    pub held: HeldView,
}

impl Default for Side {
    fn default() -> Self {
        Self {
            open: BTreeSet::new(),
            kept: BTreeMap::new(),
            counted: Counted::default(),
            held: HeldView {
                handled: Handled::NoneYet,
                ids: BTreeSet::new(),
            },
        }
    }
}

impl Side {
    /// Takes a message of Core's: its held view, the request it asks with
    /// what it names, if it asks one, and the requests it cancels. Releases
    /// what Core no longer names.
    ///
    /// # Errors
    ///
    /// How the message breaks the protocol.
    pub fn read(
        &mut self,
        held: &HeldView,
        asked: Option<(RequestNumber, &mut dyn NamesIds)>,
        cancelled: &[RequestNumber],
    ) -> Result<(), String> {
        self.held = held.clone();
        let held = &self.held;
        self.kept.retain(|id, sent| held.keeps(*id, *sent));
        if let Some(id) = held.ids.iter().find(|id| !self.kept.contains_key(id)) {
            return Err(format!("Core names {id:?}, which was released"));
        }
        if let Some((number, named)) = asked {
            if !self.open.insert(number) {
                return Err(format!("{number:?} was asked twice"));
            }
            let mut wrong = None;
            named.names_ids(&mut |named| {
                let id = named.id();
                if id.keeper() != Keeper::Elsewhere && !held.ids.contains(&id) {
                    wrong = Some(format!("a batch names {named:?}, which Core does not hold"));
                }
            });
            if let Some(wrong) = wrong {
                return Err(wrong);
            }
        }
        for number in cancelled {
            self.open.remove(number);
        }
        Ok(())
    }

    /// Takes how far Core has stepped, from a message that names no object.
    pub const fn handled(&mut self, handled: Handled) {
        self.held.handled = handled;
    }

    /// Counts `message` as sent, keeping the ids it brings; whether the
    /// request it answers, or the follow whose event it is, was open. A
    /// message of no request counts as open.
    pub fn send(&mut self, message: &mut impl NamesIds, of: Of) -> bool {
        let sent = self.counted.count();
        message.names_ids(&mut |brought| {
            self.kept.insert(brought.id(), sent);
        });
        match of {
            Of::Answer(number) => self.open.remove(&number),
            Of::Follow(number) => self.open.contains(&number),
            Of::Nothing => true,
        }
    }

    /// Whether it may send no more until Core has stepped more of it.
    #[must_use]
    pub const fn full(&self) -> bool {
        self.counted.beyond(self.held.handled) >= WINDOW
    }
}

/// What request a reader's message is of, for [`Side::send`].
#[derive(Clone, Copy, Debug)]
pub enum Of {
    /// It answers this request.
    Answer(RequestNumber),
    /// It is an event of this follow.
    Follow(RequestNumber),
    /// It is of no request.
    Nothing,
}

impl Of {
    /// What the listener's `message` is of.
    #[must_use]
    pub const fn listener(message: &FromListener) -> Self {
        match message {
            FromListener::Answer(answer) => Self::Answer(answer.number),
            FromListener::Event(_) | FromListener::Process(_) => Self::Nothing,
        }
    }

    /// What an outpost's `message` is of.
    #[must_use]
    pub const fn outpost(message: &FromOutpost) -> Self {
        match message {
            FromOutpost::Answer(answer) => Self::Answer(answer.number),
            FromOutpost::Event { follow, .. } => Self::Follow(*follow),
        }
    }
}
