# Synthesizers

eSpeak NG, OneCore, SAPI 5 with Speech Platform voices, SAPI 4, no speech and Eloquence, as extensions passing one contract suite, served by one host.

Rules: [verbatim-synth-host](../../crates/verbatim-synth-host/src/lib.rs), restated against the speech reducer; [the security model](../design/security-model.md), X6 and A3; NVDA's behaviour in [synthesizer drivers](../nvda/synth-drivers.md).

Designs: the contract suite and host, restated against the speech reducer: what every synthesizer must pass (speak, stop, marks in order, PCM length exact, settings applied and refused, a cancelled utterance never heard, a hung host judged hung), how native and Wasm synthesizers share one host, and how SAPI 4 and 32-bit SAPI 5 voices reach the reduced x86 host.

## The work

### Verbatim's work

- [ ] Generated tests for OneCore's WAV and mark parsing (any bytes: no panic, no read past the end) and eSpeak NG's mark splitting (every sample delivered once, marks in order).
- [ ] Synthesizer escapes covering control and NUL characters (J1), tested with SSML, NULs and control characters spoken as text by both built-in drivers.
- [x] Verbatim's audio stream tells Windows, as it opens, not to lower it during calls; without this, the reader's own voice drops to a fraction of its volume in a call by Discord, Signal or Phone Link (`nvda/nvdaHelper/local/wasapi.cpp:309` and 694). Built in `crates/verbatim-audio-wasapi` ([the audio device](../../books/dev/src/explanation/design/audio-device.md)).
- [x] The first sound after a pause is heard whole: one silent frame is played first after each stop, as in NVDA (`nvda/nvdaHelper/local/wasapi.cpp:361`), since Windows fades in a stream that starts on a frame that is not silent. Built in `crates/verbatim-audio-wasapi`, whose test `heard` captures what Windows plays.
- [ ] A OneCore voice that Windows refuses is found as it is set or the synthesizer starts, as eSpeak NG's driver does, not as each utterance fails in silence (`crates/verbatim-synth-onecore/src/lib.rs`).
- [ ] A value that a restart of the host dropped is told to Core as it happens, not with the answer to its next request; so are the values that move with another, as where a driver changes other settings with the voice.
- [ ] The synthesizer host's state as it reads held as one value, not loose flags: its current, cancelled, ended and clean-end flags. With it, `verbatim-synth-host` is checked for unwritable invalid states, no value standing for a miss, and no hand-written concurrency.
- [ ] Before the first synthesizer that is not Verbatim's own: a piece of audio from a synthesizer has a bounded length and rate, judged as it arrives, so that one too long ends the synthesizer's host and never Core (`decode_from_host`).
- [ ] With its feature, the test of the old fix 3ebb7be05 (a cancel that wakes a synthesizer's driver).
- [ ] The synthesizer interface covers changes of language, rate, volume and phonemes within an utterance, before it is published.

### The synthesizers

Each synthesizer is an extension in a host of its own and passes the one contract suite.

- [ ] First, before any build here: the interface a synthesizer's author writes against, designed, tried on paper against every synthesizer below (eSpeak NG, OneCore, SAPI 5, 32-bit SAPI 5, Speech Platform, SAPI 4, no speech and Eloquence), and reviewed by a separate agent. It is a public contract, so it goes to Dickson. A synthesizer is a Wasm component or a native DLL, and both are supported (Dickson, 2026-12-25), so the design gives one meaning in both forms.
- [ ] The `verbatim_synth_v1` C ABI, the `SynthDriver` trait spelled as C exports, and the adapter crate that generates them; the `verbatim:synth` world with a tone synthesizer component, served by the same host, so Wasm and native engines share one host.
- [ ] Adapters matched by architecture, read from each DLL's file header; the manifest lists only the DLLs; Core picks the machine's own architecture, then x64, then x86, and an extension with none is refused at install. A reduced x86 host carrying only the adapter loader and the protocol, cross-built for `i686-pc-windows-msvc` by `cargo xtask`, serves 32-bit engines on x64 and ARM64; a full x64 host under emulation serves x64 engines on ARM64.
- [ ] Each host's container sets its access entries in the contained launch itself, with a probe child asserting every denial.
- [ ] The synthesizer container (security model, X6): confirmed before any native code loads, read-only, limited at creation, with the host's messages checked; tested by a probe child asserting every denial on x64 and ARM64 and by a host started with the wrong token loading nothing. A host using processor time with nothing to say is ended (A7), tested by an engine that spins; the fallback after repeated crashes (A3) tested by an engine that crashes on a string; x86 emulation inside the container measured.
- [ ] The host's recovery: a backoff between starts; a start that can be cancelled, so a host that never becomes ready does not hold each utterance; after repeated failures a fallback to eSpeak NG, or to OneCore when eSpeak NG is the one failing, never to silence, saying why (security model, A3); errors that a live host returns count as failures too, as NVDA changes synthesizer after five in a row (`nvda/source/synthDrivers/oneCore.py:171` and 447 to 457); a memory cap.
- [ ] The host's command handling as one pure module both host builds share, and the speech reducer's view of a host as pure state (what the host owes, what drains, a host hung once it has owed a message for the timeout with nothing sent), unit-tested against a model of the pair: every `Speak` ends once, nothing of a cancelled utterance plays, a host that stops answering is judged hung within the timeout. The adapters' mark tables: every mark reported once and in order, the PCM length exact.
- [ ] Pipes carry the audio; a shared-memory PCM ring only if the pipes miss the budget for Eloquence, and then a well-tested crate or one with a `loom` model.
- [ ] eSpeak NG: NVDA's eSpeak driver (`nvda/source/synthDrivers/espeak.py:31`); built-in. Verbatim: `verbatim-synth-espeak`. Legacy: "Synthesizer drivers". When it switches language, a code it does not know, such as "en" or "fr" alone, is taken as one it does (`nvda/source/synthDrivers/espeak.py:59`), and a space follows each phoneme command, or the mark after it is read aloud (`nvda/source/synthDrivers/espeak.py:228`).
- [ ] eSpeak NG's raised or lowered pitch, as for a capital, goes to the library as NVDA works it out, with no limit: `pitch_percent` (`crates/verbatim-synth-espeak/src/lib.rs`) holds the sum to 0 to 100, so pitch 80 raised by 30 is 125% where NVDA's is 137% (`nvda/source/speech/commands.py:284`, `nvda/source/synthDrivers/espeak.py:218`). First find whether the two sound different, since the library may limit it itself.
- [ ] eSpeak NG's rate boost, a switch between rate and pitch in the settings ring that triples the rate, off by default (`nvda/source/synthDrivers/espeak.py:35` and 257). It comes with the Sonic library (Apache 2.0), which Verbatim does not add before this phase (Dickson, 2026-12-27) and without which eSpeak NG holds every rate to 450 words a minute. Tests: with it off, the audio at rates 50 and 100 is what it was before Sonic (`nvda/source/synthDrivers/_espeak.py:29`); with it on, the same words are shorter at rate 100.
- [ ] OneCore voices: NVDA's OneCore driver (`nvda/source/synthDrivers/oneCore.py:165`); built-in. Verbatim: `verbatim-synth-onecore`, scenario `switch_to_onecore`. A voice that was uninstalled is not offered, since it cannot speak, and one voice whose details cannot be read is left out alone; without this, one such voice makes the whole synthesizer unavailable (`nvda/source/synthDrivers/oneCore.py:565`).
- [ ] SAPI 5 voices: NVDA's SAPI 5 driver (`nvda/source/synthDrivers/sapi5.py:529`); built-in, x64 host.
  - Voices are fetched by their number, not by enumeration, and one that cannot be read is skipped; without this, voices are missing from the list (`nvda/source/synthDrivers/sapi5.py:620`).
  - The voice is set before the audio output; without this, a changed voice can sound poor (`nvda/source/synthDrivers/sapi5.py:733`).
  - One text is given to the engine at a time, never SAPI's own queue, which can deadlock (`nvda/source/synthDrivers/sapi5.py:833`).
  - Pausing is the mixer's, since the engine's own takes over half a second or does nothing (`nvda/source/synthDrivers/sapi5.py:1062`).
- [ ] 32-bit SAPI 5 voices: NVDA's 32-bit SAPI 5 driver (`nvda/source/synthDrivers/sapi5_32.py:12`); built-in, the same extension in the x86 host.
- [ ] Speech Platform voices: NVDA's `mssp` driver, SAPI 5 with Speech Platform's COM classes (`nvda/source/synthDrivers/mssp.py:10`); a variant of the SAPI 5 synthesizer extension.
- [ ] SAPI 4 voices: NVDA's 32-bit SAPI 4 driver (`nvda/source/synthDrivers/sapi4_32.py:15`); a synthesizer extension in the x86 host.
  - The receiver of the audio outlives the engine's own releases, since some engines release it too often and crash (`nvda/source/_synthDrivers32/sapi4.py:911`).
  - Pitch, rate and volume are set back to their defaults at both ends of a text that changes one; without this, some voices go on with the wrong ones (`nvda/source/_synthDrivers32/sapi4.py:944`). A volume over 65535 is never sent (`nvda/source/_synthDrivers32/sapi4.py:982`).
  - Spelling is switched off after each spelled text; without this, some engines spell all that follows (`nvda/source/_synthDrivers32/sapi4.py:993`).
  - A pause of 1 ms ends each text, since some engines ignore a mark after the last word and say all then stops (`nvda/source/_synthDrivers32/sapi4.py:995`).
  - A paused engine is resumed before it is reset; without this, some voices stay silent (`nvda/source/_synthDrivers32/sapi4.py:1018`).
- [ ] No speech: NVDA's silence driver, which speaks nothing (`nvda/source/synthDrivers/silence.py:11`); built-in.
- [ ] Eloquence: an adapter written from IBM's documented SDK as `eloquence-x86.dll`, with the engine files supplied by the user; the `eloquence_` scenarios run by Dickson by hand, never in CI. Not an NVDA item.

Ruled not applicable:

- SAPI 4 through WASAPI, NVDA's setting choosing how SAPI 4 audio is played (`nvda/source/config/configSpec.py:52`): every synthesizer returns its audio to Verbatim's mixer, as the contract suite requires.

### Moved from the skeleton

- [ ] `verbatim-synth-espeak` and `verbatim-synth-onecore` as extensions, with their guides.

### NVDA's tests worth porting

- [ ] The 28 tests of `nvda/tests/unit/test_speechXml.py`: escaping for synthesizers and balancing of SSML tags, in the adapters that build SSML.

### The old product's features

- [ ] Re-add: Switching synthesizer at run time between eSpeak NG and OneCore through the Select Synthesizer dialog, and the voice, rate and other settings changed live from the Speech page, with the old product's tests from `legacy` where a test of the port does not already cover them: scenarios `switch_to_onecore`.

## Verification

- The contract suite against every synthesizer here; WASAPI by loopback capture; the one local audible scenario family.

## Exit

- Every synthesizer passes the suite; Eloquence speaks through Verbatim under the sandbox, with the latency scenario green in Dickson's run of the `eloquence_` scenarios.

## Progress

Out of scope: 0 rows.
