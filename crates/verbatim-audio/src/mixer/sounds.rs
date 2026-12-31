//! The sounds tied to no utterance, on their lane's own thread and its own
//! stream, which Windows mixes with speech's: one starts at once, whatever is
//! queued of speech.
//!
//! The thread takes a sound, stops the last, plays the new one and waits, by the
//! methods of an [`AudioDevice`] that the mixer uses. It may block, allocate and
//! free, so where it is in its code is all its state. Its stream is held, stopped,
//! between sounds, since an open would delay each by some 10 ms. Another is opened
//! where the one held failed or the device asks for another, between sounds and
//! within one alike, and a sound goes on there; one for which none opens ends.
//!
//! NVDA's `playWaveFile` stops the last sound for each new one too
//! (`nvda/source/nvwave.py`).

use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rtrb::{Consumer, PopError};
use serde::Serialize;
use serde_json::{Value, json};
use verbatim_log::{self as log, Category};
use verbatim_model::{Tenths, UtteranceEnding, UtteranceId};
use verbatim_recording::line::Recorded;
use verbatim_recording::recorder::{Carrier, Observed, Recorder, SpeechLines as _, carrier};

use super::run::PLAYING_WAIT;
use super::timed::STALLED;
use super::{Shared, recover};
use crate::{
    AudioDevice, AudioError, DeviceEvents, LastTry, SilentDevice, SilentWake, SoundRecorder, Until,
    Waker,
};

/// A sound played by a [`Lane`](super::Lane) has ended; nothing more is reported of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoundEnded {
    /// The sound.
    pub sound: UtteranceId,
    /// How it ended: it played to its end, another was played or the mixer stopped
    /// first, or no device could play it.
    pub ending: UtteranceEnding,
}

/// Receives the end of each sound of a lane, once. Called on the lane's thread, which
/// owns it, so it must be quick: the next sound waits for it.
pub type SoundListener = Box<dyn FnMut(SoundEnded) + Send>;

/// The device a lane's sounds are played on, made on the lane's thread.
pub struct SoundDevice {
    pub(super) waker: Waker,
    make: Box<dyn FnOnce() -> Box<dyn AudioDevice> + Send>,
}

impl SoundDevice {
    /// The one `make` makes, whose wait `events` end. They are its own: no other
    /// device waits on them.
    #[must_use]
    pub fn new(
        events: &dyn DeviceEvents,
        make: impl FnOnce() -> Box<dyn AudioDevice> + Send + 'static,
    ) -> Self {
        Self {
            waker: events.waker(),
            make: Box::new(make),
        }
    }

    /// One that plays real-time silence ([`SilentDevice`]), for test audio.
    #[must_use]
    pub fn silent() -> Self {
        let wake = SilentWake::default();
        Self::new(&wake.clone(), || Box::new(SilentDevice::waking(wake)))
    }
}

/// A sound to play.
pub(super) struct NewSound {
    pub(super) sound: UtteranceId,
    /// In the mixer's format, as it is heard: its gain applied.
    pub(super) frames: Arc<[f32]>,
    pub(super) given: Instant,
}

/// What of the sounds is recorded: where each began and by what it ended, and what of it
/// was heard.
pub(super) struct Recording {
    pub(super) lines: Option<Lines>,
    pub(super) file: Option<SoundRecorder>,
}

/// The run's recording and its clock.
#[derive(Clone, Copy)]
pub(super) struct Lines {
    pub(super) recorder: &'static Recorder,
    pub(super) clock: fn(Instant) -> u64,
}

/// A lane's thread.
struct Sounds {
    shared: Arc<Shared>,
    device: Box<dyn AudioDevice>,
    /// The buffer of the stream held.
    buffer: Option<NonZeroU32>,
    asked: Consumer<NewSound>,
    ended: SoundListener,
    recording: Recording,
}

/// How a sound that a device played ended.
enum Heard {
    /// All of it had been given, and played as this says.
    Whole(KnownBy),
    /// By this one, or by the mixer's stop.
    CutBy(Option<NewSound>),
}

/// By what a sound given whole is known to have played.
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum KnownBy {
    /// The device's queue was read as empty.
    EmptyQueue,
    /// Another stream had to be opened, whose queue was not read.
    AnotherStream,
}

/// By what a sound ended, as its line has it.
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum EndedBy {
    /// It was heard whole.
    Whole(KnownBy),
    /// It was cut, with this queued.
    Cut(LeftQueued),
    /// The device failed, with this queued.
    Failed(LeftQueued),
}

/// What the device answered it had queued as a sound ended before it was heard whole,
/// which says how much of it was.
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum LeftQueued {
    /// It was not asked: the sound never began, or no sound file is written.
    Unasked,
    /// It gave no answer.
    Unread,
    /// These frames.
    Frames(u32),
}

/// What a stream to play on has queued.
enum Queued {
    /// The frames the device answered.
    Read(u32),
    /// Nothing, since it was opened just now.
    Opened,
}

/// The lane's thread: plays the sounds `asked` for on `device` until the mixer stops.
pub(super) fn run(
    device: SoundDevice,
    asked: Consumer<NewSound>,
    ended: SoundListener,
    shared: Arc<Shared>,
    recording: Recording,
) {
    let mut sounds = Sounds {
        shared,
        device: (device.make)(),
        buffer: None,
        asked,
        ended,
        recording,
    };
    let mut next = None;
    while let Some(sound) = next.take().or_else(|| sounds.waited()) {
        next = sounds.play(&sound);
    }
}

impl Sounds {
    /// The next sound, waited for with no time limit; none once the mixer has stopped
    /// and every sound given before was taken.
    fn waited(&mut self) -> Option<NewSound> {
        loop {
            // Read first, so that a sound given before the stop is found.
            let stopped = self.shared.stopped();
            if let Ok(sound) = self.asked.pop() {
                return Some(sound);
            }
            if stopped {
                return None;
            }
            recover::wait(self.device.as_mut(), Until::Woken, Duration::MAX);
        }
    }

    /// Plays `sound` and tells its end, once. Returns the one that cut it.
    fn play(&mut self, sound: &NewSound) -> Option<NewSound> {
        let mut left = &sound.frames[..];
        let mut began = None;
        let heard = self.heard(sound, &mut left, &mut began);
        let filed = self.recording.file.as_ref().zip(began);
        let mut left_queued = || match filed.map(|_| self.device.queued_frames()) {
            None => LeftQueued::Unasked,
            Some(Ok(frames)) => LeftQueued::Frames(frames),
            Some(Err(AudioError::Device(_) | AudioError::Stream(_) | AudioError::Missed(..))) => {
                LeftQueued::Unread
            }
        };
        let (ending, next, by) = match heard {
            Ok(Heard::Whole(known)) => (UtteranceEnding::Completed, None, EndedBy::Whole(known)),
            Ok(Heard::CutBy(next)) => {
                let by = EndedBy::Cut(left_queued());
                (UtteranceEnding::Cancelled, next, by)
            }
            Err(error) => {
                self.buffer = None;
                let ending = UtteranceEnding::Failed(error.to_string());
                (ending, None, EndedBy::Failed(left_queued()))
            }
        };
        if let Some((file, began)) = filed {
            let given = sound.frames.len().saturating_sub(left.len());
            let heard = match by {
                EndedBy::Cut(LeftQueued::Frames(queued))
                | EndedBy::Failed(LeftQueued::Frames(queued)) => {
                    given.saturating_sub(self.samples(queued))
                }
                // A stream that failed no longer says what it had queued, so that
                // counts as heard: at most its buffer.
                EndedBy::Whole(_) | EndedBy::Cut(_) | EndedBy::Failed(_) => given,
            };
            file.heard(Arc::clone(&sound.frames), heard, began);
        }
        self.record(
            "sound ended",
            |clock| json!({ "at": clock(Instant::now()), "sound": sound.sound, "by": by }),
        );
        self.device.stop();
        // After the sound file has it: who is told may close that.
        (self.ended)(SoundEnded {
            sound: sound.sound,
            ending,
        });
        next
    }

    /// Plays `sound` to its end or until it is cut. `left` is what was not given to
    /// the device, and `began` when it was given the first of it.
    fn heard(
        &mut self,
        sound: &NewSound,
        left: &mut &[f32],
        began: &mut Option<Instant>,
    ) -> Result<Heard, AudioError> {
        loop {
            if let Some(cut) = self.cut() {
                return Ok(cut);
            }
            let (buffer, queued) = self.ready()?;
            // Opening may have taken long.
            if let Some(cut) = self.cut() {
                return Ok(cut);
            }
            let queued = match queued {
                Queued::Read(0) if left.is_empty() => return Ok(Heard::Whole(KnownBy::EmptyQueue)),
                Queued::Opened if left.is_empty() => {
                    return Ok(Heard::Whole(KnownBy::AnotherStream));
                }
                Queued::Read(frames) => frames,
                Queued::Opened => 0,
            };
            let room = self.samples(buffer.get().saturating_sub(queued));
            let (now, later) = left.split_at(room.min(left.len()));
            if !now.is_empty() {
                self.device.write(now)?;
                *left = later;
            }
            self.device.start()?;
            if began.is_none() {
                *began = Some(self.began(sound));
            }
            recover::wait(self.device.as_mut(), Until::Played, PLAYING_WAIT);
        }
    }

    /// The next sound, which cuts the one that plays, or the mixer's stop.
    fn cut(&mut self) -> Option<Heard> {
        match self.asked.pop() {
            Ok(next) => Some(Heard::CutBy(Some(next))),
            Err(PopError::Empty) => self.shared.stopped().then_some(Heard::CutBy(None)),
        }
    }

    /// The buffer of the stream to play on, and what it has queued: the one held, or
    /// another where that failed or the device asks for one.
    fn ready(&mut self) -> Result<(NonZeroU32, Queued), AudioError> {
        if let Some(buffer) = self.buffer
            && !self.device.needs_reopen(LastTry::Opened)
            && let Ok(queued) = self.device.queued_frames()
        {
            return Ok((buffer, Queued::Read(queued)));
        }
        let buffer = self.device.open()?;
        self.buffer = Some(buffer);
        Ok((buffer, Queued::Opened))
    }

    /// Records that `sound` begins now, and logs it where that is late.
    fn began(&self, sound: &NewSound) -> Instant {
        let at = Instant::now();
        self.record(
            "sound began",
            |clock| json!({ "at": clock(at), "sound": sound.sound }),
        );
        let took = at.saturating_duration_since(sound.given);
        if took > STALLED {
            log::warning!(
                Category::Audio,
                took_ms = %Tenths::of(took),
                "a sound began late"
            );
        }
        at
    }

    /// Writes the `device` line `what`, whose content `item` makes with the run's clock,
    /// where the run is recorded.
    fn record(&self, what: &str, item: impl FnOnce(fn(Instant) -> u64) -> Value) {
        if let Some(Lines { recorder, clock }) = self.recording.lines {
            Carrier::<carrier::Speech>::of(recorder)
                .observe(|| Recorded::of(what, &item(clock)).map(Observed::Device));
        }
    }

    /// The samples of `frames` frames.
    fn samples(&self, frames: u32) -> usize {
        usize::try_from(frames)
            .unwrap_or(usize::MAX)
            .saturating_mul(usize::from(self.shared.format.channels.get()))
    }
}
