//! The ids a reader gives its objects, who keeps each, and [`NamesIds`],
//! which says what references a message holds
//! (ADR 0007, "The rewrite", "Where state lives").

use serde::{Deserialize, Serialize};

use super::message::RequestNumber;
use super::reference::Reference;

/// A reader's worker, never numbered twice in the reader's life. Only the
/// reader's crew mints one (`xtask/src/sealing.rs`); a message decodes one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct WorkerId(u64);

impl WorkerId {
    /// Worker `number`: for the reader's crew alone, which numbers each
    /// worker once.
    #[must_use]
    pub const fn mint(number: u64) -> Self {
        Self(number)
    }

    /// Its number, for a log and the crew's own places.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// Who keeps an object in a reader.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Keeper {
    /// The worker that read it, never used again.
    Worker(WorkerId),
    /// The reader's main thread, for an event's element.
    Root,
    /// Not the reader asked, so the id names nothing there.
    Elsewhere,
}

/// An object's id, never used again in its reader's life: who keeps it, and
/// that keeper's count.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Id {
    keeper: Keeper,
    number: u64,
}

impl Id {
    /// The id of object `number` of `keeper`. Only a reader mints one
    /// (`xtask/src/sealing.rs`).
    #[must_use]
    pub const fn mint(keeper: Keeper, number: u64) -> Self {
        Self { keeper, number }
    }

    /// Who keeps the object.
    #[must_use]
    pub const fn keeper(self) -> Keeper {
        self.keeper
    }
}

/// The generation of a peer, the number of the `Serve` that began it, so
/// never used again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PeerGeneration(pub RequestNumber);

/// A frame of a peer's that did not decode, as its `receive` line holds
/// it. No message has its fields, so a line's content reads back as one or
/// the other.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UndecodedFrame {
    /// The peer's generation.
    pub generation: PeerGeneration,
    /// The frame's body, lossily as text.
    pub undecoded: String,
}

/// Read from a reader's pipe to Core.
impl verbatim_windows_calls::api::HandOff for UndecodedFrame {
    fn route(&self) -> verbatim_windows_calls::api::route::Route {
        verbatim_windows_calls::api::route::Route::ReaderToCore
    }
}

/// Takes each reference a message holds.
pub type SeenRef<'a> = dyn FnMut(&mut Reference) + 'a;

/// A message's type, which says which references its values hold. Derived
/// with `#[derive(NamesIds)]`, whose every field's type must say so too;
/// `names_no_ids!` declares a type that holds none.
pub trait NamesIds {
    /// Calls `seen` for each reference this value holds, in order.
    fn names_ids(&mut self, seen: &mut SeenRef<'_>);
}

impl<T: NamesIds> NamesIds for Option<T> {
    fn names_ids(&mut self, seen: &mut SeenRef<'_>) {
        if let Some(item) = self {
            item.names_ids(seen);
        }
    }
}

impl<T: NamesIds> NamesIds for Vec<T> {
    fn names_ids(&mut self, seen: &mut SeenRef<'_>) {
        for item in self {
            item.names_ids(seen);
        }
    }
}

impl<T: NamesIds> NamesIds for Box<T> {
    fn names_ids(&mut self, seen: &mut SeenRef<'_>) {
        (**self).names_ids(seen);
    }
}

impl<T: NamesIds, E: NamesIds> NamesIds for Result<T, E> {
    fn names_ids(&mut self, seen: &mut SeenRef<'_>) {
        match self {
            Ok(item) => item.names_ids(seen),
            Err(error) => error.names_ids(seen),
        }
    }
}

impl<A: NamesIds, B: NamesIds> NamesIds for (A, B) {
    fn names_ids(&mut self, seen: &mut SeenRef<'_>) {
        self.0.names_ids(seen);
        self.1.names_ids(seen);
    }
}

/// Declares types whose values hold no reference.
macro_rules! names_no_ids {
    ($($type:ty),+ $(,)?) => {
        $(
            impl $crate::peer::NamesIds for $type {
                fn names_ids(&mut self, _seen: &mut $crate::peer::SeenRef<'_>) {}
            }
        )+
    };
}
pub(super) use names_no_ids;

names_no_ids!(
    (),
    bool,
    u8,
    u16,
    u32,
    std::num::NonZeroU32,
    std::num::NonZeroU8,
    i32,
    String,
    RequestNumber,
    verbatim_model::ActionName,
    verbatim_model::Backend,
    verbatim_model::EditSelection,
    verbatim_model::LanguageRun,
    verbatim_model::FormatRun,
    verbatim_model::Pid,
    verbatim_model::SelectionDifference,
    verbatim_model::TerminalColourRun,
    verbatim_model::TextDetails,
    verbatim_model::TextMovement,
    verbatim_model::TextUnit,
    verbatim_model::WindowHandle,
    verbatim_model::property::PropertyId,
    super::read::PropertyReads,
    super::read::Cached,
    verbatim_model::TraceId,
    super::failure::NoAnswer,
    super::failure::Failure,
    verbatim_model::objects::RuntimeId,
    verbatim_model::objects::FollowGroup,
    verbatim_model::objects::MsaaIds,
    verbatim_model::objects::Probe,
    super::window::WindowFacts,
);
