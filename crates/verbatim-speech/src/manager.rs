//! The speech manager: the running pipeline (decisions D12, D17 and D18).
//!
//! Two dedicated threads carry every utterance. The *queue thread* owns the
//! priority lanes and decides ordering and cancellation; the *synth thread*
//! owns the active driver and is where [`SynthDriver::speak`] blocks. The
//! audio mixer's own thread plays what the synth thread writes. None of
//! them touches application code, so the founding responsiveness rule
//! holds: nothing here blocks on another app.
//!
//! Priority lanes: an `Interrupt` utterance
//! cancels the current utterance and empties both lanes before it speaks; a
//! `Next` utterance jumps ahead of the queue but behind the current one;
//! `Queued` appends.
//!
//! Endings (decision D17). Every utterance [`SpeechManager::speak`] accepts
//! ends exactly once, reported through [`SpeechEvents::utterance_ended`].
//! Until the queue thread hands an utterance to the synth thread, the queue
//! thread owns its ending: one cleared from a lane is cancelled there. From
//! that hand-over on, the mixer owns it: the queue thread hands it on under
//! the speech source's cancel generation, the synth thread registers every
//! job it takes under that generation, a cancelled one too, and the mixer
//! reports it completed when its last frame has played, cancelled when the
//! generation has been raised since, or failed when synthesis or audio
//! fails. A cancel raises the generation before it cancels the job's token,
//! so an utterance
//! the cancel cut never ends completed.
//!
//! Settings. The synth thread owns the driver's values, the committed
//! values and whether the active synthesizer is the user's choice, and it
//! alone writes the settings host's mirror; changes, commits, reverts and
//! switches reach it in order through the queue thread, and it saves
//! through the [`SpeechSettingsStore`].
//!
//! When speech is cut off. Besides
//! an `Interrupt` utterance, three things end speech early:
//! [`SpeechControl::cancel`], which a key press calls; speaking while
//! paused, which cancels first, as a key press would have, as NVDA's
//! `speak` does (`nvda/source/speech/speech.py` 1159 to 1160); and
//! [`SpeechControl::drop_utterances`], with which Core drops the speech it
//! judged stale: one waiting ends on its own, and one handed to the
//! synthesizer and the mixer stops everything handed on, since audio cannot
//! be taken out of the middle of the mixer's buffer.
//! [`SpeechControl::toggle_pause`], which Shift calls,
//! holds the speech where it is until it is called again or speech is
//! cancelled, as NVDA's `cancelSpeech` ends a pause
//! (`nvda/source/speech/speech.py` 217 to 233).

mod control;
mod observer;
mod queue;
mod synth;

use std::cell::Cell;
use std::marker::PhantomData;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::Instant;

use crossbeam_channel::{bounded, unbounded};
use verbatim_audio::{Lane, Mixer, MixerBuilder, PlaybackEvent};
use verbatim_config::Indication;
use verbatim_log::{self as log, Category, SpanKind};
use verbatim_model::{
    CallerUtteranceId, Earcon, KeySeq, SegmentContent, SpeechMark, SpeechPriority, TraceId,
    Utterance, UtteranceEnding, UtteranceId, UtteranceSegment,
};
use verbatim_recording::recorder::{Carrier, Hands, carrier};

use crate::SettingsHost;
use crate::driver::{SynthDriver, SynthError};
use crate::events::SpeechEvents;
use crate::host::{Mirror, SpeechSettingsStore};
use crate::inbox::{self, SpeechInbox, SpeechInboxTaker};
use crate::registry::SynthRegistry;
use crate::settings::{SettingId, SettingValue, SynthChoice, SynthId};
use crate::theme::{ActiveTheme, ThemeHandle, ThemePresenter};

pub(crate) use control::QueueEvent;
pub use control::{CoreCommand, SpeechControl};
pub use observer::EarconHeard;
use observer::{Observer, Waiters};
use queue::QueueThread;
use synth::{SynthCommand, SynthThread};

/// The mint counter for the ids of the utterances the manager names
/// itself ([`SpeechManager::speak`] and the earcons), process-wide. It
/// starts at [`UtteranceId::PIPELINE_FIRST`], so that its ids never meet
/// those a caller names ([`SpeechManager::say_as`]), which are a
/// [`CallerUtteranceId`], below it.
static NEXT_UTTERANCE: AtomicU64 = AtomicU64::new(UtteranceId::PIPELINE_FIRST.0);

/// Reads every current setting value from a driver, in descriptor order.
fn snapshot_values(driver: &dyn SynthDriver) -> Vec<(SettingId, SettingValue)> {
    driver
        .supported_settings()
        .iter()
        .filter_map(|descriptor| {
            let id = descriptor.id().clone();
            driver.setting(&id).map(|value| (id, value))
        })
        .collect()
}

/// The registry's choice for the running `driver`, so the name the
/// settings show is the one the Select Synthesizer list shows, in
/// Verbatim's own language: a synthesizer host never loads the user's
/// locale. A driver
/// built from the registry that names itself otherwise is an error.
fn choice_of(
    registry: &SynthRegistry,
    driver: &dyn SynthDriver,
) -> Result<SynthChoice, SynthError> {
    let id = driver.id();
    registry
        .choice(&id)
        .ok_or_else(|| SynthError::Unavailable(format!("synthesizer {id} is not registered")))
}

/// Configuration for [`SpeechManager::new`].
///
/// The manager depends on nothing above the pipeline: persistence and
/// observability are injected, and drivers arrive as a [`SynthRegistry`], so
/// this crate never reaches for the settings file or the control plane
/// directly.
pub struct SpeechManagerConfig {
    /// The synth drivers available to switch between.
    pub registry: SynthRegistry,
    /// The synthesizer to make active at startup. When it cannot start, the
    /// other registered synthesizers are tried in registration order.
    pub initial_synth: SynthId,
    /// The speech section of the settings, which moves to the synth
    /// thread: the saved values of a synthesizer, applied whenever one
    /// starts, at startup or on a switch, and where a commit saves.
    pub settings: Box<dyn SpeechSettingsStore>,
    /// The mixer speech plays through, not yet started: the manager adds
    /// the speech source, with the synth thread's lane and the queue
    /// thread's control, and the events' source, with a lane for the
    /// thread that speaks and one for the settings GUI, then starts it.
    pub mixer: MixerBuilder,
    /// The observer of each utterance's milestones and ending.
    pub events: Arc<dyn SpeechEvents>,
    /// The theme speech and events are reported with from the start: the
    /// configured one, its sounds loaded. [`SpeechManager::themes`] switches
    /// it later.
    pub theme: ActiveTheme,
    /// The speech queue thread's inbox, both ends: a completion port in
    /// Verbatim, so the keyboard hook's cancel takes no lock, and
    /// [`channel_inbox`](crate::channel_inbox) in a test.
    pub inbox: (Arc<dyn SpeechInbox>, Box<dyn SpeechInboxTaker>),
}

/// The right to speak: [`SpeechManager::new`] makes the only one, and every
/// function that speaks or plays an event takes it, so only the thread
/// holding it, the reducer's, speaks. It can be sent to another thread
/// but not shared or cloned. It holds that thread's lane to the mixer's
/// events' source, which its earcons play through.
pub struct SpeakToken {
    earcons: Lane,
    /// Sendable, not shareable.
    _held_by_one_thread: PhantomData<Cell<()>>,
}

impl std::fmt::Debug for SpeakToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpeakToken").finish_non_exhaustive()
    }
}

/// The running speech pipeline.
///
/// Constructed with [`SpeechManager::new`]; feed it structured utterances with
/// [`speak`](SpeechManager::speak) and hand the settings GUI a handle from
/// [`settings_host`](SpeechManager::settings_host). Dropping the manager stops
/// both threads.
pub struct SpeechManager {
    inbox: Arc<dyn SpeechInbox>,
    /// The active theme, which presents speech and events.
    themes: ThemeHandle,
    /// The observer, every ending passing the waiters on its way.
    events: Arc<Observer>,
    /// Utterances someone waits to end ([`play_earcon_heard`](Self::play_earcon_heard)).
    waiters: Arc<Waiters>,
    /// What the settings host reads, written by the synth thread.
    mirror: Arc<Mirror>,
    queue_handle: Option<JoinHandle<()>>,
    synth_handle: Option<JoinHandle<()>>,
    /// Dropped after the threads that play through it have ended.
    _mixer: Mixer,
}

impl SpeechManager {
    /// Builds the pipeline and starts its threads and the mixer, starting
    /// the initial synthesizer with its saved settings, and returns it with
    /// the one [`SpeakToken`], for the thread that speaks, and the settings
    /// GUI's lane to the events' source, for the sounds its pages play.
    ///
    /// When the initial synthesizer cannot start, the other registered
    /// synthesizers are tried in registration order and the first that
    /// starts becomes active, all but the last within one limit they share
    /// ([`verbatim_model::SYNTHS_START_LIMIT`]). NVDA falls back too, but through its fixed
    /// list, `oneCore`, `espeak`, then `silence`
    /// (`nvda/source/synthDriverHandler.py` 501 to 579, `setSynth` and
    /// `findAndSetNextSynth`; `docs/parity/speech-audio.md`, "Speech
    /// settings model").
    ///
    /// # Errors
    ///
    /// Returns [`SynthError::Unavailable`] when no registered synthesizer can
    /// start.
    pub fn new(config: SpeechManagerConfig) -> Result<(Self, SpeakToken, Lane), SynthError> {
        let SpeechManagerConfig {
            registry,
            initial_synth,
            settings,
            mixer: mut builder,
            events,
            theme,
            inbox: (inbox, mut taker),
        } = config;
        let queue_carrier = Carrier::of(inbox.recorder());
        let themes = ThemeHandle::new(theme);
        let theme = ThemePresenter::new(themes.clone());
        // Every ending passes through the waiters on its way to the
        // observer, so a caller can wait for an utterance to be heard.
        let waiters = Arc::new(Waiters::default());
        let events = Arc::new(Observer {
            inner: events,
            waiters: Arc::clone(&waiters),
        });
        let listener_events: Arc<dyn SpeechEvents> = events.clone();
        let unavailable =
            |error: verbatim_audio::AudioError| SynthError::Unavailable(error.to_string());
        let speech = builder
            .source(playback_listener(listener_events, Arc::clone(&inbox)))
            .map_err(unavailable)?;
        let control = builder.control(speech);
        let mut lane = builder.speech_lane(speech);
        let earcons = {
            let waiters = Arc::clone(&waiters);
            builder
                .source(Arc::new(move |event, _| {
                    if let PlaybackEvent::Ended { utterance, .. } = event {
                        waiters.ended(utterance);
                    }
                }))
                .map_err(unavailable)?
        };
        let token_lane = builder.lane(earcons);
        let gui_lane = builder.lane(earcons);
        let mixer = builder.start().map_err(unavailable)?;

        let (synth_tx, synth_rx) = unbounded::<SynthCommand>();
        let (startup_tx, startup_rx) = bounded::<Result<Arc<Mirror>, SynthError>>(1);

        let synth_handle = {
            let queue_tx = Arc::clone(&inbox);
            let events = Arc::clone(&events);
            std::thread::Builder::new()
                .name("verbatim-synth".to_owned())
                .spawn(move || {
                    let Some(mut synth) =
                        SynthThread::start(registry, &initial_synth, settings, &startup_tx)
                    else {
                        return;
                    };
                    synth.run(&mut lane, &*events, &synth_rx, &*queue_tx);
                })
                .map_err(|error| {
                    SynthError::Unavailable(format!("failed to start synth thread: {error}"))
                })?
        };

        // Wait for the synth thread to build the initial driver, and the
        // mirror describing it, before the pipeline is considered up.
        let mirror = match startup_rx.recv() {
            Ok(Ok(mirror)) => mirror,
            Ok(Err(error)) => {
                let _ = synth_handle.join();
                return Err(error);
            }
            Err(crossbeam_channel::RecvError) => {
                let _ = synth_handle.join();
                return Err(SynthError::Unavailable(
                    "synth thread exited during startup".to_owned(),
                ));
            }
        };

        let queue_events: Arc<dyn SpeechEvents> = events.clone();
        let queue_handle = std::thread::Builder::new()
            .name("verbatim-speech-queue".to_owned())
            .spawn(move || {
                QueueThread::new(synth_tx, control, queue_events, theme)
                    .run(&mut *taker, queue_carrier);
            })
            .map_err(|error| {
                SynthError::Unavailable(format!("failed to start queue thread: {error}"))
            })?;

        let manager = Self {
            inbox,
            themes,
            events,
            waiters,
            mirror,
            queue_handle: Some(queue_handle),
            synth_handle: Some(synth_handle),
            _mixer: mixer,
        };
        let token = SpeakToken {
            earcons: token_lane,
            _held_by_one_thread: PhantomData,
        };
        Ok((manager, token, gui_lane))
    }

    /// Renders and enqueues one utterance according to its priority lane,
    /// returning the id its milestones and ending are reported under.
    ///
    /// Non-blocking: the utterance is handed to the queue thread and this
    /// returns at once.
    #[allow(
        clippy::must_use_candidate,
        reason = "most speech is spoken without following its utterance"
    )]
    pub fn speak(&self, _token: &SpeakToken, utterance: Utterance) -> UtteranceId {
        let id = mint_utterance();
        self.post_speech(id, utterance, None, &self.outside());
        id
    }

    /// Runs `done` on the speech queue's thread once it has taken in every
    /// utterance given to it before this call, each announced as queued to
    /// the speech events: the end-to-end harness's barrier, which then knows
    /// that everything said so far has been announced. Non-blocking. Its
    /// line is written by `by`.
    pub fn after_queued(&self, done: impl FnOnce() + Send + 'static, by: &impl Hands) {
        let _ = inbox::post(&*self.inbox, CoreCommand::after_queued(done).0, by);
    }

    /// Speaks `utterance`, as [`SpeechManager::speak`] does, caused by key
    /// press `key` (its key sequence number), if a key press caused it:
    /// when a later key press has cancelled speech before it arrives
    /// ([`SpeechControl::cancel_through`]), it ends cancelled, unspoken, as
    /// if it had come before the cancel.
    #[allow(
        clippy::must_use_candidate,
        reason = "most speech is spoken without following its utterance"
    )]
    pub fn speak_for_key(
        &self,
        _token: &SpeakToken,
        utterance: Utterance,
        key: Option<KeySeq>,
    ) -> UtteranceId {
        let id = mint_utterance();
        self.post_speech(id, utterance, key, &self.outside());
        id
    }

    /// What writes the line of an utterance spoken outside a turn.
    fn outside(&self) -> Carrier<carrier::Inbox> {
        Carrier::of(self.inbox.recorder())
    }

    /// Speaks `segments` under `id`, which the caller minted, as
    /// [`speak_for_key`](Self::speak_for_key) does for key press `key`:
    /// the rewrite's Core names its own utterances, and hears their
    /// progress by the same ids. A [`CallerUtteranceId`] is below
    /// [`UtteranceId::PIPELINE_FIRST`], where the manager's own begin, so
    /// no id of the manager's can be given here. The utterance is queued behind what is
    /// said, as NVDA's speech is unless cancelled, with no focus validity,
    /// since Core names its stale speech itself
    /// ([`SpeechControl::drop_utterances`]), and no say-all sound, since the
    /// rewrite's say-all speaks plain text, which no theme gives a sound;
    /// its trace id is `trace`, which its callbacks and the speech frames
    /// carry; its line is written by `by`.
    pub fn say_as(
        &self,
        _token: &SpeakToken,
        id: CallerUtteranceId,
        segments: Vec<UtteranceSegment>,
        (key, trace): (KeySeq, TraceId),
        by: &impl Hands,
    ) {
        let utterance = Utterance {
            trace_id: trace,
            priority: SpeechPriority::Queued,
            segments,
            source: None,
            say_all: false,
        };
        self.post_speech(id.id(), utterance, Some(key), by);
    }

    /// Posts `utterance` to the speech queue as `id`. One the queue's inbox
    /// gives back ends here, failed, through the observer every ending
    /// passes, with its marks reported failed, so say-all reads on and a
    /// waiter for it returns, as for a failed synthesis.
    fn post_speech(
        &self,
        id: UtteranceId,
        utterance: Utterance,
        key: Option<KeySeq>,
        by: &impl Hands,
    ) {
        let Err(QueueEvent::Speak(_, utterance, _)) = inbox::post(
            &*self.inbox,
            QueueEvent::Speak(id, Box::new(utterance), key),
            by,
        ) else {
            return;
        };
        let now = Instant::now();
        let ending = UtteranceEnding::Failed("the speech queue refused the utterance".to_owned());
        self.events
            .utterance_ended(id, utterance.trace_id, &ending, now);
        let marks: Vec<SpeechMark> = utterance
            .segments
            .iter()
            .filter_map(|segment| match segment.content {
                SegmentContent::Mark(mark) => Some(mark),
                SegmentContent::Text(_)
                | SegmentContent::Label(_)
                | SegmentContent::Value(_)
                | SegmentContent::Description(_)
                | SegmentContent::Shortcut(_)
                | SegmentContent::Role(_)
                | SegmentContent::State(_)
                | SegmentContent::NegatedState(_)
                | SegmentContent::Position { .. }
                | SegmentContent::Level(_)
                | SegmentContent::Row(_)
                | SegmentContent::Column(_)
                | SegmentContent::Message(_)
                | SegmentContent::SpelledCapital(_)
                | SegmentContent::Character(_)
                | SegmentContent::CharacterDescription(_)
                | SegmentContent::Phrase(_)
                | SegmentContent::Format(_) => None,
            })
            .collect();
        if !marks.is_empty() {
            self.events
                .marks_failed(id, utterance.trace_id, &marks, now);
        }
    }

    /// The handle on the active theme, which the settings dialog switches.
    #[must_use]
    pub fn themes(&self) -> ThemeHandle {
        self.themes.clone()
    }

    /// Reports an event at once, as the active theme says
    /// (`Effect::PlayEarcon`): its sound plays now on its own mixer source,
    /// through the token's lane, mixed over any speech and never cancelled
    /// by it, and its words, when the theme speaks it, are queued as
    /// speech on `trace`. Non-blocking: a sound that finds the lane full, which only a
    /// stalled audio thread leaves it, is not heard, and is logged. The
    /// words' line is written by `by`.
    pub fn play_earcon(
        &self,
        token: &mut SpeakToken,
        earcon: Earcon,
        trace: TraceId,
        by: &impl Hands,
    ) {
        let (sound, words) = self.themes.get().earcon(earcon);
        if let Some((sound, gain)) = sound {
            match token.earcons.play(&sound, gain) {
                Ok(()) => {
                    self.events
                        .sound_played(Indication::of_earcon(earcon), Instant::now());
                }
                Err(error) => {
                    log::warning!(Category::Speech, ?earcon, %error, "playing an earcon failed");
                }
            }
        }
        if let Some(words) = words {
            self.post_speech(mint_utterance(), earcon_words(words, trace), None, by);
        }
    }

    /// Reports an event as [`play_earcon`](Self::play_earcon) does, and
    /// returns at once with an [`EarconHeard`] to wait on until it has been
    /// heard: its sound played as an utterance of its own that ends when
    /// the sound has played to its end, or at once when it cannot play, and
    /// its words, if the theme speaks it, spoken to their end. For the exit
    /// sound, which must be heard before Verbatim exits, played by the
    /// thread that executes the reducer's effects while another waits; that
    /// thread never waits for the mixer.
    #[must_use]
    pub fn play_earcon_heard(
        &self,
        token: &mut SpeakToken,
        earcon: Earcon,
        trace: TraceId,
        by: &impl Hands,
    ) -> EarconHeard {
        let (sound, words) = self.themes.get().earcon(earcon);
        let (ended_tx, ended_rx) = unbounded::<UtteranceId>();
        let mut waiting = Vec::new();
        if let Some((sound, gain)) = sound {
            let id = mint_utterance();
            self.waiters.wait_for(id, ended_tx.clone());
            waiting.push(id);
            match token.earcons.play_to_end(id, trace, &sound, gain) {
                Ok(()) => {
                    self.events
                        .sound_played(Indication::of_earcon(earcon), Instant::now());
                }
                Err(error) => {
                    log::warning!(Category::Speech, ?earcon, %error, "playing an earcon failed");
                    // Refused, so the mixer never ends it: it ends here.
                    self.waiters.ended(id);
                }
            }
        }
        if let Some(words) = words {
            let id = mint_utterance();
            self.waiters.wait_for(id, ended_tx);
            waiting.push(id);
            self.post_speech(id, earcon_words(words, trace), None, by);
        }
        EarconHeard {
            ended: ended_rx,
            waiting,
            waiters: Arc::clone(&self.waiters),
        }
    }

    /// A handle for cancelling, pausing, and dropping stale speech.
    #[must_use]
    pub fn control(&self) -> SpeechControl {
        SpeechControl {
            inbox: Arc::clone(&self.inbox),
        }
    }

    /// A settings-GUI handle backed by this manager. A commit saves
    /// through the [`SpeechSettingsStore`] the manager was given, on the
    /// synth thread; this crate never reads or writes the
    /// settings file.
    #[must_use]
    pub fn settings_host(&self) -> SettingsHost {
        SettingsHost::new(Arc::clone(&self.inbox), Arc::clone(&self.mirror))
    }

    /// Settles the pipeline for exit: cancels speech, as a key does,
    /// so nothing waits behind a playing utterance, then waits until the
    /// synth thread has carried out everything posted before, a commit
    /// included, or until `deadline`. Returns `false` when the deadline
    /// passed first: a synthesizer host that has stopped answering holds
    /// the synth thread.
    #[must_use]
    pub fn settle(&self, deadline: Instant) -> bool {
        let (settled_tx, settled_rx) = bounded::<()>(1);
        let _ = inbox::post_outside(&*self.inbox, QueueEvent::Cancel(None));
        let posted = inbox::post_outside(
            &*self.inbox,
            QueueEvent::Settle(Box::new(move || {
                let _ = settled_tx.send(());
            })),
        );
        posted.is_ok() && settled_rx.recv_deadline(deadline).is_ok()
    }
}

/// Mints a new utterance id, process-wide.
fn mint_utterance() -> UtteranceId {
    UtteranceId(NEXT_UTTERANCE.fetch_add(1, Ordering::Relaxed))
}

/// The utterance speaking an event's words, on `trace`.
fn earcon_words(words: String, trace_id: TraceId) -> Utterance {
    Utterance {
        trace_id,
        priority: SpeechPriority::Queued,
        segments: vec![UtteranceSegment::text(words)],
        source: None,
        say_all: false,
    }
}

impl Drop for SpeechManager {
    fn drop(&mut self) {
        let _ = inbox::post_outside(&*self.inbox, QueueEvent::Shutdown);
        if let Some(handle) = self.queue_handle.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.synth_handle.take() {
            let _ = handle.join();
        }
    }
}

/// Turns the mixer's playback events for speech into [`SpeechEvents`]
/// calls, on the mixer's delivery thread, at the time the audio thread
/// read.
fn playback_listener(
    events: Arc<dyn SpeechEvents>,
    queue_tx: Arc<dyn SpeechInbox>,
) -> verbatim_audio::PlaybackListener {
    Arc::new(move |event, now| match event {
        PlaybackEvent::Started {
            utterance,
            trace_id,
            clocked,
        } => {
            log::under(SpanKind::Speech, trace_id, || {
                log::debug!(Category::Speech, %utterance, clocked, "audio_started");
            });
            events.audio_started(utterance, trace_id, clocked, now);
        }
        PlaybackEvent::Mark {
            utterance,
            trace_id,
            mark,
        } => {
            log::under(SpanKind::Speech, trace_id, || {
                log::debug!(Category::Speech, %utterance, mark = mark.0, "mark_reached");
            });
            events.mark_reached(utterance, trace_id, mark, now);
        }
        PlaybackEvent::Heard {
            utterance,
            trace_id,
            ago,
        } => {
            events.audio_heard(utterance, trace_id, now.checked_sub(ago).unwrap_or(now));
        }
        PlaybackEvent::Ended {
            utterance,
            trace_id,
            ending,
        } => {
            log::under(SpanKind::Speech, trace_id, || {
                if let UtteranceEnding::Failed(why) = &ending {
                    log::handled!(Category::Speech, %utterance, why, "an utterance failed");
                } else {
                    log::debug!(Category::Speech, %utterance, ?ending, "utterance_ended");
                }
            });
            events.utterance_ended(utterance, trace_id, &ending, now);
            let _ = inbox::post_outside(&*queue_tx, QueueEvent::Ended(utterance, ending));
        }
    })
}
