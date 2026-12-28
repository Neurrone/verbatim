//! The events a rule can be about: a backend with a kind that backend
//! sends, so a kind the other one alone sends cannot be written for it.

use std::fmt;

use serde::{Deserialize, Serialize};
use verbatim_model::Backend;

use crate::names::{FocusKind, MsaaKind, UiaKind};
use crate::vocabulary::Vocabulary as _;

/// A kind of event, from the backend that sends it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Event {
    /// One MSAA sends.
    Msaa(MsaaKind),
    /// One UI Automation sends.
    Uia(UiaKind),
}

/// An event that moves the focus, from either backend.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FocusEvent {
    /// Which sent it.
    pub backend: Backend,
    /// What kind it is.
    pub kind: FocusKind,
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
        FocusKind::named(self.name()).map(|kind| FocusEvent {
            backend: self.backend(),
            kind,
        })
    }
}

impl FocusEvent {
    /// The same among every kind of event.
    #[must_use]
    pub const fn event(self) -> Event {
        match (self.backend, self.kind) {
            (Backend::Msaa, FocusKind::Focus) => Event::Msaa(MsaaKind::Focus),
            (Backend::Msaa, FocusKind::Foreground) => Event::Msaa(MsaaKind::Foreground),
            (Backend::Msaa, FocusKind::MenuStart) => Event::Msaa(MsaaKind::MenuStart),
            (Backend::Uia, FocusKind::Focus) => Event::Uia(UiaKind::Focus),
            (Backend::Uia, FocusKind::Foreground) => Event::Uia(UiaKind::Foreground),
            (Backend::Uia, FocusKind::MenuStart) => Event::Uia(UiaKind::MenuStart),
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
