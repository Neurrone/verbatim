//! The reducer's saved form: its whole state as JSON.
//!
//! All of it is plain data but where an utterance's
//! [`UtteranceEnd`](super::utterance::UtteranceEnd) tells its drop, which is
//! not saved. So what is read is a `State<Traced>`, and only
//! [`State::restored`] makes the reducer's own state of it, giving each
//! utterance the restored reducer's channel: an utterance read and not given
//! one is of another type, which no step takes.

use std::fmt;
use std::sync::mpsc::Sender;

use verbatim_windows_calls::json::Json;

use super::handing::HandedOn;
use super::utterance::Traced;
use super::{SpeechReducer, State};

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
    pub fn save(&self) -> Result<Json, Unsaved> {
        Json::of(&self.state).map_err(Unsaved)
    }

    /// The reducer saved as `saved`, its sounds without samples.
    ///
    /// # Errors
    ///
    /// [`Unsaved`], where `saved` is no reducer's.
    pub fn restore(saved: &str) -> Result<Self, Unsaved> {
        let read: State<Traced> = serde_json::from_str(saved).map_err(Unsaved)?;
        let mut reducer = Self::new();
        reducer.state = read.restored(&reducer.drops);
        Ok(reducer)
    }
}

impl State<Traced> {
    /// The state saved as this one, each utterance's drop told to `drops`.
    fn restored(self, drops: &Sender<Traced>) -> State {
        let handed = self.handed.into_iter().map(|on| HandedOn {
            utterance: on.utterance.restored(drops.clone()),
            parts: on.parts,
            rest: on.rest,
        });
        let queue = self.queue.into_iter();
        State {
            queue: queue.map(|waits| waits.restored(drops.clone())).collect(),
            handed: handed.collect(),
            pause: self.pause,
            lowest: self.lowest,
            dropped: self.dropped,
            next: self.next,
            unreturned: self.unreturned,
            latest_key: self.latest_key,
            synth: self.synth,
            left_out: self.left_out,
            next_host: self.next_host,
            ending: self.ending,
            latency: self.latency,
        }
    }
}
