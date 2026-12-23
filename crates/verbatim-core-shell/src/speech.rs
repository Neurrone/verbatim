//! Speech as Core's thread holds it ([`Speech`]): the port of speech's own
//! thread ([`reducing`]), to which each of Core's speech effects is one post,
//! the synthesizer hosts' processes ([`children`]), and the mixer, with the
//! lane of the sounds outside an utterance, which speech's thread never sees.
//!
//! What speech reaches comes back to Core's inbox ([`telling`]). An event's
//! words have numbers of their own, from 2^63 up; Core's utterances keep
//! Core's ids, so that their progress is told by the ids Core holds
//! (`verbatim_speech::Renderer`).

pub mod children;
mod links;
pub mod reducing;
pub mod telling;

pub use links::HostEnds;

use std::collections::BTreeSet;
use std::io;
use std::num::{NonZeroU32, NonZeroU64};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::Instant;

use verbatim_audio::{Lane, Mixer, MixerBuilder, PassRecorder, SoundRecorder};
use verbatim_control::plane::{Broadcast, PlaneInbox};
use verbatim_live::core_shell::door::link::Poster;
use verbatim_live::core_shell::door::process::this_process;
use verbatim_live::core_shell::door::run as clock;
use verbatim_live::core_shell::door::run::{ThreadPriority, prioritize_role};
use verbatim_log::{self as log, Category};
use verbatim_model::synth::Unstarted;
use verbatim_model::{UtteranceEnding, UtteranceId};
use verbatim_protocol::peer::Time;
use verbatim_recording::extra;
use verbatim_recording::ids::LogId;
use verbatim_recording::recorder::{Carrier, Hands, carrier};
use verbatim_speech::EventSound;
use verbatim_speech::reducer::ToSpeech;

use crate::harness::Audio;
use crate::shell::{CoreInbox, Item, ToCore};
use children::{HostChildren, HostInbox, HostItem};
use reducing::ForSpeech;
use telling::{Lines, ToOthers};

/// The synthesizer host beside Core's executable, which runs every native
/// synthesizer (decision D18).
const SYNTH_HOST_EXE: &str = "verbatim-synth-host.exe";

/// The sound file of this Core, of `generation`, in a recording's `folder`.
#[must_use]
pub fn sound_file(folder: &Path, generation: NonZeroU32) -> PathBuf {
    let pid = this_process().into();
    folder.join(extra::sound_file(LogId::Core { pid, generation }))
}

/// What speech is started with.
#[derive(Debug)]
pub struct SpeechStart {
    /// The synthesizer host's executable.
    host: PathBuf,
    /// Where speech is played.
    audio: Audio,
    /// The sound file that records what is played, at a run recording's
    /// `video` level.
    record: Option<PathBuf>,
}

impl SpeechStart {
    /// Speech with the synthesizer host in `folder`. It plays on `audio`, and
    /// records to `record` at a recording's `video` level.
    #[must_use]
    pub fn new(folder: &Path, (audio, record): (Audio, Option<PathBuf>)) -> Self {
        Self {
            host: folder.join(SYNTH_HOST_EXE),
            audio,
            record,
        }
    }
}

/// Speech, on Core's thread.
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
    /// Core's own inbox, for what the port refuses.
    core: CoreInbox,
    plane: PlaneInbox,
    told: ToOthers,
    lines: Lines,
    /// What tells speech what no turn of Core's hands it.
    by: Carrier<carrier::Inbox>,
    /// What Core's exit waits for, from the time it asks to.
    leaving: Option<Leaving>,
}

/// What is to be heard before Core exits.
struct Leaving {
    /// Each ending of an utterance that is not Core's and of a sound outside
    /// one, from [`ForSpeech::quitting`] on.
    ended: Receiver<UtteranceId>,
    /// The ones waited for, so that the end of an earlier one is no answer.
    awaited: BTreeSet<UtteranceId>,
}

impl std::fmt::Debug for Speech {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Speech")
    }
}

impl Speech {
    /// Starts the mixer and speech's thread, which wait for nothing: no
    /// synthesizer is asked for until Core's [`ToSpeech::ApplySpeech`], and no
    /// audio device is opened until something is to be heard. What speech
    /// reaches is told to `core` and `plane`.
    ///
    /// # Errors
    ///
    /// The error when a port, a thread or an event cannot be made.
    #[expect(
        clippy::disallowed_methods,
        reason = "this is the lane by which `Speech::play` plays"
    )]
    pub fn start(start: SpeechStart, (core, plane): (&CoreInbox, &PlaneInbox)) -> io::Result<Self> {
        let recorder = core.recorder();
        let SpeechStart {
            host,
            audio,
            record,
        } = start;
        let (posts, queue) = reducing::port()?;
        let mut mixer = match audio {
            Audio::Device => verbatim_audio_wasapi::mixer(recorder).map_err(io::Error::other)?,
            Audio::Silent => {
                log::info!(
                    Category::Speech,
                    "test audio: speech plays silently in real time"
                );
                MixerBuilder::silent()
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
        mixer.on_audio_thread(Box::new(|| {
            prioritize_role("audio render", ThreadPriority::ProAudio);
        }));
        // The mixer's delivery thread only moves messages, so it runs
        // raised (`verbatim_process::scheduling`).
        mixer.on_delivery_thread(Box::new(|| {
            prioritize_role("the audio events delivery", ThreadPriority::Highest);
        }));
        let (played, sounds_played) = reducing::listeners(&posts, recorder);
        let parts = mixer.parts(played);
        let source = mixer.source(sounds_played);
        let sounds = mixer.lane(source);
        let mixer = mixer.start().map_err(io::Error::other)?;
        // Nothing has played.
        if let Some(path) = record {
            sound.start(path);
        }
        let hosts: HostInbox = {
            let inbox = core.outside();
            Arc::new(move |item| {
                // Core gone means the process is ending.
                let _ = inbox.inbox().send(ToCore::Host(item));
            })
        };
        let told = ToOthers::new(core.outside(), Arc::clone(&hosts), plane.clone());
        reducing::start(queue, parts, Box::new(told.clone()), recorder)?;
        Ok(Self {
            hosts: HostChildren::new(host, hosts, posts.clone(), recorder),
            posts,
            sounds,
            _mixer: mixer,
            sound,
            passes,
            core: core.clone(),
            plane: plane.clone(),
            told,
            lines: Lines(Carrier::of(recorder)),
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
        if self.posts.send(ForSpeech::checkpoint(root)).is_err() && self.posts.is_open() {
            log::defect!(Category::Speech, "speech's port refused a checkpoint");
        }
    }

    /// Takes what is asked of a synthesizer host's process, or came of it.
    pub fn host(&mut self, item: HostItem) {
        self.hosts.take(item);
    }

    /// Hands speech `item`, one of Core's effects, its line written by `by`.
    pub fn hand(&mut self, item: ToSpeech, by: &impl Hands) {
        if let ToSpeech::Say(said) = &item {
            self.awaits(said.handed.id());
        }
        let refuses = refused_in_a_test(&item);
        let item = ForSpeech::cores(by.send(item));
        let posted = if refuses {
            Err(item)
        } else {
            self.posts.send(item)
        };
        if let Err(refused) = posted {
            // Speech's thread gone means that Core is ending.
            if self.posts.is_open()
                && let Some(item) = refused.refused(by)
            {
                self.refused(item, by);
            }
        }
    }

    /// Answers for `item`, which speech's port refused, as only a system out of
    /// memory has it do.
    fn refused(&mut self, item: ToSpeech, by: &impl Hands) {
        const WHY: &str = "speech's port refused it";
        log::defect!(Category::Speech, "speech's port refused what Core asked");
        match item {
            ToSpeech::Say(said) => {
                let utterance = said.handed.id();
                let failed = UtteranceEnding::Failed(WHY.to_owned());
                let _ = self.plane.post(Broadcast::speech_ended(utterance, failed));
                if utterance.caller().is_some() {
                    let _ = self.core.send(Item::Unsaid(utterance), by);
                } else if let Some(leaving) = &mut self.leaving {
                    leaving.awaited.remove(&utterance);
                }
            }
            ToSpeech::ApplySpeech { synthesizers, .. } => {
                let untried = synthesizers.into_iter().map(|wanted| Unstarted {
                    synthesizer: wanted.synthesizer,
                    step: "asking speech for it".to_owned(),
                    why: WHY.to_owned(),
                });
                let _ = self.core.send(Item::NoSpeech(untried.collect()), by);
            }
            ToSpeech::StopAllSpeech
            | ToSpeech::DropStaleSpeech(_)
            | ToSpeech::Launched(_)
            | ToSpeech::LaunchFailed { .. }
            | ToSpeech::Exited { .. }
            | ToSpeech::Quitting
            | ToSpeech::KeyPressed(_)
            | ToSpeech::TogglePause
            | ToSpeech::Played(_)
            | ToSpeech::Read { .. }
            | ToSpeech::Lost { .. } => {}
        }
    }

    /// Plays an event's sound at once, over any speech, which no cut of speech
    /// touches. Speech's thread has its indication first, and tells of one that
    /// the mixer refuses, or that no device could play, by it.
    pub fn play(&mut self, sound: &EventSound) {
        let (id, cue) = (sound.id(), sound.cue());
        let sounding = ForSpeech::sounding(id, cue.indication.clone());
        if self.posts.send(sounding).is_err() && self.posts.is_open() {
            log::defect!(Category::Speech, "speech's port refused a sound's name");
        }
        match self.sounds.play(id, &cue.sound, cue.gain) {
            Ok(()) => {
                self.awaits(id);
                (self.lines).sound(&cue.indication, clock::ToldAt::now(), &self.told);
            }
            // The mixer never ends it, so it is ended here.
            Err(error) => {
                let ended = UtteranceEnding::Failed(error.to_string());
                let ended = ForSpeech::sound_ended(id, ended, &self.by);
                if self.posts.send(ended).is_err() && self.posts.is_open() {
                    log::defect!(Category::Speech, "speech's port refused a sound's end");
                }
            }
        }
    }

    /// Waits for the end of `id` at Core's exit, where it has begun and `id` is
    /// no utterance of Core's, whose ends its own inbox takes.
    fn awaits(&mut self, id: UtteranceId) {
        if let Some(leaving) = &mut self.leaving
            && id.caller().is_none()
        {
            leaving.awaited.insert(id);
        }
    }

    /// Has every event reported from now on be waited for by [`Self::heard`].
    pub fn await_events(&mut self) {
        let (told, ended) = channel();
        if self
            .posts
            .send(ForSpeech::quitting(told, &self.by))
            .is_err()
        {
            log::defect!(
                Category::Speech,
                "speech's port refused that Core quits, so its last sound is not waited for"
            );
        }
        self.leaving = Some(Leaving {
            ended,
            awaited: BTreeSet::new(),
        });
    }

    /// Waits until every event reported since [`Self::await_events`] has
    /// ended, or `until`; whether they all have. Then speech's thread ends, so
    /// that the recording says that it did nothing after its last line.
    ///
    /// Limit: a stuck speech thread uses up all that is left until `until`, and
    /// the last audio passes, which are written after this, may then not be.
    #[expect(
        clippy::disallowed_methods,
        reason = "what is left of the exit's bound, after Core's last step"
    )]
    pub fn heard(&mut self, until: Instant) -> bool {
        let Some(mut leaving) = self.leaving.take() else {
            return true;
        };
        while !leaving.awaited.is_empty() {
            let left = until.saturating_duration_since(Instant::now());
            match leaving.ended.recv_timeout(left) {
                Ok(ended) => {
                    leaving.awaited.remove(&ended);
                }
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => return false,
            }
        }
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
        true
    }
}

/// What a test's refusal of a post to speech picks it by.
#[cfg(test)]
#[derive(Debug)]
enum Subject {
    Utterance(UtteranceId),
    Synthesizers(verbatim_protocol::peer::RequestNumber),
    Other,
}

/// Whether a test has speech's port refuse `item`.
#[cfg(test)]
fn refused_in_a_test(item: &ToSpeech) -> bool {
    let subject = if let ToSpeech::Say(said) = item {
        Subject::Utterance(said.handed.id())
    } else if let ToSpeech::ApplySpeech { request, .. } = item {
        Subject::Synthesizers(*request)
    } else {
        Subject::Other
    };
    verbatim_faults::hit(verbatim_faults::Fault::SpeechPostRefused, &subject)
}

/// Never outside tests.
#[cfg(not(test))]
const fn refused_in_a_test(_: &ToSpeech) -> bool {
    false
}

/// When `at`, a time of the mixer's, was on the run's clock. One that
/// cannot be placed is a defect, stamped as it is told.
fn placed(at: Instant, what: &'static str) -> Time {
    match clock::at_us(at) {
        Ok(at) => Time(at),
        Err(unplaced) => {
            log::defect!(
                Category::Speech,
                ?unplaced,
                what,
                "a speech event's time could not be placed on the run's clock; it is stamped as told"
            );
            Time(clock::ToldAt::now().micros())
        }
    }
}

#[cfg(test)]
#[path = "speech_tests.rs"]
mod tests;
