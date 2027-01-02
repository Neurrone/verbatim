//! One constructor per message a test sends, so that a field added to one
//! changes one place.

use std::collections::{BTreeMap, BTreeSet};
use std::num::{NonZeroU32, NonZeroU64};

use super::batch::{Done, DonePart, Results, StepOutcome};
use super::ids::{Id, Keeper, NamesIds, PeerGeneration};
use super::message::{
    Answer, Ask, FromListener, FromOutpost, Handled, HeldView, ListenerResult, Outcome,
    OutpostResult, RequestHead, RequestNumber, Spent, Time, ToUnassignedOutpost, Worked,
};
use super::position::{Counted, Position, WINDOW};
use super::program::{AppName, NodeWindow, ProcessKey, ProcessRun, Program, ProgramOf, ServedBy};
use super::properties::{NodeApi, ReadSet};
use super::read::{Cached, PropertyRead, PropertyReads};
use super::reference::{
    CoreRef, HeldObjects, IntoCore, NodeRef, ReaderMsaaNodeRef, ReaderNodeRef, ReaderRef, Token,
    UiaNode,
};
use super::subject::{Slot, Subject, SubjectSeal};
use super::tell::{
    DesktopEvent, EventKind, EventStamp, EventThread, FollowedEvent, HungTell, InNoWindowTell,
    ListenerTell, NoWindow, ReaderChecked, ReaderDesktopElement, ReaderDesktopTell,
    ReaderFollowedTell, ReaderOutpostTell, ReaderTold, ReaderUiaFocusTell, WinEvent, WinEventTell,
};
use super::walk_answers::{ReaderNodeAnswer, ReaderPathAnswer, SubtreeAnswer};
use super::window::{Active, Facet, InFront, Topmost, WindowFacts};
use verbatim_model::ThreadId;
use verbatim_model::class::Class;
use verbatim_model::objects::{CHILDID_SELF, ElementKey, MsaaIds, WindowRelation, objid};
use verbatim_model::property::PropertyId;
use verbatim_model::window::RawWindow;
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
    // An `IAccessible2` object a test gives no unique id says it has none.
    let numbered = |answer: &PropertyRead| answer.id == PropertyId::Ia2UniqueId;
    if api == NodeApi::Ia2 && !read.values.0.iter().any(numbered) {
        read.values.0.push(PropertyRead {
            id: PropertyId::Ia2UniqueId,
            value: Ok(Some(verbatim_model::property::PropertyValue::Integer(0))),
        });
    }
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
    match done.part() {
        DonePart::Read(read) | DonePart::PathFrom(ReaderPathAnswer::Node(read)) => keep_asked(read),
        DonePart::Test(tested) => keep_asked(&mut tested.node),
        DonePart::UiaControllerFor(reads) => reads.iter_mut().for_each(keep_asked),
        DonePart::Ancestors(walked) => walked.nodes.iter_mut().for_each(keep_asked),
        DonePart::Subtree(SubtreeAnswer::Tree(tree)) | DonePart::Resume(SubtreeAnswer::Tree(tree)) => {
            let nodes = tree.nodes.iter_mut();
            nodes.for_each(|each| keep_asked(&mut each.node));
        }
        DonePart::PathFrom(ReaderPathAnswer::Missed { .. } | ReaderPathAnswer::Msaa { .. })
        | DonePart::IsOneOf(_)
        | DonePart::Activate(_)
        | DonePart::TakeFocus(())
        // A test that answers a text's gives each control the values it means.
        | DonePart::Text => {}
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

/// The element the reader keeps as token `token`, of runtime id 42, `token`:
/// another token is another element.
#[must_use]
pub fn told(token: u64) -> ReaderTold {
    told_in(token, window(1))
}

/// The same, whose nearest window is `window`.
///
/// # Panics
///
/// For a token over the greatest number a runtime id holds.
#[must_use]
#[expect(clippy::expect_used, reason = "a test's tokens are small")]
pub fn told_in(token: u64, window: NodeWindow) -> ReaderTold {
    ReaderTold::Element {
        token: token_in(token, window),
        runtime_id: element_key(&[42, i32::try_from(token).expect("a small token")]),
    }
}

/// The element the reader keeps as token `token`, whose nearest window is `window`.
#[must_use]
pub fn token_in(token: u64, window: NodeWindow) -> ReaderRef<Token> {
    ReaderRef::sent(Id::mint(Keeper::Root, token), Some(window))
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

/// What a test's request `number` carries: no deadline, on [`TRACE`].
#[must_use]
pub fn head(number: u64) -> RequestHead {
    RequestHead {
        number: request(number),
        deadline: None,
        trace: TRACE,
    }
}

/// Core as it holds nothing of a reader's and has stepped none of its messages.
#[must_use]
pub const fn nothing_held() -> HeldView {
    HeldView {
        handled: Handled::NoneYet,
        ids: BTreeSet::new(),
    }
}

/// The request `number`, which asks `ask` of a reader Core holds nothing of.
#[must_use]
pub fn ask<A>(number: u64, ask: A) -> Ask<A> {
    Ask::new(head(number), nothing_held(), ask)
}

/// The `Ping` `number`, of an outpost with no program.
#[must_use]
pub fn ping(number: u64) -> ToUnassignedOutpost {
    ToUnassignedOutpost::ping(head(number), Handled::NoneYet)
}

/// What a test's event is stamped with, where the test is not about it.
pub const STAMP: EventStamp = stamp_at(Time(0));

/// The stamp of a test's event heard at `at`.
#[must_use]
pub const fn stamp_at(at: Time) -> EventStamp {
    EventStamp { at, trace: TRACE }
}

/// The element the listener keeps as token `token`, whose nearest window is
/// `window`, as a desktop event names it.
#[must_use]
pub fn desktop_element(token: u64, window: NodeWindow) -> ReaderDesktopElement {
    ReaderDesktopElement::Element {
        runtime_id: told(token).runtime_id().clone(),
        token: token_in(token, window),
    }
}

/// A UI Automation event of the desktop's of process 40, on an element the
/// listener keeps as token `token`, or for a progress bar's change keeps nothing
/// for, in window 1, which is in front.
#[must_use]
pub fn uia(event: DesktopEvent, token: u64) -> ReaderDesktopTell {
    let element = if event.kind() == EventKind::UiaProgress {
        ReaderDesktopElement::Unkept {
            runtime_id: told(token).runtime_id().clone(),
            program: AppName::NotRead,
        }
    } else {
        desktop_element(token, window(1))
    };
    ReaderDesktopTell {
        cached: cached(event.kind()),
        event,
        element,
        window: window_of_class(1, "Window"),
        process: ProcessKey::Run(RUN),
        stamp: STAMP,
    }
}

/// A UI Automation event of the desktop's of the program `program`, on an element
/// in no window, of runtime id 42, `id`.
#[must_use]
pub fn uia_in_no_window(
    event: DesktopEvent,
    id: i32,
    (why, program): (NoWindow, Program),
) -> InNoWindowTell {
    InNoWindowTell {
        cached: cached(event.kind()),
        event,
        runtime_id: element_key(&[42, id]),
        why,
        program,
        worked: worked(0, 0, 0),
        stamp: STAMP,
    }
}

/// A UI Automation event of a followed element of process 40, on an element the
/// reader keeps as token `token`, in no window.
#[must_use]
pub fn followed_tell(event: FollowedEvent, token: u64) -> ReaderFollowedTell {
    ReaderFollowedTell {
        cached: cached(event.kind()),
        event,
        element: told(token),
        window: Ok(None),
        process: ProcessKey::Run(RUN),
        stamp: STAMP,
    }
}

/// A UI Automation focus of process 40, on an element the reader keeps as
/// token `token`: native where a rule reads its window's
/// class through UI Automation, as Verbatim's own rules do.
#[must_use]
pub fn focus(token: u64) -> ReaderUiaFocusTell {
    ReaderUiaFocusTell {
        token: token_in(token, window(1)),
        runtime_id: told(token).runtime_id().clone(),
        cached: cached(EventKind::UiaFocus),
        window: window_of_class(1, "RAIL_WINDOW"),
        checked: checked(),
        process: ProcessKey::Run(RUN),
        stamp: STAMP,
    }
}

/// A `WinEvent` on `ids`, of no thread Windows named.
#[must_use]
pub const fn win(event: WinEvent, ids: MsaaIds) -> WinEventTell {
    WinEventTell {
        event,
        ids,
        thread: EventThread::NotReported,
        stamp: STAMP,
    }
}

/// The client object of window `handle`.
#[must_use]
pub fn client(handle: u64) -> MsaaIds {
    MsaaIds {
        window: named(handle),
        object: objid::CLIENT,
        child: CHILDID_SELF,
    }
}

/// A value a test's event carries where the test names none, by which
/// `event_kinds!` writes an example of each kind.
pub trait Example {
    /// The value.
    fn example() -> Self;
}

impl Example for bool {
    /// A desktop switch to the user's desktop.
    fn example() -> Self {
        true
    }
}

impl Example for String {
    /// Empty.
    fn example() -> Self {
        Self::new()
    }
}

impl Example for verbatim_model::NotificationKind {
    fn example() -> Self {
        Self::Other
    }
}

impl Example for verbatim_model::NotificationProcessing {
    fn example() -> Self {
        Self::All
    }
}

impl Example for verbatim_model::Percent {
    /// 0.
    #[expect(clippy::expect_used, reason = "0 is a percentage")]
    fn example() -> Self {
        Self::try_from(0).expect("0 is a percentage")
    }
}

impl<T: Example, E> Example for Result<T, E> {
    /// The value's.
    fn example() -> Self {
        Ok(T::example())
    }
}

impl<T> Example for Option<T> {
    /// None.
    fn example() -> Self {
        None
    }
}

impl Example for super::Changed {
    /// The name.
    fn example() -> Self {
        Self::Name
    }
}

/// A UI Automation change of `property`, of the states by the toggle state.
///
/// # Panics
///
/// For a property whose changes no reader tells.
#[must_use]
#[expect(clippy::panic, reason = "a test names a told property")]
pub fn changed(property: PropertyId) -> FollowedEvent {
    use super::Changed;
    let told = [
        Changed::Name,
        Changed::Value,
        Changed::States(super::StateBy::ToggleState),
        Changed::Description,
        Changed::Suggestions,
        Changed::ItemStatus,
    ];
    let Some(changed) = told.into_iter().find(|changed| changed.id() == property) else {
        panic!("no reader tells a change of {property:?}");
    };
    FollowedEvent::PropertyChanged(changed)
}

/// `cached`, with `value` in place of what it holds of `id`.
///
/// # Panics
///
/// For a value of another kind than the property's.
#[must_use]
#[expect(clippy::expect_used, reason = "a test gives a value of its kind")]
pub fn recached(cached: &super::Cached, id: PropertyId, value: super::Reading) -> super::Cached {
    let super::PropertyReads(mut reads) = cached.clone().into();
    reads.retain(|read| read.id != id);
    reads.push(super::PropertyRead { id, value });
    super::Cached::new(super::PropertyReads(reads)).expect("of its kind")
}

/// The listener's tell of an event of `kind`: a `WinEvent` on window 1's
/// client object, as [`WinEvent::example`] makes it; a UI Automation event on
/// the element kept as token `token`, as [`DesktopEvent::example`] makes it; a hung window
/// 1.
///
/// # Panics
///
/// For a kind of a follow's or of a terminal's, which only an outpost tells.
#[must_use]
#[expect(clippy::panic, reason = "a test names a kind the listener tells")]
pub fn tell(kind: EventKind, token: u64) -> ListenerTell {
    match (WinEvent::example(kind), DesktopEvent::example(kind)) {
        (Some(event), _) => ListenerTell::WinEvent(win(event, client(1))),
        (None, Some(event)) => ListenerTell::Uia {
            tell: uia(event, token),
            checked: checked(),
        },
        (None, None) if kind == EventKind::UiaFocus => ListenerTell::UiaFocus(focus(token)),
        (None, None) if kind == EventKind::HungWindow => ListenerTell::Hung(HungTell {
            window: window_of_class(1, "Window"),
            process: ProcessKey::Run(RUN),
            stamp: STAMP,
        }),
        (None, None) => panic!("no listener tells {kind:?}"),
    }
}

/// An outpost's tell, on a follow, of the UI Automation event `event` on
/// the element it keeps as token `token`.
#[must_use]
pub fn followed(event: FollowedEvent, token: u64) -> ReaderOutpostTell {
    ReaderOutpostTell::Uia(followed_tell(event, token))
}

/// A foreground event of window `handle`'s own object, as the hook tells
/// it: of its client.
#[must_use]
pub fn foreground(handle: u64) -> WinEventTell {
    win(WinEvent::Foreground, client(handle))
}

/// What Windows tells of a window of class `class` that a rule can name, with no
/// control id.
#[must_use]
pub fn raw_window(class: &str) -> RawWindow {
    RawWindow {
        class: Class::of(class),
        control_id: 0,
    }
}

/// The facts of window `handle` of class `class`, its own root and the
/// foreground, in process 40.
#[must_use]
pub fn window_of_class(handle: u64, class: &str) -> Box<WindowFacts> {
    let facet = || Facet {
        handle: named(handle),
        raw: raw_window(class),
        process: ServingProcess::Process(Pid::of::<40>()),
        thread: thread(41),
    };
    let handle = named(handle);
    let facts = WindowFacts {
        window: facet(),
        parent: None,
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
            FromListener::Event { .. } | FromListener::Process(_) | FromListener::RulesInUse(_) => {
                Self::Nothing
            }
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

/// The first rules on windows, which hold none.
#[must_use]
pub const fn window_rules() -> verbatim_rule_types::WindowRules {
    verbatim_rule_types::WindowRules {
        generation: verbatim_rule_types::RulesGeneration::FIRST,
        windows_build: None,
        rules: Vec::new(),
    }
}

/// The same, as a reader's run holds them.
#[must_use]
pub fn held_rules() -> std::sync::Arc<verbatim_rule_types::WindowRules> {
    std::sync::Arc::new(window_rules())
}

/// The first rules of a run, which hold none.
#[must_use]
pub fn rules() -> verbatim_rule_types::ListenerRules {
    verbatim_rule_types::ListenerRules {
        windows: held_rules(),
        refusals: Vec::new(),
    }
}
