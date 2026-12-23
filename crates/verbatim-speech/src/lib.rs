//! Speech pipeline (decisions D12, D17 and D18).
//!
//! Stages in order: utterance, rendering on its caller's thread (the
//! [`Renderer`]'s theme and language make it a [`SpeechSequence`] of words and
//! sounds), the queue, silence trimming, synth driver, PCM, and the audio mixer, which plays the sounds at their places
//! and reports when each utterance is heard (decision D17). The
//! seams are the synchronous [`SynthDriver`] contract, the data-driven
//! [`SettingDescriptor`] model mirroring NVDA's driver settings, the
//! [`SpeechEvents`] observer, and the [`SpeechSettingsStore`] a synthesizer's
//! saved settings come from. The pipeline is told of both once, as it starts:
//! nothing asks it for others while it runs.
//!
//! Tier: logic; it runs in Core's process. The replay runs `render` and `theme` as Core's shell does, and no other part. The manager starts the mixer and two threads: the queue thread, which takes every event from one inbox, and the synth thread, which owns the driver. Start reading at `render`, then `theme`, `manager` and `inbox`.
//!
//! - A `SynthDriver` is synchronous and only produces PCM, so a Wasm component or the synthesizer host can implement it unchanged; Verbatim owns all threading and the mixer plays the audio. A driver that does not place marks never sees one, and one that does not change pitch never sees a pitch change.
//! - Only the reducer speaks: `SpeakToken` is `Send` but not `Sync`, and its fields are private.
//! - What is heard is only what a [`Renderer`] made: a [`Handed`] utterance, whose line holds its sequence whole, and an [`EventSound`], made once as its line is written, so a word or a sound that the replay does not compare does not compile.
//! - Every event the queue thread takes comes through one first-in, first-out inbox, whose order the key fence depends on (`inbox.rs`).
//! - An utterance the inbox gives back ends `Failed` on the caller's thread and is never reported queued to its events, so say-all reads on past it and a waiter returns at once.
//! - [`reducer`] holds the decisions of the pipeline that replaces the manager, the inbox and the driver threads: one pure step, whose module docs say how it works. Nothing runs it yet, so `hosting`'s messages, the trimming and Core's shell's latency ledger each have a second form there until speech runs on it.
//! - The rewrite's Core names its own utterances, and the manager's ids start in a range apart, so the two never meet.

#![forbid(unsafe_code)]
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
        clippy::todo,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used
    )
)]

mod driver;
mod events;
mod host;
pub mod hosting;
mod inbox;
mod manager;
pub mod reducer;
mod registry;
mod render;
mod settings;
pub mod ssml;
mod theme;
mod trim;

pub use driver::{
    Boundary, CancelToken, CancelWake, IndexMark, SoundCue, SpeechItem, SpeechSequence,
    SynthDriver, SynthError, SynthSink, SynthTiming,
};
pub use events::{SpeechEvents, SpeechFault};
pub use host::SpeechSettingsStore;
pub use inbox::{QueueItem, SpeechInbox, SpeechInboxTaker, channel_inbox};
pub use manager::{
    CoreCommand, EarconHeard, SpeakToken, SpeechControl, SpeechManager, SpeechManagerConfig,
};
pub use registry::{SynthFactory, SynthRegistry};
pub use render::{Event, EventSound, Handed, Renderer};
pub use settings::{SettingDescriptor, SettingId, SettingValue, SynthChoice, SynthId};
pub use theme::ActiveTheme;
pub use trim::quiet_frames;
