//! The audio of synthesizers that speech's shell drops, told in the recording a run
//! at a time, so that a synthesizer whose every piece is refused fills no ring.

use verbatim_core_shell_logic::speech::DroppedAudio;
use verbatim_model::UtteranceId;

/// The run under way, if the last audio given was dropped.
#[derive(Debug, Default)]
pub(super) struct Dropping(Option<DroppedAudio>);

impl Dropping {
    /// A piece of `utterance` is dropped, for `why`, which would have played for
    /// `audio_us`, if that is known. Gives the run it ends, where it belongs to
    /// another.
    #[must_use]
    pub(super) fn piece(
        &mut self,
        utterance: Option<UtteranceId>,
        why: &str,
        audio_us: Option<u64>,
    ) -> Option<DroppedAudio> {
        if let Some(run) = &mut self.0
            && run.utterance == utterance
            && run.why == why
        {
            run.pieces = run.pieces.saturating_add(1);
            run.audio_us = run
                .audio_us
                .zip(audio_us)
                .map(|(run, piece)| run.saturating_add(piece));
            return None;
        }
        self.0.replace(DroppedAudio {
            utterance,
            why: why.to_owned(),
            pieces: 1,
            audio_us,
        })
    }

    /// The run is over, if there is one: audio plays again, its part has no more,
    /// or speech is let go of.
    #[must_use]
    pub(super) const fn over(&mut self) -> Option<DroppedAudio> {
        self.0.take()
    }
}
