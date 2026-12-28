//! The speech reducer: everything said, from Core's `Say` to the audio
//! thread, and the synthesizer that runs, decided in one pure step, which
//! Core's shell runs on speech's thread.
//!
//! [`SpeechReducer::step`] takes one [`Input`] with the time it was taken at
//! and gives the [`Effect`]s its shell carries out in order. It holds no
//! handle, lock, thread or clock, so all its state is data, which
//! [`SpeechReducer::save`] writes and [`SpeechReducer::restore`] reads. Start
//! reading at [`SpeechReducer::step`], then `handing`, `feeding` and `hosts`.
//!
//! - **One queue**, first in, first out. An utterance goes to its host and
//!   the audio thread in parts of at most `utterance::PIECE` characters, each with an
//!   [`OutputGeneration`] of its own. `hand_on` alone makes one, at the end of
//!   every step.
//! - **Taking back** what was handed on is one function, `drop_from`; ending
//!   everything is another, `stop`.
//! - **Every utterance ends once**: `UtteranceEnd` is the duty to say so.
//! - **Order.** In a step's effects a control comes before every part made
//!   after it, a part's registering before its `Speak`, and the lowest live
//!   generation before the pause.
//! - What the audio thread did comes back only as [`Played`]. The number of
//!   its records and the audio that have not come back is one count, never
//!   reset, by which a host is read on.
//!
//! Its shell takes a completed read before a due [`wake`](SpeechReducer::wake),
//! so that a host is not judged hung by an answer that waits.

mod feeding;
mod handing;
mod hosts;
mod latency;
mod messages;
mod non_empty;
mod saved;
#[cfg(test)]
mod tests;
mod utterance;

use std::collections::{BTreeMap, VecDeque};
use std::marker::PhantomData;
use std::ops::Range;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use verbatim_log::{self as log, Category, SpanKind};
use verbatim_model::{KeySeq, UtteranceEnding};
use verbatim_protocol::peer::Time;
use verbatim_protocol::speech::{SpeechAsk, SpeechProgress};

pub use feeding::LARGEST_READ;
pub use messages::{
    Carried, Chunk, Control, Effect, FromCore, FromHost, HostNumber, Input, Measured, Played,
    Record, Say, ToHost, ToHosts, ToPlane, ToSpeech,
};
pub use saved::Unsaved;
pub use verbatim_audio::{OutputGeneration, RoomNumber};

use feeding::Unreturned;
use handing::HandedOn;
use hosts::{Ending, LeftOut, Synth};
use latency::Records;
use utterance::{Traced, Utterance, UtteranceEnd};

/// Whether speech is held where it is. Never on with nothing held.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Pause {
    Off,
    On,
}

/// All that the reducer holds, as data. `E` is what each utterance holds of
/// its end, as [`Utterance`] says.
#[derive(Debug, Serialize, Deserialize)]
struct State<E = UtteranceEnd> {
    /// What waits.
    queue: VecDeque<Utterance<E>>,
    /// What the host and the audio thread have, in order.
    handed: VecDeque<HandedOn<E>>,
    pause: Pause,
    /// The lowest live generation, as the audio thread's control has it.
    lowest: OutputGeneration,
    /// The dropped range, as the control has it.
    dropped: Option<Range<OutputGeneration>>,
    /// The next generation to give out.
    next: OutputGeneration,
    unreturned: Unreturned,
    /// The newest key whose cut speech took.
    latest_key: Option<KeySeq>,
    synth: Synth,
    left_out: LeftOut,
    /// The next host to ask for.
    next_host: HostNumber,
    /// The hosts let go of, each until its process has exited.
    ending: BTreeMap<HostNumber, Ending>,
    latency: Records,
}

/// The speech reducer. It stays on the thread that made it.
#[derive(Debug)]
pub struct SpeechReducer {
    state: State,
    /// How long a host may owe an answer: [`hosts::HANG_TIMEOUT`], but in a
    /// test's.
    hang_timeout: Duration,
    /// Where an utterance let go of without its end being told says so.
    ends: Receiver<Traced>,
    drops: Sender<Traced>,
    _not_send: PhantomData<*const ()>,
}

impl Default for SpeechReducer {
    fn default() -> Self {
        Self::new()
    }
}

impl SpeechReducer {
    /// One with nothing said and no synthesizer asked for.
    #[must_use]
    pub fn new() -> Self {
        let (drops, ends) = channel();
        Self {
            state: State {
                queue: VecDeque::new(),
                handed: VecDeque::new(),
                pause: Pause::Off,
                lowest: OutputGeneration(0),
                dropped: None,
                next: OutputGeneration(0),
                unreturned: Unreturned::new(),
                latest_key: None,
                synth: Synth::Unasked,
                left_out: LeftOut::default(),
                next_host: HostNumber(1),
                ending: BTreeMap::new(),
                latency: Records::default(),
            },
            hang_timeout: hosts::HANG_TIMEOUT,
            ends,
            drops,
            _not_send: PhantomData,
        }
    }

    /// [`new`](Self::new), but judging a host hung once it has owed an answer
    /// for `hang_timeout`, for a test that waits a real host's hang out. Its
    /// replay must start from the same one, since no recording holds the time;
    /// one restored has the product's. The product cannot make it: only a
    /// dev-dependency turns the `test-support` feature on.
    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn judging_hung_after(hang_timeout: Duration) -> Self {
        Self {
            hang_timeout,
            ..Self::new()
        }
    }

    /// Takes `input` at `now`: what its shell does then, in order.
    #[must_use]
    pub fn step(&mut self, input: Input, now: Time) -> Vec<Effect> {
        let mut step = Step {
            state: &mut self.state,
            drops: &self.drops,
            hang_timeout: self.hang_timeout,
            now,
            effects: Vec::new(),
        };
        step.take(input);
        step.hand_on();
        if step.state.queue.is_empty() && step.state.handed.is_empty() {
            step.set_pause(Pause::Off);
        }
        step.read_on();
        while let Ok(dropped) = self.ends.try_recv() {
            log::under(SpanKind::Speech, dropped.trace, || {
                let utterance = dropped.utterance;
                log::defect!(Category::Speech, %utterance, "an utterance was let go of unended");
            });
            step.tell_end(dropped, UtteranceEnding::Cancelled, now);
        }
        step.effects
    }

    /// When it next wants [`Input::Timer`], if it does.
    #[must_use]
    pub fn wake(&self) -> Option<Time> {
        let state = &self.state;
        [state.hosts_due(self.hang_timeout), state.stalled_at()]
            .into_iter()
            .flatten()
            .min()
    }
}

/// One step: the state, the time and the effects so far.
struct Step<'a> {
    state: &'a mut State,
    drops: &'a Sender<Traced>,
    hang_timeout: Duration,
    now: Time,
    effects: Vec<Effect>,
}

impl Step<'_> {
    fn give(&mut self, effect: Effect) {
        self.effects.push(effect);
    }

    fn take(&mut self, input: Input) {
        match input {
            Input::Item(item) => self.take_item(item),
            Input::Timer => {
                self.hosts_timer();
                self.judge_stall();
            }
        }
    }

    fn take_item(&mut self, item: ToSpeech) {
        match item {
            ToSpeech::Core(FromCore::Say(say)) => self.say(*say),
            ToSpeech::Core(FromCore::Asked(ask)) => self.take_ask(ask),
            ToSpeech::Launched(host) => self.launched(host),
            ToSpeech::LaunchFailed { host, why } => self.launch_failed(host, &why),
            ToSpeech::Exited { host, code } => self.exited(host, code),
            // What comes beside it is the shell's, which has it by now.
            ToSpeech::Quitting => {}
            ToSpeech::KeyPressed(key) => {
                self.state.latest_key = self.state.latest_key.max(Some(key));
                self.stop(&UtteranceEnding::Cancelled);
            }
            ToSpeech::TogglePause => match self.state.pause {
                Pause::On => self.set_pause(Pause::Off),
                Pause::Off if self.state.is_heard() => self.set_pause(Pause::On),
                // Words about to begin are said (`nvda/nvdaHelper/local/wasapi.cpp`
                // 650 to 653).
                Pause::Off => {}
            },
            ToSpeech::Played(played) => self.take_played(played),
            ToSpeech::Read { host, frames } => self.take_read(host, frames),
            ToSpeech::Lost { host, why } => self.lose(host, &why),
        }
    }

    fn take_ask(&mut self, ask: SpeechAsk) {
        match ask {
            SpeechAsk::ApplySpeech { request, asked } => self.apply(request, asked),
            SpeechAsk::StopAllSpeech => self.stop(&UtteranceEnding::Cancelled),
            SpeechAsk::DropStaleSpeech(stale) => self.drop_stale(&stale),
        }
    }

    /// Queues what is said, or ends it at once, where a
    /// later key cut speech before it came. While paused, everything held
    /// ends first (`nvda/source/speech/speech.py` 1159 to 1160).
    fn say(&mut self, say: Say) {
        let Say { handed, measured } = say;
        let sequence = handed.sequence;
        let (id, trace) = (sequence.utterance, sequence.trace_id);
        let text = sequence.text();
        log::under(SpanKind::Speech, trace, || {
            log::io!(Category::Speech, utterance = %id, "speaking {text:?}");
        });
        if let Some(measured) = measured {
            self.state.latency.queued(id, measured, text, self.now);
        }
        let utterance = Utterance::new(sequence, self.drops.clone());
        if handed.key.is_some() && handed.key < self.state.latest_key {
            self.end(utterance, UtteranceEnding::Cancelled, self.now);
        } else {
            if self.state.pause == Pause::On {
                self.stop(&UtteranceEnding::Cancelled);
            }
            self.state.queue.push_back(utterance);
        }
    }

    fn set_pause(&mut self, pause: Pause) {
        if self.state.pause == pause {
            return;
        }
        self.state.pause = pause;
        let paused = pause == Pause::On;
        if !paused {
            self.state.unreturned.moved(self.now);
        }
        self.give(Effect::Control(Control::Pause(paused)));
        let at = self.now;
        self.give(Effect::Plane(ToPlane::Paused { paused, at }));
    }

    /// Ends `utterance`, which nothing holds any more, as `ending`.
    fn end(&mut self, utterance: Utterance, ending: UtteranceEnding, at: Time) {
        let told = utterance.end.told();
        self.tell_end(told, ending, at);
    }

    fn tell_end(&mut self, Traced { utterance, trace }: Traced, ending: UtteranceEnding, at: Time) {
        let latency = self.state.latency.ended(utterance);
        self.finish_latency(latency);
        self.give(Effect::Plane(ToPlane::Ended {
            utterance,
            trace,
            ending,
            at,
        }));
        self.give(match utterance.caller() {
            Some(cores) => Effect::spoke(SpeechProgress::Ended { utterance: cores }),
            None => Effect::Told(utterance),
        });
    }

    fn finish_latency(&mut self, record: Option<verbatim_protocol::latency::LatencyRecord>) {
        if let Some(record) = record {
            self.give(Effect::Plane(ToPlane::Latency(Box::new(record))));
        }
    }
}

/// How speech ends that no device played ([`Played::Lost`](verbatim_audio::Played::Lost)).
fn no_device() -> UtteranceEnding {
    UtteranceEnding::Failed(
        "no audio device played it: none opened, or another was chosen".to_owned(),
    )
}

/// The time `delay` after `time`.
fn after(time: Time, delay: Duration) -> Time {
    Time(
        time.0
            .saturating_add(u64::try_from(delay.as_micros()).unwrap_or(u64::MAX)),
    )
}
