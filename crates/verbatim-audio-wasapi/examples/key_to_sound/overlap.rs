//! What starts while something else plays: the one that plays is quiet and the one
//! that starts is loud, so that the capture tells them apart.

use std::num::NonZeroU32;

use verbatim_audio::{OutputGeneration, PcmFormat, Sound};
use verbatim_audio_wasapi::mixer;
use verbatim_model::UtteranceId;
use verbatim_settings::PlayerConfig;
use windows::Win32::Media::Audio::IAudioRenderClient;

use super::known::{opened, write, write_silent_frame};
use super::{Heard, Levels, Listener, MIX, MS, between, figures, now, part_of, wait_until};

/// How loud what plays first is, of the 16-bit range.
const QUIET: i16 = 300;

/// How loud what starts is.
const LOUD: i16 = 6_000;

/// A level between the two, by which only what starts sounds.
const TOLD: Levels = Levels {
    sounds: 0.05,
    heard: 0.05,
};

/// What a round starts, and what plays by then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Round {
    /// A sound outside an utterance, with nothing playing, by the mixer.
    SoundAlone,
    /// The same as speech plays.
    SoundOverSpeech,
    /// The same, on a stream of its own started for it.
    OwnStreamOverSpeech,
    /// A sound as another plays, by the mixer.
    SoundOverSound,
    /// The same on one stream of its own, which is stopped and emptied for the second.
    /// NVDA stops the first sound too, but opens a stream for the second
    /// (`nvda/source/nvwave.py` 96 to 133), whose time is not in this.
    OwnStreamCutsItself,
    /// Speech, with nothing playing.
    SpeechAlone,
    /// Speech as a sound plays.
    SpeechOverSound,
}

/// `ms` milliseconds in `format`, of signs that change with no silence between them.
fn samples(format: PcmFormat, ms: u32, loud: i16) -> Vec<i16> {
    let frames = format.sample_rate.get() / 1_000 * ms;
    (0..frames * u32::from(format.channels.get()))
        .map(|sample| if sample % 14 < 6 { loud } else { -loud })
        .collect()
}

/// Times each round `count` times, from when what starts is given to the mixer, or to
/// Windows, to its first frame in the capture.
pub(super) fn overlap(count: usize) {
    let voice = PcmFormat::mono(NonZeroU32::new(22_050).unwrap());
    let sound = |ms, loud| Sound::from_pcm(MIX, samples(MIX, ms, loud)).unwrap();
    let (quiet, loud) = (sound(400, QUIET), sound(50, LOUD));
    let mut generation = OutputGeneration(0);
    for round in [
        Round::SoundAlone,
        Round::SoundOverSpeech,
        Round::OwnStreamOverSpeech,
        Round::SoundOverSound,
        Round::OwnStreamCutsItself,
        Round::SpeechAlone,
        Round::SpeechOverSound,
    ] {
        let recorder = verbatim_recording::recorder::unrecorded();
        let mut builder = mixer(recorder, &PlayerConfig::default()).unwrap();
        let source = builder.source(Box::new(|_ended| {}));
        let mut sounds = builder.lane(source);
        let (mut parts, _control) = builder.parts(Box::new(|_played| {}));
        let _mixer = builder.start().unwrap();
        let mut speak = |ms, loud| {
            generation = OutputGeneration(generation.0 + 1);
            parts.register(generation).unwrap();
            parts
                .frames(generation, voice, &samples(voice, ms, loud))
                .unwrap();
            parts.finish(generation).unwrap();
        };
        let mut listener = Listener::start(TOLD);
        let own = opened(false);
        // SAFETY: a plain COM call on this thread.
        let render: IAudioRenderClient = unsafe { own.GetService() }.unwrap();
        let mut taken = Vec::new();
        for _ in 0..count {
            let began = now();
            match round {
                Round::SoundAlone | Round::SpeechAlone => {}
                Round::SoundOverSpeech | Round::OwnStreamOverSpeech => speak(400, QUIET),
                Round::OwnStreamCutsItself => {
                    write_silent_frame(&render);
                    write(&render, 9_000, 0.01);
                    // SAFETY: a plain COM call on this thread.
                    unsafe { own.Start() }.unwrap();
                }
                Round::SoundOverSound | Round::SpeechOverSound => {
                    sounds.play(UtteranceId(1), &quiet, 1.0).unwrap();
                }
            }
            // While what the first queued still plays: the stream here holds 200 ms.
            wait_until(began + 120 * MS + part_of(20 * MS));
            let at = now();
            match round {
                Round::SoundAlone | Round::SoundOverSpeech | Round::SoundOverSound => {
                    sounds.play(UtteranceId(2), &loud, 1.0).unwrap();
                }
                Round::OwnStreamCutsItself | Round::OwnStreamOverSpeech => {
                    if round == Round::OwnStreamCutsItself {
                        // SAFETY: plain COM calls on this thread.
                        unsafe {
                            own.Stop().unwrap();
                            own.Reset().unwrap();
                        }
                    }
                    write_silent_frame(&render);
                    write(&render, 2_400, 0.18);
                    // SAFETY: a plain COM call on this thread.
                    unsafe { own.Start() }.unwrap();
                }
                Round::SpeechAlone | Round::SpeechOverSound => speak(50, LOUD),
            }
            listener.until(at + 1_000 * MS, |captured| {
                captured.heard(at, false) != Heard::Nothing
            });
            match listener.captured.heard(at, false) {
                Heard::At(found) => taken.push(between(at, found)),
                other @ (Heard::Nothing | Heard::NotApart | Heard::NotTimed) => {
                    panic!("what started was not told apart: {other:?}")
                }
            }
            // Until both have ended.
            listener.until(began + 700 * MS, |_| false);
            // SAFETY: plain COM calls on this thread.
            unsafe {
                own.Stop().unwrap();
                own.Reset().unwrap();
            }
        }
        figures(&format!("{round:?}"), taken);
    }
}
