//! Speech as its owner holds it, and its thread: how the thread waits, how the
//! synthesizers' hosts are launched, linked and read, how audio reaches the mixer, and
//! what is told of each. What an input of the thread's comes to is decided by
//! `verbatim-speech`, whose `thread::turn` the replay runs too.
//!
//! [`Speech`] is what the thread that started it holds, Core's in Verbatim: the port of
//! speech's own thread ([`reducing`]), to which each of Core's speech effects is one
//! post, the hosts' processes ([`children`]), and the mixer, with the lane of the sounds
//! outside an utterance, which speech's thread never sees.
//!
//! - What speech reaches is told by [`Around`], which whoever starts it gives, in
//!   speech's own types: this crate knows nothing of who listens, and never reaches
//!   `verbatim-core`.
//! - An event's words have numbers of their own, from 2^63 up; Core's utterances keep
//!   Core's ids, so that their progress is told by the ids Core holds
//!   (`verbatim_speech::Renderer`).
//! - It reaches Windows only through its list of the door it shares with Core's shell,
//!   `verbatim_core_live::speech`, and through `verbatim-audio-wasapi`.
//!
//! Tier: Windows-specific. Its threads are speech's, `verbatim-speech`, which runs the
//! speech reducer; the mixer's three, one of them for the sounds tied to no utterance;
//! and one launch thread per host. Start reading at [`Speech::start`].

// Unit tests may panic, index, cast and compute freely, and reach files and
// processes.
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]
#![forbid(unsafe_code)]

pub mod children;
mod dropping;
mod from_hook;
mod links;
pub mod reducing;
mod telling;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;

pub use telling::{Around, Told};

use std::collections::BTreeSet;
use std::io;
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Instant;

use verbatim_audio::{
    DeviceAnswer, DeviceOpened, Lane, Mixer, MixerBuilder, PassRecorder, SoundDevice, SoundRecorder,
};
use verbatim_core_live::speech::{
    Poster, ThreadPriority, ToldAt, at_us, prioritize_role, render_audio,
};
use verbatim_log::{self as log, Category};
use verbatim_model::{OutputChoice, UtteranceEnding, UtteranceId};
use verbatim_protocol::peer::{RequestNumber, Time};
use verbatim_recording::recorder::{Carrier, Hands, Recorder, carrier};
use verbatim_settings::{AwakeSeconds, PlayerConfig};
use verbatim_speech::EventSound;
use verbatim_speech::reducer::{FromCore, SpeechReducer, ToSpeech};

use children::{HostChildren, HostInbox, HostItem};
use reducing::{ForSpeech, post};
use telling::Lines;

/// The synthesizer host beside the executable that starts speech, which runs every
/// native synthesizer (decision D18).
pub const SYNTH_HOST_EXE: &str = "verbatim-synth-host.exe";

/// Where speech is played.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Audio {
    /// The default audio device.
    Device,
    /// A silent device, in real time.
    Silent,
}

/// What speech is started with.
#[derive(Debug)]
pub struct SpeechStart {
    /// The synthesizer host's executable.
    host: PathBuf,
    /// Where speech is played.
    audio: Audio,
    /// What the audio device and the audio thread are made from.
    player: PlayerConfig,
    /// The sound file that records what is played, at a run recording's
    /// `video` level.
    record: Option<PathBuf>,
}

impl SpeechStart {
    /// Speech with the synthesizer host in `folder`. It plays on `audio`, whose
    /// thread is made from `player`, and records to `record` at a recording's `video` level.
    #[must_use]
    pub fn new(
        folder: &Path,
        player: &PlayerConfig,
        (audio, record): (Audio, Option<PathBuf>),
    ) -> Self {
        Self {
            host: folder.join(SYNTH_HOST_EXE),
            audio,
            player: player.clone(),
            record,
        }
    }
}

/// Speech, on the thread that started it.
pub struct Speech {
    /// Speech's port.
    posts: Poster<ForSpeech>,
    hosts: HostChildren,
    /// The lane of the sounds outside an utterance.
    sounds: Lane,
    /// Held for its drop, which stops it.
    _mixer: Mixer,
    /// Records what is played, for a recording's video.
    sound: SoundRecorder,
    /// Has the audio passes so far written, while Core is recorded.
    passes: Option<PassRecorder>,
    told: Arc<dyn Around>,
    lines: Lines,
    /// What tells speech what no turn of Core's hands it.
    by: Carrier<carrier::Inbox>,
    /// The events' sounds and words that Core's exit waits for, from the time it
    /// asks to: by their ids, so that the end of an earlier one is no answer.
    leaving: Option<BTreeSet<UtteranceId>>,
}

impl std::fmt::Debug for Speech {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Speech")
    }
}

impl Speech {
    /// Starts the mixer and speech's thread, which wait for nothing: no
    /// synthesizer is asked for until Core's
    /// [`SpeechAsk::ApplySpeech`](verbatim_protocol::speech::SpeechAsk::ApplySpeech), and no
    /// audio device is opened until something is to be heard. What speech
    /// reaches is told by `told`, and written by `recorder`.
    ///
    /// # Errors
    ///
    /// The error when a port, a thread or an event cannot be made.
    #[expect(
        clippy::disallowed_methods,
        reason = "this makes the lane by which `Speech::play` plays"
    )]
    pub fn start(
        start: SpeechStart,
        told: Arc<dyn Around>,
        recorder: &'static Recorder,
    ) -> io::Result<Self> {
        let SpeechStart {
            host,
            audio,
            player,
            record,
        } = start;
        let (posts, queue) = reducing::port()?;
        let (mut mixer, sound_device) = match audio {
            Audio::Device => {
                verbatim_audio_wasapi::mixer(recorder, &player).map_err(io::Error::other)?
            }
            Audio::Silent => {
                log::info!(
                    Category::Speech,
                    "test audio: speech plays silently in real time"
                );
                (MixerBuilder::silent(&player), SoundDevice::silent())
            }
        };
        let passes = mixer
            .record(recorder, |at| placed(at, "an audio pass").0)
            .map_err(io::Error::other)?;
        let sound = mixer
            .record_sound(|at| placed(at, "a sound file's start").0)
            .map_err(io::Error::other)?;
        // Audio is rendered ahead of ordinary work, so that the small buffer
        // stays fed while the system is busy, and whichever device plays: the
        // silent one keeps real time too, and a quit waits for its last sound.
        mixer.on_audio_thread(Arc::new(move || render_audio("audio render", recorder)));
        // The mixer's delivery thread only moves messages, so it runs
        // raised (`verbatim_win32::scheduling`).
        mixer.on_delivery_thread(Box::new(|| {
            prioritize_role("the audio events delivery", ThreadPriority::Highest);
        }));
        let (played, sounds_played) = reducing::listeners(&posts, recorder);
        let parts = mixer.parts(played);
        let (mixer, sounds) = mixer
            .start_with_sounds(sound_device, sounds_played)
            .map_err(io::Error::other)?;
        // Nothing has played.
        if let Some(path) = record {
            sound.start(path);
        }
        let hosts: HostInbox = {
            let told = Arc::clone(&told);
            Arc::new(move |item| told.host(item))
        };
        let thread: Arc<dyn Told> = Arc::<dyn Around>::clone(&told);
        reducing::start(queue, parts, thread, recorder, SpeechReducer::new)?;
        Ok(Self {
            hosts: HostChildren::new(host, hosts, posts.clone(), recorder),
            posts,
            sounds,
            _mixer: mixer,
            sound,
            passes,
            told,
            lines: Lines::new(recorder),
            by: Carrier::of(recorder),
            leaving: None,
        })
    }

    /// Where the keyboard hook posts each key's effect on speech.
    #[must_use]
    pub fn posts(&self) -> Poster<ForSpeech> {
        self.posts.clone()
    }

    /// What records the sound played to a file.
    pub const fn sound(&self) -> &SoundRecorder {
        &self.sound
    }

    /// What has the audio passes so far written, where Core is recorded.
    pub fn passes(&self) -> Option<PassRecorder> {
        self.passes.clone()
    }

    /// Has speech's thread write its part of the root part numbered `root`,
    /// behind all that Core gave it before.
    pub fn checkpoint(&self, root: NonZeroU64) {
        post(&self.posts, ForSpeech::checkpoint(root));
    }

    /// Takes what is asked of a synthesizer host's process, or came of it.
    pub fn host(&mut self, item: HostItem) {
        self.hosts.take(item);
    }

    /// Hands speech `item`, one of Core's effects, its line written by `by`.
    pub fn hand(&mut self, item: FromCore, by: &impl Hands) {
        if let FromCore::Say(said) = &item {
            self.awaits(said.handed.id());
        }
        post(&self.posts, ForSpeech::cores(by.send(ToSpeech::Core(item))));
    }

    /// Plays an event's sound at once, over any speech, which no cut of speech
    /// touches. Speech's thread has its indication first, and tells of one that
    /// the mixer refuses, or that no device could play, by it.
    pub fn play(&mut self, sound: &EventSound) {
        let (id, cue) = (sound.id(), sound.cue());
        self.sounding(sound);
        match self.sounds.play(id, &cue.sound, cue.gain) {
            Ok(()) => self.sounded(sound),
            // The mixer never ends it, so it is ended here.
            Err(error) => {
                let ended = UtteranceEnding::Failed(error.to_string());
                let ended = ForSpeech::sound_ended(id, ended, self.by);
                post(&self.posts, ended);
            }
        }
    }

    /// [`Self::play`], of a sound that the mixer took and never ends, which a test of
    /// Core's exit waits for.
    #[cfg(feature = "test-support")]
    pub fn play_endless(&mut self, sound: &EventSound) {
        self.sounding(sound);
        self.sounded(sound);
    }

    /// Tells speech's thread that `sound` is about to be played.
    fn sounding(&self, sound: &EventSound) {
        let sounding = ForSpeech::sounding(sound.id(), sound.cue().indication.clone());
        post(&self.posts, sounding);
    }

    /// The mixer took `sound`.
    fn sounded(&mut self, sound: &EventSound) {
        self.awaits(sound.id());
        (self.lines).sound(&sound.cue().indication, ToldAt::now(), &*self.told);
    }

    /// Has the audio thread open `output`, by the lane of the sounds outside an
    /// utterance: whether it did is told as the answer to `request`.
    pub fn open_device(&mut self, request: RequestNumber, output: &OutputChoice) {
        let told = Arc::clone(&self.told);
        let answer = DeviceAnswer::new(move |opened| {
            let opened = match opened {
                DeviceOpened::Opened => true,
                DeviceOpened::NotOpened => false,
            };
            told.device_opened(request, opened);
        });
        // Nothing more is needed of a refusal here: the token was dropped with the
        // choice, which has told that the device did not open.
        if let Err(error) = self.sounds.change_device(output.clone(), answer) {
            log::warning!(
                Category::Speech,
                ?output, %error,
                "the audio thread could not be asked for another audio output"
            );
        }
    }

    /// Has the audio thread keep the device awake for `seconds`, by the same lane.
    pub fn keep_awake(&mut self, seconds: AwakeSeconds) {
        if let Err(error) = self.sounds.keep_awake(seconds) {
            log::warning!(
                Category::Speech,
                seconds = seconds.get(), %error,
                "how long the audio device is kept awake changes only at the next start"
            );
        }
    }

    /// Waits for the end of `id` at Core's exit, where it has begun and `id` is
    /// no utterance of Core's, whose ends its own inbox takes.
    fn awaits(&mut self, id: UtteranceId) {
        if let Some(leaving) = &mut self.leaving
            && id.caller().is_none()
        {
            leaving.insert(id);
        }
    }

    /// Has every event reported from now on be one that Core's exit
    /// [awaits](Self::awaits_events), the end of each told ([`Around::event_ended`]).
    pub fn await_events(&mut self) {
        let told = Arc::clone(&self.told);
        let quitting = ForSpeech::quitting(move |ended| told.event_ended(ended), &self.by);
        post(&self.posts, quitting);
        self.leaving = Some(BTreeSet::new());
    }

    /// Whether an event reported since [`Self::await_events`] has not ended.
    #[must_use]
    pub fn awaits_events(&self) -> bool {
        self.leaving
            .as_ref()
            .is_some_and(|awaited| !awaited.is_empty())
    }

    /// Takes the end of an event, as [`Around::event_ended`] told it.
    pub fn event_ended(&mut self, ended: UtteranceId) {
        if let Some(awaited) = &mut self.leaving {
            awaited.remove(&ended);
        }
    }

    /// Ends speech's thread at Core's exit, once nothing is awaited, so that the
    /// recording says that it did nothing after its last line; and waits for
    /// that line until `until`.
    ///
    /// Limit: a stuck speech thread uses up all that is left until `until`, and
    /// the last audio passes, which are written after this, may then not be.
    #[expect(
        clippy::disallowed_methods,
        reason = "what is left of the exit's bound, after Core's last step"
    )]
    pub fn end(&self, until: Instant) {
        let (written, over) = channel();
        // Refused only where the thread has ended or Windows is out of memory.
        let _ = self.posts.send(ForSpeech::over(written));
        let left = until.saturating_duration_since(Instant::now());
        if over.recv_timeout(left) == Err(RecvTimeoutError::Timeout) {
            log::warning!(
                Category::Speech,
                "speech's thread had not ended by the exit's bound"
            );
        }
    }
}

/// When `at`, a time of the mixer's, was on the run's clock. One that
/// cannot be placed is a defect, stamped as it is told.
fn placed(at: Instant, what: &'static str) -> Time {
    match at_us(at) {
        Ok(at) => Time(at),
        Err(unplaced) => {
            log::defect!(
                Category::Speech,
                ?unplaced,
                what,
                "a speech event's time could not be placed on the run's clock; it is stamped as told"
            );
            Time(ToldAt::now().micros())
        }
    }
}

#[cfg(test)]
mod tests;
