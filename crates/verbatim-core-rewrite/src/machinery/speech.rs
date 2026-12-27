//! What Core says, and the jobs of the marks that speech is to reach.

use std::collections::{BTreeMap, VecDeque};

use verbatim_model::{
    CallerUtteranceId, Message, Phrase, Role, SegmentContent, SpeechMark, State, TraceId,
    UtteranceId, UtteranceSegment,
};

use super::focus::WhichControl;
use crate::core::NotSend;
use crate::features::Job;

/// A part of what an utterance says, which the speech process puts into words.
/// A feature that needs another kind of [`SegmentContent`] adds its constructor
/// here. None makes a mark, since only [`Speech::at_mark`] and
/// [`Marked::then_mark`] give one its job.
#[derive(Clone, Debug, PartialEq)]
pub struct Span(UtteranceSegment);

impl Span {
    pub(super) const fn new(content: SegmentContent) -> Self {
        let language = None;
        Self(UtteranceSegment { content, language })
    }

    /// Text of no other kind.
    #[must_use]
    pub fn text(text: impl Into<String>) -> Self {
        Self::new(SegmentContent::Text(text.into()))
    }

    /// An object's name.
    #[must_use]
    pub fn label(label: impl Into<String>) -> Self {
        Self::new(SegmentContent::Label(label.into()))
    }

    /// An object's value.
    #[must_use]
    pub fn value(value: impl Into<String>) -> Self {
        Self::new(SegmentContent::Value(value.into()))
    }

    /// An object's description.
    #[must_use]
    pub fn description(description: impl Into<String>) -> Self {
        Self::new(SegmentContent::Description(description.into()))
    }

    /// An object's keyboard shortcut.
    #[must_use]
    pub fn shortcut(shortcut: impl Into<String>) -> Self {
        Self::new(SegmentContent::Shortcut(shortcut.into()))
    }

    /// An object's role.
    #[must_use]
    pub const fn role(role: Role) -> Self {
        Self::new(SegmentContent::Role(role))
    }

    /// A state an object has.
    #[must_use]
    pub const fn state(state: State) -> Self {
        Self::new(SegmentContent::State(state))
    }

    /// A state an object lacks, as in "not selected".
    #[must_use]
    pub const fn lacks(state: State) -> Self {
        Self::new(SegmentContent::NegatedState(state))
    }

    /// An object's place in its set, from 1, and the set's size if known.
    #[must_use]
    pub const fn position(position: u32, set_size: Option<u32>) -> Self {
        Self::new(SegmentContent::Position { position, set_size })
    }

    /// An object's level, from 1.
    #[must_use]
    pub const fn level(level: u32) -> Self {
        Self::new(SegmentContent::Level(level))
    }

    /// One character, by its name if it has one.
    #[must_use]
    pub fn character(character: impl Into<String>) -> Self {
        Self::new(SegmentContent::Character(character.into()))
    }

    /// The description of a character just said, after a pause: an utterance of
    /// its own, which is not said where the character has none.
    #[must_use]
    pub fn delayed_description(character: impl Into<String>) -> Self {
        Self::new(SegmentContent::DelayedDescription(character.into()))
    }

    /// A key of a shortcut that is one character, by its name if it has one.
    #[must_use]
    pub const fn shortcut_key(key: char) -> Self {
        Self::new(SegmentContent::ShortcutKey(key))
    }

    /// A phrase of Verbatim's own, such as "blank" for an empty line. `msg!`
    /// replaces this once it is built.
    #[must_use]
    pub const fn message(message: Message) -> Self {
        Self::new(SegmentContent::Message(message))
    }

    /// A phrase with a value, such as "52 items". `msg!` replaces this once
    /// it is built.
    #[must_use]
    pub const fn phrase(phrase: Phrase) -> Self {
        Self::new(SegmentContent::Phrase(phrase))
    }

    /// The same, in the language of this BCP 47 tag.
    #[must_use]
    pub fn in_language(mut self, language: String) -> Self {
        self.0.language = Some(language);
        self
    }
}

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

    /// Whether it has nothing but empty text, which NVDA's `speak` drops
    /// (`speech/speech.py` 1195 to 1207).
    pub(super) fn is_empty(&self) -> bool {
        self.0.iter().all(|part| match &part.content {
            SegmentContent::Text(text)
            | SegmentContent::Label(text)
            | SegmentContent::Value(text)
            | SegmentContent::Description(text)
            | SegmentContent::Shortcut(text)
            | SegmentContent::Character(text)
            | SegmentContent::DelayedDescription(text) => text.is_empty(),
            SegmentContent::Role(_)
            | SegmentContent::State(_)
            | SegmentContent::NegatedState(_)
            | SegmentContent::Position { .. }
            | SegmentContent::Level(_)
            | SegmentContent::Row(_)
            | SegmentContent::Column(_)
            | SegmentContent::Message(_)
            | SegmentContent::SpelledCapital(_)
            | SegmentContent::ShortcutKey(_)
            | SegmentContent::CharacterDescription(_)
            | SegmentContent::Mark(_)
            | SegmentContent::Phrase(_)
            | SegmentContent::Format(_) => false,
        })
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

impl From<Vec<Span>> for Speech {
    fn from(parts: Vec<Span>) -> Self {
        Self(parts.into_iter().map(|part| part.0).collect())
    }
}

impl<const N: usize> From<[Span; N]> for Speech {
    fn from(parts: [Span; N]) -> Self {
        Self(parts.into_iter().map(|part| part.0).collect())
    }
}

/// The jobs of an utterance's marks, in the marks' order.
pub(super) type Marks = VecDeque<(SpeechMark, Job)>;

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
        let mark = last.map_or(SpeechMark::FIRST, |(last, _)| last.next());
        let content = SegmentContent::Mark(mark);
        self.segments.push(UtteranceSegment::new(content));
        self.jobs.push_back((mark, job.into()));
        self
    }

    /// What is said, and its marks' jobs.
    pub(super) fn apart(self) -> (Speech, Marks) {
        (Speech(self.segments), self.jobs)
    }
}

/// Core's record of an utterance sent, until it ends: the jobs of the marks
/// a plain utterance has yet to reach, or the subject of the committed
/// focus's announcement, which has no marks and which a later commit drops as stale
/// once its subject is no longer current.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
enum Sent {
    /// Its marks' jobs, and the trace it was said on.
    Plain(Marks, TraceId),
    /// Which control it announced, fixed at its `Say`, as NVDA's
    /// `FocusLossCancellableSpeechCommand` keeps its object.
    Focus(WhichControl),
}

/// The utterances sent that have marks or a subject, each until it ends or,
/// for marks, until their ticket is dropped.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Utterances {
    last: Option<CallerUtteranceId>,
    sent: BTreeMap<UtteranceId, Sent>,
    _not_send: NotSend,
}

impl Utterances {
    /// A new utterance.
    pub(super) fn mint(&mut self) -> CallerUtteranceId {
        let next = self
            .last
            .map_or(CallerUtteranceId::FIRST, CallerUtteranceId::next);
        self.last = Some(next);
        next
    }

    /// Awaits the marks of `utterance`, said on the trace `trace`.
    pub(super) fn expect(&mut self, utterance: UtteranceId, marks: Marks, trace: TraceId) {
        self.sent.insert(utterance, Sent::Plain(marks, trace));
    }

    /// Keeps which control `utterance` announced, until it ends.
    pub(super) fn about(&mut self, utterance: UtteranceId, subject: WhichControl) {
        self.sent.insert(utterance, Sent::Focus(subject));
    }

    /// Takes the next job that is due once speech has reached `mark`, with the
    /// trace its utterance was said on. A voice can skip a mark with no text
    /// before the next one, so every mark up to it is reached, as in NVDA's
    /// `_handleIndex` (`speech/manager.py`).
    pub(super) fn reached(
        &mut self,
        utterance: UtteranceId,
        mark: SpeechMark,
    ) -> Option<(Job, TraceId)> {
        let Some(Sent::Plain(marks, trace)) = self.sent.get_mut(&utterance) else {
            return None;
        };
        let due = marks.pop_front_if(|(each, _)| *each <= mark);
        due.map(|(_, job)| (job, *trace))
    }

    /// Forgets `utterance`, which ended.
    pub(super) fn ended(&mut self, utterance: UtteranceId) {
        self.sent.remove(&utterance);
    }

    /// Forgets `utterance`, whose marks' ticket was dropped. Only a plain
    /// utterance has marks, so a ticket.
    pub(super) fn unwanted(&mut self, utterance: UtteranceId) {
        if let Some(Sent::Plain(..)) = self.sent.get(&utterance) {
            self.sent.remove(&utterance);
        }
    }

    /// The focus utterances not yet ended whose subject `current` does not
    /// hold, in the order they were said.
    pub(crate) fn expired(&self, current: impl Fn(&WhichControl) -> bool) -> Vec<UtteranceId> {
        let focus = self.sent.iter().filter_map(|(id, sent)| match sent {
            Sent::Focus(subject) => Some((id, subject)),
            Sent::Plain(..) => None,
        });
        let expired = focus.filter(|(_, subject)| !current(subject));
        expired.map(|(id, _)| *id).collect()
    }

    /// How many utterances Core keeps a record of.
    pub(crate) fn awaited(&self) -> usize {
        self.sent.len()
    }

    /// How many of them have a subject.
    pub(crate) fn subjects(&self) -> usize {
        let focus = self.sent.values();
        focus.filter(|sent| matches!(sent, Sent::Focus(_))).count()
    }
}
