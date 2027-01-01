//! What the keyboard hook's thread runs of speech's shell for each key, every key of
//! the system waiting for it: the conversion of a key's effect into the item of speech's
//! port, which takes no lock, waits on nothing and allocates nothing. `cargo xtask ci`
//! checks this module as it checks the hook's own (`xtask/src/ownership.rs`, the hook rule).

use verbatim_input::KeySpeechEffect;
use verbatim_model::KeySeq;
use verbatim_recording::recorder::Stamped;
use verbatim_speech::reducer::ToSpeech;

use crate::reducing::ForSpeech;

impl From<Stamped<(KeySpeechEffect, KeySeq)>> for ForSpeech {
    fn from(told: Stamped<(KeySpeechEffect, KeySeq)>) -> Self {
        Self::cores(told.map(to_speech))
    }
}

/// What speech's thread is told of a key's effect. A cancel names the
/// key's number, so that speech earlier keys caused is fenced off.
fn to_speech((effect, key): (KeySpeechEffect, KeySeq)) -> ToSpeech {
    match effect {
        KeySpeechEffect::Cancel => ToSpeech::KeyPressed(key),
        KeySpeechEffect::TogglePause => ToSpeech::TogglePause,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cancel names its own key, and Shift's toggle is no cancel: the hook's own
    /// tests stop at its post.
    #[test]
    fn a_keys_effect_is_told_speech_as_its_cut_or_its_toggle() {
        let key = KeySeq::new(7);
        let cut = to_speech((KeySpeechEffect::Cancel, key));
        assert!(
            matches!(cut, ToSpeech::KeyPressed(cut) if cut == key),
            "{cut:?}"
        );
        let toggle = to_speech((KeySpeechEffect::TogglePause, key));
        assert!(matches!(toggle, ToSpeech::TogglePause), "{toggle:?}");
    }
}
