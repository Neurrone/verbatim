# verbatim-speech

The speech pipeline (`books/dev/src/reference/crates/verbatim-speech.md`): priority lanes, synth
threads, token rendering, and the settings host the GUI talks to.

Public API:

- `SynthDriver` — the synchronous driver contract: identity, data-driven
  `supported_settings`, `setting` and `set_setting`, `places_marks`, and a
  blocking `speak(sequence, sink)`. Synchronous by design so a Wasm
  component or the synthesizer host (decision D18) can implement it
  unchanged; Verbatim owns all threading. A driver only produces PCM and
  never plays it (decision D17). `places_marks` says whether the driver
  reports each index mark at its exact place in its audio; a driver that
  says `false` never sees a mark (see the mark fallback below).
  `changes_pitch` (default `false`) says whether it speaks a pitch change
  itself; a driver that says `false` never sees one (see "Pitch changes"
  below). A driver's values may change by themselves during `speak`, as
  a hosted driver's do when a new host refuses a value it is given.
- `SynthSink` — receives the driver's output: `push_pcm(format, samples)`
  takes interleaved 16-bit PCM in whatever format the driver produces and
  returns `ControlFlow::Break` to request cooperative cancellation, and
  `index_reached(mark)` says the audio pushed so far reaches a mark, and
  `is_cancelled()` lets a driver that works a while before it has audio
  (OneCore) stop early; `synth_timing(timing)`, a default no-op, takes a
  `SynthTiming` from a driver that can tell the parts of its start apart
  (the request, its trip to the host, the host's first chunk, and the trip
  back to the driver's handling of the first chunk, each in microseconds), before its first audio;
  and
  `on_cancel(wake)`, a default no-op, registers a `CancelWake` to be
  called, from whichever thread cancels, when the utterance is cancelled,
  or at once if it is, for a driver that waits for its synthesizer and so
  has no push at which to see a cancel (the speech manager cancels the
  mixer first, then the job, whose waker it calls).
- `CancelToken` — an utterance's cancellation, signalled rather than
  polled ([verbatim-synth-host](verbatim-synth-host.md), "The protocol"): a flag and the one waker
  a driver registered, under one lock, so `on_cancel` decides whether to
  wake at once by reading the flag in the hold that registers the waker.
  `cancel()` sets the flag and calls the waker once, after unlocking;
  `is_cancelled()` reads the flag; `on_cancel(wake)` registers the waker,
  or calls it at once if the token is already cancelled. The speech
  manager keeps one per job and its sink answers `is_cancelled` and
  `on_cancel` from it; a test's sink can do the same.
- `SpeechSequence` — what a synthesizer is asked to speak: the utterance
  id, the trace id, an optional BCP 47 language, and `items`, a list of
  `SpeechItem::Text`, `SpeechItem::Mark`, `SpeechItem::Pitch` (an
  offset from the configured pitch, `0` to return to it), and
  `SpeechItem::Sound` (a `SoundCue`: the id of the indication it reports,
  the decoded `verbatim_audio::Sound`, and its gain). Plain
  serializable data, so it can cross a process or Wasm boundary unchanged,
  except sounds, which are never serialized: the manager places them in
  the mixer itself and no driver sees one.
  `text` joins the text items, with each sound in its place as `sound:`
  and its indication's id (`sound: spelling-error`), which is what is
  reported as queued, so the control plane and the end-to-end suite see
  sounds like words; `has_text` says whether there is text to speak;
  `has_marks` and `has_pitch_changes` report
  whether any mark or pitch change is present, and
  `split(at_marks, at_pitch)` cuts the sequence into pieces each followed
  by the mark or pitch change that ended it.
- `SpeechItem`, `SynthError`, and `IndexMark`, a place a driver reports: a
  mark of the utterance's (`SpeechMark`) or the place of a sound. A
  synthesizer that takes marks by number or name is given `number`, and
  `from_number` reads it back, a number no mark has being `None`.
- `SettingDescriptor` (`Numeric` with range and steps, `Choice` with option
  pairs, `Toggle`), `SettingId`, `SettingValue`, `SynthId`, `SynthChoice` —
  NVDA's driver-setting model, the source the settings GUI generates its
  controls from. Label fields are Fluent message ids, never display text.
- `Setting`, `SettingLabel` — a driver's setting as the settings dialog
  shows it: `Setting::parse` takes its descriptor and parses its label
  key once, where the speech manager takes the driver's settings, into
  `SettingLabel::Message` for a key that names a message, or
  `Unlabelled` for a key that is empty or names none, logged there once
  as the driver's miss. The setting's fields are private, so only the
  parse pairs a label with its descriptor.
  `Setting::label_text` is the message, or the setting's id.
- `SynthRegistry`, `SynthFactory` — drivers registered by id, built on
  demand, switchable at runtime.
- `SpeechManager` — `new(SpeechManagerConfig)`, which starts the mixer
  and returns the manager with the one `SpeakToken` and the settings
  GUI's `Lane` to the events' source, for the sounds its pages play;
  `speak(token, utterance)`, which returns the `UtteranceId` the
  utterance's milestones and ending are reported under; `settings_host()`;
  and `settle(deadline)`, which cancels speech, as a key does, and waits
  until the synth thread has carried out everything posted before, a
  commit included, for Verbatim's exit. `say_as(token, id, segments,
  (key, trace))` speaks under an id the caller minted, with the caller's
  trace id, as `speak_for_key` does for key press `key`, queued, with no focus validity and no say-all sound: the rewrite's Core names its own utterances, from 1,
  and hears their progress by those ids, while the ids the manager mints
  itself, for `speak`, `speak_for_key` and its earcons, start at 2^63, so
  the two never meet. `speak`, `speak_for_key` and `say_as` take
  `&SpeakToken`, and `play_earcon` and `play_earcon_heard` take
  `&mut SpeakToken`, which holds the speaking
  thread's lane to the mixer's events' source; its fields are private to
  this crate; it is not `Clone` and holds a `PhantomData<Cell<()>>`, so
  it is `Send` but not `Sync` and only the thread that owns it, the
  reducer's in Verbatim, speaks ("Only the reducer speaks",
  `books/dev/src/explanation/architecture.md`, "Standing rules without a number"). The config carries the registry,
  the initial synth, the speech section of the settings as a
  `SpeechSettingsStore`, which moves to the synth thread, the
  `MixerBuilder` speech plays through, not yet started (the manager adds
  the speech source, with the synth thread's `SpeechLane` and the queue
  thread's `SourceControl`, and the events' source, with the token's lane
  and the GUI's, then starts it), the observer (`events`),
  the `ActiveTheme` to start with (`theme`: the configured theme, its
  sounds loaded, so the manager never holds a stand-in), and the queue
  thread's inbox (`inbox`, below).
  `control()` returns a `SpeechControl`.
  `themes()` returns the manager's `ThemeHandle`, holding that theme,
  which the presenter and `play_earcon` read and the settings
  dialog switches.
  `play_earcon(token, earcon, trace)` reports an event at once (`Effect::PlayEarcon`)
  as the active theme says: its sound plays now on the events' own mixer
  source, through the token's lane, mixed over speech and never cancelled
  by it (a progress tone rising with the percentage), and its words, when
  the theme speaks it or its sound is unavailable, are queued as an
  utterance. A sound that finds the lane full, which only a stalled audio
  thread leaves it, is not heard, and is logged.
  `play_earcon_heard(token, earcon, trace)` does the same and returns at once with an
  `EarconHeard`, whose `wait_until(deadline)` waits until the event has
  been heard: its sound plays as an utterance of its own on the events'
  source (`Lane::play_to_end`), which ends when the sound has played to
  its end, or at once when it cannot play, and its words, if any, are
  spoken to their end. Verbatim plays its exit sound this way, on the
  reducer thread, which never waits for the mixer, while the main thread
  waits before it exits. Every ending passes the manager's own waiters on
  its way to the configured observer. `speak`, `speak_for_key` and
  `play_earcon_heard`'s words post through one function: an utterance
  the inbox gives back (the port gone at shutdown, or refused) ends there,
  on the caller's thread, `Failed`, followed by `marks_failed` with its
  marks when it has any, so say-all reads on past it and a waiter for it
  returns at once; it is never reported queued.
- `ssml` — the text the drivers that take SSML are given, one writer for
  all: `strip_embedded(text)` deletes U+0001, which eSpeak NG reads as
  the start of an embedded command (a V and a voice's name after it
  switch the voice), as NVDA's eSpeak NG driver deletes it;
  `escape(text, controls)` deletes it too and escapes the five XML
  characters, passing the other control characters XML 1.0 forbids or
  making each a space (`Controls::Keep` or `Controls::Space`); and
  `ssml(items, controls, pitch_percent)` writes text escaped, each mark a
  `mark` element named by its number, and each pitch change a `prosody`
  element whose percentage the driver's own formula gives.
- `SpeechInbox`, `SpeechInboxTaker` and `QueueItem` — the queue thread's
  inbox (`books/dev/src/explanation/design/ownership.md`):
  every event the queue thread takes, from the manager, `SpeechControl`,
  the settings host, the synth thread and the playback listener, is an
  opaque `QueueItem`, stamped by its poster's `send` line or, from the
  keyboard hook, by its key's number and place
  (`QueueItem::cancel_through`, `QueueItem::toggle_pause`), posted to one
  `Arc<dyn SpeechInbox>`
  (`post(item) -> Result<(), QueueItem>`, never waiting) and taken in
  order by the queue thread's `SpeechInboxTaker` (`take`, waiting). The
  inbox is first in, first out across posters, so a key's cancel and
  every `Speak` keep the one order the fence depends on. Verbatim gives
  it a completion port, whose post takes no lock, since the keyboard
  hook's thread cancels speech through it on every key;
  `channel_inbox()` makes a crossbeam pair, for this crate's tests and
  any pipeline no hook posts to, whose post takes the channel's waker
  lock. Each inbox holds the process's recorder, handed to it at its
  making (`SpeechInbox::recorder()`; `channel_inbox(recorder)`), which
  writes each post's `send` line and the queue thread's `take`.
  `SpeechInbox::is_open()`, which every inbox implements, says
  whether a post given back was refused for now or the queue has gone;
  the channel inbox's is always true, as it cannot see its taker go;
  `QueueItem::cancel_through(key)` and `QueueItem::toggle_pause()` make
  a key press's cancel and Shift's toggle, which the keyboard hook posts
  to the queue's completion port itself;
  `QueueItem::cancels_through()` names the key a key
  press's cancel carries, for a test that reads what was posted, and
  `QueueItem::speaks()` the utterance a `Speak` carries, the subject of
  the app's `SpeechPostRefused` fault point.
- `SpeechControl` — a cheap, cloneable handle for cutting speech off from
  any thread without blocking, which the reducer's effects use:
  `cancel()` cancels current and queued speech and ends a pause;
  `cancel_through(key)` posts a key press's cancel and returns whether the
  inbox took it, and `is_open()` whether a cancel given back may be posted
  again; `toggle_pause()` pauses speech where it is, or resumes it when paused,
  and returns, as `cancel_through` does, whether the inbox took it; `drop_expired(now)` drops focus speech whose `FocusValidity` no
  longer holds for the `FocusNow` given, and `drop_utterances(ids)` the
  utterances named, Core's stale focus speech (see "When speech is cut
  off" below).
- `SpeechSettingsHost` (trait) and `SettingsHost` (implementation) — the
  GUI's live handle (`books/dev/src/explanation/design/ownership.md`): list synthesizers, switch the active one
  (`switch_synthesizer`, which returns at once and hands the outcome to a
  `SwitchDone`, a `Responder` made by `switch_done(callback)` whose drop
  unanswered hands the callback a failed switch, on the synth thread, after the mirror describes
  the new synthesizer; a synthesizer that cannot start, its host's time
  limit passed included, fails the switch and the previous one stays),
  read descriptors and values as the synth thread last read them from
  the driver, `set_setting(id, value, change)` validating against the
  mirror and posting the change numbered `change` (slider drags are
  audible as they happen), `commit` saving what the driver has, and
  `revert` restoring the committed values, each carried out on the synth
  thread in order behind every change and switch posted before it, and
  `answer_to(answered)`, which gives every `SettingsAnswer` to the GUI:
  after a change or a revert the synth thread reads every value back
  from the driver, so a refused or clamped value and a side effect such
  as a voice that resets the rate come back as the driver has them, with
  the number of the latest change applied. Because a switch does not
  block, the settings dialog can be closed while one is under way, which
  NVDA's blocking switch never allows: a `commit` is then carried out
  behind the switch, so it saves the synthesizer the switch ended with,
  and a `revert` after a failed switch restores the previous
  synthesizer's committed values, while after a successful one it
  restores the values the new synthesizer started with
  (`docs/parity/speech-audio.md`, "Settings dialog during a synthesizer
  switch").
- `SpeechSettingsStore` (trait) — the speech section of the settings,
  which the synth thread owns: `saved(synth)`, the values a synthesizer
  starts with, read each time one starts, and `persist(synth, chosen,
  values)`, a commit, with the values read from the driver and whether
  the active synthesizer is the user's choice (one started in place of
  the configured one is not, until one is chosen in the dialog), so this
  crate never reads or writes the settings file; of `verbatim-config` it
  uses the theme types alone.
- `SettingsAnswer` and `SettingsAnswered` — the synth thread's answer,
  every value the driver has and the number of the latest change applied,
  and the callback that takes it.
- `SpeechEvents` — the observability seam, one call per milestone of each
  utterance: `utterance_queued` (with its rendered text), `audio_started`
  (its first frame has played, and whether the device's clock is to
  report it too), `audio_heard` (the device's clock passed
  that frame; a default no-op, for the latency log), `mark_reached` (playback reached an index
  mark; a default no-op), `synthesis_started`, `synthesizer_audio` (the
  driver's first audio), `synth_timing` (the driver's `SynthTiming`, for
  a synthesizer host), and `audio_to_mixer` (its first audio past the
  trimmer; these three are default no-ops, called on the synth thread,
  for the latency log), `utterance_ended` (its one ending, as an
  `UtteranceEnding`), and `sound_played` (an event's sound played at once,
  with its indication, for reporting as `sound:` and its id; a default
  no-op, called on the thread that asked for the earcon), and
  `speech_paused` (speech paused, or resumed, once the mixer has been
  told; a default no-op, called on the queue thread once per change, for
  a toggle and for a cancel that ends a pause), `marks_cancelled` (an
  utterance carrying index marks cut off before playback reached them all,
  by any cancel, an interrupting utterance, a synthesizer switch, expired
  focus speech or a later key press's fence, with every mark it carried)
  and `marks_failed` (the same for one that failed); both default no-ops,
  called on the queue thread once per such utterance and never for one
  with no marks, and always after its `utterance_ended`, including for
  one the mixer ended, whose ending the mixer's thread reports before
  handing it to the queue thread: the queue
  thread keeps the marks of each utterance with marks it has handed on
  until the mixer reports its ending, so that utterance costs one small
  list, and no other speech costs anything). `utterance_queued`, and the ending of an utterance
  cancelled before synthesis, are called on the queue thread; the rest on
  the mixer's delivery thread, so every implementation must be cheap and
  non-blocking.
- `ThemePresenter` — the presentation stage (decision
  D12, [verbatim-config](verbatim-config.md), "Themes"): it flattens each structured utterance to the
  `SpeechSequence` handed to the synthesizer, with `flatten(utterance,
  id)`, on the queue thread when the utterance is accepted, and resolves
  each span through the active theme of a `ThemeHandle`. Content is always spoken: labels,
  values, and text as their text, messages and phrases with values
  through `verbatim-i18n`, a character spoken on its own
  (`SegmentContent::Character`) by its name from the character table of
  the segment's language ("comma"), or, with no name, as itself; a
  character description by the table's description, falling back to the
  character; and an index mark (`SegmentContent::Mark`) as a mark item
  where it stands, which is how the reducer's marks reach the mixer, which
  reports them as they are played (`SpeechEvents::mark_reached`; the shell
  posts each to Core as `SpeechProgress::Mark`). A span that is an
  indication (`verbatim_config::Indication::of_segment`: roles, states,
  descriptions, shortcuts, positions, levels, formatting, "blank",
  skipped lines) is reported as the theme says: nothing for off; its
  words for speech (roles and states through `verbatim-i18n`, positions
  as "2 of 5" and nothing without a set size, levels as "level 3",
  formatting as "spelling error" and "out of spelling error"); a sound
  item where the span stands for sound; the sound item and then the words
  for both. An error's or a link's sound marks where it starts, not where
  it ends. A
  span with nothing to say (a state never announced) plays nothing
  either. An indication set to sound alone whose sound is unavailable is
  spoken instead, and so is one whose sound plays when
  `ThemeOptions::speak_sounded_indications` is on. In an utterance say-all
  reads (`Utterance::say_all`) with `ThemeOptions::sounds_during_say_all`
  off, no indication plays its sound, so one set to sound alone is spoken
  instead. Replacement words
  replace a role's or state's name, and come before what carries content
  of its own (a description, a position, a font); a voice style with a
  pitch change speaks the words between two pitch items. A capital letter
  spoken on its own (a spelled capital, a capital character with no name,
  a capital's description; a capital by `verbatim_text::is_capital`,
  judged and spoken in composed form, so "E" with a combining acute is
  "É") follows the `capital` indication: raised in
  pitch by `CAPITAL_PITCH_OFFSET` when spoken, after its tone when it
  plays one, and as it is when off. A sound's gain is the theme's, the
  indication's, and the sound volume multiplied. With the built-in default
  theme and no sounds loaded, speech is plain NVDA-style speech.
  Utterances still carry their source node's role and screen rectangle
  for the positional sound phase.
- `ActiveTheme` and `ThemeHandle` — a theme ready to present with, and a
  cloneable, switchable handle on the active one. `ActiveTheme::new(theme,
  sound_file, options)` resolves every indication against the default
  theme, takes each sound file the theme names from `sound_file` (a file
  name to its decoded sound, which the shell finds through
  `verbatim-config`'s `LoadedTheme::sound_path` and decodes with
  `Sound::from_wav_file` over its `FilesApi`), generates its tones, and reports and logs
  each sound that is missing or cannot be decoded (`problems`);
  `with_options` changes the settings that go with it, keeping its
  sounds; `reported` gives the details it reports, from which Core
  chooses what its reads fetch. There is no default: a handle always
  holds a theme made by `new`. `ThemeHandle::get`, `set`, and `set_options` read and switch it; a switch applies to the
  next utterance presented.

- `hosting` (a public module) — the synthesizer host protocol (decision
  D18), the `SynthDriver` contract made into messages so a host process
  runs any driver unchanged. `ToHost` is what the hosted driver sends: `Speak(sequence)`,
  `Cancel(utterance_id)`, and `SetSetting { id, value }`. `FromHost` is
  what a host sends: `Ready(HostDescription)` first, or `Unavailable(reason)`
  before exiting; then, for each utterance, every message naming it:
  `FirstAudio(utterance, HostTiming)` just before its first audio (when
  the host read the request and when it wrote this, on the clock every
  process shares, `hosting::now_us()`, and how long it took from reading
  the request to the first chunk, any wait behind an utterance still
  ending included), `Pcm(utterance, format, samples)`,
  `Mark(utterance, mark)`, and `Done(utterance)` or
  `Failed(utterance, reason)`; and `SettingApplied(refusal)` for each
  setting. `FromHost::utterance()` names a message's utterance and
  `ends_utterance()` says whether it is `Done` or `Failed`, which is how
  the hosted driver drops a cancelled utterance's last frames. `HostDescription` carries the display name,
  `places_marks`, `changes_pitch`, the setting descriptors, and their
  current values.
  Each message is one frame of the transport
  (`verbatim_process::transport`, in a Windows crate, so not here), and
  this module gives its parts: `encode_to_host` and `decode_to_host`
  serve the Core-to-host direction, a JSON body alone;
  `put_from_host` writes a message from a host through a `Framing`, the
  transport's two ways of putting a frame together, a body alone or a
  body then a raw section, so that a `Pcm` frame cannot be written
  without its samples; `put_pcm` writes a `Pcm` frame straight from a
  slice of samples, the samples as its raw section; and
  `decode_from_host(body, raw)` reads a message from its body and raw
  section. `synth_ids` holds the ids of the hosted synthesizers, which
  Core registers and the host builds by: `ESPEAK` (`espeak`) and
  `ONECORE` (`onecore`). The host process is
  [verbatim-synth-host](verbatim-synth-host.md),
  and its Core-side driver is
  [verbatim-synth-hosted](verbatim-synth-hosted.md).

Implementation notes, `SpeechManager`: two dedicated threads, plus the
mixer's audio and delivery threads that play what they produce and
report it. The queue thread owns the priority lanes — `Interrupt`
cancels current and queued speech, `Next` jumps ahead of `Queued` — and
dispatches one job at a time, synchronized by a finished handshake from
the synth thread. The synth thread owns the active driver and is where
`SynthDriver::speak` blocks, writing into the speech source's
`SpeechLane`. Setting changes, commits, reverts and synth switches travel
to the synth thread as commands, in order. The synth thread owns the
speech section of the settings, the committed values and whether the
active synthesizer is the user's choice, and alone writes the mirror of
descriptors and values that `SettingsHost` reads, so GUI reads never hop
threads. After each utterance, the driver's values are read and written
into the mirror when they differ from it, as a hosted driver's do when a
new host refuses one, so the settings dialog shows what the driver uses. A commit reads every value from the driver and saves them, as
NVDA saves the driver's own values; a switch that succeeds makes the new
synthesizer the user's choice, with its values as it started as the
committed ones. The active synthesizer's name is the registry's, which
verbatim.exe builds in the user's language: a driver has no name of its
own, and one whose id is not registered fails its start or switch. The
synth thread builds the mirror from the first synthesizer it starts and
hands it back at startup, so the mirror always describes a running
synthesizer.

Starting a synthesizer, at startup or on a switch, builds it from the
registry and then applies its saved values, read from the
`SpeechSettingsStore` at that moment so a switch sees values committed
since startup. Values are applied in the driver's descriptor order, voice first,
each checked against its descriptor and then set. At startup, when the
initial synthesizer cannot be built, the manager tries every other
registered synthesizer in registration order (the app registers eSpeak
NG first) and logs which one it used; `new` fails only when none starts.
This is NVDA's model; the behaviour and its differences are in
`docs/parity/speech-audio.md`, "Speech settings model".

Endings (decision D17). Every utterance `speak` accepts ends exactly once,
reported through `SpeechEvents::utterance_ended`. Until the queue thread
hands an utterance to the synth thread, the queue thread owns its ending:
an utterance cleared from a lane is reported cancelled there. It hands a
job on under the speech source's cancel generation, and from then on the
mixer owns the ending: the synth thread registers every job it takes
under that generation, a job cancelled before it started too, and the
mixer reports it completed when the device has played the last frame,
cancelled when the generation has been raised since, or failed when
synthesis fails (the synth thread calls `SpeechLane::fail`) or the audio
device fails. The mixer's playback events become `SpeechEvents` calls in
a listener the manager installs on its source, which runs on the mixer's
delivery thread with the time the audio thread read.

Cancellation is per utterance. Each job carries its own cancellation flag,
which the pipeline's sink checks on every `push_pcm`. Cancelling
everything (an `Interrupt`, `SpeechControl::cancel`, speech arriving
while paused, a synth switch, or shutdown) reports every lane entry
cancelled, raises the speech source's cancel generation
(`SourceControl::cancel`), which ends every utterance the mixer holds as
cancelled and discards its unplayed audio, and then sets the in-flight
job's flag. The order is the mixer's ordering rule
([verbatim-audio](verbatim-audio.md), "Ordering rules"), which makes a
cancel exact. The lane refuses further
audio for an utterance registered before the raise, so a driver still
running gets `Break` on its next push even if its flag was not yet seen.
Utterances handed on after the cancellation, under the raised
generation, are unaffected.

When speech is cut off (`docs/parity/focus-events.md`, "When speech is cut off, and
cancellation of expired focus speech"). Besides an `Interrupt` utterance,
three things end speech early, all carried to the queue thread as events:

- A key press's cancel (`QueueItem::cancel_through`), which every key press posts with its
  number (`verbatim_model::KeySeq`), cancels everything as above, at once, and fences
  off speech an earlier key press caused that reaches the queue thread
  after it: `SpeechManager::speak_for_key`, given that earlier press's
  number, which Core stamped on it, ends such an utterance cancelled, announced as queued and ended
  together, unspoken, exactly as if it had come before the cancel. A
  press cancels from the hook thread while the press before it may still
  be on its way to the reducer; NVDA runs a key's cancel in order behind
  the earlier keys' scripts, and the fence keeps that order without making
  the cancel wait. `SpeechControl::cancel` cancels the same way with no
  fence, for the reducer's own stops.
- `SpeechControl::drop_utterances(ids)`, the rewrite's Core's
  `DropStaleSpeech`, drops the utterances it names wherever the queue
  thread still holds them: one waiting in a lane ends cancelled, unspoken,
  and when one has been handed on, everything handed on is stopped, as
  for expired focus speech below. An id it no longer holds is ignored.
- `SpeechControl::drop_expired`, which every focus change calls, drops
  expired focus speech, judged as NVDA judges it. The queue thread
  remembers the validity of every utterance it has handed on whose ending
  the mixer has not reported yet. When any of those no longer holds,
  everything handed on is stopped (the raised generation and the
  in-flight job's flag): audio cannot be taken out of the middle of the
  mixer's buffer, so speech handed on after the expired utterance is
  stopped too, which NVDA keeps. Waiting speech is not judged then: the
  queue thread keeps the latest `FocusNow`, and `pump` checks each waiting
  utterance against it when its turn comes, reporting one that no longer
  holds cancelled and moving on, so valid speech queued ahead of expired
  speech is still heard. Utterances without a validity never expire.
- Pausing. Shift's toggle (`QueueItem::toggle_pause`) pauses the
  manager's mixer source (`SourceControl::pause`), which holds its audio and
  playback events where they are; calling it again resumes. Any cancel ends
  the pause, and an utterance arriving while paused cancels what was paused
  first, as NVDA does, since the key press that would otherwise come first
  would have cancelled it. Each pause and resume is reported through
  `SpeechEvents::speech_paused` once applied.

Silence trimming (`trim.rs`). Every driver's PCM passes through a trimmer
before reaching the mixer. Quiet frames (every sample within 64 of zero,
about -54 dBFS) before the first audible frame are dropped, so the first
word is not delayed; everything after it is passed on, so pauses between
words and the synthesizer's own trailing audio play as it made them, as
NVDA trims only leading silence (`docs/nvda/audio.md`). With eSpeak NG an
utterance's trailing silence is only the tail of its last sound, a few
milliseconds, since neither NVDA nor Verbatim asks it for the last
clause's pause. A mark reached during the leading silence is placed
before the first audio.

Sounds in the speech stream (decision D17). Before a job is synthesized,
each sound item is replaced by the mark of its place
(`IndexMark::Sound`); the mark fallback below treats it like
any mark, so the sound keeps its exact place
whatever the driver does with marks. When such a mark arrives at the
sink, it is placed in the mixer as a sound of the utterance
(`SpeechLane::sound`) instead of as a mark, so it starts when playback reaches
it, plays on over the speech that follows, and is dropped or stopped with
the utterance; it is never reported as a mark. A piece of a sequence with
no text, such as a sound with no words, is not given to the driver: its
marks and sounds are placed where it stands. `tests/sounds.rs` checks
that a sound plays between the words around it, the second word mixed
under it and none of that word after it, without the synthesizer
seeing it, and that an event with no sound to play is spoken.

Mark fallback. When the active driver's `places_marks` is `false` and the
sequence has marks, the synth thread splits it at them with `split` and
speaks the pieces one after another into the same utterance, placing each
mark after the piece it ended. Every mark is then exact at the cost of a
synthesis boundary at each mark. No built-in driver needs it: OneCore and
eSpeak NG place marks themselves.

Pitch changes. `ThemePresenter` renders a `SegmentContent::SpelledCapital`,
and a capital letter spoken as a character or by its description,
as a pitch change of `CAPITAL_PITCH_OFFSET` (30, NVDA's default), the
letter, and a return to the configured pitch. A driver whose
`changes_pitch` is `true` (eSpeak NG and OneCore) is given the sequence
with its pitch changes and speaks them within one synthesis, as NVDA's
drivers do. For any other, a sequence holding one is split at it (and at
marks too, when the driver cannot place them), and between pieces the
synth thread sets the driver's own `pitch` setting to the value it had
when the job began plus the offset, limited to 0 to 100; after the job,
however it ended, the pitch is put back. That can leave a short pause
around the capital. A driver with neither has the pitch changes removed.

Host message frames (`hosting.rs`). Each message is one frame of the
transport, whose header, raw section and 32 MB limit are
`verbatim_process::transport`'s ([verbatim-process](verbatim-process.md)). Every body is JSON, serde's encoding of the message. A PCM frame's
body is `{"Pcm":{"utterance":7,"sample_rate":22050,"channels":1,"samples":[0,2646]}}`,
the last its samples' place in the frame's raw section, which they fill,
as little-endian `i16`s, since a synthesizer streams far more audio than
anything else and JSON would multiply its size; no other message has a
raw section. A body that is not a message, a PCM frame with no raw
section, with samples that are not its whole raw section or that end
inside a sample, and any other message with a raw section, are
`InvalidData`.
`Cancel` names the utterance it cancels, so a cancel that crosses that
utterance's `Done` on the pipe cannot cancel the next utterance. Unit
tests encode and decode every message of both directions, check a PCM
frame's exact body and raw section, and refuse each malformed PCM frame.
