//! Speech in Core's process: today's
//! `verbatim-speech` pipeline, run until the speech reducer replaces it in
//! the product phase. Core's speech effects are carried
//! out on Core's thread, each a post to the speech queue's completion port,
//! and what speech reaches comes back to Core's inbox as
//! `Input::SpeechProgress`.
//!
//! The pipeline mints ids of its own only for what Core never says through
//! it, from 2^63 up; Core's utterances keep Core's ids, so that their
//! progress is told by the ids Core holds
//! (`verbatim_speech::SpeechManager::say_as`).

use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use serde::Serialize;
use serde_json::json;
use verbatim_audio::{MixerBuilder, Sound, SoundRecorder};
use verbatim_config::themes::{self, LoadedTheme};
use verbatim_config::{ConfigStore, ConfigValue, Settings, SpeechConfig};
use verbatim_control::plane::{Broadcast, PlaneInbox, SynthName};
use verbatim_core_rewrite::{IdleAnswer, SpeechProgress};
use verbatim_live::core_shell::door::process::this_process;
use verbatim_live::core_shell::door::run as clock;
use verbatim_log::{self as log, Category};
use verbatim_protocol::peer::Time;
use verbatim_recording::extra;
use verbatim_recording::ids::LogId;
use verbatim_recording::line::Recorded;
use verbatim_recording::recorder::{Carrier, Hands, Observed, Recorder, SpeechLines as _, carrier};
use verbatim_windows_calls::api::FilesApi;

use verbatim_config::Indication;
use verbatim_live::core_shell::door::link::{PortQueue, Poster};
use verbatim_live::core_shell::door::run::{ThreadPriority, prioritize_role};
use verbatim_model::{
    CallerUtteranceId, Earcon, KeySeq, SpeechMark, TraceId, UtteranceEnding, UtteranceId,
};
use verbatim_speech::hosting::synth_ids;
use verbatim_speech::{
    ActiveTheme, EarconHeard, QueueItem, SettingId, SettingValue, SpeakToken, SpeechEvents,
    SpeechInbox, SpeechInboxTaker, SpeechManager, SpeechManagerConfig, SpeechSettingsHost,
    SpeechSettingsStore, SynthId, SynthRegistry, SynthTiming,
};
use verbatim_synth_capture::CaptureSynth;

use crate::harness::Audio;
use crate::latency::Ledger;
use crate::shell::{Item, OutsideInbox};

/// The synthesizer host beside Core's executable, which runs every native
/// synthesizer (decision D18).
const SYNTH_HOST_EXE: &str = "verbatim-synth-host.exe";

/// The sound file of this Core, of `generation`, in a recording's `folder`.
#[must_use]
pub fn sound_file(folder: &Path, generation: NonZeroU32) -> PathBuf {
    let pid = this_process().into();
    folder.join(extra::sound_file(LogId::Core { pid, generation }))
}

/// What speech is started with, read from the settings at start.
pub struct SpeechStart {
    /// The speech section, read only: the new shell saves no settings
    /// until the rewrite decides who writes `settings.toml`.
    section: SpeechConfig,
    /// The configured theme, its sounds loaded.
    theme: ActiveTheme,
    /// The synthesizer host's executable.
    host: PathBuf,
    /// Where speech is played.
    audio: Audio,
    /// The sound file that records what is played, at a run recording's
    /// `video` level.
    record: Option<PathBuf>,
}

impl std::fmt::Debug for SpeechStart {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SpeechStart")
            .field("host", &self.host)
            .finish_non_exhaustive()
    }
}

impl SpeechStart {
    /// Speech as `settings` configure it, with the synthesizer host, the
    /// themes and the shared sounds in `folder`, as the settings file is. A
    /// theme that cannot be loaded is logged, and the built-in default
    /// theme is used in its place, so speech never depends on a theme
    /// file. It plays on `audio`, and records to `record` at a recording's
    /// `video` level. The theme's sound files are read through `files`.
    #[must_use]
    pub fn new<F: FilesApi<Blob: AsRef<[u8]>>>(
        settings: &Settings,
        folder: &Path,
        (audio, record): (Audio, Option<PathBuf>),
        files: &mut F,
    ) -> Self {
        let id = &settings.theme.id;
        let options = settings.theme.options;
        let sounds = folder.join(ConfigStore::SOUNDS_DIR);
        let themes = folder.join(ConfigStore::THEMES_DIR);
        let loaded = themes::find_theme(&themes, &sounds, id).unwrap_or_else(|error| {
            log::warning!(
                Category::Speech,
                %error, theme = id, "the configured theme cannot be loaded; using the default theme"
            );
            LoadedTheme::builtin()
        });
        for problem in &loaded.problems {
            log::warning!(Category::Speech, theme = %loaded.theme.id, %problem, "theme problem");
        }
        let theme = ActiveTheme::new(
            loaded.theme.clone(),
            |file| {
                let path = loaded.sound_path(file, &sounds)?;
                Some(Sound::from_wav_file(files, &path))
            },
            options,
        );
        Self {
            section: settings.speech.clone(),
            theme,
            host: folder.join(SYNTH_HOST_EXE),
            audio,
            record,
        }
    }
}

/// Today's speech pipeline as Core's shell holds it: the manager, the one
/// right to speak, and the settings dialog's lane, kept for the pipeline's
/// life.
pub struct Speech {
    manager: SpeechManager,
    token: SpeakToken,
    _settings_lane: verbatim_audio::Lane,
    /// Records what is played, for a recording's video.
    sound: SoundRecorder,
    /// The latency ledger, which the speech callbacks complete.
    ledger: Arc<Ledger>,
}

impl std::fmt::Debug for Speech {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Speech")
    }
}

impl Speech {
    /// Starts the pipeline: the configured synthesizer, or eSpeak NG when
    /// none is configured, through the speech queue's port `queue`, the
    /// default audio device or a silent one, `core`, Core's inbox, where
    /// what speech reaches is told, and `plane`, the control plane's, where
    /// it is reported to speech subscribers.
    ///
    /// # Errors
    ///
    /// The error when the audio device cannot open or no registered
    /// synthesizer can start.
    pub fn start(
        start: SpeechStart,
        queue: (Poster<QueueItem>, PortQueue<QueueItem>),
        (core, plane): (OutsideInbox, PlaneInbox),
        ledger: Arc<Ledger>,
    ) -> std::io::Result<Self> {
        let recorder = core.recorder();
        let SpeechStart {
            section,
            theme,
            host,
            audio,
            record,
        } = start;
        let mut registry = SynthRegistry::new();
        // eSpeak NG is the default, so it is listed first, and is the
        // fallback tried first.
        for (id, name) in [
            (synth_ids::ESPEAK, verbatim_i18n::t!("synth-name-espeak")),
            (synth_ids::ONECORE, verbatim_i18n::t!("synth-name-onecore")),
        ] {
            let factory = verbatim_synth_hosted::factory(host.clone(), SynthId::new(id), recorder);
            registry.register(SynthId::new(id), name, factory);
        }
        let initial_synth = section
            .synthesizer
            .as_deref()
            .map_or_else(|| SynthId::new(synth_ids::ESPEAK), SynthId::new);
        let mut mixer = match audio {
            Audio::Device => {
                verbatim_audio_wasapi::mixer(recorder).map_err(std::io::Error::other)?
            }
            Audio::Silent => {
                log::info!(
                    Category::Speech,
                    "test audio: the capture synthesizer is registered, and speech plays silently in real time"
                );
                registry.register(
                    SynthId::new("capture"),
                    "Capture (test audio)",
                    Box::new(|_| {
                        let synth: Box<dyn verbatim_speech::SynthDriver> =
                            Box::new(CaptureSynth::new());
                        Ok(synth)
                    }),
                );
                MixerBuilder::silent()
            }
        };
        mixer.record(recorder, |at| placed(at, "an audio pass").0);
        let sound = mixer
            .record_sound(|at| placed(at, "a sound file's start").0)
            .map_err(std::io::Error::other)?;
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
        let (posts, waiting) = queue;
        let started = plane.clone();
        let told = core.clone();
        let chosen = registry.choice(&initial_synth);
        let chosen = chosen.map_or_else(|| initial_synth.0.clone(), |choice| choice.display_name);
        let configured = initial_synth.clone();
        let (manager, token, settings_lane) = SpeechManager::new(SpeechManagerConfig {
            registry,
            initial_synth,
            settings: Box::new(ReadOnly(section)),
            mixer,
            events: Arc::new(ToCoreEvents {
                lines: Carrier::of(recorder),
                sink: Shell { core, plane },
                ledger: Arc::clone(&ledger),
            }),
            theme,
            inbox: (
                Arc::new(PortInbox(posts, recorder)),
                Box::new(PortTaker(waiting)),
            ),
        })
        .map_err(std::io::Error::other)?;
        // The device has opened and nothing has played.
        if let Some(path) = record {
            sound.start(path);
        }
        let host = manager.settings_host();
        let active = host.active_synthesizer();
        if active.id != configured {
            let used = active.display_name;
            // Core gone means the process is ending.
            let _ = told.send(Item::Spoke(SpeechProgress::FellBack { chosen, used }));
        }
        let synthesizer = SynthName::new(move || host.active_synthesizer().id.0);
        // A plane gone means the process is ending.
        let _ = started.speech_ready(synthesizer, ledger.reader());
        Ok(Self {
            manager,
            token,
            _settings_lane: settings_lane,
            sound,
            ledger,
        })
    }

    /// What records the sound played to a file.
    pub const fn sound(&self) -> &SoundRecorder {
        &self.sound
    }

    /// Carries out one of Core's speech effects, the line of what it hands
    /// the speech queue written by `by`.
    pub fn apply(&self, effect: SpeechEffect, by: &impl Hands) {
        match effect.0 {
            // Caused while `key` was the newest key, so that a later key's
            // cut fences it off.
            // The ledger has the utterance's path before speech's first
            // callback, which comes after `say_as`.
            Said::Say(id, key, speech, path) => {
                let trace = path.cause().trace();
                self.ledger.said(id.id(), *path);
                let segments = speech.segments().to_vec();
                self.manager
                    .say_as(&self.token, id, segments, (key, trace), by);
            }
            Said::StopAll => self.manager.control().cancel(by),
            Said::DropStale(ids) => self.manager.control().drop_utterances(ids, by),
        }
    }

    /// Plays `earcon` on `trace` as the theme gives it: its sound, its words
    /// or nothing, as [`Speech::apply`] hands it on.
    pub fn play(&mut self, earcon: Earcon, trace: TraceId, by: &impl Hands) {
        self.manager.play_earcon(&mut self.token, earcon, trace, by);
    }

    /// Plays the exit sound on `trace` as the theme gives it, as
    /// [`Speech::apply`] hands it on, and gives what waits for its end.
    pub fn farewell(&mut self, trace: TraceId, by: &impl Hands) -> EarconHeard {
        self.manager
            .play_earcon_heard(&mut self.token, Earcon::Exit, trace, by)
    }

    /// Gives `answer` once the speech queue has taken everything posted
    /// before it, asked as [`Speech::apply`] hands on.
    pub fn after_queued(&self, answer: IdleAnswer, by: &impl Hands) {
        self.manager.after_queued(move || answer.give(), by);
    }
}

/// One of Core's effects that today's speech carries out, made only from
/// one of the three effects it names.
#[derive(Debug)]
pub struct SpeechEffect(Said);

#[derive(Debug)]
enum Said {
    Say(
        CallerUtteranceId,
        KeySeq,
        verbatim_core_rewrite::Speech,
        Box<verbatim_core_rewrite::Path>,
    ),
    StopAll,
    DropStale(Vec<UtteranceId>),
}

impl SpeechEffect {
    /// `Effect::Say`, its path completed as the shell applies it.
    #[must_use]
    pub fn say(
        id: CallerUtteranceId,
        key: KeySeq,
        speech: verbatim_core_rewrite::Speech,
        path: verbatim_core_rewrite::Path,
    ) -> Self {
        Self(Said::Say(id, key, speech, Box::new(path)))
    }

    /// `Effect::StopAllSpeech`.
    #[must_use]
    pub const fn stop_all() -> Self {
        Self(Said::StopAll)
    }

    /// `Effect::DropStaleSpeech`.
    #[must_use]
    pub const fn drop_stale(ids: Vec<UtteranceId>) -> Self {
        Self(Said::DropStale(ids))
    }
}

/// The speech section, read only: the values it holds are applied whenever
/// a synthesizer starts, and nothing is saved.
struct ReadOnly(SpeechConfig);

impl SpeechSettingsStore for ReadOnly {
    fn saved(&self, synth: &SynthId) -> Vec<(SettingId, SettingValue)> {
        self.0
            .synth_settings
            .get(&synth.0)
            .into_iter()
            .flatten()
            .filter_map(|(id, value)| {
                let value = match value {
                    ConfigValue::Integer(number) => {
                        let Ok(number) = i32::try_from(*number) else {
                            log::warning!(
                                Category::Speech,
                                %synth, setting = id, number, "a saved number is out of range; the synthesizer keeps its own value"
                            );
                            return None;
                        };
                        SettingValue::Number(number)
                    }
                    ConfigValue::Text(option) => SettingValue::Choice(option.clone()),
                    ConfigValue::Flag(flag) => SettingValue::Toggle(*flag),
                };
                Some((SettingId::new(id.clone()), value))
            })
            .collect()
    }

    /// Nothing commits a setting in the new shell, which has no settings
    /// dialog yet; a commit would be a defect.
    fn persist(&mut self, synth: &SynthId, _: bool, _: &[(SettingId, SettingValue)]) {
        log::defect!(
            Category::Speech,
            %synth, "a speech setting was committed with no settings dialog"
        );
    }
}

/// Tells Core what speech reached of the utterances Core said, each mark
/// reached and each ending, and reports speech to the control plane's
/// speech subscribers. An id the pipeline minted itself
/// ([`UtteranceId::caller`] none) is no utterance of Core's and is not told
/// to Core.
struct ToCoreEvents<S = Shell> {
    sink: S,
    /// The latency ledger, which keeps only Core's utterances.
    ledger: Arc<Ledger>,
    /// What writes each utterance's queueing, start, marks and end.
    lines: Carrier<carrier::Speech>,
}

/// Where speech's progress goes: what is told, to Core, and what is
/// reported, to the control plane's speech subscribers.
trait Sink: Send + Sync + 'static {
    /// Tells Core `progress`.
    fn tell(&self, progress: SpeechProgress);
    /// Reports `broadcast`.
    fn report(&self, broadcast: Broadcast);
}

/// Core's inbox and the control plane's.
struct Shell {
    core: OutsideInbox,
    plane: PlaneInbox,
}

impl Sink for Shell {
    /// Core gone means the process is ending.
    fn tell(&self, progress: SpeechProgress) {
        let _ = self.core.send(Item::Spoke(progress));
    }

    /// A plane gone means the process is ending, and the plane logs a
    /// refused wake itself.
    fn report(&self, broadcast: Broadcast) {
        let _ = self.plane.post(broadcast);
    }
}

impl<S: Sink> ToCoreEvents<S> {
    /// Tells Core `progress` of utterance `utterance`, when it is Core's.
    fn tell(&self, utterance: UtteranceId, progress: SpeechProgress) {
        if utterance.caller().is_none() {
            return;
        }
        self.sink.tell(progress);
    }

    fn report(&self, broadcast: Broadcast) {
        self.sink.report(broadcast);
    }

    /// Writes a `speech` line: `what` happened to an utterance, with
    /// `item` as its content.
    fn record<T: Serialize>(&self, what: &str, item: &T) {
        self.lines
            .observe(|| Recorded::of(what, item).map(Observed::Speech));
    }
}

/// When `at`, a callback's own time, was on the run's clock. One that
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

impl<S: Sink> SpeechEvents for ToCoreEvents<S> {
    /// The frame's event time is the cause's, for a key or a reader's
    /// event, as the ledger gives it.
    /// The frame's and the ledger's time are the callback's own.
    fn utterance_queued(&self, utterance: UtteranceId, trace_id: TraceId, text: &str, at: Instant) {
        let queued = placed(at, "queued");
        self.record(
            "queued",
            &json!({"utterance": utterance, "text": text, "at": queued.0}),
        );
        let observed = if utterance.caller().is_some() {
            self.ledger.queued(utterance, text, queued)
        } else {
            None
        };
        let frame =
            Broadcast::speech_queued(utterance, trace_id, text.to_owned(), observed, queued);
        self.report(frame);
    }

    fn audio_started(&self, utterance: UtteranceId, _: TraceId, clocked: bool, at: Instant) {
        let played = placed(at, "audio started");
        self.record(
            "start",
            &json!({"utterance": utterance, "clocked": clocked, "at": played.0}),
        );
        self.ledger.audio_started(utterance, clocked, played);
        self.report(Broadcast::speech_started(utterance, played));
    }

    fn audio_heard(&self, utterance: UtteranceId, _: TraceId, at: Instant) {
        self.ledger
            .audio_heard(utterance, clock::at_us(at).map(Time));
    }

    fn synthesis_started(&self, utterance: UtteranceId, _: TraceId, at: Instant) {
        let at = placed(at, "synthesis started");
        self.ledger.synthesis_started(utterance, at);
    }

    fn synthesizer_audio(&self, utterance: UtteranceId, _: TraceId, at: Instant) {
        let at = placed(at, "synthesizer audio");
        self.ledger.synthesizer_audio(utterance, at);
    }

    fn synth_timing(&self, utterance: UtteranceId, _: TraceId, timing: SynthTiming) {
        self.ledger.synth_timing(utterance, timing);
    }

    fn audio_to_mixer(&self, utterance: UtteranceId, _: TraceId, at: Instant) {
        let at = placed(at, "audio to mixer");
        self.ledger.audio_to_mixer(utterance, at);
    }

    /// Stamped with the time the mixer's delivery thread reached it, the
    /// callback's own: the time that begins the trace of what its job
    /// says. One that cannot be placed on the run's clock is a defect, and
    /// is stamped as it is told.
    fn mark_reached(&self, utterance: UtteranceId, _: TraceId, mark: SpeechMark, at: Instant) {
        let reached = placed(at, "mark reached");
        self.record(
            "mark",
            &json!({"utterance": utterance, "mark": mark, "at": reached.0}),
        );
        self.tell(
            utterance,
            SpeechProgress::Mark {
                utterance,
                mark,
                reached,
            },
        );
    }

    fn sound_played(&self, indication: Indication, at: Instant) {
        let played = placed(at, "sound played");
        self.record(
            "sound",
            &json!({"indication": indication.id(), "at": played.0}),
        );
        self.report(Broadcast::sound(indication.id(), clock::ToldAt::now()));
    }

    fn speech_paused(&self, paused: bool, _: Instant) {
        self.report(Broadcast::speech_paused(paused, clock::ToldAt::now()));
    }

    /// Reported to the plane before Core is told, so a harness answered
    /// idle, which Core answers only once it has taken the end, has been
    /// sent the end first.
    fn utterance_ended(
        &self,
        utterance: UtteranceId,
        _: TraceId,
        ending: &UtteranceEnding,
        at: Instant,
    ) {
        let what = match ending {
            UtteranceEnding::Completed => "end",
            UtteranceEnding::Cancelled => "cut",
            UtteranceEnding::Failed(_) => "failed",
        };
        let ended = placed(at, "ended");
        self.record(
            what,
            &json!({"utterance": utterance, "ending": ending, "at": ended.0}),
        );
        self.ledger.ended(utterance);
        self.report(Broadcast::speech_ended(utterance, ending.clone()));
        self.tell(utterance, SpeechProgress::Ended { utterance });
    }
}

/// The speech queue's inbox as a completion port's posting end: one
/// `PostQueuedCompletionStatus`, which takes no lock and never waits.
struct PortInbox(Poster<QueueItem>, &'static Recorder);

impl SpeechInbox for PortInbox {
    fn post(&self, item: QueueItem) -> Result<(), QueueItem> {
        self.0.send(item)
    }

    fn is_open(&self) -> bool {
        self.0.is_open()
    }

    fn recorder(&self) -> &'static Recorder {
        self.1
    }
}

/// The speech queue thread's end of its completion port.
struct PortTaker(PortQueue<QueueItem>);

impl SpeechInboxTaker for PortTaker {
    fn take(&mut self) -> Option<QueueItem> {
        self.0.recv()
    }
}

#[cfg(test)]
#[path = "speech_tests.rs"]
mod tests;
