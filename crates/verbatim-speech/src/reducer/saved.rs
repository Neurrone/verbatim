//! The reducer's saved form: its whole state as JSON.
//!
//! All of it is plain data but the sender that an
//! [`UtteranceEnd`](super::utterance::UtteranceEnd) tells its drop by, which
//! is saved as nothing and restored as the restored reducer's own, in a scope
//! of this thread's, as Core restores its tickets
//! (`crates/verbatim-core-rewrite/src/machinery/saved.rs`). Outside a restore
//! an utterance cannot be read back.

use std::cell::RefCell;
use std::fmt;
use std::sync::mpsc::Sender;

use super::utterance::Dropped;
use super::{SpeechReducer, State};

thread_local! {
    static ENDS: RefCell<Option<Sender<Dropped>>> = const { RefCell::new(None) };
}

/// Why the reducer was not saved, or not restored.
#[derive(Debug)]
pub struct Unsaved(serde_json::Error);

impl fmt::Display for Unsaved {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "speech was not saved or restored: {}", self.0)
    }
}

impl std::error::Error for Unsaved {}

impl SpeechReducer {
    /// Its saved form, at the end of any step. A sound is written as which
    /// it is.
    ///
    /// # Errors
    ///
    /// [`Unsaved`], where its state has no JSON.
    pub fn save(&self) -> Result<String, Unsaved> {
        serde_json::to_string(&self.state).map_err(Unsaved)
    }

    /// The reducer saved as `saved`, its sounds without samples.
    ///
    /// # Errors
    ///
    /// [`Unsaved`], where `saved` is no reducer's.
    pub fn restore(saved: &str) -> Result<Self, Unsaved> {
        /// Clears the scope, even as a read unwinds.
        struct Clear;
        impl Drop for Clear {
            fn drop(&mut self) {
                ENDS.take();
            }
        }
        let mut reducer = Self::new();
        ENDS.set(Some(reducer.drops.clone()));
        let clear = Clear;
        reducer.state = serde_json::from_str::<State>(saved).map_err(Unsaved)?;
        drop(clear);
        Ok(reducer)
    }
}

/// The sender an utterance's end holds.
pub(super) mod ends {
    use serde::de::Error as _;
    use serde::{Deserialize, Deserializer, Serializer};

    use super::{Dropped, ENDS, Sender};

    #[expect(
        clippy::ref_option,
        reason = "serde's `with` passes the field by reference"
    )]
    pub(in crate::reducer) fn serialize<S: Serializer>(
        _: &Option<Sender<Dropped>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_unit()
    }

    pub(in crate::reducer) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Sender<Dropped>>, D::Error> {
        <()>::deserialize(deserializer)?;
        let drops = ENDS.with_borrow(Clone::clone);
        drops
            .map(Some)
            .ok_or_else(|| D::Error::custom("an utterance is restored only by its reducer"))
    }
}
