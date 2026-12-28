# Speech reducer

Speech in Core's process on its own thread with its own audio thread: one record per utterance, one form of cancel, stale focus speech dropped at each commit, and the audio device's containment.

Rules: [Speech](../../books/dev/src/explanation/design/speech.md) and [the audio device](../../books/dev/src/explanation/design/audio-device.md), how the first part works; [the settings and their dialog](../../books/dev/src/explanation/design/settings.md), "The synthesizer and its settings"; NVDA's behaviour in [speech](../nvda/speech.md) and [audio](../nvda/audio.md).

Designs: the second part's changing and saving of speech's settings, in [the settings and their dialog](../../books/dev/src/explanation/design/settings.md), "The synthesizer and its settings", on Core's side and the reducer's: Core asks the reducer to apply a speech value and takes it in effect at its `SpeechApplied` answer.

## Order of the work

The phase is built in two parts, the first before the skeleton is resumed.

- **The first part** is built. It is the audio device's containment, the speech reducer in place of the old lanes and locks, Core's list of synthesizers with their settings as it starts, and the replay running the reducer.
- **The second part** comes after the skeleton, [the commands' keys and saved settings](command-keys-settings.md) and [the recording fixes](recording-fixes.md): changing and saving speech's settings, changing the synthesizer while one runs, the settings ring's commands, and every other item left open below. Built of it: the ring's commands, changing and saving the running synthesizer's settings by them and by the Speech page, and changing the synthesizer.

## The work

### NVDA's speech and audio

- [x] `firstValueSynthRing`: Set the first value of the current setting in the synth settings ring. `nvda/source/globalCommands.py:511`.
- [x] `lastValueSynthRing`: Set the last value of the current setting in the synth settings ring. `nvda/source/globalCommands.py:524`.
- [x] `increaseSynthSetting`: Increases the currently active setting in the synth settings ring. `nvda/source/globalCommands.py:538`.
- [x] `increaseLargeSynthSetting`: Increases the currently active setting in the synth settings ring in a larger step. `nvda/source/globalCommands.py:552`.
- [x] `decreaseSynthSetting`: Decreases the currently active setting in the synth settings ring. `nvda/source/globalCommands.py:566`.
- [x] `decreaseLargeSynthSetting`: Decreases the currently active setting in the synth settings ring in a larger step. `nvda/source/globalCommands.py:580`.
- [x] `nextSynthSetting`: Moves to the next available setting in the synth settings ring. `nvda/source/globalCommands.py:594`.
- [x] `previousSynthSetting`: Moves to the previous available setting in the synth settings ring. `nvda/source/globalCommands.py:608`.
- [x] `toggleDelayedCharacterDescriptions`: Toggles on and off delayed descriptions for characters on cursor movement. `nvda/source/globalCommands.py:1368`.
- [x] Setting `speech.synth`, `string(default=auto)`. `nvda/source/config/configSpec.py:36`. port: synthesizer choice; its settings-file key is `synthesizer`, of `[speech]`. Legacy: "Synthesizer switching". Generated.
- [x] Setting `speech.delayedCharacterDescriptions`, `boolean(default=false)`. `nvda/source/config/configSpec.py:49`. port: the settings package: delayed character descriptions; its settings-file key is `delayed_character_descriptions`, of `[reader]`. Generated.
- [x] Setting `speech.trimLeadingSilence`, `boolean(default=true)`. `nvda/source/config/configSpec.py:51`. port: speech and audio pipeline; its settings-file key is `trim_leading_silence`, of `[speech]`. Generated.
- [x] Setting `speech/__many__.capPitchChange`, `integer(default=30,min=-100,max=100)`. `nvda/source/config/configSpec.py:56`. port: capitals and spelling; its settings-file key is `capital_pitch_change`, of `[speech.spelling.<synthesizer>]`. Generated.
- [x] Setting `speech/__many__.sayCapForCapitals`, `boolean(default=false)`. `nvda/source/config/configSpec.py:57`. port: capitals and spelling; its settings-file key is `say_cap_for_capitals`, of the same section. Generated.
- [x] Setting `speech/__many__.useSpellingFunctionality`, `boolean(default=true)`. `nvda/source/config/configSpec.py:59`. port: capitals and spelling; its settings-file key is `use_spelling_functionality`, of the same section. Legacy: "Spelling, capitals and character descriptions". Generated.
- [x] Setting `audio.outputDevice`, `string(default=default)`. `nvda/source/config/configSpec.py:63`. port: audio pipeline; its settings-file key is `output_device` of `[audio]`. Generated.
- [x] Setting `audio.soundVolumeFollowsVoice`, `boolean(default=false)`. `nvda/source/config/configSpec.py:65`. port: audio pipeline; its settings-file key is `sound_volume_follows_voice` of `[audio]`. Generated.
- [x] Setting `audio.soundVolume`, `integer(default=100, min=0, max=100)`. `nvda/source/config/configSpec.py:66`. port: audio pipeline; its settings-file key, `sound_volume` of `[audio]`, is the volume of every sound, as recorded at 100. Generated.
- [x] Setting `audio.audioAwakeTime`, `integer(default=30, min=0, max=3600)`. `nvda/source/config/configSpec.py:67`. port: audio pipeline; its settings-file key is `awake_seconds` of `[audio]`. Generated.
- [x] Setting `audio.whiteNoiseVolume`, `integer(default=0, min=0, max=100)`. `nvda/source/config/configSpec.py:68`. port: audio pipeline; its settings-file key is `white_noise_volume` of `[audio]`. Generated.

### Verbatim's own features

- [ ] Status cues: an indication in the theme's Events group plays through key presses, and one in any other group is content and is cut off, a rule of the group and not a setting. Built for sounds, which no cut touches. Missing: an event reported in words, not a sound, outlasts a key. Each cue comes with its event, in that event's phase.
- [x] Sound-only announcements: an announcement a theme reports by sound alone is queued, timed, measured and cancelled exactly like a spoken one (`an_utterance_with_no_words_is_not_given_to_the_host`, `an_utterance_with_only_a_sound_has_a_start_and_a_line`, `a_part_with_only_a_sound_starts_and_ends_as_its_sound_is_heard`). The start sound, which Core's thread plays outside the reducer, has no latency measured (Dickson, 2026-12-28).

### Verbatim's work

- [x] The speech reducer ([Speech](../../books/dev/src/explanation/design/speech.md)), on its own thread in Core's process with its own audio thread and no shared locks, holding the running synthesizer but neither the settings ring nor the profiles, which are Core's; what it has handed on one value, in order, whose first utterance is the one being heard; what is said and played is already rendered on Core's thread and replayed (`Renderer`, `crates/verbatim-speech/src/render.rs`); one record per utterance from waiting to handed on to stopping, and one form of cancel.
- [x] Its first build, the audio device's containment: every error contained at the device edge, no busy loop reopening the device after a write fails, and each call that stalls the audio thread measured and logged, never falling back to silence.
- [ ] An audit of the speech and audio pipeline against NVDA: for each step the rule, the order, what happens on a slow or failed engine and what is heard, across cancellation, dropping stale focus speech, index marks, the synthesizer host and the mixer.
- [x] When anything handed on has expired, everything handed on stops and the still-valid utterances are handed on again, as NVDA's speech manager does, so a valid say-all chunk never ends cancelled or twice.
- [x] The menu-item clause of dropping stale speech judged for every waiting utterance, as NVDA does, one about an earlier item and one said after the focus left its item too (`Subject`, `crates/verbatim-core-rewrite/src/machinery/focus/subject.rs`).
- [x] Stale focus speech dropped at each focus commit, not judged at each utterance's turn as NVDA does, so the speech reducer asks Core nothing (the difference is in [the focus parity entry](../parity/focus-events.md)).
- [ ] Long utterances: with OneCore and eSpeak NG, the time to first audio, the host's memory and that cancelling stops it, measured for a text of 100,000 characters, once of words with spaces between them and once of random letters and digits with no space, then for both at 500,000 (Dickson, 2026-12-28); if that confirms OneCore synthesizing a whole utterance first, long utterances go to the synthesizer in pieces split at sentence or clause boundaries, each synthesized while the one before plays, every piece keeping its marks. The pieces are built (`a_long_line_is_asked_for_a_piece_at_a_time`). Missing, with both synthesizers and at most 20 runs each: those measurements. The joins are measured (2026-12-24, debug build, silent device, 5 runs a case, idle and with every processor busy): the next piece came with at least 559 ms still to play, and the mixer had no gap at a join. A sentence's end that falls at a join has 49 ms of silence with OneCore against about 450 ms in the same text uncut, a clause 49 ms against 157 ms, and a word 42 ms against 4 ms; with eSpeak NG a sentence has 13 ms against 35 ms and the rest differ by 3 ms at most. The cause of OneCore's is not established; its shorter pause at a sentence's end is accepted until this phase's second part. The measurements replace the one second a host may be ahead (`AHEAD`, `crates/verbatim-speech/src/reducer/feeding.rs`), a starting value; OneCore took 82 ms for 1,000 characters on an idle machine (2026-12-23).
- [x] The audio stream stays awake after speech for a configurable period, 30 seconds by default as NVDA's, and keeps running while an utterance is unfinished; a push wakes the audio thread once. Built: the stream kept awake ([the audio device](../../books/dev/src/explanation/design/audio-device.md), "Keeping the device awake"), and one wake for each thing given, not for each 5 ms of audio (`each_thing_given_wakes_the_audio_thread_once`). Pushes go on waking it while the device plays, since the device's own event brings a pass every 10 ms then, and one or two more for each piece of audio are not worth a second event (Claude, 2026-12-28).
- [x] A test by hand that Windows gives notice of a new default output, a lost one and a returned one, as a person changes them (closed by Dickson, 2026-12-28).
- [x] The mixer's decisions tested pass by pass on the fake device; threading tests stay on the real threads, waiting only on evidence; the producer's room check made exact. Built: the tests on the fake device (`crates/verbatim-audio/tests/mixer/`), a producer that never waits, and the exact count of what is out.
- [ ] Key press to first audio measured for NVDA and Verbatim on one machine, to the first frame of speech heard, the same way for both, with the aim that Verbatim hands sound to Windows as soon as it can (Dickson, 2026-12-28), and through the real synthesizer host and audio device, as the old product's `measure_speech_real` did; then the 10 ms start threshold, which NVDA lacks, tried; cancelling keeps Stop and Reset; the engine period trial. The larger device buffer is tried and built, 80 ms where NVDA asks for 400 ([the audio device](../../books/dev/src/explanation/design/audio-device.md), "The queue"): its length changed neither the time from a key to the cut nor to the next speech's first frame.
- [ ] A stream of its own for the sounds tied to no utterance, which Windows mixes with speech's, so that neither waits behind what the other has queued, once measured (Dickson, 2026-12-28). It starts with as little delay as a sound from silence, 10 to 20 ms from its being given to Windows, whatever plays, so a new one stops the last, as in NVDA (`nvda/source/nvwave.py`, `playWaveFile`). Tones tied to no utterance get another, by the same rule (`nvda/source/tones.py`, `beep`), with the first feature that plays one. A sound of an utterance, an indication's with its words and an indentation tone among them, stays in speech's stream, in its place, and is cancelled with it. It takes the place of the re-mix below.
- [ ] The earcon re-mix: speech that starts while an earcon plays is mixed into audio not yet played, so an indication's sound and its speech start together and cancelling an utterance cancels both; the latency ledger stops counting earlier speech's tail as "mixer and device". Tried by a stop, a reset and a refill of the device (2026-12-24, with no new state): the sound is mixed in at once however long the queue, but in 4 of 236 the engine took a period in between, which is heard as 10 ms lost, repeated or silent.
- [x] The device running dry in the middle of an utterance explained: with every processor busy, Windows at times does not run the audio thread, or any thread at its priority, for longer than the 40 ms the device held. It now holds 80 ([the audio device](../../books/dev/src/explanation/design/audio-device.md), "The queue").
- [x] What a host is given next is the reducer's rule alone, held by its own tests (`crates/verbatim-speech/src/reducer/tests/`); the replay, which runs the real reducer, keeps no copy of it.
- [x] A part with only a sound ends, for the mixer, once the sound was heard or a later part begins over it.
- [x] With the features they protect, the tests of the old fixes de8f50cb5 (a refused audio device opened again) and ed6a539a3 (the audio paths kept from hanging). No device is refused for its format, since Windows converts the mixer's one format, and one that does not open is tried again by `absent.rs`'s and `awake.rs`'s rules; no wait or retry of the audio thread is as long as the clock's range but the idle one, which has no end (`a_wait_past_what_windows_counts_has_no_end`); `finish_ends_when_the_resampler_makes_no_frames` is kept.
- [ ] A gap in the middle of an utterance (Dickson's trial of a debug build, 2026-12-28, once in about four minutes with eSpeak): the audio device ran dry. First it is reproduced, if it can be, and whether the warning can come with nothing audible is checked; then the cause is found, and removed if it is Verbatim's. Built: the utterance's latency line, which was lost at such a moment, since a pass of the audio thread that came late told the start later than the device's clock had passed it (`a_start_learned_after_a_gap_is_no_later_than_it_was_heard`).

### Moved from the skeleton

- [x] `verbatim-speech`'s priority lanes and shared locks replaced by the reducer, and its guide, `crates/verbatim-speech/src/lib.rs`, rewritten.
- [x] The settings owner's apply step: Core's one whole request, as it starts, at each change by the ring's commands or the Speech page, saved once it runs, and at a change of synthesizer, from Select Synthesizer.
- [x] In the second part, changing and saving speech's settings, and changing the synthesizer while one runs ([the rules](../../books/dev/src/explanation/design/settings.md), "The synthesizer and its settings"). Built: both, by the settings ring, the Speech page and Select Synthesizer, with their tests in `changing.rs` and `switching.rs` of `crates/verbatim-speech/src/reducer/tests/` and in `speech_settings.rs`, `speech_tries.rs` and `switching.rs` of `crates/verbatim-core-rewrite/src/tests/`; what the pages show of the synthesizers and their settings; and the exit's wait for a save.
- [ ] Audio-driver stalls measured on the reducer's audio thread. Built: a call into the device over 50 ms is logged (`crates/verbatim-audio/src/mixer/timed.rs`). Missing: how often it happens.

Each kept crate is checked for unwritable invalid states, no value standing for a miss, and no hand-written concurrency, against the reducer's code:

- [ ] `verbatim-audio`. The mixer has one format for the whole run (`MIX`), so no format is published to other threads. The range of parts dropped is two 32-bit numbers in one atomic value, so that both ends change at once (`Controls::dropped`, `crates/verbatim-audio/src/mixer/part_lane.rs`). Left: the rest of the check above.

### NVDA's tests worth porting

- [x] The cases of `nvda/tests/unit/test_speechManager/` (queue, index callbacks) that need neither priorities nor profiles, as behaviour cases of the reducer, each citing its NVDA test; the reducer is a different mechanism, so each asserts what is spoken and when, not NVDA's calls (`crates/verbatim-speech/src/reducer/tests/nvda.rs`, which names the rest). The six with priorities are [review's](review.md), the five that switch profiles [the profiles'](profiles.md).

### The old product's features

- [x] Re-add: The old product's speech events, and recording Verbatim's audio to a file: closed, since the reducer and the recordings do both (Dickson, 2026-12-28). Its real-speech measurement is part of the key press to first audio item.

## Verification

- Unit tests of the reducer's decisions, pass by pass on the fake device; threading tests on the real threads, waiting only on evidence.
- Scenarios: speech cancel and pause; the WASAPI device by loopback capture, with one local audible scenario family.

## Exit

- The old lanes and locks are gone, and the speech scenarios pass.
- Every item checked or ruled; each difference from NVDA's speech has its parity entry; the area's NVDA reference runs retired once its NVDA items are built.

## Progress

Out of scope: 0 rows.
