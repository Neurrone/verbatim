# Synth drivers

A synth driver is NVDA's adapter between the speech manager
([Speech](speech.md)) and one synthesis engine. The contract is
`synthDriverHandler.SynthDriver` (`source/synthDriverHandler.py`);
the in-tree drivers (`source/synthDrivers/`) are the worked examples:
`espeak` (bundled, C library), `oneCore` (Windows voices), `sapi5` and `sapi5_32`, `sapi4_32` (via out-of-process
bridging for 32-bit-only engines; `_synthDrivers32`), `mssp`
(Microsoft Speech Platform), `silence`. The default synthesizer
setting is "auto" (config/configSpec.py 36), which tries OneCore, then
eSpeak, then the silent driver, and uses the first that starts
(`defaultSynthPriorityList`, synthDriverHandler.py 501 and 526 to
528).

## The contract

- `speak(speechSequence)` — receives the manager's processed sequence
  (strings plus commands). The driver declares which command types it
  supports (`supportedCommands`) and which settings
  (`supportedSettings`: rate, pitch, volume, voice, variant, rate
  boost…, each a `DriverSetting` with min/max normalization to 0–100);
  the manager only sends what is declared, converting the rest (for
  example, synthesizing utterance breaks itself for drivers without
  `BreakCommand`).
- `cancel()` — stop immediately and drop anything queued in the
  engine. NVDA calls this constantly (every keystroke that interrupts
  speech); a driver where cancel is slow makes the whole screen
  reader feel laggy — cancel latency is effectively part of input
  latency.
- `pause(switch)` — used by shift (pause speech) where supported.
- Notifications, via extension points (`synthIndexReached`,
  `synthDoneSpeaking`, module level): the driver must report index
  marks as playback (not synthesis) passes them, and done-speaking
  when audio truly finishes; both may fire from any thread and are
  re-queued to the main thread by the manager. Index timing accuracy
  directly determines say-all caret tracking and profile-switch
  timing ([Speech](speech.md)).
- Voice/setting change handling, `loadSettings`/`saveSettings`
  via the shared driver machinery (`source/driverHandler.py`,
  `autoSettingsUtils/`), and availability probing (`check()` class
  method — whether the engine exists on this system).

`setSynth(name)` (same file) tears down the old driver and
instantiates the new one, re-applying config; drivers can come from
add-ons ([App modules mechanism](app-modules-mechanism.md)).

## Loading settings and falling back

Each driver has its own section of saved settings, so every synthesizer
keeps its own voice, rate and so on. Starting a driver, at startup or
when the user picks another synthesizer, loads that driver's section:
the voice first, since changing voice can reset other parameters, then
each remaining supported setting in the driver's order. A saved voice the
driver rejects, typically one that is no longer installed, is not fatal:
NVDA logs a warning, keeps the driver's current voice, and writes that
voice back into the config. A setting the driver does not support is
ignored. A driver that is starting for the first time has no saved
section; it starts with its own defaults, which are then saved.

When a synthesizer fails to start (its engine is missing, or its
constructor or settings loading raises), NVDA does not leave the user
without speech. If a synthesizer other than the silent one was
active before, as when the user switched from one to another, it goes
back to that one (synthDriverHandler.py 548 to 552). Otherwise,
as at startup, it walks a fixed priority list of default synthesizers
(OneCore, then eSpeak, then the silent driver), skipping the one that
just failed, and uses the first that starts. A synthesizer reached this
way is a fallback: it is logged, but the configured synthesizer is not
overwritten, so the user's choice is tried again at the next start. The
silent driver is the last resort, so the screen reader itself always
starts.

## Audio delivery

Drivers do not touch audio devices directly: they synthesize PCM and
feed it through `nvwave.WavePlayer` ([Audio output](audio.md)) — espeak and oneCore
literally receive PCM callbacks and `feed()` chunks with the index
attached via feed's completion callbacks, which is how index-reached
aligns with *playback* position. SAPI5 is the exception: it can let
the engine push audio to a SAPI audio object; NVDA wraps this so
routing and ducking still apply.

## The text eSpeak NG is given

NVDA's eSpeak NG driver (`source/synthDrivers/espeak.py`,
`_processText`) passes every text with eSpeak NG's SSML flag, and before
that deletes U+0001, writes `<` and `>` as the entities `&lt;` and
`&gt;`, and puts a space before each `[`. eSpeak NG reads U+0001
followed by a letter as an embedded command, U+0001 and V with a voice's
name as a switch to that voice, so the deletion keeps text such as a
window title from switching the voice. The space before `[` guards
eSpeak NG's `[[` phoneme input, which it reads only under its phoneme
flag, which NVDA passes.

## The SAPI drivers, concretely

API background for both generations:
[Speech APIs](../../books/dev/src/explanation/windows/speech-apis.md).

- **SAPI 5** (`source/synthDrivers/sapi5.py`): the centerpiece is
  `SynthDriverAudioStream`, a COM object NVDA implements (interfaces
  `ISpAudio`, `ISpEventSource`, `ISpEventSink`) and hands to
  `ISpVoice::SetOutput` — so the engine "plays" into NVDA's buffers,
  which are fed to the shared `WavePlayer`
  ([Audio output](audio.md)) instead of SAPI's own device path. SAPI
  then delivers *all* events (start stream, bookmark) to that audio
  object, and the driver re-dispatches bookmark events as
  `synthIndexReached` — which is what makes index timing follow
  NVDA's real playback clock rather than SAPI's. Index marks are
  injected as `<bookmark mark="N"/>` elements in the generated SAPI
  XML; rate/pitch/volume map to the voice's native scales; pause uses
  the audio stream rather than `ISpVoice::Pause`. Voice enumeration
  walks the SAPI token categories including the OneCore-mirrored
  ones.
- **SAPI 4** (`source/_synthDrivers32/sapi4.py` and `_sapi4.py`): the
  interface definitions (`ITTSEnum`, `ITTSCentral`, `ITTSAttributes`,
  `ITTSBufNotifySink`, `IAudioDest`) are transcribed by hand in
  `_sapi4.py` — SAPI 4 predates usable type libraries — and the
  driver implements an audio destination to capture PCM, with
  `TextData` buffer callbacks providing start/done/bookmark events.
- **The 32-bit bridge**: SAPI 4 engines are 32-bit only, and plenty of
  SAPI 5 voices are too, while NVDA's main process bitness stopped
  matching them. `synthDrivers/sapi4_32.py` and `sapi5_32.py` are thin
  `SynthDriverProxy32` wrappers (`source/_bridge/clients/synthDriverHost32/`):
  the `_bridge` package (`source/_bridge/base.py`) spawns a 32-bit
  host process, connects RPYC (Python object remoting) over anonymous
  pipes, and runs the real driver from `source/_synthDrivers32/`
  inside the host, proxying the whole `SynthDriver` contract across —
  audio and index callbacks included. Availability checks read the
  32-bit registry view (`KEY_WOW64_32KEY`) to detect engines the main
  process cannot see.

## Design facts with system-wide consequences

- Drivers run *in the NVDA process* (except the two bridged 32-bit
  drivers, `sapi4_32` and `sapi5_32`); an engine crash is an NVDA
  crash. The bridge pattern for 32-bit engines (`_synthDrivers32` — a
  helper process with the engine, PCM shipped back) is NVDA's only
  out-of-process synth precedent.
- The rate-boost feature for engines without native fast rates is
  implemented by resampling through *sonic*
  (`source/synthDrivers/_sonic.py`, C library) between the engine
  and the player.
- The trickiest part of any driver, judging by all in-tree examples,
  is index bookkeeping across cancel: after `cancel()`, indexes from
  the aborted stream must not fire late (they would run stale
  callbacks — the manager guards, but drivers are expected to flush).
