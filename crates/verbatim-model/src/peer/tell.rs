//! The tell: an event a reader heard, as an item of the follow it was heard
//! under (`docs/design/rewrite/design.md`, "Items").

use serde::{Deserialize, Serialize};
use verbatim_names_ids::NamesPlaces;

use super::ids::{IdRef, Minted, Node, Token};
use super::message::Time;
use crate::event_kind::EventKind;
use crate::property::{PropertyValues, RuntimeId};
use crate::request::{MsaaIds, Probe};
use crate::tell::{Payload, Read, TellWindow};
use crate::{Pid, WindowHandle};

/// An event a reader heard.
#[derive(Debug, PartialEq, Serialize, Deserialize, NamesPlaces)]
pub struct Tell {
    /// The ids it brings.
    pub ids: Vec<Minted>,
    /// What happened.
    pub kind: EventKind,
    /// The process that serves the object.
    pub process: Pid,
    /// The thread that raised it, 0 when none is known.
    pub thread: u32,
    /// When the reader received it.
    pub at: Time,
    /// The object it names.
    pub object: Told,
    /// The values cached with it.
    pub cached: PropertyValues,
    /// What its kind brings beyond them.
    pub payload: Payload,
    /// The window it is judged by, with the facts it is judged on.
    pub window: TellWindow,
    /// For a foreground event, the foreground window's owners, nearest
    /// first; empty for any other.
    pub owners: Vec<WindowHandle>,
    /// What the listener found at delivery, for an event it checks.
    pub checked: Option<Checked>,
}

/// The object a tell names.
#[derive(Debug, PartialEq, Serialize, Deserialize, NamesPlaces)]
pub enum Told {
    /// An element the reader keeps.
    Element {
        /// Its token.
        token: IdRef<Token>,
        /// Its runtime id.
        runtime_id: RuntimeId,
    },
    /// An element the reader keeps nothing for.
    Followed {
        /// Its runtime id.
        runtime_id: RuntimeId,
    },
    /// The node a follow follows.
    Node(IdRef<Node>),
    /// An MSAA object.
    Msaa(MsaaIds),
}

/// What the listener found at an event's delivery, by the calls NVDA's
/// handler for it makes.
#[derive(Debug, PartialEq, Serialize, Deserialize, NamesPlaces)]
pub struct Checked {
    /// The provider probe of its nearest window, when one was needed.
    pub probe: Option<Probe>,
    /// Whether the element has the keyboard focus, when read.
    pub keyboard_focus: Option<Read<bool>>,
    /// For each kept element with the event's runtime id, whether it still
    /// has the keyboard focus.
    pub kept: Vec<(IdRef<Token>, Read<bool>)>,
    /// Whether it has a previous sibling, when read.
    pub previous_sibling: Option<Read<bool>>,
}

crate::names_no_ids!(Minted, Time, Read<bool>);
