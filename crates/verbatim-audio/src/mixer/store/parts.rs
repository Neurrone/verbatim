//! What a source keeps of the reducer's parts, and what it drops of them:
//! every part that is not live, from the middle where a range says so, each
//! room of it given back at once.

use std::ops::Range;
use std::time::{Duration, Instant};

use rtrb::Producer;
use verbatim_model::{SpeechMark, UtteranceEnding};

use super::{EVENTS, Kind, Owner, Pending, SourceState, Tracked, VoiceState};
use crate::PlaybackEvent;
use crate::mixer::part_lane::{OutputGeneration, Played, Read, RoomNumber};
use crate::mixer::records::{Key, Outbound};

/// Which parts are live, as this thread last read the controls and as streams
/// that did not open have lost them.
pub(crate) struct Live {
    pub(super) lowest: OutputGeneration,
    dropped: Range<OutputGeneration>,
    /// The newest part lost.
    lost: Option<OutputGeneration>,
    /// The part taken from the lane last: a room that comes next is of it.
    latest: Option<OutputGeneration>,
    /// A loss not told yet.
    untold: Option<OutputGeneration>,
}

impl Live {
    pub(super) const fn new() -> Self {
        let none = OutputGeneration(0);
        Self {
            lowest: none,
            dropped: none..none,
            lost: None,
            latest: None,
            untold: None,
        }
    }

    /// Whether what `key` names is kept: a part only while it is live.
    fn keeps(&self, key: Key) -> bool {
        match key {
            Key::Part(part) => {
                part >= self.lowest
                    && !self.dropped.contains(&part)
                    && self.lost.is_none_or(|lost| part > lost)
            }
            Key::Utterance(_) => true,
        }
    }
}

impl SourceState {
    /// Takes the controls as `read`, the pause apart.
    pub(crate) fn set_live(&mut self, read: &Read) {
        self.live.lowest = read.lowest;
        self.live.dropped = read.dropped.clone();
    }

    /// Whether what `key` names is taken from a lane only to be let go of.
    pub(crate) fn lets_go_of(&self, key: Key) -> bool {
        !self.live.keeps(key)
    }

    /// The part `part` comes next.
    pub(crate) fn register_part(&mut self, part: OutputGeneration) {
        self.live.latest = Some(part);
        if self.live.keeps(Key::Part(part)) {
            self.tracked.push(Tracked {
                owner: Owner::Part(part),
                generation: 0,
                start: self.write_end,
                writing: true,
                started: false,
            });
        }
    }

    /// Whether a room asked back can be kept. Those to be told at once count
    /// too, since a drop makes the one of the other.
    pub(crate) fn admits_room(&self) -> bool {
        self.events.len().saturating_add(self.returned.len()) < EVENTS
    }

    /// Asks `room` back, of the part taken last.
    pub(crate) fn room(&mut self, room: RoomNumber) {
        let live = &self.live;
        match live.latest.filter(|part| live.keeps(Key::Part(*part))) {
            Some(part) => self.events.push_back(Pending {
                position: self.write_end,
                owner: Owner::Part(part),
                kind: Kind::Room(room),
            }),
            None => self.returned.push_back(room),
        }
    }

    /// Whether `owner` has not ended.
    pub(super) fn tracks(&self, owner: Owner) -> bool {
        self.tracked.iter().any(|tracked| tracked.owner == owner)
    }

    /// Where the audio of what is tracked at `index` ends.
    fn end_of(&self, index: usize) -> u64 {
        let next = self.tracked.get(index.saturating_add(1));
        next.map_or(self.write_end, |next| next.start)
    }

    /// Whether the device holds anything of a part that is not live.
    pub(crate) fn drops_from_device(&self) -> bool {
        let mut tracked = self.tracked.iter().enumerate();
        tracked.any(|(index, tracked)| {
            let start = tracked.start.max(self.data_start);
            let end = self.end_of(index).min(self.mixed_end);
            self.lets_go_of(tracked.owner.key()) && start < end
        }) || self.voices.iter().any(|voice| {
            matches!(voice.state, VoiceState::Playing { .. })
                && voice.key.is_some_and(|key| self.lets_go_of(key))
        })
    }

    /// Drops every part that is not live, after the device's queue was
    /// discarded if it held any of it: their audio not mixed, their events and
    /// their sounds. What stands behind moves up, and what stands before is not
    /// touched. Every room asked of them is given back.
    pub(crate) fn drop_dead(&mut self) {
        // The last first, so that where each ends is still known.
        for index in (0..self.tracked.len()).rev() {
            let to = self.end_of(index);
            let dead = self.tracked.get(index);
            let dead = dead.filter(|tracked| self.lets_go_of(tracked.owner.key()));
            let Some(from) = dead.map(|dead| dead.start.max(self.mixed_end)) else {
                continue;
            };
            self.tracked.remove(index);
            if from < to {
                self.take_out(from, to);
            }
        }
        let live = &self.live;
        let returned = &mut self.returned;
        self.events.retain(|pending| {
            let kept = live.keeps(pending.owner.key());
            if !kept && let Kind::Room(room) = pending.kind {
                returned.push_back(room);
            }
            kept
        });
        for voice in &mut self.voices {
            if voice.key.is_some_and(|key| !live.keeps(key)) {
                voice.state = VoiceState::Retired;
            }
        }
    }

    /// Takes the frames `from..to`, none of them mixed, out of the source's
    /// audio, and moves up all that stands behind.
    fn take_out(&mut self, from: u64, to: u64) {
        let removed = to.saturating_sub(from);
        let samples = self.sample_index(from)..self.sample_index(to);
        self.data.drain(samples);
        self.release_count(removed);
        let starts = self.tracked.iter_mut().map(|tracked| &mut tracked.start);
        let events = self.events.iter_mut().map(|pending| &mut pending.position);
        let voices = self.voices.iter_mut();
        let waiting = voices.filter(|voice| voice.state == VoiceState::Waiting);
        let triggers = waiting.map(|voice| &mut voice.trigger);
        for position in starts.chain(events).chain(triggers) {
            if *position >= to {
                *position = position.saturating_sub(removed);
            }
        }
        self.write_end = self.write_end.saturating_sub(removed);
    }

    /// Loses every part held, and all taken up to the newest, since no stream
    /// opened to play them.
    pub(crate) fn lose_parts(&mut self) {
        let mut tracked = self.tracked.iter();
        if tracked.any(|tracked| matches!(tracked.owner, Owner::Part(_))) {
            self.live.lost = self.live.latest;
            self.live.untold = self.live.latest;
            self.drop_dead();
        }
    }

    /// Tells, while the ring has room, each room given back at once, then a
    /// loss. Returns whether it told anything.
    pub(super) fn tell_dropped(&mut self, source: usize, out: &mut Producer<Outbound>) -> bool {
        let mut told = false;
        while !out.is_full() {
            let played = if let Some(room) = self.returned.pop_front() {
                Played::Room(room)
            } else if let Some(through) = self.live.untold.take() {
                Played::Lost { through }
            } else {
                break;
            };
            let _ = out.push(Outbound::Played { source, played });
            told = true;
        }
        told
    }
}

/// What playback did with an utterance or a part.
pub(super) enum Reached {
    Started {
        clocked: bool,
    },
    /// The device's clock passed its first frame so long before the pass.
    Heard(Duration),
    Mark(SpeechMark),
    Finished,
}

impl Reached {
    /// What the delivery thread is told of it.
    pub(super) fn of(self, source: usize, owner: Owner, at: Instant) -> Outbound {
        match owner {
            Owner::Part(generation) => {
                let played = match self {
                    Self::Started { clocked } => Played::Started {
                        generation,
                        at,
                        clocked,
                    },
                    Self::Heard(ago) => Played::Heard {
                        generation,
                        at: at.checked_sub(ago),
                    },
                    Self::Mark(mark) => Played::Mark {
                        generation,
                        mark,
                        at,
                    },
                    Self::Finished => Played::Finished { generation, at },
                };
                Outbound::Played { source, played }
            }
            Owner::Utterance(utterance, trace_id) => {
                let event = match self {
                    Self::Started { clocked } => PlaybackEvent::Started {
                        utterance,
                        trace_id,
                        clocked,
                    },
                    Self::Heard(ago) => PlaybackEvent::Heard {
                        utterance,
                        trace_id,
                        ago,
                    },
                    Self::Mark(mark) => PlaybackEvent::Mark {
                        utterance,
                        trace_id,
                        mark,
                    },
                    Self::Finished => PlaybackEvent::Ended {
                        utterance,
                        trace_id,
                        ending: UtteranceEnding::Completed,
                    },
                };
                Outbound::Event { source, event, at }
            }
        }
    }
}
