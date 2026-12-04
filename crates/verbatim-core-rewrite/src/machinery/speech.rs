//! What Core says, and the jobs of the marks that speech is to reach.

use std::collections::{BTreeMap, VecDeque};

use verbatim_model::{SegmentContent, SpeechMark, UtteranceId, UtteranceSegment};

use crate::core::NotSend;
use crate::features::Job;

/// What an utterance says.
#[derive(Clone, Debug, PartialEq)]
pub struct Speech(Vec<UtteranceSegment>);

impl Speech {
    /// Speech that begins with a mark, at which `job` is queued.
    pub fn at_mark(job: impl Into<Job>) -> Marked {
        let nothing = Marked {
            segments: Vec::new(),
            jobs: VecDeque::new(),
        };
        nothing.then_mark(job)
    }

    /// Its segments.
    #[must_use]
    pub fn segments(&self) -> &[UtteranceSegment] {
        &self.0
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

/// The jobs of an utterance's marks, by the marks' numbers in it.
pub(super) type Marks = VecDeque<(u32, Job)>;

/// Speech with marks, each with the job that is queued when it is reached.
/// [`Cx::say_marked`](crate::Cx::say_marked) alone says it.
#[derive(Debug)]
#[must_use]
pub struct Marked {
    segments: Vec<UtteranceSegment>,
    jobs: Marks,
}

impl Marked {
    /// The same, and then `speech`.
    pub fn then(mut self, speech: impl Into<Speech>) -> Self {
        self.segments.extend(speech.into().0);
        self
    }

    /// The same, and then a mark, at which `job` is queued.
    pub fn then_mark(mut self, job: impl Into<Job>) -> Self {
        let last = self.jobs.back();
        let mark = last.map_or(0, |(last, _)| last.saturating_add(1));
        let content = SegmentContent::Mark(SpeechMark(mark.into()));
        self.segments.push(UtteranceSegment::new(content));
        self.jobs.push_back((mark, job.into()));
        self
    }

    /// What is said, and its marks' jobs.
    pub(super) fn apart(self) -> (Speech, Marks) {
        (Speech(self.segments), self.jobs)
    }
}

/// The utterances with marks, each until it ends or its ticket is dropped.
#[derive(Debug, Default)]
pub(crate) struct Utterances {
    last: u64,
    /// The jobs of the marks that each has yet to reach.
    awaited: BTreeMap<u64, Marks>,
    _not_send: NotSend,
}

impl Utterances {
    /// A new utterance.
    pub(super) fn mint(&mut self) -> UtteranceId {
        self.last = self.last.saturating_add(1);
        UtteranceId(self.last)
    }

    /// Awaits the marks of `utterance`.
    pub(super) fn expect(&mut self, utterance: UtteranceId, marks: Marks) {
        self.awaited.insert(utterance.0, marks);
    }

    /// Takes the next job that is due once speech has reached `mark`. A voice
    /// can skip a mark with no text before the next one, so every mark up to
    /// it is reached, as in NVDA's `_handleIndex` (`speech/manager.py`).
    pub(super) fn reached(&mut self, utterance: UtteranceId, mark: u32) -> Option<Job> {
        let marks = self.awaited.get_mut(&utterance.0)?;
        let due = marks.pop_front_if(|(each, _)| *each <= mark);
        due.map(|(_, job)| job)
    }

    /// Forgets `utterance`, which ended, or whose ticket was dropped.
    pub(super) fn forget(&mut self, utterance: UtteranceId) {
        self.awaited.remove(&utterance.0);
    }

    /// Whether `utterance` has marks that speech may still reach.
    pub(crate) fn awaits(&self, utterance: UtteranceId) -> bool {
        let marks = self.awaited.get(&utterance.0);
        marks.is_some_and(|marks| !marks.is_empty())
    }

    /// How many utterances are awaited.
    pub(crate) fn awaited(&self) -> usize {
        self.awaited.len()
    }
}
