//! The synth driver registry: named factories the pipeline builds the driver
//! it starts from.
//!
//! Registration records an id and display name alongside the factory, so a
//! synthesizer that cannot start has its name too.

use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::driver::{SynthDriver, SynthError};
use verbatim_model::synth::SynthId;

/// Builds a fresh driver instance on demand.
///
/// Invoked on the pipeline's synth thread, so a driver may touch
/// thread-affine resources during construction. It is given when to give
/// up, or `None` to wait as long as the driver itself allows: only a driver
/// that waits for another process heeds it.
///
/// # Errors
///
/// Returns [`SynthError::Unavailable`] when the synthesizer cannot be
/// initialized.
pub type SynthFactory =
    Box<dyn Fn(Option<Instant>) -> Result<Box<dyn SynthDriver>, SynthError> + Send>;

/// One entry in the synthesizer list: id plus display name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SynthChoice {
    /// Stable identifier.
    pub id: SynthId,
    /// Human-readable name shown in the Select Synthesizer dialog.
    pub display_name: String,
}

struct RegisteredSynth {
    id: SynthId,
    display_name: String,
    factory: SynthFactory,
}

/// A set of synth driver factories keyed by [`SynthId`], in registration
/// (display) order.
#[derive(Default)]
pub struct SynthRegistry {
    entries: Vec<RegisteredSynth>,
}

impl SynthRegistry {
    /// Creates an empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Registers a factory under `id` with the given display name.
    ///
    /// A later registration with the same id replaces the earlier one, so a
    /// composition root can override a default driver.
    pub fn register(
        &mut self,
        id: SynthId,
        display_name: impl Into<String>,
        factory: SynthFactory,
    ) {
        let display_name = display_name.into();
        if let Some(existing) = self.entries.iter_mut().find(|entry| entry.id == id) {
            existing.display_name = display_name;
            existing.factory = factory;
        } else {
            self.entries.push(RegisteredSynth {
                id,
                display_name,
                factory,
            });
        }
    }

    /// The registered synthesizers as choices, in display order.
    #[must_use]
    pub fn choices(&self) -> Vec<SynthChoice> {
        self.entries
            .iter()
            .map(|entry| SynthChoice {
                id: entry.id.clone(),
                display_name: entry.display_name.clone(),
            })
            .collect()
    }

    /// The synthesizer registered as `id`, as a choice: the name the
    /// Select Synthesizer list shows for it.
    #[must_use]
    pub fn choice(&self, id: &SynthId) -> Option<SynthChoice> {
        self.entries
            .iter()
            .find(|entry| &entry.id == id)
            .map(|entry| SynthChoice {
                id: entry.id.clone(),
                display_name: entry.display_name.clone(),
            })
    }

    /// Builds the driver registered under `id`, giving up at `give_up_at`
    /// ([`SynthFactory`]).
    ///
    /// # Errors
    ///
    /// Returns [`SynthError::Unavailable`] when no driver is registered under
    /// `id`, or when the factory itself fails to initialize the driver.
    pub fn build(
        &self,
        id: &SynthId,
        give_up_at: Option<Instant>,
    ) -> Result<Box<dyn SynthDriver>, SynthError> {
        let entry = self
            .entries
            .iter()
            .find(|entry| &entry.id == id)
            .ok_or_else(|| SynthError::Unavailable(format!("no synthesizer registered as {id}")))?;
        (entry.factory)(give_up_at)
    }
}
