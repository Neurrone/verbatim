//! One constructor per message a test sends, so that a field added to one
//! changes one place.

use std::collections::{BTreeMap, BTreeSet};
use std::num::{NonZeroU32, NonZeroU64};

use super::batch::{Batch, Done, Following, NodeRead, Op, Results, StepOutcome};
use super::ids::{Id, IdRef, Keeper, NamesIds};
use super::message::{
    Answer, Asked, Handled, HeldView, Item, ItemSeq, Outcome, Part, RequestNumber, Time, ToPeer,
};
use super::position::{Counted, Fate, Position, WINDOW};
use super::tell::{Tell, Told};
use crate::event_kind::EventKind;
use crate::property::PropertyValues;
use crate::request::NodeWindow;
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

/// A top-level window of process 40.
#[must_use]
pub const fn window(handle: u64) -> NodeWindow {
    NodeWindow {
        handle: WindowHandle(handle),
        top_level: WindowHandle(handle),
        root_owner: WindowHandle(handle),
        process: Some(Pid(40)),
        thread: 41,
        desktop: false,
    }
}

/// A reference a reader sends, to its object `number` in window `handle`.
#[must_use]
pub const fn sent<K>(number: u64, handle: u64) -> IdRef<K> {
    IdRef::sent(Id::mint(Keeper::Root, number), Some(window(handle)))
}

/// The read of node `number` in window `handle`.
#[must_use]
pub const fn node_read(number: u64, handle: u64, values: PropertyValues) -> NodeRead {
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
    Tell {
        kind,
        process: Pid(40),
        thread: 41,
        at: Time(0),
        object: Told::Element {
            token: sent(token, 1),
            runtime_id: crate::property::RuntimeId(vec![42, 1]),
        },
        cached: PropertyValues::default(),
        payload: Payload::None,
        window: TellWindow::NoWindow,
        owners: Vec::new(),
        checked: None,
    }
}

/// A foreground event of window `handle`, owned by `owners`.
#[must_use]
pub fn foreground(handle: u64, owners: &[u64]) -> Tell {
    let facet = || WindowFacet {
        handle: WindowHandle(handle),
        class: "Window".to_owned(),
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
    Tell {
        window: TellWindow::Found(Box::new(facts)),
        owners: owners.iter().copied().map(WindowHandle).collect(),
        ..tell(EventKind::Foreground, handle.0)
    }
}

/// A peer's side of its pipe, kept by the protocol's rules, for what stands
/// in for a peer.
#[derive(Debug)]
pub struct Side {
    /// The requests it has yet to end.
    pub open: BTreeSet<RequestNumber>,
    /// The follow each batch it has yet to answer may open.
    pub opens: BTreeMap<RequestNumber, RequestNumber>,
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
            opens: BTreeMap::new(),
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
            ToPeer::Ack(held) => held,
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
                if let Asked::Batch(batch) = &mut ask.ask {
                    let mut wrong = None;
                    batch.names_ids(&mut |named| {
                        if !held.ids.contains(&named.id()) {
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
                    if let Some(follow) = opened(batch) {
                        self.open.insert(follow);
                        self.opens.insert(ask.number, follow);
                    }
                }
            }
            ToPeer::Cancel(cancel) => {
                for (number, _) in &cancel.cancelled {
                    self.open.remove(number);
                    if let Some(follow) = self.opens.remove(number) {
                        self.open.remove(&follow);
                    }
                }
            }
            ToPeer::Ack(_) => {}
        }
        Ok(())
    }

    /// Counts `answer` as sent, keeping the ids it brings; whether its
    /// request was open.
    pub fn send(&mut self, answer: &mut Answer) -> bool {
        self.counted.count(Fate::Sent);
        if let Handled::Through(sent) = self.counted.through() {
            answer.names_ids(&mut |brought| {
                self.kept.insert(brought.id(), sent);
            });
        }
        let Part::Final(outcome) = &answer.part else {
            return self.open.contains(&answer.number);
        };
        let follow = self.opens.remove(&answer.number);
        let opened =
            |step: &StepOutcome| matches!(step, StepOutcome::Done(Done::Follow(Following::Opened)));
        let opened =
            matches!(outcome, Outcome::Result(results) if results.steps.iter().any(opened));
        if let (Some(follow), false) = (follow, opened) {
            self.open.remove(&follow);
        }
        self.open.remove(&answer.number)
    }

    /// Whether it may send no more until Core has stepped more of it.
    #[must_use]
    pub const fn full(&self) -> bool {
        self.counted.beyond(self.held.handled) >= WINDOW
    }
}

/// The follow `batch` opens.
#[must_use]
fn opened(batch: &Batch) -> Option<RequestNumber> {
    batch.steps().iter().find_map(|step| match &step.op {
        Op::Follow(follow) => Some(follow.number),
        _ => None,
    })
}
