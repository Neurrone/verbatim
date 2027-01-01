//! Everything said, from an utterance's rendering to the audio thread
//! (decisions D12, D17 and D18).
//!
//! - [`Renderer`], on its caller's thread: a theme and a language make an
//!   utterance a [`SpeechSequence`] of words and sounds.
//! - [`reducer`]: the decisions of speech's thread, one pure step, whose module
//!   docs say how it works. `verbatim-speech-shell` runs it.
//! - [`thread`]: what speech's thread does with each input, live and replayed: one
//!   step of the reducer, then what it gives, each written before [`thread::Outside`]
//!   carries it out. The replay's carries out nothing. The determinism rule holds this
//!   file alone of the crate.
//! - [`hosting`]: the messages between it and a synthesizer's host, which holds
//!   the engine behind [`SynthDriver`].
//!
//! Tier: logic; it runs in Core's process and, for the drivers' contract, in
//! each synthesizer's host. The replay runs `render` and `theme` as Core's shell
//! does.
//!
//! - A `SynthDriver` is synchronous and only produces PCM, so a Wasm component or the synthesizer host can implement it unchanged; Verbatim owns all threading and the mixer plays the audio.
//! - What is heard is only what a [`Renderer`] made: a [`Handed`] utterance, whose line holds its sequence whole, and an [`EventSound`], made once as its line is written, so a word or a sound that the replay does not compare does not compile.
//! - An utterance is Core's, by Core's number, or an event's words, whose numbers start in a range apart, so the two never meet.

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
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]

mod driver;
pub mod hosting;
pub mod reducer;
mod render;
pub mod ssml;
mod theme;
pub mod thread;
mod trim;

pub use driver::{
    CancelWake, IndexMark, SoundCue, SpeechItem, SpeechSequence, SynthDriver, SynthError, SynthSink,
};
pub use render::{Event, EventSound, Handed, Renderer, Reported, SoundTold};
pub use theme::ActiveTheme;
pub use trim::quiet_frames;
pub use verbatim_model::synth::{Setting, SettingId, SettingValue, SynthId};
