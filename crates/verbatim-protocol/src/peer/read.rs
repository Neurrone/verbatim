//! A property read as the rewrite's messages carry it: each property's
//! value, none, or why its call failed, so that Core treats a failure as
//! empty explicitly where it uses the value (`books/dev/src/reference/crates/verbatim-model.md`, "The rewrite's messages").

use std::fmt;

use serde::{Deserialize, Serialize};

use verbatim_model::property::{PropertyId, PropertyValue, ValueKind};
use verbatim_windows_calls::failure::AppFailure;

use super::matcher::{WrongKind, of_kind};
use super::tell::PropertyChange;

/// A property's read: its value, `Ok(None)` when the object has none, or
/// why the call that read it failed.
pub type Reading = Result<Option<PropertyValue>, AppFailure>;

/// One property as a reader read it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PropertyRead {
    /// The property.
    pub id: PropertyId,
    /// Its value, none, or why its read failed.
    pub value: Reading,
}

/// The properties a reader read, as they travel: each property the read
/// named, once.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PropertyReads(pub Vec<PropertyRead>);

impl PropertyReads {
    /// The read of `id`, `None` when the read did not name it.
    #[must_use]
    pub fn answer(&self, id: PropertyId) -> Option<&PropertyRead> {
        self.0.iter().find(|answer| answer.id == id)
    }
}

/// The values a tell's event was cached with, each of its property's kind:
/// made by [`Cached::new`], which the decoding calls too, so that no reader
/// of one checks a kind again.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "PropertyReads", into = "PropertyReads")]
pub struct Cached(PropertyReads);

impl Cached {
    /// `reads`, as a tell's cached values.
    ///
    /// # Errors
    ///
    /// [`WrongKind`] for the first value not of its property's kind.
    pub fn new(reads: PropertyReads) -> Result<Self, WrongKind> {
        for PropertyRead { id, value } in &reads.0 {
            if let Ok(Some(value)) = value {
                of_kind(*id, value)?;
            }
        }
        Ok(Self(reads))
    }

    /// It, with `change` in place of its property's read.
    #[must_use]
    pub fn with(&self, change: &PropertyChange) -> Self {
        let id = change.property().id();
        let others = self.0.0.iter().filter(|read| read.id != id).cloned();
        let changed = PropertyRead {
            id,
            value: change.value().clone(),
        };
        Self(PropertyReads(
            others.chain(std::iter::once(changed)).collect(),
        ))
    }

    /// The read of `id`, `None` when the event was cached without it.
    #[must_use]
    pub fn answer(&self, id: PropertyId) -> Option<&PropertyRead> {
        self.0.answer(id)
    }
}

impl TryFrom<PropertyReads> for Cached {
    type Error = WrongKind;

    fn try_from(reads: PropertyReads) -> Result<Self, WrongKind> {
        Self::new(reads)
    }
}

impl From<Cached> for PropertyReads {
    fn from(cached: Cached) -> Self {
        cached.0
    }
}

/// Why [`PropertyReads`] are not the answer to a set's read: the reader
/// broke the protocol.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetMismatch {
    /// A property of the set has no answer.
    Missing(PropertyId),
    /// A property has more than one answer.
    Repeated(PropertyId),
    /// A property the set does not name was answered.
    Unasked(PropertyId),
    /// A property's value is not of its declared type.
    WrongKind {
        /// The property.
        id: PropertyId,
        /// The type its value had.
        found: ValueKind,
    },
}

impl fmt::Display for SetMismatch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(id) => write!(formatter, "no answer for {}", id.entry().name),
            Self::Repeated(id) => write!(formatter, "two answers for {}", id.entry().name),
            Self::Unasked(id) => write!(formatter, "an answer for {}, not asked", id.entry().name),
            Self::WrongKind { id, found } => write!(
                formatter,
                "{} answered as {found:?}, declared {:?}",
                id.entry().name,
                id.entry().kind
            ),
        }
    }
}

impl std::error::Error for SetMismatch {}

/// Checks that `values` answer exactly `properties`, each once and, when
/// read, of its declared type, and returns them in the order of
/// `properties`. A failed read is kept as it is.
///
/// # Errors
///
/// [`SetMismatch`] when they do not.
pub fn answers_in_order(
    properties: &[PropertyId],
    values: PropertyReads,
) -> Result<Vec<Reading>, SetMismatch> {
    let mut slots: Vec<Option<Reading>> = vec![None; properties.len()];
    for answer in values.0 {
        let place = properties
            .iter()
            .position(|id| *id == answer.id)
            .ok_or(SetMismatch::Unasked(answer.id))?;
        if let Ok(Some(value)) = &answer.value {
            let declared = answer.id.entry().kind;
            if value.kind() != declared {
                return Err(SetMismatch::WrongKind {
                    id: answer.id,
                    found: value.kind(),
                });
            }
        }
        let slot = slots
            .get_mut(place)
            .ok_or(SetMismatch::Unasked(answer.id))?;
        if slot.is_some() {
            return Err(SetMismatch::Repeated(answer.id));
        }
        *slot = Some(answer.value);
    }
    properties
        .iter()
        .zip(slots)
        .map(|(id, slot)| slot.ok_or(SetMismatch::Missing(*id)))
        .collect()
}
