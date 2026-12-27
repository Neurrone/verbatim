# Speech reducer

Speech in Core's process on its own thread with its own audio thread: one record per utterance, one form of cancel, the interrupt-and-resume priority, say-all's resumption, stale focus speech dropped at each commit, and the audio device's containment.

Rules: [Speech](../../books/dev/src/explanation/design/speech.md) and [the audio device](../../books/dev/src/explanation/design/audio-device.md), how the first part works; [the settings design](../design/settings-owner.md), "The apply step"; NVDA's behaviour in [speech](../nvda/speech.md) and [audio](../nvda/audio.md).

Designs: the second part's changing and saving of speech's settings, in [the settings design](../design/settings-owner.md), "Speech", on Core's side and the reducer's: Core asks the reducer to apply a speech value and takes it in effect at its `SpeechApplied` answer.

Waiting for Dickson:

- The walkthrough of the messages by which the settings dialog asks Core to read and change speech's settings, before the second part builds them.

## Order of the work

The phase is built in two parts, the first before the skeleton is resumed.

- **The first part** is built. It is the audio device's containment, the speech reducer in place of the old lanes and locks, Core's list of synthesizers with their settings as it starts, and the replay running the reducer.
- **The second part** comes after the skeleton, [the commands' keys and saved settings](command-keys-settings.md) and [the recording fixes](recording-fixes.md): changing and saving speech's settings, changing the synthesizer while one runs, the settings ring's commands, and every other item left open below. Built of it: the ring's commands, and changing and saving the running synthesizer's settings by them.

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
- [ ] Setting `speech.synth`, `string(default=auto)`. `nvda/source/config/configSpec.py:36`. port: synthesizer choice. Legacy: "Synthesizer switching". Generated.
- [x] Setting `speech.delayedCharacterDescriptions`, `boolean(default=false)`. `nvda/source/config/configSpec.py:49`. port: the settings package (M4.3's): delayed character descriptions; its settings-file key is `delayed_character_descriptions`, of `[reader]`. Generated.
- [x] Setting `speech.trimLeadingSilence`, `boolean(default=true)`. `nvda/source/config/configSpec.py:51`. port: speech and audio pipeline; its settings-file key is `trim_leading_silence`, of `[speech]`. Generated.
- [ ] Setting `speech.sayAllReadingUnit`, `featureFlag(optionsEnum="SayAllReadingUnitFlag", behaviorOfDefault="sentence")`. `nvda/source/config/configSpec.py:53`. port: say all settings. Legacy: "Say all settings". Generated.
- [x] Setting `speech/__many__.capPitchChange`, `integer(default=30,min=-100,max=100)`. `nvda/source/config/configSpec.py:56`. port: capitals and spelling; its settings-file key is `capital_pitch_change`, of `[speech.spelling.<synthesizer>]`. Generated.
- [x] Setting `speech/__many__.sayCapForCapitals`, `boolean(default=false)`. `nvda/source/config/configSpec.py:57`. port: capitals and spelling; its settings-file key is `say_cap_for_capitals`, of the same section. Generated.
- [ ] Setting `speech/__many__.beepForCapitals`, `boolean(default=false)`. `nvda/source/config/configSpec.py:58`. covered: themes' capital indication by word or sound. Legacy: "Themes and sounds". Generated.
- [x] Setting `speech/__many__.useSpellingFunctionality`, `boolean(default=true)`. `nvda/source/config/configSpec.py:59`. port: capitals and spelling; its settings-file key is `use_spelling_functionality`, of the same section. Legacy: "Spelling, capitals and character descriptions". Generated.
- [x] Setting `audio.outputDevice`, `string(default=default)`. `nvda/source/config/configSpec.py:63`. port: audio pipeline; its settings-file key is `output_device` of `[audio]`. Generated.
- [x] Setting `audio.soundVolumeFollowsVoice`, `boolean(default=false)`. `nvda/source/config/configSpec.py:65`. port: audio pipeline; its settings-file key is `sound_volume_follows_voice` of `[audio]`. Generated.
- [x] Setting `audio.soundVolume`, `integer(default=100, min=0, max=100)`. `nvda/source/config/configSpec.py:66`. port: audio pipeline; its settings-file key, `sound_volume` of `[audio]`, is the volume of every sound, as recorded at 100. Generated.
- [x] Setting `audio.audioAwakeTime`, `integer(default=30, min=0, max=3600)`. `nvda/source/config/configSpec.py:67`. port: audio pipeline; its settings-file key is `awake_seconds` of `[audio]`. Generated.
- [x] Setting `audio.whiteNoiseVolume`, `integer(default=0, min=0, max=100)`. `nvda/source/config/configSpec.py:68`. port: audio pipeline; its settings-file key is `white_noise_volume` of `[audio]`. Generated.

### Verbatim's own features

- [ ] Status cues (built for Core's start, exit and error sounds, which no cut touches; missing the rest, and that an event reported in words, not a sound, outlasts a key): every indication in the theme's Events group (start and exit, error, application not responding, browse and focus mode, suggestions opened and closed, progress) plays through key presses; indications in every other group are content and are cut off; built-in behaviour defined by the group, not a setting.
- [ ] Sound-only announcements: an announcement a theme reports by sound alone is queued, timed, measured and cancelled exactly like a spoken one; the start-up sound is one. Built: queued and cancelled (`an_utterance_with_no_words_is_not_given_to_the_host`). Missing: its start told and its latency measured, since a part's start is told at its first frame of speech, and the start-up sound, which Core's thread plays outside the reducer.

### Verbatim's work

- [x] The speech reducer ([Speech](../../books/dev/src/explanation/design/speech.md)), on its own thread in Core's process with its own audio thread and no shared locks, holding the running synthesizer but neither the settings ring nor the profiles, which are Core's; what it has handed on one value, in order, whose first utterance is the one being heard; what is said and played is already rendered on Core's thread and replayed (`Renderer`, `crates/verbatim-speech/src/render.rs`); one record per utterance from waiting to handed on to stopping, and one form of cancel.
- [x] Its first build, the audio device's containment: every error contained at the device edge, no busy loop reopening the device after a write fails, and each call that stalls the audio thread measured and logged, never falling back to silence.
- [ ] An audit of the speech and audio pipeline against NVDA: for each step the rule, the order, what happens on a slow or failed engine and what is heard, across priorities and cancellation, dropping stale focus speech, index marks and say-all's continuation, the synthesizer host and the mixer.
- [x] When anything handed on has expired, everything handed on stops and the still-valid utterances are handed on again, as NVDA's speech manager does, so a valid say-all chunk never ends cancelled or twice.
- [ ] The menu-item clause of dropping stale speech judged for every waiting utterance, as NVDA does. Built for the menu item the focus has just left (`Focus::menu_item_under`, `crates/verbatim-core-rewrite/src/machinery/focus/record.rs`); missing for an utterance about an earlier item, and for one said after the focus left its item.
- [x] Stale focus speech dropped at each focus commit, not judged at each utterance's turn as NVDA does, so the speech reducer asks Core nothing (the difference is in [the focus parity entry](../parity/focus-events.md)).
- [ ] An interrupting priority that resumes: a MostRecent or ImportantMostRecent UI Automation notification during say-all is spoken at once and say-all resumes where it was, as NVDA's NOW priority (`nvda/source/NVDAObjects/UIA/__init__.py:2546`, `nvda/source/speech/priorities.py:22`, `nvda/source/speech/manager.py:257`); say-all pauses in the same step that emits the notification. It adds two queues in front of the reducer's one, NVDA's `Now` and `Next`, which use the same way of taking back what is handed on. They come with the lane half of the old `next_lane_jumps_ahead_of_queued_and_each_completes_once_played`. Until this is built, neither queue is in the reducer.
- [ ] An MSAA alert (an alert-role object raising its alert event) spoken at NOW priority, interrupting queued speech (`nvda/source/NVDAObjects/IAccessible/__init__.py:2025`).
- [ ] Long utterances: with OneCore and eSpeak NG, the time to first audio, the host's memory and that cancelling stops it, measured for a text of 100,000 characters; if that confirms OneCore synthesizing a whole utterance first, long utterances go to the synthesizer in pieces split at sentence or clause boundaries, each synthesized while the one before plays, every piece keeping its marks. The pieces are built (`a_long_line_is_asked_for_a_piece_at_a_time`). Missing, with both synthesizers and at most 20 runs each: those measurements. The joins are measured (2026-12-24, debug build, silent device, 5 runs a case, idle and with every processor busy): the next piece came with at least 559 ms still to play, and the mixer had no gap at a join. A sentence's end that falls at a join has 49 ms of silence with OneCore against about 450 ms in the same text uncut, a clause 49 ms against 157 ms, and a word 42 ms against 4 ms; with eSpeak NG a sentence has 13 ms against 35 ms and the rest differ by 3 ms at most. The cause of OneCore's is not established; its shorter pause at a sentence's end is accepted until this phase's second part. The measurements replace the one second a host may be ahead (`AHEAD`, `crates/verbatim-speech/src/reducer/feeding.rs`), a starting value; OneCore took 82 ms for 1,000 characters on an idle machine (2026-12-23).
- [ ] The audio stream stays awake after speech for a configurable period, 30 seconds by default as NVDA's, and keeps running while an utterance is unfinished; a push wakes the audio thread only for an utterance's first record, a cancel or a pause. Built: the stream kept awake ([the audio device](../../books/dev/src/explanation/design/audio-device.md), "Keeping the device awake"). Missing: which pushes wake.
- [x] The mixer's decisions tested pass by pass on the fake device; threading tests stay on the real threads, waiting only on evidence; the producer's room check made exact. Built: the tests on the fake device (`crates/verbatim-audio/tests/mixer/`), a producer that never waits, and the exact count of what is out.
- [ ] Key press to first audio measured for NVDA and Verbatim on one machine; then the 10 ms start threshold, which NVDA lacks, tried; cancelling keeps Stop and Reset; the engine period trial. The larger device buffer is tried and built, 80 ms where NVDA asks for 400 ([the audio device](../../books/dev/src/explanation/design/audio-device.md), "The queue"): its length changed neither the time from a key to the cut nor to the next speech's first frame.
- [ ] The earcon re-mix: speech that starts while an earcon plays is mixed into audio not yet played, so an indication's sound and its speech start together and cancelling an utterance cancels both; the latency ledger stops counting earlier speech's tail as "mixer and device". Tried by a stop, a reset and a refill of the device (2026-12-24, with no new state): the sound is mixed in at once however long the queue, but in 4 of 236 the engine took a period in between, which is heard as 10 ms lost, repeated or silent.
- [x] The device running dry in the middle of an utterance explained: with every processor busy, Windows at times does not run the audio thread, or any thread at its priority, for longer than the 40 ms the device held. It now holds 80 ([the audio device](../../books/dev/src/explanation/design/audio-device.md), "The queue").
- [ ] A cut string known to speech (U4).

### Moved from the skeleton

- [x] `verbatim-speech`'s priority lanes and shared locks replaced by the reducer, and its guide, `crates/verbatim-speech/src/lib.rs`, rewritten.
- [ ] The settings owner's apply step. Built: Core's request as it starts, and a setting the ring's commands change while Verbatim runs, saved once it runs. Missing: a change of synthesizer.
- [ ] In the second part, changing and saving speech's settings, and changing the synthesizer while one runs ([the rules](../design/settings-owner.md), "Speech"), with what the first part deleted from the old pipeline, whose code and tests are in `crates/verbatim-speech` at commit 7045f3abe (`src/host.rs`, `src/manager/synth.rs`, `tests/pipeline/settings.rs`). `verbatim-gui`'s settings pages still ask for all of it, through `SpeechSettingsHost` and `ThemeHost`:
  - The change of synthesizer: current speech stops, the new one starts with its saved settings while the asker waits for nothing, and the outcome is told; one that cannot start, or is lost at a saved setting, leaves the one before it with its values. `a_synth_that_cannot_start_fails_the_switch_and_the_previous_one_stays`, `a_synth_lost_at_a_saved_setting_fails_the_switch_and_the_previous_one_stays`, `switching_synth_starts_it_with_its_saved_settings`, and the change's half of `the_active_synthesizer_is_named_as_the_registry_names_it`.
  - Changing and saving: a value out of its setting's range is refused before it is sent; one in range is heard at once and answered with every value the synthesizer then has, a refused or clamped one as its own; OK and Apply save what the synthesizer has, and it as the user's choice unless it is a fallback; Cancel puts back what was last saved; each is carried out after a change of synthesizer still under way. `settings_host_get_set_commit_revert`, `a_change_and_a_commit_during_a_switch_save_the_synth_the_switch_started`, `a_revert_during_a_switch_that_fails_restores_the_committed_values`, `a_commit_after_a_refused_change_saves_the_drivers_value`, `a_refused_change_is_answered_with_the_drivers_value`, `values_a_driver_changes_by_itself_reach_the_mirror_and_are_saved`, `a_fallback_synth_is_not_saved_as_the_users_choice`.
  - Reading them for the settings pages: the synthesizers there are, the one running, its settings with their labels and their values, a value the synthesizer changed by itself included (`Mirror`).
  - The theme page's sound played as the user tries it out (`PreviewLane`), and the exit's wait, up to a deadline, until a save asked for before it is done (`SpeechManager::settle`). Neither had a test.
- [ ] Audio-driver stalls measured on the reducer's audio thread. Built: a call into the device over 50 ms is logged (`crates/verbatim-audio/src/mixer/timed.rs`). Missing: how often it happens.

Each kept crate is checked for unwritable invalid states, no value standing for a miss, and no hand-written concurrency, against the reducer's code:

- [ ] `verbatim-audio`. The mixer has one format for the whole run (`MIX`), so no format is published to other threads. The range of parts dropped is two 32-bit numbers in one atomic value, so that both ends change at once (`Controls::dropped`, `crates/verbatim-audio/src/mixer/part_lane.rs`). Left: the rest of the check above.
- [ ] `verbatim-synth-host`: its current, cancelled, ended and clean-end flags.

### NVDA's tests worth porting

- [ ] The 26 cases of `nvda/tests/unit/test_speechManager/` (queue, priorities, index callbacks) as behaviour cases of the reducer, each citing its NVDA test; the reducer is a different mechanism, so each asserts what is spoken and when, not NVDA's calls. Built: those that need neither priorities nor profiles (`crates/verbatim-speech/src/reducer/tests/nvda.rs`, which names the rest). Missing: the six with priorities and the five that switch profiles.

### The old product's features

- [ ] Re-add: The old product's speech events, its real-speech measurement, and recording Verbatim's audio to a file with `VERBATIM_RECORD_AUDIO`, with the old product's tests from `legacy` where a test of the port does not already cover them: scenarios `measure_speech_real`; tests `legacy:old/verbatim-app/src/speech_events.rs`.

## Verification

- Unit tests of the reducer's decisions, pass by pass on the fake device; threading tests on the real threads, waiting only on evidence.
- Scenarios: speech cancel, pause, and say-all with an interrupting notification; the WASAPI device by loopback capture, with one local audible scenario family.

## Exit

- The old lanes and locks are gone, and the speech scenarios pass.
- Every item checked or ruled; each difference from NVDA's speech has its parity entry; the area's NVDA reference runs retired once its NVDA items are built.

## Progress

Out of scope: 0 rows.
