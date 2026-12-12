//! One constructor per message a test sends, so that a field added to one
//! changes one place.

use std::collections::{BTreeMap, BTreeSet};
use std::num::{NonZeroU32, NonZeroU64};

use super::batch::{Done, NodeRead, Results, StepOutcome};
use super::ids::{Id, Keeper, MsaaNodeRef, NamesIds, NodeRef, Sent, UiaNodeRef};
use super::message::{
    Answer, FromListener, FromOutpost, Handled, HeldView, ListenerResult, Outcome, OutpostResult,
    RequestNumber, Spent, Time, Worked,
};
use super::position::{Counted, Position, WINDOW};
use super::program::{AppName, NodeWindow, ProcessKey, ProcessRun, Program, ProgramOf, ServedBy};
use super::properties::{NodeApi, ReadSet};
use super::read::{PropertyRead, PropertyReads};
use super::subject::{Subject, SubjectSeal};
use super::window::{Active, Facet, InFront, Topmost, WindowFacts};
use super::{Payload, Tell, Told};
use verbatim_model::ThreadId;
use verbatim_model::class::Class;
use verbatim_model::event_kind::EventKind;
use verbatim_model::objects::{ElementKey, WindowRelation};
use verbatim_model::property::PropertyId;
use verbatim_model::window::ServingProcess;
use verbatim_model::{Pid, WindowHandle};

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
    pid: Pid(40),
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

/// A top-level window of process 40, on a thread of its own.
#[must_use]
pub fn window(handle: u64) -> NodeWindow {
    NodeWindow {
        handle: WindowHandle(handle),
        top_level: WindowHandle(handle),
        root_owner: WindowHandle(handle),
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
pub fn sent<R: Sent>(number: u64, handle: u64) -> R {
    R::sent(Id::mint(Keeper::Root, number), Some(window(handle)))
}

/// A reference a reader sends to its UI Automation element `number` in
/// window `handle`.
#[must_use]
pub fn node(number: u64, handle: u64) -> NodeRef {
    NodeRef::Uia(sent(number, handle))
}

/// A reference a reader sends to its plain MSAA object `number` in window
/// `handle`.
#[must_use]
pub fn msaa_node(number: u64, handle: u64) -> NodeRef {
    NodeRef::Msaa(MsaaNodeRef::Plain(sent(number, handle)))
}

/// The read of UI Automation node `number` in window `handle`, which has no
/// identity: its runtime id, the one identity property its API is asked,
/// was read as none.
#[must_use]
pub fn node_read(number: u64, handle: u64, mut values: PropertyReads) -> NodeRead {
    values.0.push(PropertyRead {
        id: PropertyId::RuntimeId,
        value: Ok(None),
    });
    NodeRead {
        node: node(number, handle),
        window: window(handle),
        values,
    }
}

/// The read of plain MSAA object `number` in window `handle`, which has no
/// identity: its address, the one identity property its API is asked, was
/// read as none.
#[must_use]
pub fn msaa_read(number: u64, handle: u64, mut values: PropertyReads) -> NodeRead {
    values.0.push(PropertyRead {
        id: PropertyId::MsaaAddress,
        value: Ok(None),
    });
    NodeRead {
        node: msaa_node(number, handle),
        window: window(handle),
        values,
    }
}

/// `read` as a reader answers it: of the values a test gave, only those
/// asked of a node of its reference's API, with its identity's property,
/// so that a test may give a set's values once whichever API it answers.
#[must_use]
pub fn as_answered(mut read: NodeRead) -> NodeRead {
    keep_asked(&mut read);
    read
}

/// Keeps of `read`'s values those a reader answers ([`as_answered`]).
fn keep_asked(read: &mut NodeRead) {
    let api = NodeApi::of(&read.node);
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
        Done::Read(read) => keep_asked(read),
        Done::Test(tested) => keep_asked(&mut tested.node),
        Done::Related(reads) => reads.iter_mut().for_each(keep_asked),
        Done::Ancestors(ancestry) => ancestry.ancestors.iter_mut().for_each(keep_asked),
        Done::Descendants(descended) => {
            for each in &mut descended.nodes {
                keep_asked(&mut each.node);
            }
        }
        Done::IsOneOf(_)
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
pub fn focus_subject<R>() -> Subject<R>
where
    Subject<UiaNodeRef>: Into<Subject<R>>,
{
    Subject::<UiaNodeRef>::focus(SubjectSeal::fixture()).into()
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

/// An event of process 40, on an element the reader keeps as token
/// `token`.
#[must_use]
pub fn tell(kind: EventKind, token: u64) -> Tell {
    // A UI Automation focus is native only in a window whose API is UI
    // Automation, which a class on NVDA's good list decides.
    let window = match kind {
        EventKind::UiaFocus => Ok(Some(window_of_class(1, "RAIL_WINDOW"))),
        EventKind::MsaaFocus
        | EventKind::Foreground
        | EventKind::ShellForeground
        | EventKind::MenuStart
        | EventKind::MenuEnd
        | EventKind::PopupStart
        | EventKind::PopupEnd
        | EventKind::SwitchEnd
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
        | EventKind::UiaMenuOpened
        | EventKind::UiaElementSelected
        | EventKind::UiaWindowOpened
        | EventKind::UiaNotification
        | EventKind::UiaProgress
        | EventKind::UiaPropertyChanged
        | EventKind::UiaTextChanged
        | EventKind::UiaTextSelectionChanged
        | EventKind::ConsoleCaret
        | EventKind::ConsoleUpdateRegion
        | EventKind::ConsoleUpdateSimple
        | EventKind::ConsoleUpdateScroll
        | EventKind::ConsoleLayout
        | EventKind::TerminalChanged
        | EventKind::HungWindow => Ok(None),
    };
    Tell {
        kind,
        process: ProcessKey::Run(RUN),
        at: Time(0),
        object: Told::Element {
            token: sent(token, 1),
            runtime_id: element_key(&[42, 1]),
        },
        // Every property its kind is cached with, each read as absent.
        cached: PropertyReads(
            (kind.entry().cached.iter())
                .map(|id| PropertyRead {
                    id: *id,
                    value: Ok(None),
                })
                .collect(),
        ),
        payload: Payload::None,
        window,
        checked: None,
    }
}

/// A foreground event of window `handle`.
#[must_use]
pub fn foreground(handle: u64) -> Tell {
    Tell {
        window: Ok(Some(window_of_class(handle, "Window"))),
        ..tell(EventKind::Foreground, handle)
    }
}

/// The facts of window `handle` of class `class`, its own root and the
/// foreground, in process 40.
#[must_use]
pub fn window_of_class(handle: u64, class: &str) -> Box<WindowFacts> {
    let facet = || Facet {
        handle: WindowHandle(handle),
        class: Class::of(class),
        process: ServingProcess::Process(Pid(40)),
        thread: thread(41),
    };
    let handle = WindowHandle(handle);
    let facts = WindowFacts {
        window: facet(),
        parent_class: None,
        root: facet(),
        root_owner: facet(),
        topmost: Topmost::Neither,
        foreground: Some(InFront {
            window: handle,
            class: Class::of(class),
            process: ServingProcess::Process(Pid(40)),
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
                if named.release().is_some() {
                    wrong = Some(format!("a batch carries Core's own {named:?}"));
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
