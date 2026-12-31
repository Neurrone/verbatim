//! The facts about objects and windows that the rewrite's messages carry
//! and that its readers mint: MSAA ids, UI Automation runtime ids, probes
//! of a window for a provider, followed groups and window relations.

use std::num::NonZeroI32;

use serde::{Deserialize, Serialize};

use crate::WindowHandle;
pub use crate::windows_numbers::childid::CHILDID_SELF;
pub use crate::windows_numbers::objid;

/// An MSAA object's ids, ordered by window, object and child.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct MsaaIds {
    /// The window.
    pub window: WindowHandle,
    /// The object id.
    pub object: i32,
    /// The child id.
    pub child: i32,
}

impl MsaaIds {
    /// These ids as an object made by them holds them.
    #[must_use]
    pub const fn event_ids(self) -> EventIds {
        EventIds {
            window: Some(self.window),
            object: self.object,
            child: self.child,
        }
    }

    /// These ids as those of an object held by the child id `held_child`.
    #[must_use]
    pub const fn held_at(self, held_child: i32) -> HeldIds {
        HeldIds {
            event: Some(self.event_ids()),
            held_child,
        }
    }
}

/// The event ids an MSAA object holds, NVDA's `event_windowHandle`,
/// `event_objectID` and `event_childID`: those it was made by, or those its
/// identity string names, all three taken together even where the string
/// names window 0 (`NVDAObjects/IAccessible/__init__.py` 802 to 807, and
/// 829, which replaces only a window never given). Two objects whose ids
/// name no window are the same as NVDA's 0 equals 0
/// (`isDuplicateIAccessibleEvent`, 863 to 872).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct EventIds {
    /// The window, `None` where the identity string names 0; written as 0.
    #[serde(with = "crate::event::window_or_zero")]
    pub window: Option<WindowHandle>,
    /// The object id.
    pub object: i32,
    /// The child id.
    pub child: i32,
}

impl EventIds {
    /// The ids Windows can be asked for the object by, `None` for ones that
    /// name no window.
    #[must_use]
    pub fn msaa_ids(self) -> Option<MsaaIds> {
        let (object, child) = (self.object, self.child);
        self.window.map(|window| MsaaIds {
            window,
            object,
            child,
        })
    }
}

impl From<MsaaIds> for EventIds {
    fn from(ids: MsaaIds) -> Self {
        ids.event_ids()
    }
}

/// The MSAA ids a focus was read by, with the child id the outpost holds
/// the object by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HeldIds {
    /// The ids the event named; for a focus a redirect took to its
    /// focused child, that child's ids, as NVDA builds the redirected
    /// object with the child's id as its event's; for an object reached
    /// from another, by `accFocus`, `accParent` or a child, the address its
    /// identity string names; and `None` for one with no identity string,
    /// which has no address of its own, so that no event is its duplicate,
    /// as NVDA's object built with no event takes its ids from
    /// `IAccIdentity` or has none
    /// (`NVDAObjects/IAccessible/__init__.py` 799 to 808).
    pub event: Option<EventIds>,
    /// The child id the outpost holds the object by.
    pub held_child: i32,
}

/// What tells an `IAccessible2` object from another without a call: its window
/// and its unique id, which is its own only within that window.
#[derive(Clone, Copy, Debug)]
pub struct Ia2Key {
    /// Its window.
    pub window: WindowHandle,
    /// Its `uniqueID`, `None` for one that answered 0 or failed to answer.
    pub unique_id: Option<NonZeroI32>,
}

impl Ia2Key {
    /// Whether both are one object, `None` when their keys do not say and the
    /// rest of what is known of them must: those in two windows are never one,
    /// and in one window the unique ids decide once either has one
    /// (`_isEqual`, `NVDAObjects/IAccessible/__init__.py` 914 to 928). Core's
    /// comparison of identities and a reader's of the nodes it holds both ask
    /// this.
    #[must_use]
    pub fn same(self, other: Self) -> Option<bool> {
        if self.window != other.window {
            return Some(false);
        }
        self.unique_id
            .or(other.unique_id)
            .map(|_| self.unique_id == other.unique_id)
    }
}

/// A probe of a window for a UI Automation provider: one raw
/// `WM_GETOBJECT` for the UI Automation root object, waiting at most 3
/// seconds (`docs/parity/backends.md`, "The UIA provider probe"). A window
/// that a rule decides by its program's version is sent none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Probe {
    /// The window.
    pub window: WindowHandle,
    /// The thread that owns it, which keys the verdict with the window.
    pub thread: super::ThreadId,
    /// What the window answered, or the rule said.
    pub answer: ProviderAnswer,
    /// When the probe began, in microseconds on the run's shared clock.
    pub began_us: u64,
}

/// What a [`Probe`] came to, parsed where the probe is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProviderAnswer {
    /// It has a UI Automation provider NVDA uses.
    Provider,
    /// It answered with no provider, or with one NVDA does not use.
    NoProvider,
    /// It did not answer within the probe's wait, or Windows judged its
    /// thread hung and did not wait.
    TimedOut,
    /// Windows refused or failed the message.
    Failed,
    /// The window was not asked: the rules, which here know its program's
    /// version, say that it is read through this interface.
    ByRule(crate::Backend),
}

impl ProviderAnswer {
    /// The API a window that answered so is read through
    /// (`docs/parity/backends.md`, "The UIA provider probe").
    #[must_use]
    #[expect(
        clippy::match_same_arms,
        reason = "each answer says what it decides, so that a new answer is decided too"
    )]
    pub const fn backend(self) -> crate::Backend {
        match self {
            Self::Provider => crate::Backend::Uia,
            Self::NoProvider => crate::Backend::Msaa,
            // A window too busy to answer is read through MSAA, as NVDA's
            // cancelled check answers "no provider".
            Self::TimedOut => crate::Backend::Msaa,
            // As NVDA's helper answers "no provider" on an error.
            Self::Failed => crate::Backend::Msaa,
            Self::ByRule(backend) => backend,
        }
    }
}

/// How long a probe's answer stands from the probe's start, in
/// microseconds: NVDA's half-second cache period, timed from the probe's
/// start (`nvda/source/UIAHandler/__init__.py` 1368 to 1381,
/// `isUIAWindow`). Core's backend
/// cache keeps a verdict this long, and a listener's check thread makes
/// no second probe of a window within it.
pub const PROBE_LIFE_US: u64 = 500_000;

/// Whether the answer of a probe begun at `began_us` stands at `at_us`:
/// it began no earlier than [`PROBE_LIFE_US`] before.
#[must_use]
pub fn probe_stands(began_us: u64, at_us: u64) -> bool {
    began_us.saturating_add(PROBE_LIFE_US) >= at_us
}

/// The events a followed node's registration takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FollowGroup {
    /// The base group: property changes and the caret event, for every
    /// focus but those below, text fields included.
    Base,
    /// The extended group, adding text changes, for Word's document alone
    /// (`nvda/source/UIAHandler/__init__.py` 145 to 151 and 697 to 724,
    /// `addLocalEventHandlerGroupToElement`).
    Extended,
    /// A terminal: the extended group, but a console host's terminal
    /// without its text and caret events, which its console's own events
    /// tell.
    Terminal {
        /// Whether its window is a console host's.
        console: bool,
    },
}

/// A UI Automation runtime id.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RuntimeId(pub Vec<i32>);

/// How a window stands to another, by `IsChild`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WindowRelation {
    /// The same window.
    Equal,
    /// A descendant of it.
    Under,
    /// Neither.
    Outside,
}

/// An element's runtime id, never empty: an element with an empty one is
/// told from no other, so it has no identity and its events are never
/// merged. The one parse of the rule, made where the id is read, and again
/// where a peer's message is read.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "RuntimeId", into = "RuntimeId")]
pub struct ElementKey(RuntimeId);

impl TryFrom<RuntimeId> for ElementKey {
    type Error = &'static str;

    fn try_from(runtime_id: RuntimeId) -> Result<Self, Self::Error> {
        Self::of(runtime_id).ok_or("an empty runtime id is no element's key")
    }
}

impl From<ElementKey> for RuntimeId {
    fn from(key: ElementKey) -> Self {
        key.0
    }
}

impl ElementKey {
    /// The key of `runtime_id`, `None` for an empty one.
    #[must_use]
    pub fn of(runtime_id: RuntimeId) -> Option<Self> {
        (!runtime_id.0.is_empty()).then_some(Self(runtime_id))
    }

    /// Its runtime id.
    #[must_use]
    pub const fn runtime_id(&self) -> &RuntimeId {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::ProviderAnswer;
    use crate::Backend;

    /// A window is read through UI Automation only when its probe found a
    /// provider: one that found none, timed out or failed is read through MSAA,
    /// as NVDA's helper answers "no provider" on a cancelled or failed call
    /// (`docs/parity/backends.md`, "The UIA provider probe"). A window a rule
    /// answered for is read through the API the rule names.
    #[test]
    fn a_probe_decides_ui_automation_only_for_a_provider() {
        for (answer, backend) in [
            (ProviderAnswer::Provider, Backend::Uia),
            (ProviderAnswer::NoProvider, Backend::Msaa),
            (ProviderAnswer::TimedOut, Backend::Msaa),
            (ProviderAnswer::Failed, Backend::Msaa),
            (ProviderAnswer::ByRule(Backend::Uia), Backend::Uia),
            (ProviderAnswer::ByRule(Backend::Msaa), Backend::Msaa),
        ] {
            assert_eq!(answer.backend(), backend, "{answer:?}");
        }
    }
}
