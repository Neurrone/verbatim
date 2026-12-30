//! The events a rule can be about: a backend with a kind that backend
//! sends, so a kind the other one alone sends cannot be written for it.

use std::fmt;

use serde::{Deserialize, Serialize};
use verbatim_model::Backend;

use crate::names::{FocusKind, MsaaKind, UiaFocusKind, UiaKind};
use crate::vocabulary::Vocabulary as _;

/// A kind of event, from the backend that sends it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Event {
    /// One MSAA sends.
    Msaa(MsaaKind),
    /// One UI Automation sends.
    Uia(UiaKind),
}

/// An event that moves the focus, from the backend that sends it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FocusEvent {
    /// One MSAA sends.
    Msaa(FocusKind),
    /// One UI Automation sends.
    Uia(UiaFocusKind),
}

impl Event {
    /// Every kind `backend` sends.
    #[must_use]
    pub fn sent_by(backend: Backend) -> Vec<Self> {
        match backend {
            Backend::Uia => UiaKind::ALL.iter().copied().map(Self::Uia).collect(),
            Backend::Msaa => MsaaKind::ALL.iter().copied().map(Self::Msaa).collect(),
        }
    }

    /// Every kind of `backend` that `kind = "any"` covers.
    #[must_use]
    pub fn in_any(backend: Backend) -> Vec<Self> {
        let is_in_any = |event: &Self| match event {
            Self::Uia(kind) => kind.is_in_any(),
            Self::Msaa(kind) => kind.is_in_any(),
        };
        let sent = Self::sent_by(backend).into_iter();
        sent.filter(is_in_any).collect()
    }

    /// The kind of this name, or `None` if `backend` never sends one.
    #[must_use]
    pub fn named(backend: Backend, name: &str) -> Option<Self> {
        match backend {
            Backend::Uia => UiaKind::named(name).map(Self::Uia),
            Backend::Msaa => MsaaKind::named(name).map(Self::Msaa),
        }
    }

    /// Its kind's name in a rule file.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Msaa(kind) => kind.name(),
            Self::Uia(kind) => kind.name(),
        }
    }

    /// Which backend sends it.
    #[must_use]
    pub const fn backend(self) -> Backend {
        match self {
            Self::Msaa(_) => Backend::Msaa,
            Self::Uia(_) => Backend::Uia,
        }
    }

    /// The same as an event that moves the focus, or `None` if it does not.
    #[must_use]
    pub fn focus(self) -> Option<FocusEvent> {
        match self {
            Self::Msaa(kind) => FocusKind::named(kind.name()).map(FocusEvent::Msaa),
            Self::Uia(kind) => UiaFocusKind::named(kind.name()).map(FocusEvent::Uia),
        }
    }
}

impl FocusEvent {
    /// The same among every kind of event.
    #[must_use]
    pub const fn event(self) -> Event {
        match self {
            Self::Msaa(FocusKind::Focus) => Event::Msaa(MsaaKind::Focus),
            Self::Msaa(FocusKind::Foreground) => Event::Msaa(MsaaKind::Foreground),
            Self::Msaa(FocusKind::MenuStart) => Event::Msaa(MsaaKind::MenuStart),
            Self::Uia(UiaFocusKind::Focus) => Event::Uia(UiaKind::Focus),
            Self::Uia(UiaFocusKind::MenuStart) => Event::Uia(UiaKind::MenuStart),
        }
    }
}

/// As a refusal names it: `MSAA "focus"`.
impl fmt::Display for Event {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let backend = match self.backend() {
            Backend::Uia => "UI Automation",
            Backend::Msaa => "MSAA",
        };
        write!(f, "{backend} \"{}\"", self.name())
    }
}
