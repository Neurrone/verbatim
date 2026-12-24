# Synthesizers

eSpeak NG, OneCore, SAPI 5 with Speech Platform voices, SAPI 4, no speech and Eloquence, as extensions passing one contract suite, served by one host.

Rules: [verbatim-synth-host](../../crates/verbatim-synth-host/src/lib.rs), restated against the speech reducer; [the security model](../design/security-model.md), X6 and A3; NVDA's behaviour in [synthesizer drivers](../nvda/synth-drivers.md).

Designs: the contract suite and host, restated against the speech reducer: what every synthesizer must pass (speak, stop, marks in order, PCM length exact, settings applied and refused, a cancelled utterance never heard, a hung host judged hung), how native and Wasm synthesizers share one host, and how SAPI 4 and 32-bit SAPI 5 voices reach the reduced x86 host.

## The work

### Verbatim's work

- [ ] Generated tests for OneCore's WAV and mark parsing (any bytes: no panic, no read past the end) and eSpeak NG's mark splitting (every sample delivered once, marks in order).
- [ ] Synthesizer escapes covering control and NUL characters (J1), tested with SSML, NULs and control characters spoken as text by both built-in drivers.

### The synthesizers

Each synthesizer is an extension in a host of its own and passes the one contract suite.

- [ ] First, before any build here: the interface a synthesizer's author writes against, designed, tried on paper against every synthesizer below (eSpeak NG, OneCore, SAPI 5, 32-bit SAPI 5, Speech Platform, SAPI 4, no speech and Eloquence), and reviewed by a separate agent. It is a public contract, so it goes to Dickson. It settles whether a synthesizer can be a Wasm component, as the item after this one plans, or native code only, as [the extension system](../design/extensions.md), "The kinds of extension", describes.
- [ ] The `verbatim_synth_v1` C ABI, the `SynthDriver` trait spelled as C exports, and the adapter crate that generates them; the `verbatim:synth` world with a tone synthesizer component, served by the same host, so Wasm and native engines share one host.
- [ ] Adapters matched by architecture, read from each DLL's file header; the manifest lists only the DLLs; Core picks the machine's own architecture, then x64, then x86, and an extension with none is refused at install. A reduced x86 host carrying only the adapter loader and the protocol, cross-built for `i686-pc-windows-msvc` by `cargo xtask`, serves 32-bit engines on x64 and ARM64; a full x64 host under emulation serves x64 engines on ARM64.
- [ ] Each host's container sets its access entries in the contained launch itself, with a probe child asserting every denial.
- [ ] The synthesizer container (security model, X6): confirmed before any native code loads, read-only, limited at creation, with the host's messages checked; tested by a probe child asserting every denial on x64 and ARM64 and by a host started with the wrong token loading nothing. A host using processor time with nothing to say is ended (A7), tested by an engine that spins; the fallback after repeated crashes (A3) tested by an engine that crashes on a string; x86 emulation inside the container measured.
- [ ] The host's recovery: a backoff between starts; a start that can be cancelled, so a host that never becomes ready does not hold each utterance; after repeated failures a fallback to eSpeak NG, or to OneCore when eSpeak NG is the one failing, never to silence, saying why (security model, A3); a memory cap.
- [ ] The host's command handling as one pure module both host builds share, and the speech reducer's view of a host as pure state (what the host owes, what drains, a host hung once it has owed a message for the timeout with nothing sent), unit-tested against a model of the pair: every `Speak` ends once, nothing of a cancelled utterance plays, a host that stops answering is judged hung within the timeout. The adapters' mark tables: every mark reported once and in order, the PCM length exact.
- [ ] Pipes carry the audio; a shared-memory PCM ring only if the pipes miss the budget for Eloquence, and then a well-tested crate or one with a `loom` model.
- [ ] eSpeak NG: NVDA's eSpeak driver (`nvda/source/synthDrivers/espeak.py:31`); built-in. Verbatim: `verbatim-synth-espeak`. Legacy: "Synthesizer drivers".
- [ ] OneCore voices: NVDA's OneCore driver (`nvda/source/synthDrivers/oneCore.py:165`); built-in. Verbatim: `verbatim-synth-onecore`, scenario `switch_to_onecore`.
- [ ] SAPI 5 voices: NVDA's SAPI 5 driver (`nvda/source/synthDrivers/sapi5.py:529`); built-in, x64 host.
- [ ] 32-bit SAPI 5 voices: NVDA's 32-bit SAPI 5 driver (`nvda/source/synthDrivers/sapi5_32.py:12`); built-in, the same extension in the x86 host.
- [ ] Speech Platform voices: NVDA's `mssp` driver, SAPI 5 with Speech Platform's COM classes (`nvda/source/synthDrivers/mssp.py:10`); a variant of the SAPI 5 synthesizer extension.
- [ ] SAPI 4 voices: NVDA's 32-bit SAPI 4 driver (`nvda/source/synthDrivers/sapi4_32.py:15`); a synthesizer extension in the x86 host.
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
