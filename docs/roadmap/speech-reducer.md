# Speech reducer

Speech in Core's process on its own thread with its own audio thread: one record per utterance, one form of cancel, stale focus speech dropped at each commit, and the audio device's containment.

Rules: [Speech](../../books/dev/src/explanation/design/speech.md) and [the audio device](../../books/dev/src/explanation/design/audio-device.md), how the first part works; [the settings and their dialog](../../books/dev/src/explanation/design/settings.md), "The synthesizer and its settings"; NVDA's behaviour in [speech](../nvda/speech.md) and [audio](../nvda/audio.md).

Designs: the second part's changing and saving of speech's settings, in [the settings and their dialog](../../books/dev/src/explanation/design/settings.md), "The synthesizer and its settings", on Core's side and the reducer's: Core asks the reducer to apply a speech value and takes it in effect at its `SpeechApplied` answer.

## Order of the work

The phase was built in two parts, both finished (2026-12-29).

- **The first part** is built. It is the audio device's containment, the speech reducer in place of the old lanes and locks, Core's list of synthesizers with their settings as it starts, and the replay running the reducer.
- **The second part** came after the skeleton, [the commands' keys and saved settings](command-keys-settings.md) and [the recording fixes](recording-fixes.md). It is the ring's commands, changing and saving the running synthesizer's settings by them and by the Speech page, changing the synthesizer while one runs, and the measurements below.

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

- [x] Status cues: a sound in the theme's Events group plays through key presses, and one in any other group is content and is cut off, a rule of the group and not a setting. An event reported in words is cut by a key like other speech, as NVDA's are, since words kept would delay the answer to the key (Dickson, 2026-12-29). Each cue comes with its event, in that event's phase.
- [x] Sound-only announcements: an announcement a theme reports by sound alone is queued, timed, measured and cancelled exactly like a spoken one (`an_utterance_with_no_words_is_not_given_to_the_host`, `an_utterance_with_only_a_sound_has_a_start_and_a_line`, `a_part_with_only_a_sound_starts_and_ends_as_its_sound_is_heard`). The start sound, which Core's thread plays outside the reducer, has no latency measured (Dickson, 2026-12-28).

### Verbatim's work

- [x] The speech reducer ([Speech](../../books/dev/src/explanation/design/speech.md)), on its own thread in Core's process with its own audio thread and no shared locks, holding the running synthesizer but neither the settings ring nor the profiles, which are Core's; what it has handed on one value, in order, whose first utterance is the one being heard; what is said and played is already rendered on Core's thread and replayed (`Renderer`, `crates/verbatim-speech/src/render.rs`); one record per utterance from waiting to handed on to stopping, and one form of cancel.
- [x] Its first build, the audio device's containment: every error contained at the device edge, no busy loop reopening the device after a write fails, and each call that stalls the audio thread measured and logged, never falling back to silence.
- [x] An audit of the speech and audio pipeline against NVDA: for each step the rule, the order, what happens on a slow or failed engine and what is heard, across cancellation, dropping stale focus speech, index marks, the synthesizer host and the mixer.
- [x] When anything handed on has expired, everything handed on stops and the still-valid utterances are handed on again, as NVDA's speech manager does, so a valid say-all chunk never ends cancelled or twice.
- [x] The menu-item clause of dropping stale speech judged for every waiting utterance, as NVDA does, one about an earlier item and one said after the focus left its item too (`Subject`, `crates/deterministic/verbatim-core/src/machinery/focus/subject.rs`).
- [x] Stale focus speech dropped at each focus commit, not judged at each utterance's turn as NVDA does, so the speech reducer asks Core nothing (the difference is in [the focus parity entry](../parity/focus-events.md)).
- [x] Long utterances: each goes to the synthesizer in pieces split at sentence or clause boundaries, each synthesized while the one before plays, every piece keeping its marks (`a_long_line_is_asked_for_a_piece_at_a_time`). Measured with a line of 100,000 and of 500,000 characters, of words and of random letters and digits (Dickson, 2026-12-28; release build, 2026-12-29): the first sound within 165 ms of the key with OneCore and 90 ms with eSpeak NG, where NVDA takes 9 s to over a minute and 0.6 to 3 s; silence within 21 ms of a key; the host's memory under 20 MB, where NVDA's reaches 6.6 GB. OneCore gives no sound until a piece is whole, 91 ms for 1,000 characters, so the one second a host may be ahead (`AHEAD`, `crates/verbatim-speech/src/reducer/feeding.rs`) is ample. The first piece is no shorter than the rest (Dickson, 2026-12-29). A sentence's end at a join has 49 ms of silence with OneCore, against about 450 ms in the same text uncut; the cause is not established, and the shorter pause is accepted.
- [x] The audio stream stays awake after speech for a configurable period, 30 seconds by default as NVDA's, and keeps running while an utterance is unfinished; a push wakes the audio thread once. Built: the stream kept awake ([the audio device](../../books/dev/src/explanation/design/audio-device.md), "Keeping the device awake"), and one wake for each thing given, not for each 5 ms of audio (`each_thing_given_wakes_the_audio_thread_once`). Pushes go on waking it while the device plays, since the device's own event brings a pass every 10 ms then, and one or two more for each piece of audio are not worth a second event (Claude, 2026-12-28).
- [x] A test by hand that Windows gives notice of a new default output, a lost one and a returned one, as a person changes them (closed by Dickson, 2026-12-28).
- [x] The mixer's decisions tested pass by pass on the fake device; threading tests stay on the real threads, waiting only on evidence; the producer's room check made exact. Built: the tests on the fake device (`crates/verbatim-audio/tests/mixer/`), a producer that never waits, and the exact count of what is out.
- [x] Key press to the first frame of speech heard, measured the same way for NVDA and Verbatim on one machine, with the aim that Verbatim hands sound to Windows as soon as it can (Dickson, 2026-12-28), by [`key_to_sound`](../../books/dev/src/how-to/measuring.md). About 20 keys a case, release build, 2026-12-28, medians in ms, Verbatim then NVDA. With eSpeak NG: a text box 22.7 and 28.7, Notepad 28.1 and 33.2, a dialog 26.9 and 35.2, a key that cuts speech 26.5 and 27.4, after 16 s of quiet 21.0 and 23.4. With OneCore: 41.8 and 46.8, 40.4 and 52.6, 38.8 and 54.9, 40.2 and 45.3, 38.2 and 37.1. A stream starts with whatever audio there is, as NVDA's does: a wait for 10 ms of it held 3 keys of 202, for 0.2 ms, and guarded against nothing seen (Claude, 2026-12-29). Cancelling keeps Stop and Reset, and the engine's period stays Windows' own (Dickson, 2026-12-28). The device's buffer is 80 ms where NVDA asks for 400 ([the audio device](../../books/dev/src/explanation/design/audio-device.md), "The queue"): its length changed neither the time from a key to the cut nor to the next speech's first frame.
- [x] A stream of its own for the sounds tied to no utterance, on a thread of its own, which Windows mixes with speech's, so that neither waits behind what the other has queued ([the audio device](../../books/dev/src/explanation/design/audio-device.md), "The sounds tied to no utterance") (Dickson, 2026-12-28). A new one stops the last, as in NVDA (`nvda/source/nvwave.py`, `playWaveFile`). Tones tied to no utterance get another, by the same rule (`nvda/source/tones.py`, `beep`), with the first feature that plays one. A sound of an utterance, an indication's with its words and an indentation tone among them, stays in speech's stream, in its place, and is cancelled with it.
- [x] The device running dry in the middle of an utterance explained: with every processor busy, Windows at times does not run the audio thread, or any thread at its priority, for longer than the 40 ms the device held. It now holds 80 ([the audio device](../../books/dev/src/explanation/design/audio-device.md), "The queue").
- [x] What a host is given next is the reducer's rule alone, held by its own tests (`crates/verbatim-speech/src/reducer/tests/`); the replay, which runs the real reducer, keeps no copy of it.
- [x] A part with only a sound ends, for the mixer, once the sound was heard or a later part begins over it.
- [x] With the features they protect, the tests of the old fixes de8f50cb5 (a refused audio device opened again) and ed6a539a3 (the audio paths kept from hanging). No device is refused for its format, since Windows converts the mixer's one format, and one that does not open is tried again by `absent.rs`'s and `awake.rs`'s rules; no wait or retry of the audio thread is as long as the clock's range but the idle one, which has no end (`a_wait_past_what_windows_counts_has_no_end`); `finish_ends_when_the_resampler_makes_no_frames` is kept.
- [x] A gap in the middle of an utterance, heard once in about four minutes of Dickson's trial of a debug build with eSpeak NG (2026-12-28), when the audio device ran dry. It did not come again in 353 utterances over nine minutes of a debug build, 260 of them cut and the last three minutes with every processor busy (2026-12-29), and its cause is not known. Closed after one try to reproduce it (Dickson, 2026-12-29), and opened again if it is heard: the log then has the warning that the device ran dry and the utterance's latency line (`a_start_learned_after_a_gap_is_no_later_than_it_was_heard`).

### Moved from the skeleton

- [x] `verbatim-speech`'s priority lanes and shared locks replaced by the reducer, and its guide, `crates/verbatim-speech/src/lib.rs`, rewritten.
- [x] The settings owner's apply step: Core's one whole request, as it starts, at each change by the ring's commands or the Speech page, saved once it runs, and at a change of synthesizer, from Select Synthesizer.
- [x] In the second part, changing and saving speech's settings, and changing the synthesizer while one runs ([the rules](../../books/dev/src/explanation/design/settings.md), "The synthesizer and its settings"). Built: both, by the settings ring, the Speech page and Select Synthesizer, with their tests in `changing.rs` and `switching.rs` of `crates/verbatim-speech/src/reducer/tests/` and in `speech_settings.rs`, `speech_tries.rs` and `switching.rs` of `crates/deterministic/verbatim-core/src/tests/`; what the pages show of the synthesizers and their settings; and the exit's wait for a save.
- [x] Audio-driver stalls measured on the reducer's audio thread: in nine minutes of speech, no write took over 5 ms, and the one call that did opened the device, at 22 ms; with OneCore, two starts took 11 and 15 ms (2026-12-29, one machine). A call over 50 ms is logged (`crates/verbatim-audio/src/mixer/timed.rs`).

Each kept crate is checked for unwritable invalid states, no value standing for a miss, and no hand-written concurrency, against the reducer's code:

- [x] `verbatim-audio`. The mixer has one format for the whole run (`MIX`), so no format is published to other threads. The range of parts dropped is two 32-bit numbers in one atomic value, so that both ends change at once (`Controls::dropped`, `crates/verbatim-audio/src/mixer/part_lane.rs`). Checked whole, 2026-12-29: no other value stands for a miss, and what threads share is locks, condition variables, atomic values, channels and `rtrb`'s rings. Left for when the recovery code next changes, since no sequence found breaks it (Claude, 2026-12-29): whether a stream is open and whether it plays are two values (`Stream`, `state.rs`, and `Device`, `run.rs`), so a device that plays with no stream can be written; only `close` (`recover.rs`) and the checks before a start (`frames_to_mix` and `keep_awake_for_a_sound`, `run.rs`) keep them together.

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
