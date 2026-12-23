# Speech reducer

Speech in Core's process on its own thread with its own audio thread: one record per utterance, one form of cancel, the interrupt-and-resume priority, say-all's resumption, stale focus speech dropped at each commit, and the audio device's containment.

Rules: [the speech reducer's design](../design/speech-reducer.md); [the settings design](../design/settings-owner.md), "The apply step"; NVDA's behaviour in [speech](../nvda/speech.md) and [audio](../nvda/audio.md).

Designs: the speech reducer, built as the protocol's change 11 ([the speech reducer's design](../design/speech-reducer.md)). Before its build the design is redone against the code as it stands, since it predates the guardian's quit rule, the recording's writers and Core's pump. With it, the settings' apply step: Core asks the reducer to apply a speech value and takes it in effect at its `SpeechApplied` answer.

Waiting for Dickson:

- The walkthrough of change 11's messages not yet walked through: setting changes, the hook's cut and pause, the hosts' messages, `NoSpeech`, the settings dialog's requests and `Latency`.
- A long utterance's piece size, a latency budget; what Verbatim does when the first OneCore activation after logon passes the start's limit (`SYNTHS_START_LIMIT`); today it says so and speaks with eSpeak NG until it starts again.
- The key that turns off dropping stale focus speech, NVDA's `cancelExpiredFocusSpeech`, an on/off key, on by default.

## Order of the work

The phase is built in two parts. The first is next, and is finished before the skeleton is resumed, so that speech is never left half replaced:

1. Dickson's choices under "Waiting for Dickson", and the walkthrough of the messages.
2. The design redone against the code as it stands, with `REVIEW.md`'s tables, and reviewed once. Rendering on Core's thread is already built (`crates/verbatim-speech/src/render.rs`); the design also says what the recording holds of the reducer's inputs and outputs, so that the replay runs its decisions.
3. The audio device's containment.
4. The speech reducer, replacing `verbatim-speech`'s lanes and locks, with the settings owner's apply step, and the replay running it.
5. The scenarios recorded again, once, after the last change to what a recording holds.

The second part comes after the skeleton and the generated tables: the settings, the settings ring's commands, and the other items below that the first part does not need.

## The work

### NVDA's speech and audio

- [ ] `firstValueSynthRing`: Set the first value of the current setting in the synth settings ring. `nvda/source/globalCommands.py:511`.
- [ ] `lastValueSynthRing`: Set the last value of the current setting in the synth settings ring. `nvda/source/globalCommands.py:524`.
- [ ] `increaseSynthSetting`: Increases the currently active setting in the synth settings ring. `nvda/source/globalCommands.py:538`.
- [ ] `increaseLargeSynthSetting`: Increases the currently active setting in the synth settings ring in a larger step. `nvda/source/globalCommands.py:552`.
- [ ] `decreaseSynthSetting`: Decreases the currently active setting in the synth settings ring. `nvda/source/globalCommands.py:566`.
- [ ] `decreaseLargeSynthSetting`: Decreases the currently active setting in the synth settings ring in a larger step. `nvda/source/globalCommands.py:580`.
- [ ] `nextSynthSetting`: Moves to the next available setting in the synth settings ring. `nvda/source/globalCommands.py:594`.
- [ ] `previousSynthSetting`: Moves to the previous available setting in the synth settings ring. `nvda/source/globalCommands.py:608`.
- [ ] `toggleDelayedCharacterDescriptions`: Toggles on and off delayed descriptions for characters on cursor movement. `nvda/source/globalCommands.py:1368`.
- [ ] Setting `speech.synth`, `string(default=auto)`. `nvda/source/config/configSpec.py:36`. port: synthesizer choice. Legacy: "Synthesizer switching". Generated.
- [ ] Setting `speech.delayedCharacterDescriptions`, `boolean(default=false)`. `nvda/source/config/configSpec.py:49`. port: the settings package (M4.3's): delayed character descriptions. Generated.
- [ ] Setting `speech.trimLeadingSilence`, `boolean(default=true)`. `nvda/source/config/configSpec.py:51`. port: speech and audio pipeline. Generated.
- [ ] Setting `speech.sayAllReadingUnit`, `featureFlag(optionsEnum="SayAllReadingUnitFlag", behaviorOfDefault="sentence")`. `nvda/source/config/configSpec.py:53`. port: say all settings. Legacy: "Say all settings". Generated.
- [ ] Setting `speech/__many__.capPitchChange`, `integer(default=30,min=-100,max=100)`. `nvda/source/config/configSpec.py:56`. port: capitals and spelling. Generated.
- [ ] Setting `speech/__many__.sayCapForCapitals`, `boolean(default=false)`. `nvda/source/config/configSpec.py:57`. port: the settings package's say "cap" before capitals. Generated.
- [ ] Setting `speech/__many__.beepForCapitals`, `boolean(default=false)`. `nvda/source/config/configSpec.py:58`. covered: themes' capital indication by word or sound. Legacy: "Themes and sounds". Generated.
- [ ] Setting `speech/__many__.useSpellingFunctionality`, `boolean(default=true)`. `nvda/source/config/configSpec.py:59`. port: capitals and spelling. Legacy: "Spelling, capitals and character descriptions". Generated.
- [ ] Setting `audio.outputDevice`, `string(default=default)`. `nvda/source/config/configSpec.py:63`. port: audio pipeline. Generated.
- [ ] Setting `audio.soundVolumeFollowsVoice`, `boolean(default=false)`. `nvda/source/config/configSpec.py:65`. port: audio pipeline. Generated.
- [ ] Setting `audio.soundVolume`, `integer(default=100, min=0, max=100)`. `nvda/source/config/configSpec.py:66`. port: audio pipeline. Generated.
- [ ] Setting `audio.audioAwakeTime`, `integer(default=30, min=0, max=3600)`. `nvda/source/config/configSpec.py:67`. port: audio pipeline. Generated.
- [ ] Setting `audio.whiteNoiseVolume`, `integer(default=0, min=0, max=100)`. `nvda/source/config/configSpec.py:68`. port: audio pipeline. Generated.

### Verbatim's own features

- [ ] Status cues: every indication in the theme's Events group (start and exit, error, application not responding, browse and focus mode, suggestions opened and closed, progress) plays through key presses; indications in every other group are content and are cut off; built-in behaviour defined by the group, not a setting.
- [ ] Sound-only announcements: an announcement a theme reports by sound alone is queued, timed, measured and cancelled exactly like a spoken one; the start-up sound is one.

### Verbatim's work

- [ ] The speech reducer ([design](../design/speech-reducer.md)), on its own thread in Core's process with its own audio thread and no shared locks, holding the running synthesizer but neither the settings ring nor the profiles, which are Core's; its output one value naming the current utterance; what is said and played is already rendered on Core's thread and replayed (`Renderer`, `crates/verbatim-speech/src/render.rs`); one record per utterance from waiting to handed on to stopping, and one form of cancel.
- [x] Its first build, the audio device's containment: every error contained at the device edge, no busy loop reopening the device after a write fails, and each call that stalls the audio thread measured and logged, never falling back to silence.
- [ ] An audit of the speech and audio pipeline against NVDA: for each step the rule, the order, what happens on a slow or failed engine and what is heard, across priorities and cancellation, dropping stale focus speech, index marks and say-all's continuation, the synthesizer host and the mixer.
- [ ] When anything handed on has expired, everything handed on stops and the still-valid utterances are handed on again, as NVDA's speech manager does, so a valid say-all chunk never ends cancelled or twice.
- [ ] The menu-item clause of dropping stale speech judged for every waiting utterance, as NVDA does.
- [ ] Stale focus speech dropped at each focus commit, not judged at each utterance's turn as NVDA does, so the speech reducer asks Core nothing (the difference is in [the focus parity entry](../parity/focus-events.md)).
- [ ] An interrupting priority that resumes: a MostRecent or ImportantMostRecent UI Automation notification during say-all is spoken at once and say-all resumes where it was, as NVDA's NOW priority (`nvda/source/NVDAObjects/UIA/__init__.py:2546`, `nvda/source/speech/priorities.py:22`, `nvda/source/speech/manager.py:257`); say-all pauses in the same step that emits the notification. Its queues come with the lane half of the old `next_lane_jumps_ahead_of_queued_and_each_completes_once_played`.
- [ ] An MSAA alert (an alert-role object raising its alert event) spoken at NOW priority, interrupting queued speech (`nvda/source/NVDAObjects/IAccessible/__init__.py:2025`).
- [ ] Long utterances: with OneCore and eSpeak NG, the time to first audio, the host's memory and that cancelling stops it, measured for a text of 100,000 characters; if that confirms OneCore synthesizing a whole utterance first, long utterances go to the synthesizer in pieces split at sentence or clause boundaries, each synthesized while the one before plays, every piece keeping its marks.
- [ ] The audio stream stays awake after speech, writing silence, for a configurable period, 30 seconds by default as NVDA's, and keeps running while an utterance is unfinished; a push wakes the audio thread only for an utterance's first record, a cancel or a pause.
- [ ] The mixer's decisions tested pass by pass on the fake device, with generated invariants (every utterance ends once, a cancel ends only older ones, nothing plays after its cancel, marks in order, a waiting producer always woken); threading tests stay on the real threads, waiting only on evidence; the producer's room check made exact.
- [ ] Key press to first audio measured for NVDA and Verbatim on one machine; then a larger device buffer (NVDA asks for 400 ms, `nvda/nvdaHelper/local/wasapi.cpp`, against Verbatim's 40 ms) and the 10 ms start threshold, which NVDA lacks, tried; cancelling keeps Stop and Reset; the engine period trial.
- [ ] The earcon re-mix: speech that starts while an earcon plays is mixed into audio not yet played, so an indication's sound and its speech start together and cancelling an utterance cancels both; the latency ledger stops counting earlier speech's tail as "mixer and device".
- [ ] The device running dry in the middle of an utterance, logged in passing runs, explained.
- [ ] Speech moved to another audio device while the default refuses Verbatim (A5), tested with the default held in exclusive mode; a cut string known to speech (U4).

### Moved from the skeleton

- [ ] `verbatim-speech`'s priority lanes and shared locks replaced by the reducer, and its guide, `crates/verbatim-speech/src/lib.rs`, rewritten.
- [ ] The settings owner's apply step.
- [ ] In the second part, changing and saving speech's settings, and changing the synthesizer while one runs ([the rules](../design/speech-reducer.md), "For the second part"), with what the first part deleted from the old pipeline, whose code and tests are in `crates/verbatim-speech` at commit 7045f3abe (`src/host.rs`, `src/manager/synth.rs`, `tests/pipeline/settings.rs`). `verbatim-gui`'s settings pages still ask for all of it, through `SpeechSettingsHost` and `ThemeHost`:
  - The change of synthesizer: current speech stops, the new one starts with its saved settings while the asker waits for nothing, and the outcome is told; one that cannot start, or is lost at a saved setting, leaves the one before it with its values. `a_synth_that_cannot_start_fails_the_switch_and_the_previous_one_stays`, `a_synth_lost_at_a_saved_setting_fails_the_switch_and_the_previous_one_stays`, `switching_synth_starts_it_with_its_saved_settings`, and the change's half of `the_active_synthesizer_is_named_as_the_registry_names_it`.
  - Changing and saving: a value out of its setting's range is refused before it is sent; one in range is heard at once and answered with every value the synthesizer then has, a refused or clamped one as its own; OK and Apply save what the synthesizer has, and it as the user's choice unless it is a fallback; Cancel puts back what was last saved; each is carried out after a change of synthesizer still under way. `settings_host_get_set_commit_revert`, `a_change_and_a_commit_during_a_switch_save_the_synth_the_switch_started`, `a_revert_during_a_switch_that_fails_restores_the_committed_values`, `a_commit_after_a_refused_change_saves_the_drivers_value`, `a_refused_change_is_answered_with_the_drivers_value`, `values_a_driver_changes_by_itself_reach_the_mirror_and_are_saved`, `a_fallback_synth_is_not_saved_as_the_users_choice`.
  - Reading them for the settings pages: the synthesizers there are, the one running, its settings with their labels and their values, a value the synthesizer changed by itself included (`Mirror`).
  - The theme page's sound played as the user tries it out (`PreviewLane`), and the exit's wait, up to a deadline, until a save asked for before it is done (`SpeechManager::settle`). Neither had a test.
- [ ] Audio-driver stalls measured on the reducer's audio thread.

### NVDA's tests worth porting

- [ ] The 26 cases of `nvda/tests/unit/test_speechManager/` (queue, priorities, index callbacks) as behaviour cases of the reducer, each citing its NVDA test; the reducer is a different mechanism, so each asserts what is spoken and when, not NVDA's calls.

### The old product's features

- [ ] Re-add: The old product's speech events, its real-speech measurement, and recording Verbatim's audio to a file with `VERBATIM_RECORD_AUDIO`, with the old product's tests from `legacy` where a test of the port does not already cover them: scenarios `measure_speech_real`; tests `legacy:old/verbatim-app/src/speech_events.rs`.

## Verification

- Unit tests of the reducer's decisions, pass by pass on the fake device; threading tests on the real threads, waiting only on evidence.
- Scenarios: speech cancel, pause, and say-all with an interrupting notification; the WASAPI device by loopback capture, with one local audible scenario family.

## Exit

- The old lanes and locks are gone, and the speech scenarios pass.
- Every item checked or ruled; each difference from NVDA's speech has its parity entry; the area's NVDA reference runs retired once its NVDA items are built.

## Progress

Parity: 0 of 24 NVDA items in scope done.

Out of scope: 0 rows.
