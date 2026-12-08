//! One constructor per message a test sends, so that a field added to one
//! changes one place.

use std::collections::{BTreeMap, BTreeSet};
use std::num::{NonZeroU32, NonZeroU64};

use super::batch::{NodeRead, Results, StepOutcome};
use super::identity::Identity;
use super::ids::{Id, IdRef, Keeper, NamesIds};
use super::message::{
    Answer, Asked, Handled, HeldView, Item, ItemSeq, Outcome, Part, RequestNumber, Time, ToPeer,
};
use super::position::{Counted, Position, WINDOW};
use super::program::{
    AppName, NodeWindow, ProcessKey, ProcessRun, Program, ProgramOf, ServedBy, ThreadId,
};
use super::tell::{Tell, Told};
use crate::event_kind::EventKind;
use crate::property::{PropertyAnswer, PropertyValues};
use crate::tell::{AcceptanceFacts, Payload, Relation, TellWindow, WindowFacet};
use crate::{Pid, WindowHandle};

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
        desktop: false,
    }
}

/// Thread `id`, the last thread for 0 or an id past a thread's.
#[must_use]
pub fn thread(id: u64) -> ThreadId {
    let id = u32::try_from(id).ok().and_then(NonZeroU32::new);
    ThreadId::from(id.unwrap_or(NonZeroU32::MAX))
}

/// A reference a reader sends, to its object `number` in window `handle`.
#[must_use]
pub fn sent<K>(number: u64, handle: u64) -> IdRef<K> {
    IdRef::sent(Id::mint(Keeper::Root, number), Some(window(handle)))
}

/// The read of node `number` in window `handle`, which has no identity.
#[must_use]
pub fn node_read(number: u64, handle: u64, mut values: PropertyValues) -> NodeRead {
    let none = |id| PropertyAnswer { id, value: None };
    values.0.extend(Identity::PROPERTIES.map(none));
    NodeRead {
        node: sent(number, handle),
        window: window(handle),
        values,
    }
}

/// The result of `number`: one step's outcome.
#[must_use]
pub fn result(number: RequestNumber, step: StepOutcome) -> Answer {
    ended(number, Outcome::Result(Results { steps: vec![step] }))
}

/// The ending of `number`.
#[must_use]
pub const fn ended(number: RequestNumber, outcome: Outcome) -> Answer {
    Answer {
        number,
        part: Part::Final(outcome),
    }
}

/// The item numbered `seq` of `number`.
#[must_use]
pub fn item(number: RequestNumber, seq: u32, item: Item) -> Answer {
    Answer {
        number,
        part: Part::Item {
            seq: ItemSeq(NonZeroU32::new(seq).unwrap_or(NonZeroU32::MIN)),
            item,
        },
    }
}

/// An event of process 40, on an element the reader keeps as token
/// `token`.
#[must_use]
pub fn tell(kind: EventKind, token: u64) -> Tell {
    // A UI Automation focus is native only in a window whose API is UI
    // Automation, which a class on NVDA's good list decides.
    let window = match kind {
        EventKind::UiaFocus => window_of_class(1, "RAIL_WINDOW"),
        _ => TellWindow::NoWindow,
    };
    Tell {
        kind,
        process: ProcessKey::Run(RUN),
        at: Time(0),
        object: Told::Element {
            token: sent(token, 1),
            runtime_id: crate::property::RuntimeId(vec![42, 1]),
        },
        cached: PropertyValues::default(),
        payload: Payload::None,
        window,
        checked: None,
    }
}

/// A foreground event of window `handle`.
#[must_use]
pub fn foreground(handle: u64) -> Tell {
    Tell {
        window: window_of_class(handle, "Window"),
        ..tell(EventKind::Foreground, handle)
    }
}

/// The facts of window `handle` of class `class`, its own root and the
/// foreground, in process 40.
#[must_use]
pub fn window_of_class(handle: u64, class: &str) -> TellWindow {
    let facet = || WindowFacet {
        handle: WindowHandle(handle),
        class: class.to_owned(),
        process: Some(Pid(40)),
        thread: 41,
    };
    let handle = WindowHandle(handle);
    let facts = AcceptanceFacts {
        window: facet(),
        parent_class: String::new(),
        root: facet(),
        root_owner: facet(),
        window_topmost: false,
        root_topmost: false,
        foreground: handle,
        foreground_root_owner: handle,
        window_to_foreground: Relation::Equal,
        root_owner_to_foreground: Relation::Equal,
        root_owner_is_foregrounds: true,
        active_window: handle,
        window_to_active: Relation::Equal,
        desktop: false,
        hidden_frame: false,
        hidden_frame_owned: false,
    };
    TellWindow::Found(Box::new(facts))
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
    /// Takes a message of Core's, releasing what it no longer names.
    ///
    /// # Errors
    ///
    /// How the message breaks the protocol.
    pub fn read(&mut self, message: &mut ToPeer) -> Result<(), String> {
        let held = match &*message {
            ToPeer::Ask(ask) => &ask.held,
            ToPeer::Cancel(cancel) => &cancel.held,
            ToPeer::HeldView(held) => held,
            // It names no object.
            ToPeer::Watch(_) | ToPeer::Assign(_) => return Ok(()),
        };
        self.held = held.clone();
        let held = &self.held;
        self.kept.retain(|id, sent| held.keeps(*id, *sent));
        if let Some(id) = held.ids.iter().find(|id| !self.kept.contains_key(id)) {
            return Err(format!("Core names {id:?}, which was released"));
        }
        match message {
            ToPeer::Ask(ask) => {
                if !self.open.insert(ask.number) {
                    return Err(format!("{:?} was asked twice", ask.number));
                }
                let Asked::Batch(batch) = &mut ask.ask;
                {
                    let mut wrong = None;
                    batch.names_ids(&mut |named| {
                        let id = named.id();
                        if id.keeper() != Keeper::Elsewhere && !held.ids.contains(&id) {
                            wrong =
                                Some(format!("a batch names {named:?}, which Core does not hold"));
                        }
                        if named.release().is_some() {
                            wrong = Some(format!("a batch carries Core's own {named:?}"));
                        }
                    });
                    if let Some(wrong) = wrong {
                        return Err(wrong);
                    }
                }
            }
            ToPeer::Cancel(cancel) => {
                for (number, _) in &cancel.cancelled {
                    self.open.remove(number);
                }
            }
            ToPeer::HeldView(_) | ToPeer::Watch(_) | ToPeer::Assign(_) => {}
        }
        Ok(())
    }

    /// Counts `answer` as sent, keeping the ids it brings; whether its
    /// request was open.
    pub fn send(&mut self, answer: &mut Answer) -> bool {
        let sent = self.counted.count();
        answer.names_ids(&mut |brought| {
            self.kept.insert(brought.id(), sent);
        });
        match answer.part {
            Part::Item { .. } => self.open.contains(&answer.number),
            Part::Final(_) => self.open.remove(&answer.number),
        }
    }

    /// Whether it may send no more until Core has stepped more of it.
    #[must_use]
    pub const fn full(&self) -> bool {
        self.counted.beyond(self.held.handled) >= WINDOW
    }
}
