//! One constructor per message a test sends, so that a field added to one
//! changes one place.

use std::num::{NonZeroU32, NonZeroU64};

use super::batch::{NodeRead, Results, StepOutcome};
use super::ids::{Id, IdKind, IdPlace, IdRef, Minted};
use super::message::{Answer, Item, ItemSeq, Outcome, Part, RequestNumber, Time};
use super::tell::{Tell, Told};
use crate::event_kind::EventKind;
use crate::property::PropertyValues;
use crate::request::NodeWindow;
use crate::tell::{AcceptanceFacts, Payload, Relation, TellWindow, WindowFacet};
use crate::{Pid, WindowHandle};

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

/// An id a reader mints for an object in window `handle`.
#[must_use]
pub const fn minted(kind: IdKind, number: u64, handle: u64) -> Minted {
    Minted {
        id: Id::mint(kind, number),
        window: Some(window(handle)),
    }
}

/// The id at `at` in the table of the answer to `of`.
#[must_use]
pub const fn id<K>(of: RequestNumber, at: u16) -> IdRef<K> {
    IdRef::at(IdPlace { of: of.0, at })
}

/// The read of a node in window `handle`, the first id of its answer.
#[must_use]
pub fn node_read(of: RequestNumber, handle: u64, values: PropertyValues) -> NodeRead {
    NodeRead {
        node: Some(id(of, 0)),
        window: window(handle),
        values,
    }
}

/// The result of `number`: one step's outcome, with the ids it brings.
#[must_use]
pub fn result(number: RequestNumber, ids: Vec<Minted>, step: StepOutcome) -> Answer {
    ended(
        number,
        Outcome::Result(Results {
            ids,
            steps: vec![step],
        }),
    )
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
/// `token`, told under the follow `of`.
#[must_use]
pub fn tell(of: RequestNumber, kind: EventKind, token: u64) -> Tell {
    Tell {
        ids: vec![minted(IdKind::Token, token, 1)],
        kind,
        process: Pid(40),
        thread: 41,
        at: Time(0),
        object: Told::Element {
            token: id(of, 0),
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
pub fn foreground(of: RequestNumber, handle: u64, owners: &[u64]) -> Tell {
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
        ..tell(of, EventKind::Foreground, handle.0)
    }
}
