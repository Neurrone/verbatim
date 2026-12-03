//! What Core says, and the routes of the utterances a record awaits.

use std::collections::BTreeMap;

use verbatim_model::{UtteranceId, UtteranceSegment};
use verbatim_names_ids::NamesIds;

use super::ids::NotSend;
use crate::features::RecordKey;

/// What an utterance says.
#[derive(Clone, Debug, PartialEq)]
pub struct Speech(Vec<UtteranceSegment>);

impl Speech {
    /// Its segments.
    #[must_use]
    pub fn segments(&self) -> &[UtteranceSegment] {
        &self.0
    }
}

impl From<Vec<UtteranceSegment>> for Speech {
    fn from(segments: Vec<UtteranceSegment>) -> Self {
        Self(segments)
    }
}

impl From<&str> for Speech {
    fn from(text: &str) -> Self {
        Self(vec![UtteranceSegment::text(text)])
    }
}

impl From<String> for Speech {
    fn from(text: String) -> Self {
        Self(vec![UtteranceSegment::text(text)])
    }
}

/// What the speech process reports of an utterance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, NamesIds)]
pub enum SpeechItem {
    /// It reached the mark of this number.
    Mark(u32),
    /// It was spoken to its end, or dropped.
    Ended,
}

/// Which record awaits each utterance's marks and ending.
#[derive(Debug, Default, NamesIds)]
pub(crate) struct Utterances {
    last: u64,
    awaited: BTreeMap<u64, RecordKey>,
    not_send: NotSend,
}

impl Utterances {
    /// A new utterance, awaited by `key` when given.
    pub(crate) fn mint(&mut self, key: Option<RecordKey>) -> UtteranceId {
        self.last = self.last.saturating_add(1);
        if let Some(key) = key {
            self.awaited.insert(self.last, key);
        }
        UtteranceId(self.last)
    }

    /// The record `item` of `utterance` wakes, its route ended with the
    /// utterance.
    pub(crate) fn route(&mut self, utterance: UtteranceId, item: SpeechItem) -> Option<RecordKey> {
        match item {
            SpeechItem::Mark(_) => self.awaited.get(&utterance.0).copied(),
            SpeechItem::Ended => self.awaited.remove(&utterance.0),
        }
    }

    /// How many utterances are awaited.
    pub(crate) fn awaited(&self) -> usize {
        self.awaited.len()
    }
}
