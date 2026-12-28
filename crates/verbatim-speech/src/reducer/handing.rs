//! Handing utterances on, a part at a time, and taking them back.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};
use verbatim_model::{UtteranceEnding, UtteranceId};

use super::hosts::{Host, Synth};
use super::messages::{Control, Effect, Record, ToHost};
use super::non_empty::NonEmpty;
use super::utterance::{HandedBack, Place, Utterance, UtteranceEnd};
use super::{OutputGeneration, Pause, State, Step};
use crate::driver::{IndexMark, SpeechItem};

/// The most parts handed on at once: half of what a source of the mixer
/// tracks.
const MOST_PARTS: usize = 32;

/// An utterance with parts that the audio thread has and has not finished.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct HandedOn<E = UtteranceEnd> {
    pub(super) utterance: Utterance<E>,
    pub(super) parts: NonEmpty<Part>,
    /// Where its next part starts, on the last one handed on alone.
    pub(super) rest: Option<Place>,
}

/// One part, which is live until it finishes or is let go.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(super) struct Part {
    pub(super) generation: OutputGeneration,
    pub(super) from: Place,
}

impl State {
    /// Where the part `generation` is held.
    pub(super) fn holds(&self, generation: OutputGeneration) -> Option<usize> {
        let mut handed = self.handed.iter();
        handed.position(|on| on.parts.iter().any(|part| part.generation == generation))
    }

    /// Whether the audio thread keeps what it has of `generation`.
    pub(super) fn is_live(&self, generation: OutputGeneration) -> bool {
        let dropped = self.dropped.as_ref();
        generation >= self.lowest && !dropped.is_some_and(|range| range.contains(&generation))
    }

    /// Whether there is anything to hand on.
    pub(super) fn waits(&self) -> bool {
        let last = self.handed.back();
        last.is_some_and(|on| on.rest.is_some()) || !self.queue.is_empty()
    }
}

impl Step<'_> {
    /// Hands on whatever can be: while the host
    /// owes no part and few enough are handed on, the rest of the last
    /// utterance, else the front of the queue. A host that is gone is started
    /// again instead. Nothing is while the ring has too little free, and it
    /// waits, where a key ends it: what gives records back is a step, which ends
    /// here again. A pause does not stop it. With no synthesizer left to say it,
    /// all that waits ends as failed.
    pub(super) fn hand_on(&mut self) {
        while self.state.waits() {
            if matches!(self.state.synth, Synth::Failed) {
                let why = "no synthesizer runs".to_owned();
                return self.stop(&UtteranceEnding::Failed(why));
            }
            let handed = self.state.handed.iter().map(|on| on.parts.len());
            if handed.sum::<usize>() >= MOST_PARTS || !self.state.fits_part() {
                return;
            }
            let Synth::Running(running) = &self.state.synth else {
                return;
            };
            match &running.host {
                Host::Up(up) if up.speaking().is_none() => self.hand_on_part(),
                Host::Up(_) | Host::Restarting { .. } => return,
                Host::Gone => return self.start_again(),
            }
        }
    }

    /// Hands on the next part: registers it in the lane, then asks the host for it. One with nothing to say has its marks and sounds placed where
    /// it stands, and the host is not asked.
    fn hand_on_part(&mut self) {
        let generation = self.state.next;
        self.state.next = generation.next();
        let on = match self.state.handed.back_mut() {
            Some(HandedOn {
                utterance,
                parts,
                rest: rest @ Some(_),
            }) => rest.take().map(|from| {
                parts.push(Part { generation, from });
                let piece = utterance.piece(from);
                *rest = piece.rest;
                (utterance.id(), piece)
            }),
            Some(HandedOn { rest: None, .. }) | None => {
                self.state.queue.pop_front().map(|utterance| {
                    let from = utterance.from();
                    let piece = utterance.piece(from);
                    let id = utterance.id();
                    self.state.handed.push_back(HandedOn {
                        utterance,
                        parts: NonEmpty::of(Part { generation, from }),
                        rest: piece.rest,
                    });
                    (id, piece)
                })
            }
        };
        let Some((id, piece)) = on else {
            return;
        };
        self.state.latency.synthesis_started(id, self.now);
        self.push(generation, Record::Register { generation });
        if piece.sequence.has_text() {
            self.ask(generation, piece.sequence);
            return;
        }
        for item in piece.sequence.items {
            match item {
                SpeechItem::Mark(mark) => {
                    if matches!(mark, IndexMark::Sound(_)) {
                        self.state.latency.sound(id, self.now);
                    }
                    self.place(generation, mark);
                }
                SpeechItem::Text(_)
                | SpeechItem::Character(_)
                | SpeechItem::Break { .. }
                | SpeechItem::Pitch(_)
                | SpeechItem::Sound(_) => {}
            }
        }
        self.finish_part(generation);
    }

    /// Places `mark` at the end of `generation`'s audio so far.
    pub(super) fn place(&mut self, generation: OutputGeneration, mark: IndexMark) {
        let record = match mark {
            IndexMark::Speech(mark) => Some(Record::Mark { generation, mark }),
            IndexMark::Sound(index) => {
                let on = self.state.holds(generation);
                let on = on.and_then(|at| self.state.handed.get(at));
                on.and_then(|on| {
                    let cue = on.utterance.sound(index)?.clone();
                    let utterance = on.utterance.id();
                    Some(Record::Sound {
                        generation,
                        utterance,
                        cue,
                    })
                })
            }
        };
        if let Some(record) = record {
            self.push(generation, record);
        }
    }

    /// Ends everything held, waiting or handed on, as `ending`, and a pause
    /// with it.
    pub(super) fn stop(&mut self, ending: &UtteranceEnding) {
        self.raise(self.state.next);
        self.set_pause(Pause::Off);
        let handed = std::mem::take(&mut self.state.handed);
        self.let_go_of_output();
        let queue = std::mem::take(&mut self.state.queue);
        for utterance in handed.into_iter().map(|on| on.utterance).chain(queue) {
            self.end(utterance, ending.clone(), self.now);
        }
    }

    /// Ends the utterances `stale`. Where one is handed on, everything from
    /// the first of them on is taken back, and what is not stale goes on
    /// again.
    pub(super) fn drop_stale(&mut self, stale: &[UtteranceId]) {
        let first = {
            let mut handed = self.state.handed.iter();
            handed.find(|on| stale.contains(&on.utterance.id()))
        };
        if let Some(first) = first.map(|on| on.parts.first().generation) {
            self.drop_from(first);
        }
        let queue = std::mem::take(&mut self.state.queue);
        let (ended, kept): (VecDeque<_>, VecDeque<_>) = queue
            .into_iter()
            .partition(|waits| stale.contains(&waits.id()));
        self.state.queue = kept;
        for utterance in ended {
            self.end(utterance, UtteranceEnding::Cancelled, self.now);
        }
    }

    /// Drops the utterance at `at` of those handed on from its first part,
    /// and ends it as failed for `why`.
    pub(super) fn fail(&mut self, at: usize, why: &str) {
        let Some(on) = self.state.handed.get(at) else {
            return;
        };
        let failed = on.utterance.id();
        self.drop_from(on.parts.first().generation);
        // All its parts are let go, so it waits, behind any before it that
        // was let go with it.
        let mut queue = self.state.queue.iter();
        if let Some(at) = queue.position(|waits| waits.id() == failed)
            && let Some(utterance) = self.state.queue.remove(at)
        {
            self.end(utterance, UtteranceEnding::Failed(why.to_owned()), self.now);
        }
    }

    /// Ends the front of the queue as failed for `why`.
    pub(super) fn fail_front(&mut self, why: &str) {
        if let Some(utterance) = self.state.queue.pop_front() {
            self.end(utterance, UtteranceEnding::Failed(why.to_owned()), self.now);
        }
    }

    /// The host ended owing `generation`: what of the utterance it had not
    /// given whole is handed on again, the first time.
    pub(super) fn hand_back(&mut self, generation: OutputGeneration, why: &str) {
        let Some(at) = self.state.holds(generation) else {
            return;
        };
        let Some(on) = self.state.handed.get_mut(at) else {
            return;
        };
        match on.utterance.handed_back {
            HandedBack::Never => {
                on.utterance.handed_back = HandedBack::Once;
                self.drop_from(generation);
            }
            HandedBack::Once => self.fail(at, why),
        }
    }

    /// Takes back the part `from` and every one after it: the one way to
    /// take back some of what is handed on. With an unfinished part before
    /// it, only a range is dropped, so that part plays on untouched. There is
    /// one range: one in force above the first part held is widened to both,
    /// and what it leaves out in between, which has not begun to play, is
    /// taken back too; one below it is covered by raising the lowest live
    /// generation to its end first.
    pub(super) fn drop_from(&mut self, from: OutputGeneration) {
        let first = self.state.handed.front();
        let Some(first) = first.map(|on| on.parts.first().generation) else {
            return;
        };
        let from = if from <= first {
            self.raise(self.state.next);
            first
        } else {
            let in_force = self.state.dropped.as_ref();
            let from = match in_force.map(|range| (range.start, range.end)) {
                Some((start, _)) if start > first => start.min(from),
                // No further than its end: a finished part after it may still
                // sound.
                Some((_, end)) => {
                    self.raise(end);
                    from
                }
                None => from,
            };
            let range = from..self.state.next;
            self.state.dropped = Some(range.clone());
            self.give(Effect::Control(Control::Dropped(range)));
            from
        };
        self.let_go_of_output();
        while let Some(mut on) = self.state.handed.pop_back() {
            if on.parts.first().generation >= from {
                self.state.queue.push_front(on.utterance);
                continue;
            }
            if let Some(cut) = on.parts.cut(|part| part.generation >= from) {
                on.rest = Some(cut.from);
            }
            self.state.handed.push_back(on);
            break;
        }
    }

    /// Raises the lowest live generation to `lowest`.
    fn raise(&mut self, lowest: OutputGeneration) {
        if self.state.lowest < lowest {
            self.state.lowest = lowest;
            self.give(Effect::Control(Control::Lowest(lowest)));
        }
    }

    /// The part being synthesized is let go, if there is one: what was pushed
    /// of it is closed, so that it comes back, and its host told. It is the
    /// newest, so whatever is taken back holds it.
    fn let_go_of_output(&mut self) {
        self.close_stretch();
        if let Some((host, generation)) = self.state.synth.cancel() {
            self.give(Effect::Host(host, ToHost::Cancel(generation)));
        }
    }
}
