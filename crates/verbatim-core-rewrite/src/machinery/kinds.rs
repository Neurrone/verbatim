//! The kinds of job: what one that arrives does to those already there
//! (`docs/design/rewrite/design.md`, "Core's queue and its async rules",
//! rule 7). The driver gives a job its kind by how it arrived.

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::{AbortedBy, Item, MergeKey, RequestNumber};

/// What a job is to the jobs around it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A key press's.
    Command,
    /// A focus event's.
    Focus,
    /// Another event's, of this watch, with what it is merged by.
    Event(RequestNumber, Option<MergeKey>),
    /// Any other.
    Other,
}

impl Kind {
    /// The kind of the job of `item`, which `watch` told.
    pub(crate) fn told(watch: RequestNumber, item: &Item) -> Self {
        match item {
            Item::Event(tell) if tell.kind == EventKind::UiaFocus => Self::Focus,
            Item::Event(tell) => Self::Event(watch, tell.merge_key()),
            _ => Self::Other,
        }
    }

    /// Whether a job of this kind replaces a waiting one of kind `waiting`.
    pub(crate) fn replaces(&self, waiting: &Self) -> bool {
        match self {
            Self::Event(_, Some(_)) => self == waiting,
            Self::Event(_, None) | Self::Command | Self::Focus | Self::Other => false,
        }
    }

    /// What a waiting job of this kind ends a caret watch as.
    pub(crate) const fn ends_watch(&self) -> Option<AbortedBy> {
        match self {
            Self::Command => Some(AbortedBy::Command),
            Self::Focus => Some(AbortedBy::Focus),
            Self::Event(..) | Self::Other => None,
        }
    }
}
