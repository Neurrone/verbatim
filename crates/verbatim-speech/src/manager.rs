//! The speech manager: the running pipeline (decisions D12, D17 and D18).
//!
//! Two dedicated threads carry every utterance. The *queue thread* owns the
//! priority lanes and decides ordering and cancellation; the *synth thread*
//! owns the active driver and is where [`SynthDriver::speak`] blocks. The
//! audio mixer's own thread plays what the synth thread writes. None of
//! them touches application code, so the founding responsiveness rule
//! holds: nothing here blocks on another app.
//!
//! Priority lanes follow `books/dev/src/reference/crates/verbatim-speech.md`. An `Interrupt` utterance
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
//! fails. A cancel raises the generation before it cancels the job's token
//! (`books/dev/src/explanation/design/ownership.md`), so an utterance
//! the cancel cut never ends completed.
//!
//! Settings (`books/dev/src/explanation/design/ownership.md`). The synth thread owns the driver's values, the committed
//! values and whether the active synthesizer is the user's choice, and it
//! alone writes the settings host's mirror; changes, commits, reverts and
//! switches reach it in order through the queue thread, and it saves
//! through the [`SpeechSettingsStore`].
//!
//! When speech is cut off (`docs/nvda/speech.md`, "Cancellation"). Besides
//! an `Interrupt` utterance, three things end speech early:
//! [`SpeechControl::cancel`], which a key press calls; speaking while
//! paused, which cancels first, as a key press would have; and
//! [`SpeechControl::drop_expired`], which a focus change calls. As in
//! NVDA, that judges only speech already handed to the synthesizer and the
//! mixer: if any of it no longer holds ([`FocusValidity`]), everything
//! handed on is stopped, since audio cannot be taken out of the middle of
//! the mixer's buffer (NVDA stops at the newest expired utterance). Waiting
//! speech is judged when its turn comes, against where the focus is then,
//! and dropped on its own if it no longer holds. [`SpeechControl::toggle_pause`], which Shift calls,
//! holds the speech where it is until it is called again or speech is
//! cancelled.

use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::marker::PhantomData;
use std::ops::ControlFlow;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Instant;

use crossbeam_channel::{Receiver, Sender, bounded, unbounded};
use tracing::{info, trace, warn};
use verbatim_audio::{
    Lane, Mixer, MixerBuilder, PcmFormat, PlaybackEvent, SourceControl, SpeechLane,
};
use verbatim_model::{
    CallerUtteranceId, Earcon, FocusNow, FocusValidity, Indication, KeySeq, SegmentContent,
    SpeechPriority, TraceId, Utterance, UtteranceEnding, UtteranceId, UtteranceSegment,
};

use crate::driver::{
    Boundary, CancelToken, CancelWake, IndexMark, SoundCue, SpeechItem, SpeechSequence,
    SynthDriver, SynthError, SynthSink, SynthTiming,
};
use crate::events::SpeechEvents;
use crate::host::{Description, Mirror, SpeechSettingsStore};
use crate::inbox::{self, QueueItem, SpeechInbox, SpeechInboxTaker};
use crate::registry::SynthRegistry;
use crate::settings::{Setting, SettingId, SettingValue, SynthChoice, SynthId};
use crate::theme::{ActiveTheme, ThemeHandle, ThemePresenter};
use crate::trim::Trimmer;
use crate::{SettingsHost, SwitchDone};
use verbatim_recording::recorder::Recorder;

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
/// locale (`books/dev/src/explanation/design/ownership.md`). A driver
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
/// this crate never reaches for config or the control plane directly.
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
/// holding it, the reducer's, speaks ("Only the reducer speaks",
/// `books/dev/src/explanation/architecture.md`, "Standing rules without a number"). It can be sent to another thread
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

/// Commands the queue thread accepts, from the manager, the settings host, and
/// (as `SynthFinished`) the synth thread itself. A reply or a closure is
/// no content of its line.
#[derive(serde::Serialize)]
pub(crate) enum QueueEvent {
    /// Speak an utterance, caused by the key press numbered as given, if a
    /// key press caused it ([`SpeechManager::speak_for_key`]).
    Speak(UtteranceId, Box<Utterance>, Option<KeySeq>),
    /// Apply a setting, as the settings GUI's change number `change`.
    ApplySetting {
        id: SettingId,
        value: SettingValue,
        change: u64,
    },
    /// Save the active synthesizer and its driver's values.
    Commit,
    /// Restore the committed values.
    Revert,
    SwitchSynth {
        id: SynthId,
        #[serde(skip)]
        reply: SwitchDone,
    },
    /// Run this on the synth thread once it has carried out everything
    /// handed to it before.
    Settle(#[serde(skip)] Box<dyn FnOnce() + Send>),
    SynthFinished,
    /// Cancel everything, as a key press does; the key press's number, when
    /// a key press cancels, fences off speech earlier presses cause that
    /// arrives after it ([`SpeechControl::cancel_through`]).
    Cancel(Option<KeySeq>),
    /// Pause speech, or resume it when paused.
    TogglePause,
    /// The focus moved: drop focus speech that no longer holds.
    DropExpired(Box<FocusNow>),
    /// Drop these utterances wherever they still are
    /// ([`SpeechControl::drop_utterances`]).
    Drop(Vec<UtteranceId>),
    /// The mixer ended an utterance it had been handed, as `ending` says.
    Ended(UtteranceId, UtteranceEnding),
    /// Run this once every event sent before it has been handled.
    AfterQueued(#[serde(skip)] Box<dyn FnOnce() + Send>),
    Shutdown,
}

/// A handle for cutting speech off, from any thread, without blocking:
/// what a key press and a focus change use. Cheap to clone. Each call is
/// one post to the speech queue's inbox, which in Verbatim takes no lock.
#[derive(Clone)]
pub struct SpeechControl {
    inbox: Arc<dyn SpeechInbox>,
}

impl SpeechControl {
    /// Cancels current and queued speech, and ends a pause.
    pub fn cancel(&self) {
        let _ = inbox::post(&*self.inbox, QueueEvent::Cancel(None));
    }

    /// Posts a key press's cancel for key press `key`
    /// ([`QueueItem::cancel_through`]).
    ///
    /// Returns whether the queue's inbox took the cancel; one given back,
    /// refused or with the queue gone ([`is_open`](Self::is_open) says
    /// which), is the caller's to post again or drop.
    #[must_use]
    pub fn cancel_through(&self, key: KeySeq) -> bool {
        inbox::post(&*self.inbox, QueueEvent::Cancel(Some(key))).is_ok()
    }

    /// Whether the speech queue still takes what is posted
    /// ([`SpeechInbox::is_open`]).
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.inbox.is_open()
    }

    /// Pauses speech where it is, or resumes it when paused.
    ///
    /// Returns whether the queue's inbox took the toggle; one given back,
    /// as with [`cancel_through`](Self::cancel_through), is the caller's
    /// to post again or drop.
    #[must_use]
    pub fn toggle_pause(&self) -> bool {
        inbox::post(&*self.inbox, QueueEvent::TogglePause).is_ok()
    }

    /// Tells the manager where the focus now is: speech being spoken whose
    /// focus has moved on is stopped, and waiting focus speech is judged
    /// against this when its turn comes.
    pub fn drop_expired(&self, now: FocusNow) {
        let _ = inbox::post(&*self.inbox, QueueEvent::DropExpired(Box::new(now)));
    }

    /// Drops the utterances `ids`, each where the queue still holds it, as
    /// NVDA's speech manager drops cancelled speech: one waiting in a lane
    /// ends cancelled, unspoken; and when one has been handed to the
    /// synthesizer and the mixer, everything handed on is stopped, as a
    /// focus change stops expired speech ([`drop_expired`](Self::drop_expired)),
    /// valid speech handed on after it included, where NVDA speaks that
    /// speech again (`docs/parity/focus-events.md`, "When speech is cut
    /// off"). An id the queue no longer holds is ignored.
    pub fn drop_utterances(&self, ids: Vec<UtteranceId>) {
        let _ = inbox::post(&*self.inbox, QueueEvent::Drop(ids));
    }
}

/// A sequence waiting in a lane, with what its focus speech is about.
struct Waiting {
    sequence: SpeechSequence,
    validity: Option<FocusValidity>,
}

/// Commands the synth thread accepts from the queue thread.
enum SynthCommand {
    Job(Job),
    SetSetting {
        id: SettingId,
        value: SettingValue,
        change: u64,
    },
    Commit,
    Revert,
    Switch {
        id: SynthId,
        reply: SwitchDone,
    },
    Settle(Box<dyn FnOnce() + Send>),
    Shutdown,
}

/// One sequence handed to the synth thread, with its own cancellation flag
/// and the speech source's cancel generation when it was handed on.
struct Job {
    sequence: SpeechSequence,
    cancel: Arc<CancelToken>,
    generation: u64,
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
    /// starts becomes active, as NVDA falls back (docs/nvda/synth-drivers.md).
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
        let queue_recorder = inbox.recorder();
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
                    .run(&mut *taker, queue_recorder);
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
        self.speak_as(id, utterance);
        id
    }

    /// Runs `done` on the speech queue's thread once it has taken in every
    /// utterance given to it before this call, each announced as queued to
    /// the speech events: the end-to-end harness's barrier, which then knows
    /// that everything said so far has been announced. Non-blocking.
    pub fn after_queued(&self, done: impl FnOnce() + Send + 'static) {
        let _ = inbox::post(&*self.inbox, QueueEvent::AfterQueued(Box::new(done)));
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
        self.post_speech(id, utterance, key);
        id
    }

    /// Enqueues `utterance` under an id already minted.
    fn speak_as(&self, id: UtteranceId, utterance: Utterance) {
        self.post_speech(id, utterance, None);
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
    /// its trace id is `trace`, Core's trace number, which its callbacks
    /// and the speech frames carry.
    pub fn say_as(
        &self,
        _token: &SpeakToken,
        id: CallerUtteranceId,
        segments: Vec<UtteranceSegment>,
        (key, trace): (KeySeq, TraceId),
    ) {
        let utterance = Utterance {
            trace_id: trace,
            priority: SpeechPriority::Queued,
            segments,
            source: None,
            validity: None,
            say_all: false,
        };
        self.post_speech(id.id(), utterance, Some(key));
    }

    /// Posts `utterance` to the speech queue as `id`. One the queue's inbox
    /// gives back ends here, failed, through the observer every ending
    /// passes, with its marks reported failed, so say-all reads on and a
    /// waiter for it returns, as for a failed synthesis.
    fn post_speech(&self, id: UtteranceId, utterance: Utterance, key: Option<KeySeq>) {
        let Err(QueueEvent::Speak(_, utterance, _)) = inbox::post(
            &*self.inbox,
            QueueEvent::Speak(id, Box::new(utterance), key),
        ) else {
            return;
        };
        let now = Instant::now();
        let ending = UtteranceEnding::Failed("the speech queue refused the utterance".to_owned());
        self.events
            .utterance_ended(id, utterance.trace_id, &ending, now);
        let marks: Vec<IndexMark> = utterance
            .segments
            .iter()
            .filter_map(|segment| match segment.content {
                SegmentContent::Mark(mark) => Some(IndexMark(mark.0)),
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
    /// speech. Non-blocking: a sound that finds the lane full, which only a
    /// stalled audio thread leaves it, is not heard, and is logged.
    pub fn play_earcon(&self, token: &mut SpeakToken, earcon: Earcon) {
        let (sound, words) = self.themes.get().earcon(earcon);
        if let Some((sound, gain)) = sound {
            match token.earcons.play(&sound, gain) {
                Ok(()) => {
                    self.events
                        .sound_played(Indication::of_earcon(earcon), Instant::now());
                }
                Err(error) => {
                    warn!(target: "verbatim::speech", ?earcon, %error, "playing an earcon failed");
                }
            }
        }
        if let Some(words) = words {
            self.speak(token, earcon_words(words));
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
    pub fn play_earcon_heard(&self, token: &mut SpeakToken, earcon: Earcon) -> EarconHeard {
        let (sound, words) = self.themes.get().earcon(earcon);
        let (ended_tx, ended_rx) = unbounded::<UtteranceId>();
        let mut waiting = Vec::new();
        if let Some((sound, gain)) = sound {
            let id = mint_utterance();
            self.waiters.wait_for(id, ended_tx.clone());
            waiting.push(id);
            match token.earcons.play_to_end(id, TraceId::mint(), &sound, gain) {
                Ok(()) => {
                    self.events
                        .sound_played(Indication::of_earcon(earcon), Instant::now());
                }
                Err(error) => {
                    warn!(target: "verbatim::speech", ?earcon, %error, "playing an earcon failed");
                    // Refused, so the mixer never ends it: it ends here.
                    self.waiters.ended(id);
                }
            }
        }
        if let Some(words) = words {
            let id = mint_utterance();
            self.waiters.wait_for(id, ended_tx);
            waiting.push(id);
            self.speak_as(id, earcon_words(words));
        }
        EarconHeard {
            ended: ended_rx,
            waiting,
            waiters: Arc::clone(&self.waiters),
        }
    }

    /// A handle for cancelling, pausing, and dropping expired speech.
    #[must_use]
    pub fn control(&self) -> SpeechControl {
        SpeechControl {
            inbox: Arc::clone(&self.inbox),
        }
    }

    /// A settings-GUI handle backed by this manager. A commit saves
    /// through the [`SpeechSettingsStore`] the manager was given, on the
    /// synth thread; this crate never depends on the config layer.
    #[must_use]
    pub fn settings_host(&self) -> SettingsHost {
        SettingsHost::new(Arc::clone(&self.inbox), Arc::clone(&self.mirror))
    }

    /// Settles the pipeline for exit (`books/dev/src/explanation/design/ownership.md`): cancels speech, as a key does,
    /// so nothing waits behind a playing utterance, then waits until the
    /// synth thread has carried out everything posted before, a commit
    /// included, or until `deadline`. Returns `false` when the deadline
    /// passed first: a synthesizer host that has stopped answering holds
    /// the synth thread.
    #[must_use]
    pub fn settle(&self, deadline: Instant) -> bool {
        let (settled_tx, settled_rx) = bounded::<()>(1);
        let _ = inbox::post(&*self.inbox, QueueEvent::Cancel(None));
        let posted = inbox::post(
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

/// The utterance speaking an event's words.
fn earcon_words(words: String) -> Utterance {
    Utterance {
        trace_id: TraceId::mint(),
        priority: SpeechPriority::Queued,
        segments: vec![UtteranceSegment::text(words)],
        source: None,
        say_all: false,
        validity: None,
    }
}

/// An event reported by [`SpeechManager::play_earcon_heard`], to wait on
/// until it has been heard. Sendable, so one thread can play it and another
/// wait.
pub struct EarconHeard {
    ended: Receiver<UtteranceId>,
    waiting: Vec<UtteranceId>,
    waiters: Arc<Waiters>,
}

impl EarconHeard {
    /// Waits until the event's sound has played to its end and its words,
    /// if any, have been spoken, or until `deadline`. Returns `false` when
    /// the deadline passed first.
    #[must_use]
    pub fn wait_until(self, deadline: Instant) -> bool {
        let heard = self
            .waiting
            .iter()
            .all(|_| self.ended.recv_deadline(deadline).is_ok());
        for id in &self.waiting {
            self.waiters.forget(*id);
        }
        heard
    }
}

/// Utterances someone waits to end, each with where to say it has.
#[derive(Default)]
struct Waiters(Mutex<HashMap<UtteranceId, Sender<UtteranceId>>>);

impl Waiters {
    /// Says on `ended` when `utterance` ends.
    fn wait_for(&self, utterance: UtteranceId, ended: Sender<UtteranceId>) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(utterance, ended);
    }

    /// Stops waiting for `utterance`.
    fn forget(&self, utterance: UtteranceId) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&utterance);
    }

    /// `utterance` has ended: tells whoever waits for it. Cheap, as the
    /// mixer's delivery thread calls it.
    fn ended(&self, utterance: UtteranceId) {
        let waiter = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&utterance);
        if let Some(waiter) = waiter {
            let _ = waiter.send(utterance);
        }
    }
}

/// The observer the pipeline reports to: the configured one, with every
/// ending also passed to the [`Waiters`].
struct Observer {
    inner: Arc<dyn SpeechEvents>,
    waiters: Arc<Waiters>,
}

impl SpeechEvents for Observer {
    fn utterance_queued(&self, utterance: UtteranceId, trace_id: TraceId, text: &str, at: Instant) {
        self.inner.utterance_queued(utterance, trace_id, text, at);
    }

    fn audio_started(&self, utterance: UtteranceId, trace_id: TraceId, clocked: bool, at: Instant) {
        self.inner.audio_started(utterance, trace_id, clocked, at);
    }

    fn audio_heard(&self, utterance: UtteranceId, trace_id: TraceId, at: Instant) {
        self.inner.audio_heard(utterance, trace_id, at);
    }

    fn synthesis_started(&self, utterance: UtteranceId, trace_id: TraceId, at: Instant) {
        self.inner.synthesis_started(utterance, trace_id, at);
    }

    fn synthesizer_audio(&self, utterance: UtteranceId, trace_id: TraceId, at: Instant) {
        self.inner.synthesizer_audio(utterance, trace_id, at);
    }

    fn synth_timing(&self, utterance: UtteranceId, trace_id: TraceId, timing: SynthTiming) {
        self.inner.synth_timing(utterance, trace_id, timing);
    }

    fn audio_to_mixer(&self, utterance: UtteranceId, trace_id: TraceId, at: Instant) {
        self.inner.audio_to_mixer(utterance, trace_id, at);
    }

    fn mark_reached(
        &self,
        utterance: UtteranceId,
        trace_id: TraceId,
        mark: IndexMark,
        at: Instant,
    ) {
        self.inner.mark_reached(utterance, trace_id, mark, at);
    }

    fn sound_played(&self, indication: Indication, at: Instant) {
        self.inner.sound_played(indication, at);
    }

    fn speech_paused(&self, paused: bool, at: Instant) {
        self.inner.speech_paused(paused, at);
    }

    fn utterance_ended(
        &self,
        utterance: UtteranceId,
        trace_id: TraceId,
        ending: &UtteranceEnding,
        at: Instant,
    ) {
        self.inner.utterance_ended(utterance, trace_id, ending, at);
        self.waiters.ended(utterance);
    }

    fn marks_cancelled(
        &self,
        utterance: UtteranceId,
        trace_id: TraceId,
        marks: &[IndexMark],
        at: Instant,
    ) {
        self.inner.marks_cancelled(utterance, trace_id, marks, at);
    }

    fn marks_failed(
        &self,
        utterance: UtteranceId,
        trace_id: TraceId,
        marks: &[IndexMark],
        at: Instant,
    ) {
        self.inner.marks_failed(utterance, trace_id, marks, at);
    }
}

impl Drop for SpeechManager {
    fn drop(&mut self) {
        let _ = inbox::post(&*self.inbox, QueueEvent::Shutdown);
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
            trace!(target: "verbatim::speech", %utterance, trace_id = %trace_id, clocked, "audio_started");
            events.audio_started(utterance, trace_id, clocked, now);
        }
        PlaybackEvent::Mark {
            utterance,
            trace_id,
            mark,
        } => {
            trace!(target: "verbatim::speech", %utterance, trace_id = %trace_id, mark, "mark_reached");
            events.mark_reached(utterance, trace_id, IndexMark(mark), now);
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
            trace!(target: "verbatim::speech", %utterance, trace_id = %trace_id, ?ending, "utterance_ended");
            events.utterance_ended(utterance, trace_id, &ending, now);
            let _ = inbox::post(&*queue_tx, QueueEvent::Ended(utterance, ending));
        }
    })
}

/// The queue thread: owns the priority lanes and dispatches one job at a
/// time to the synth thread.
struct QueueThread {
    synth_tx: Sender<SynthCommand>,
    /// The speech source's cancel generation and pause.
    control: SourceControl,
    events: Arc<dyn SpeechEvents>,
    theme: ThemePresenter,
    next_lane: VecDeque<Waiting>,
    queued_lane: VecDeque<Waiting>,
    /// The cancellation flag of the job the synth thread is working on.
    in_flight: Option<Arc<CancelToken>>,
    /// Utterances handed to the synth thread and the mixer whose ending
    /// has not been reported yet, oldest first, for dropping expired speech.
    handed_on: VecDeque<(UtteranceId, Option<FocusValidity>)>,
    /// Speech is paused.
    paused: bool,
    /// Where the focus was last reported, for judging waiting focus speech
    /// when its turn comes.
    focus_now: Option<FocusNow>,
    /// The number of the latest key press that cancelled speech: speech
    /// an earlier key press caused is dropped when it arrives.
    cancelled_through: KeySeq,
    /// Utterances with index marks handed to the synth thread and the
    /// mixer whose ending has not come yet, with their trace and marks, so
    /// a cut one is reported ([`SpeechEvents::marks_cancelled`]).
    marked: HashMap<UtteranceId, (TraceId, Vec<IndexMark>)>,
}

impl QueueThread {
    /// A queue thread with nothing waiting, speaking through `synth_tx`
    /// into the source `control` cancels and pauses.
    fn new(
        synth_tx: Sender<SynthCommand>,
        control: SourceControl,
        events: Arc<dyn SpeechEvents>,
        theme: ThemePresenter,
    ) -> Self {
        Self {
            synth_tx,
            control,
            events,
            theme,
            next_lane: VecDeque::new(),
            queued_lane: VecDeque::new(),
            in_flight: None,
            handed_on: VecDeque::new(),
            paused: false,
            focus_now: None,
            cancelled_through: KeySeq::NONE_YET,
            marked: HashMap::new(),
        }
    }

    fn run(mut self, taker: &mut dyn SpeechInboxTaker, recorder: &'static Recorder) {
        while let Some(QueueItem(event)) = taker.take() {
            match recorder.take(event) {
                QueueEvent::Speak(id, utterance, key)
                    if key.is_some_and(|key| key < self.cancelled_through) =>
                {
                    self.fenced_off(id, &utterance);
                }
                QueueEvent::Speak(id, utterance, _) => self.speak(id, &utterance),
                QueueEvent::ApplySetting { id, value, change } => {
                    let _ = self
                        .synth_tx
                        .send(SynthCommand::SetSetting { id, value, change });
                }
                QueueEvent::Commit => {
                    let _ = self.synth_tx.send(SynthCommand::Commit);
                }
                QueueEvent::Revert => {
                    let _ = self.synth_tx.send(SynthCommand::Revert);
                }
                QueueEvent::Settle(done) => {
                    let _ = self.synth_tx.send(SynthCommand::Settle(done));
                }
                QueueEvent::SwitchSynth { id, reply } => {
                    // Silence current speech so the switch, and its reply,
                    // do not wait behind a long utterance.
                    self.cancel_everything();
                    let _ = self.synth_tx.send(SynthCommand::Switch { id, reply });
                }
                QueueEvent::SynthFinished => {
                    self.in_flight = None;
                    self.pump();
                }
                QueueEvent::Cancel(key) => {
                    if let Some(key) = key {
                        self.cancelled_through = self.cancelled_through.max(key);
                    }
                    self.cancel_everything();
                }
                QueueEvent::TogglePause => {
                    self.paused = !self.paused;
                    self.control.pause(self.paused);
                    self.report_pause();
                }
                QueueEvent::DropExpired(now) => self.drop_expired(*now),
                QueueEvent::Drop(ids) => self.drop_utterances(&ids),
                QueueEvent::Ended(id, ending) => {
                    self.handed_on.retain(|(handed, _)| *handed != id);
                    if let Some((trace_id, marks)) = self.marked.remove(&id) {
                        match ending {
                            UtteranceEnding::Completed => {}
                            UtteranceEnding::Cancelled => {
                                self.report_marks_cancelled(id, trace_id, &marks, Instant::now());
                            }
                            UtteranceEnding::Failed(_) => {
                                self.events
                                    .marks_failed(id, trace_id, &marks, Instant::now());
                            }
                        }
                    }
                }
                QueueEvent::AfterQueued(done) => done(),
                QueueEvent::Shutdown => {
                    self.cancel_everything();
                    let _ = self.synth_tx.send(SynthCommand::Shutdown);
                    break;
                }
            }
        }
    }

    fn speak(&mut self, id: UtteranceId, utterance: &Utterance) {
        let sequence = self.theme.flatten(utterance, id);
        self.events
            .utterance_queued(id, sequence.trace_id, &sequence.text(), Instant::now());
        trace!(
            target: "verbatim::speech",
            utterance = %id,
            trace_id = %sequence.trace_id,
            priority = ?utterance.priority,
            "utterance_queued"
        );
        // Speech arriving while paused cancels what was paused first, as
        // the key press that would otherwise have come first does.
        if self.paused {
            self.cancel_everything();
        }
        let waiting = Waiting {
            sequence,
            validity: utterance.validity,
        };
        match utterance.priority {
            SpeechPriority::Interrupt => {
                self.cancel_everything();
                self.next_lane.push_back(waiting);
            }
            SpeechPriority::Next => self.next_lane.push_back(waiting),
            SpeechPriority::Queued => self.queued_lane.push_back(waiting),
        }
        self.pump();
    }

    /// The focus moved. As NVDA does, only speech already handed on is
    /// judged now: when any of it no longer holds, everything handed on is
    /// stopped. Waiting speech is judged when its turn comes (`pump`),
    /// against where the focus is then.
    fn drop_expired(&mut self, now: FocusNow) {
        let expired = self
            .handed_on
            .iter()
            .any(|(_, validity)| validity.is_some_and(|validity| !validity.holds(&now)));
        self.focus_now = Some(now);
        if expired {
            self.stop_handed_on();
        }
    }

    /// Drops the utterances `ids`: those waiting end cancelled; when any
    /// was handed on, everything handed on is stopped, as for expired
    /// focus speech.
    fn drop_utterances(&mut self, ids: &[UtteranceId]) {
        let named = |waiting: &Waiting| ids.contains(&waiting.sequence.utterance);
        let mut dropped = Vec::new();
        for lane in [&mut self.next_lane, &mut self.queued_lane] {
            let (out, kept): (VecDeque<_>, VecDeque<_>) = lane.drain(..).partition(named);
            *lane = kept;
            dropped.extend(out);
        }
        self.end_waiting(dropped);
        if self
            .handed_on
            .iter()
            .any(|(handed, _)| ids.contains(handed))
        {
            self.stop_handed_on();
        }
    }

    /// Stops everything handed to the synth thread and the mixer.
    fn stop_handed_on(&mut self) {
        // The generation first, so an utterance it ends is ended cancelled
        // even when the synthesizer's driver, woken by the cancel, returns
        // and has it finished: the synth thread's records after it saw the
        // token are ordered after the raised generation
        // (`books/dev/src/explanation/design/ownership.md`).
        self.control.cancel();
        if let Some(cancel) = &self.in_flight {
            cancel.cancel();
        }
        // Everything handed on has just been cancelled. The mixer reports
        // each ending a little later, on its own thread; until then these
        // must not be judged again, or a focus change in between would
        // find them expired and stop speech handed on since.
        self.handed_on.clear();
        self.unpause();
    }

    /// Reports waiting sequences cancelled.
    /// Ends an utterance an earlier key press caused that arrived after a
    /// later key press's cancel: announced as queued and at once as
    /// cancelled, unspoken, exactly as if it had come before the cancel.
    fn fenced_off(&self, id: UtteranceId, utterance: &Utterance) {
        let sequence = self.theme.flatten(utterance, id);
        trace!(
            target: "verbatim::speech",
            utterance = %id,
            trace_id = %sequence.trace_id,
            cancelled_through = self.cancelled_through.get(),
            "utterance cancelled: a later key press cancelled speech before it arrived"
        );
        let now = Instant::now();
        self.events
            .utterance_queued(id, sequence.trace_id, &sequence.text(), now);
        self.events
            .utterance_ended(id, sequence.trace_id, &UtteranceEnding::Cancelled, now);
        self.report_marks_cancelled(id, sequence.trace_id, &sequence.marks(), now);
    }

    fn end_waiting(&self, waiting: impl IntoIterator<Item = Waiting>) {
        let now = Instant::now();
        for waiting in waiting {
            self.events.utterance_ended(
                waiting.sequence.utterance,
                waiting.sequence.trace_id,
                &UtteranceEnding::Cancelled,
                now,
            );
            self.report_marks_cancelled(
                waiting.sequence.utterance,
                waiting.sequence.trace_id,
                &waiting.sequence.marks(),
                now,
            );
        }
    }

    /// Reports an utterance cut off before playback reached all its
    /// `marks`, when it has any.
    fn report_marks_cancelled(
        &self,
        id: UtteranceId,
        trace_id: TraceId,
        marks: &[IndexMark],
        at: Instant,
    ) {
        if marks.is_empty() {
            return;
        }
        self.events.marks_cancelled(id, trace_id, marks, at);
    }

    fn unpause(&mut self) {
        if self.paused {
            self.paused = false;
            self.control.pause(false);
            self.report_pause();
        }
    }

    /// Reports the pause just applied to the mixer, or the resume.
    fn report_pause(&self) {
        trace!(target: "verbatim::speech", paused = self.paused, "speech paused");
        self.events.speech_paused(self.paused, Instant::now());
    }

    /// Hands the next sequence to the synth thread when it is idle, under
    /// the speech source's cancel generation now, which the synth thread
    /// registers it under; from here on the mixer owns its ending.
    fn pump(&mut self) {
        if self.in_flight.is_some() {
            return;
        }
        let Waiting { sequence, validity } = loop {
            let Some(waiting) = self
                .next_lane
                .pop_front()
                .or_else(|| self.queued_lane.pop_front())
            else {
                return;
            };
            // Focus speech whose focus has moved on is dropped when its turn
            // comes, as NVDA checks it before speaking it.
            let expired = waiting
                .validity
                .zip(self.focus_now.as_ref())
                .is_some_and(|(validity, now)| !validity.holds(now));
            if !expired {
                break waiting;
            }
            self.end_waiting([waiting]);
        };
        self.handed_on.push_back((sequence.utterance, validity));
        if sequence.has_marks() {
            self.marked
                .insert(sequence.utterance, (sequence.trace_id, sequence.marks()));
        }
        let generation = self.control.generation();
        let cancel = Arc::new(CancelToken::new());
        self.in_flight = Some(Arc::clone(&cancel));
        let _ = self.synth_tx.send(SynthCommand::Job(Job {
            sequence,
            cancel,
            generation,
        }));
    }

    /// Cancels everything: the job being synthesized, every sequence waiting
    /// in a lane, and every utterance the mixer has not finished playing;
    /// and ends a pause.
    fn cancel_everything(&mut self) {
        let waiting = self
            .next_lane
            .drain(..)
            .chain(self.queued_lane.drain(..))
            .collect::<Vec<_>>();
        self.end_waiting(waiting);
        self.stop_handed_on();
    }
}

/// The synth thread: owns the active driver, which it runs
/// [`SynthDriver::speak`] on, the speech section of the settings, the
/// committed values and whether the active synthesizer is the user's
/// choice, and writes the settings host's mirror.
struct SynthThread {
    registry: SynthRegistry,
    settings: Box<dyn SpeechSettingsStore>,
    mirror: Arc<Mirror>,
    driver: Box<dyn SynthDriver>,
    /// The values a revert restores: the driver's when last committed, or
    /// as it started.
    committed: Vec<(SettingId, SettingValue)>,
    /// The active synthesizer is the user's choice, not a fallback.
    chosen: bool,
    /// The number of the latest change applied.
    applied: u64,
}

impl SynthThread {
    /// Starts the initial synthesizer with its saved settings, or the first
    /// that can start, and reports to `startup_tx` the mirror describing
    /// it; `None` when none could start.
    fn start(
        registry: SynthRegistry,
        initial_synth: &SynthId,
        settings: Box<dyn SpeechSettingsStore>,
        startup_tx: &Sender<Result<Arc<Mirror>, SynthError>>,
    ) -> Option<Self> {
        let started = start_first_available(&registry, initial_synth, settings.as_ref())
            .and_then(|driver| Ok((describe(&registry, driver.as_ref())?, driver)));
        let (description, driver) = match started {
            Ok(started) => started,
            Err(error) => {
                let _ = startup_tx.send(Err(error));
                return None;
            }
        };
        let chosen = driver.id() == *initial_synth;
        let committed = description.values.clone();
        let mirror = Arc::new(Mirror::new(description));
        let _ = startup_tx.send(Ok(Arc::clone(&mirror)));
        Some(Self {
            registry,
            settings,
            mirror,
            driver,
            committed,
            chosen,
            applied: 0,
        })
    }

    /// Takes commands until shut down.
    fn run(
        &mut self,
        lane: &mut SpeechLane,
        events: &dyn SpeechEvents,
        synth_rx: &Receiver<SynthCommand>,
        queue_tx: &dyn SpeechInbox,
    ) {
        while let Ok(command) = synth_rx.recv() {
            match command {
                SynthCommand::Job(job) => {
                    run_job(self.driver.as_mut(), lane, events, &job);
                    // A hosted driver's values change by themselves when a
                    // new host refuses one: the mirror, which the settings
                    // dialog shows, is compared with the driver's values
                    // and written when they differ. Every other command
                    // writes it from the driver already.
                    self.mirror
                        .refresh_values(snapshot_values(self.driver.as_ref()));
                    let _ = inbox::post(queue_tx, QueueEvent::SynthFinished);
                }
                SynthCommand::SetSetting { id, value, change } => {
                    if let Err(error) = self.driver.set_setting(&id, value) {
                        warn!(target: "verbatim::speech", %id, %error, "applying setting failed");
                    }
                    self.applied = change;
                    self.answer();
                }
                SynthCommand::Commit => self.commit(),
                SynthCommand::Revert => {
                    for (id, value) in self.committed.clone() {
                        if let Err(error) = self.driver.set_setting(&id, value) {
                            warn!(target: "verbatim::speech", %id, %error, "restoring setting failed");
                        }
                    }
                    self.answer();
                }
                SynthCommand::Switch { id, reply } => {
                    let started = start_synth(&self.registry, &id, self.settings.as_ref())
                        .and_then(|driver| {
                            Ok((describe(&self.registry, driver.as_ref())?, driver))
                        });
                    match started {
                        Ok((description, driver)) => {
                            self.driver = driver;
                            self.chosen = true;
                            self.committed.clone_from(&description.values);
                            self.mirror.set_driver(description);
                            reply.answer(Ok(()));
                        }
                        // The previous synthesizer stays: a synthesizer that
                        // cannot start, or whose host does not answer within
                        // its time limit, fails here.
                        Err(error) => reply.answer(Err(error)),
                    }
                }
                SynthCommand::Settle(done) => done(),
                SynthCommand::Shutdown => break,
            }
        }
    }

    /// Reads every value back from the driver and answers with them, into
    /// the mirror and to the settings GUI.
    fn answer(&self) {
        self.mirror
            .answer(self.applied, snapshot_values(self.driver.as_ref()));
    }

    /// Saves the active synthesizer and the values its driver has, as NVDA
    /// saves what the driver has, and keeps them as the committed values.
    fn commit(&mut self) {
        let values = snapshot_values(self.driver.as_ref());
        self.settings
            .persist(&self.driver.id(), self.chosen, &values);
        self.committed.clone_from(&values);
        self.mirror.set_values(values);
    }
}

/// What the settings host shows of `driver`, just started: the registered
/// synthesizers, the driver's choice among them, its settings and their
/// values as it started, which become the committed ones.
fn describe(registry: &SynthRegistry, driver: &dyn SynthDriver) -> Result<Description, SynthError> {
    Ok(Description {
        synths: registry.choices(),
        active: choice_of(registry, driver)?,
        settings: driver
            .supported_settings()
            .into_iter()
            .map(Setting::parse)
            .collect(),
        values: snapshot_values(driver),
    })
}

/// Starts `preferred`, or when it cannot start, the first other registered
/// synthesizer that can, in registration order: NVDA's fallback
/// (docs/nvda/synth-drivers.md), less its silent last resort.
fn start_first_available(
    registry: &SynthRegistry,
    preferred: &SynthId,
    settings: &dyn SpeechSettingsStore,
) -> Result<Box<dyn SynthDriver>, SynthError> {
    let others = registry
        .choices()
        .into_iter()
        .map(|choice| choice.id)
        .filter(|id| id != preferred);
    let mut failures = Vec::new();
    for id in std::iter::once(preferred.clone()).chain(others) {
        match start_synth(registry, &id, settings) {
            Ok(driver) => {
                if failures.is_empty() {
                    info!(target: "verbatim::speech", synth = %id, "synthesizer started");
                } else {
                    warn!(
                        target: "verbatim::speech",
                        synth = %id,
                        configured = %preferred,
                        "the configured synthesizer could not start; fell back"
                    );
                }
                return Ok(driver);
            }
            Err(error) => {
                warn!(target: "verbatim::speech", synth = %id, %error, "synthesizer could not start");
                failures.push(format!("{id}: {error}"));
            }
        }
    }
    Err(SynthError::Unavailable(format!(
        "no synthesizer could start ({})",
        failures.join("; ")
    )))
}

/// Builds the synthesizer registered as `id` and applies its saved settings.
fn start_synth(
    registry: &SynthRegistry,
    id: &SynthId,
    settings: &dyn SpeechSettingsStore,
) -> Result<Box<dyn SynthDriver>, SynthError> {
    let mut driver = registry.build(id)?;
    apply_saved_settings(driver.as_mut(), &settings.saved(id));
    Ok(driver)
}

/// Applies saved values in the driver's descriptor order, which puts the
/// voice first. A value the descriptors or the driver refuse, such as a
/// voice no longer installed, is skipped with a warning and the driver
/// keeps its own value, so one stale setting never costs speech
/// (docs/nvda/synth-drivers.md). Saved values for settings the driver does
/// not have are ignored.
fn apply_saved_settings(driver: &mut dyn SynthDriver, saved: &[(SettingId, SettingValue)]) {
    for descriptor in driver.supported_settings() {
        let id = descriptor.id();
        let Some((_, value)) = saved.iter().find(|(saved_id, _)| saved_id == id) else {
            continue;
        };
        let applied = crate::host::validate(std::iter::once(&descriptor), id, value)
            .and_then(|()| driver.set_setting(id, value.clone()));
        if let Err(error) = applied {
            warn!(
                target: "verbatim::speech",
                synth = %driver.id(),
                setting = %id,
                %error,
                "saved setting refused; keeping the synthesizer's own value"
            );
        }
    }
}

/// Synthesizes one job into the mixer. The job's utterance is registered
/// first, under the generation it was handed on under, a cancelled one
/// too, so the mixer, which reports its ending, ends it exactly once; this
/// then tells the mixer when the audio is complete or that synthesis
/// failed.
fn run_job(
    driver: &mut dyn SynthDriver,
    lane: &mut SpeechLane,
    events: &dyn SpeechEvents,
    job: &Job,
) {
    // Sounds become marks the sink places them at, so they keep their
    // places in the audio however the driver handles marks.
    let (sequence, sounds) = sounds_as_marks(&job.sequence);
    let sequence = &sequence;
    let utterance = sequence.utterance;
    lane.register(utterance, sequence.trace_id, job.generation);
    if job.cancel.is_cancelled() {
        // Cancelled before it started: the cancel raised the generation
        // before it cancelled the token, so the mixer ends it cancelled.
        return;
    }
    events.synthesis_started(utterance, sequence.trace_id, Instant::now());
    // A driver that changes pitch itself is given the pitch changes. For
    // any other, a pitch change is its own pitch setting, changed between
    // pieces from the value it had when the job began, and always put back;
    // a driver with no pitch setting is not split for pitch at all.
    let inline_pitch = driver.changes_pitch();
    let base_pitch = match driver.setting(&PITCH) {
        Some(SettingValue::Number(pitch)) if !inline_pitch && sequence.has_pitch_changes() => {
            Some(pitch)
        }
        _ => None,
    };
    let split_marks = !driver.places_marks() && sequence.has_marks();
    let split_pitch = base_pitch.is_some();
    let sequence = if inline_pitch || split_pitch {
        sequence.clone()
    } else {
        sequence.without_pitch_changes()
    };
    let pieces = if split_marks || split_pitch {
        sequence.split(split_marks, split_pitch)
    } else {
        vec![(sequence.clone(), None)]
    };
    let mut sink = PipelineSink {
        lane,
        utterance,
        trace_id: sequence.trace_id,
        sounds: &sounds,
        events,
        cancel: &job.cancel,
        trimmer: Trimmer::default(),
        stopped: false,
        driver_audio: false,
        mixer_audio: false,
    };
    let mut result = Ok(());
    for (piece, mark) in pieces {
        if piece.has_text() {
            result = driver.speak(&piece, &mut sink);
            if result.is_err() || sink.stopped || job.cancel.is_cancelled() {
                break;
            }
        } else {
            // Nothing to synthesize, as in a sound with no words: its marks,
            // and the sounds standing as marks, are placed where it stands.
            for mark in piece.marks() {
                sink.index_reached(mark);
            }
        }
        match mark {
            Some(Boundary::Mark(mark)) => sink.index_reached(mark),
            Some(Boundary::Pitch(offset)) => {
                if let Some(base) = base_pitch {
                    set_pitch(driver, base.saturating_add(offset));
                }
            }
            None => {}
        }
    }
    if let Some(base) = base_pitch {
        set_pitch(driver, base);
    }
    match result {
        Ok(()) => sink.lane.finish(utterance),
        Err(error) => {
            warn!(target: "verbatim::speech", %utterance, %error, "synthesis failed");
            sink.lane.fail(utterance, error.to_string());
        }
    }
}

/// The marks standing for sounds have this bit set; the reducer's marks
/// never reach it.
const SOUND_MARK: u64 = 1 << 63;

/// `sequence` with each sound replaced by a mark with [`SOUND_MARK`] set
/// and the sound's index, and the sounds in order.
fn sounds_as_marks(sequence: &SpeechSequence) -> (SpeechSequence, Vec<SoundCue>) {
    let mut sounds = Vec::new();
    let items = sequence
        .items
        .iter()
        .map(|item| match item {
            SpeechItem::Sound(cue) => {
                // A sound's index within `u64`, as every `usize` is.
                let index = u64::try_from(sounds.len()).unwrap_or(u64::MAX);
                sounds.push(cue.clone());
                SpeechItem::Mark(IndexMark(SOUND_MARK | index))
            }
            other @ (SpeechItem::Text(_) | SpeechItem::Mark(_) | SpeechItem::Pitch(_)) => {
                other.clone()
            }
        })
        .collect();
    (
        SpeechSequence {
            utterance: sequence.utterance,
            trace_id: sequence.trace_id,
            language: sequence.language.clone(),
            items,
        },
        sounds,
    )
}

/// The setting a [`SpeechItem::Pitch`] changes.
static PITCH: std::sync::LazyLock<SettingId> = std::sync::LazyLock::new(|| SettingId::new("pitch"));

/// Sets the driver's pitch, within the 0 to 100 every numeric setting
/// uses.
fn set_pitch(driver: &mut dyn SynthDriver, pitch: i32) {
    if let Err(error) = driver.set_setting(&PITCH, SettingValue::Number(pitch.clamp(0, 100))) {
        warn!(target: "verbatim::speech", %error, "changing pitch for a capital failed");
    }
}

/// Bridges a driver's [`SynthSink`] output, its leading silence trimmed, to
/// the mixer.
struct PipelineSink<'a> {
    lane: &'a mut SpeechLane,
    utterance: UtteranceId,
    trace_id: verbatim_model::TraceId,
    /// The sequence's sounds, placed where the marks standing for them
    /// arrive.
    sounds: &'a [SoundCue],
    events: &'a dyn SpeechEvents,
    /// The driver has given audio, and the trimmer has passed audio on.
    driver_audio: bool,
    mixer_audio: bool,
    cancel: &'a CancelToken,
    trimmer: Trimmer,
    /// The mixer refused audio: the utterance has ended.
    stopped: bool,
}

impl SynthSink for PipelineSink<'_> {
    fn push_pcm(&mut self, format: PcmFormat, samples: &[i16]) -> ControlFlow<()> {
        if self.stopped || self.cancel.is_cancelled() {
            return ControlFlow::Break(());
        }
        if !self.driver_audio {
            self.driver_audio = true;
            self.events
                .synthesizer_audio(self.utterance, self.trace_id, Instant::now());
        }
        let samples = self.trimmer.push(format, samples);
        if samples.is_empty() {
            return ControlFlow::Continue(());
        }
        if !self.mixer_audio {
            self.mixer_audio = true;
            self.events
                .audio_to_mixer(self.utterance, self.trace_id, Instant::now());
        }
        if self.lane.write(self.utterance, format, samples).is_break() {
            self.stopped = true;
            return ControlFlow::Break(());
        }
        ControlFlow::Continue(())
    }

    fn synth_timing(&mut self, timing: SynthTiming) {
        self.events
            .synth_timing(self.utterance, self.trace_id, timing);
    }

    fn index_reached(&mut self, mark: IndexMark) {
        if self.stopped {
            return;
        }
        if mark.0 & SOUND_MARK == 0 {
            self.lane.mark(self.utterance, mark.0);
            return;
        }
        let index = usize::try_from(mark.0 & !SOUND_MARK).unwrap_or(usize::MAX);
        if let Some(cue) = self.sounds.get(index)
            && let Err(error) = self.lane.sound(self.utterance, &cue.sound, cue.gain)
        {
            warn!(target: "verbatim::speech", utterance = %self.utterance, %error, "placing a sound failed");
        }
    }

    fn is_cancelled(&self) -> bool {
        self.stopped || self.cancel.is_cancelled()
    }

    fn on_cancel(&mut self, wake: CancelWake) {
        self.cancel.on_cancel(wake);
    }
}
