//! A child of Core's as both sides of its pipe name it: its message, the
//! JSON its pipe carries, and its log's name, each said once for Core's
//! shell and the replay.

use std::num::NonZeroU32;

use serde::Serialize;
use verbatim_core::{ChildKind, Input, ToChild};
use verbatim_model::Pid;
use verbatim_protocol::peer::{FromListener, FromOutpost, PeerGeneration, UndecodedFrame};
use verbatim_windows_calls::ids::{LogId, ReaderRole};

/// A child's message, of its pair's, written in a recording as the pair
/// writes it.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum FromChild {
    /// The listener's.
    Listener(FromListener),
    /// An outpost's, in either of its states.
    Outpost(FromOutpost),
}

/// Read from a reader's pipe to Core.
impl verbatim_windows_calls::api::HandOff for FromChild {
    fn route(&self) -> verbatim_windows_calls::api::route::Route {
        verbatim_windows_calls::api::route::Route::ReaderToCore
    }
}

impl FromChild {
    /// The message of a child of `kind` that `content`, a `receive` line's,
    /// holds.
    ///
    /// # Errors
    ///
    /// The content is none of the child's pair's.
    pub fn read(kind: ChildKind, content: &str) -> serde_json::Result<Self> {
        match kind {
            ChildKind::Listener => serde_json::from_str(content).map(Self::Listener),
            ChildKind::Outpost => serde_json::from_str(content).map(Self::Outpost),
        }
    }

    /// The reducer's input of it, from `generation`.
    #[must_use]
    pub fn input(self, generation: PeerGeneration) -> Input {
        match self {
            Self::Listener(message) => Input::Listener(generation, message),
            Self::Outpost(message) => Input::Outpost(generation, message),
        }
    }
}

impl From<FromListener> for FromChild {
    fn from(message: FromListener) -> Self {
        Self::Listener(message)
    }
}

impl From<FromOutpost> for FromChild {
    fn from(message: FromOutpost) -> Self {
        Self::Outpost(message)
    }
}

/// The frame that did not decode which `content`, a `receive` line's, holds;
/// none for a message.
#[must_use]
pub fn undecoded(content: &str) -> Option<UndecodedFrame> {
    serde_json::from_str(content).ok()
}

/// A message of Core's to a child, as the child's pipe carries it: its
/// pair's, without what Core knows it by.
#[derive(Debug)]
pub struct Carried<'a>(pub &'a ToChild);

impl Serialize for Carried<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.0 {
            ToChild::UnstartedListener(message) => message.serialize(serializer),
            ToChild::Listener(message) => message.serialize(serializer),
            ToChild::Unassigned(message) => message.serialize(serializer),
            ToChild::Assigned(message) => message.serialize(serializer),
            // Its pair's variant of the same name, in each of the four.
            ToChild::Recording(message) => {
                serializer.serialize_newtype_variant("ToReader", 0, "Recording", message)
            }
        }
    }
}

/// The name of the log of the child of `generation`, a `kind` with process
/// `pid`, of the Core of generation `core`.
#[must_use]
pub fn child_log(core: NonZeroU32, kind: ChildKind, pid: Pid, generation: PeerGeneration) -> LogId {
    LogId::Reader {
        role: match kind {
            ChildKind::Listener => ReaderRole::Listener,
            ChildKind::Outpost => ReaderRole::Outpost,
        },
        pid: pid.into(),
        generation: core,
        peer: generation.0.0,
    }
}

/// What kind of child a log of `role` is.
#[must_use]
pub const fn kind_of(role: ReaderRole) -> ChildKind {
    match role {
        ReaderRole::Listener => ChildKind::Listener,
        ReaderRole::Outpost => ChildKind::Outpost,
    }
}
