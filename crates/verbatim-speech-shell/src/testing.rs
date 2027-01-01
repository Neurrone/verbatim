//! What the tests of speech's thread, and those of Core with it, share.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::missing_panics_doc,
    clippy::must_use_candidate,
    reason = "only tests call it, and a panic is how a test fails"
)]

use std::num::NonZeroU32;

use verbatim_audio::{MIX, PcmFormat, Sound};
use verbatim_core_live::speech::ToldAt;
use verbatim_model::synth::{SynthId, SynthRequest, Wanted};
use verbatim_protocol::peer::RequestNumber;
use verbatim_protocol::speech::SpeechAsk;
use verbatim_recording::ids::LogId;
use verbatim_recording::memory::Memory;
use verbatim_speech::reducer::FromCore;
use verbatim_speech::{ActiveTheme, Renderer};
use verbatim_themes::{Indication, IndicationSetting, Presentation, SoundSource, Theme};

/// How loud a test's sound is.
pub const LOUD: i16 = 24_000;

/// A recorder on the run's clock, by whose lines speech's thread steps.
pub fn memory() -> Memory {
    let core = LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    };
    let clock = Box::new(|| ToldAt::now().micros());
    Memory::clocked(core, clock).expect("a recorder")
}

/// What asks speech for the first of `synths` that can start.
pub fn asking(request: RequestNumber, synths: &[&str]) -> FromCore {
    let mut wanted = synths.iter().map(|synth| Wanted {
        synthesizer: SynthId::new(*synth),
        settings: Vec::new(),
    });
    FromCore::Asked(SpeechAsk::ApplySpeech {
        request,
        asked: SynthRequest {
            first: wanted.next().expect("a synthesizer"),
            fallbacks: wanted.collect(),
            whole: verbatim_settings::Settings::default()
                .per_profile
                .speech
                .whole(),
        },
    })
}

/// Each `speech` line in `memory`: what it says and its item.
pub fn lines(memory: &Memory) -> Vec<(String, serde_json::Value)> {
    let written = memory.written().expect("a log").into_iter();
    let speech = written.filter(|(kind, _)| *kind == "speech");
    speech
        .map(|(_, content)| {
            let mut line: serde_json::Value = serde_json::from_str(&content).expect("JSON");
            let what = line["what"].as_str().expect("what").to_owned();
            (what, line["item"].take())
        })
        .collect()
}

/// The exit reported by a sound of `frames` frames at half its volume.
pub fn exits_by_sound(frames: usize) -> Renderer {
    let mut theme = Theme::new("sounded", "Sounded");
    theme.gain = 50;
    theme.indications.insert(
        Indication::Exit,
        IndicationSetting {
            report: Presentation::Sound,
            sound: Some(SoundSource::File("exit.wav".to_owned())),
            ..IndicationSetting::default()
        },
    );
    let mono = PcmFormat::mono(MIX.sample_rate);
    let sound = |_: &str| Some(Sound::from_pcm(mono, vec![LOUD; frames]));
    Renderer::new(ActiveTheme::new(theme, sound), None)
}
