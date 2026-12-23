# The speech reducer

The design for the speech reducer, in [the product phase](../roadmap/speech-reducer.md) ("Speech and audio"). It replaces today's speech pipeline (`crates/verbatim-speech/src/manager.rs`: a queue thread and a synth thread sharing locks, per-priority lanes that can speak at once, and stale focus speech judged at each utterance's turn) with one reducer and no shared locks, as [ADR 0007](../../books/dev/src/reference/adr/0007-the-rewrite.md) ("The speech reducer") decided. Who owns, applies and saves the speech settings is [the settings design](settings-owner.md), "The apply step"; what a panic does is [containment](containment.md), section 1.5. Nothing here is built.

Terms used here:

- **Speech reducer**: the reducer, on its own thread in Core's process, that owns everything said from Core's `Say` to the audio thread, and the running synthesizer's applied settings.
- **Utterance**: one `Say` of Core's, named by the `UtteranceId` Core minted, carrying the speech sequence Core's shell rendered.
- **Handed on**: written to the synthesizer host and registered in the speech lane. Several utterances can be handed on at once; the first is the one playing.
- **Output generation**: the number the speech reducer gives each handing-on of an utterance, or of its rest after a mark. The host's requests and frames and the speech lane's registrations and events are keyed by it, so an event of an earlier handing-on is told apart and dropped.
- **Lowest live generation**: the number below which the speech lane plays nothing; raising it stops every utterance handed on under a lower number.
- **Requeue**: taking every handed-on utterance back to the front of its queue, each from its last mark reached, with the audio already handed on stopped.
- **Latest key**: the newest key press whose cancel the speech reducer has taken.
- **Host**: a synthesizer host process, `verbatim-synth-host.exe` until the extensions phase, launched by Core's shell for the speech reducer.

## The speech boundary in Core's process

- The speech reducer runs on its own thread in Core's process, with no shared locks, and its own audio thread. Core's shell posts it `Say`, `ApplySpeech`, `ChangeSpeechSetting`, `StopAllSpeech` and `DropStaleSpeech`; it posts Core `SpeechProgress { Mark { utterance, mark }, Ended { utterance } }` and `SpeechApplied`, inputs of Core's reducer. Core owns every setting and takes a value as in effect, and saves it, only once applied ([the settings design](settings-owner.md), "The apply step").
- It carries no busy stamp; the build measures how often an audio driver's call stalls the audio thread, and a watch is designed only if it does ([ADR 0010](../../books/dev/src/reference/adr/0010-the-guardian.md)). A panic on it or the audio thread is a panic in Core, which restarts Core. At `Synth::Failed` it posts Core `NoSpeech`, and Core exits with `CoreEnd::NoSpeech`.
- Synthesizers are extensions in hosts launched by Core's shell: the reducer posts `Launch`, `ClosePipe` and `EndChild` for its own numbers to Core's shell thread, which posts back `Launched`, `LaunchFailed` and `Exited`. Until the extensions phase, today's `verbatim-synth-host` is launched this way.

## 1. Scope

From the product phase's "Speech and audio" list: the speech reducer, one record per utterance and one way to stop speech; the audio device's containment (section 8); handing on again the still-valid utterances when one handed on has expired; the interrupting priority that resumes; dropping stale focus speech at each commit; and the start and exit sounds the skeleton requires of the shell (section 7). Left to their own items: the long utterance's piece size and OneCore's first activation, from measurements; the audio stream kept awake; the earcon re-mix; device choice; ducking, which waits for UIAccess; the speech-text stage for translators; and Remote's speech.

## 2. Threads

- **The speech reducer** runs at `Highest` priority, as the threads that move messages do (Claude, 2026-12-08). It waits on its own completion port, a `RootPort` (`crates/verbatim-process/src/link/root_port.rs`), which carries its inbox and the read ends of its hosts' pipes. Every call it makes returns at once or is posted elsewhere; it reads no file after its start. Reason: the hook's cancel must take effect at once.
- **It reads its hosts' pipes itself.** Reason: it issues a host's next read only once the lane has taken the last frame, so pacing needs no token between threads, and a host's frames and its pipe's end arrive in one order on one port.
- **The audio thread**, `verbatim-audio`, owns the mixer and the device, as today ([verbatim-audio](../../crates/verbatim-audio/src/lib.rs)). It alone calls the audio client and may stall in it; its calls and waits are timed.
- **The device-events thread**, today's `verbatim-audio-events`, takes the audio thread's outbound ring. It posts the speech reducer the events of section 9 and nothing else; it logs the device's state and answers a sound's reply itself.
- **Core's thread** renders each `Say` into a speech sequence with the theme as Core's shell executes the effect, and posts sounds outside an utterance straight to the mixer's sounds lane (section 7). A theme's files are loaded by a worker of Core's shell.
- **Others post to its inbox without waiting**: Core's shell (Core's effects, and a host's `Launched`, `LaunchFailed` and `Exited`), the hook thread through `KeyPorts` (a press's cancel and Shift's pause), the GUI thread (`Describe`), and the control plane's thread (`Latency`).

The reducer's state is one value with a `NotSend` marker, made on its thread.

## 3. Messages

| From | Item | What it does |
|---|---|---|
| Core's shell | `Say { utterance, latest_key, priority, sequence, path }` | queues or drops an utterance (section 4) |
| Core's shell | `ApplySpeech { values, asked }` | applies the stack's speech values, or a chosen synthesizer ([the settings design](settings-owner.md), "Speech") |
| Core's shell | `ChangeSpeechSetting { setting, change, from }` | the one path that changes a speech setting's value, for the ring's keys and the dialog's controls alike (section 7) |
| Core's shell | `SelectSpeechSetting { step, utterance, latest_key }` | moves the settings ring and speaks the setting |
| Core's shell | `StopAllSpeech` | stops everything held |
| Core's shell | `DropStaleSpeech(Vec<UtteranceId>)` | stops the named utterances it still holds (section 4) |
| Core's shell | `Launched`, `LaunchFailed`, `Exited` for its host numbers | moves a host's link (section 7) |
| A host's pipe, on the reducer's port | each `FromHost` frame, and the read's end | a host's audio, marks and answers (section 6) |
| Hook, by `KeyPorts` | `Pressed(KeySeq)` | a press's cancel: stops everything held and moves the latest key |
| Hook, by `KeyPorts` | `TogglePause` | Shift alone: pauses or resumes |
| Device-events thread | `Played { generation, event, at }` and `Writable` | section 9 |
| GUI thread | `Describe` with its `Responder` | the running synthesizer's descriptors, for the settings dialog |
| Control plane | `Latency(Reply)` | answered from its records ([ADR 0011](../../books/dev/src/reference/adr/0011-logging-and-latency.md)) |

| To | Item |
|---|---|
| Core's reducer | `SpeechProgress::Mark { utterance, mark, reached }`, `SpeechProgress::Ended { utterance }`, `SpeechApplied` through each request's `Responder<Applied>`, and `NoSpeech(tried)` |
| Core's shell thread | `Launch`, `ClosePipe` and `EndChild` for its host numbers |
| A host | `Speak { generation, sequence }`, `Cancel(generation)`, `SetSetting { id, value }` |
| The audio thread | registrations, frames, marks, finishes and failures of an output generation, through the `SpeechLane`; stopping and pausing through the `SourceControl` |
| The control plane | `Speech`, `SpeechStarted` and `SpeechEnded`, as today, posted to its thread |

- **The host's protocol is keyed by output generation**, where today every request and frame names an `UtteranceId` (`crates/verbatim-speech/src/hosting.rs`), so a resumed utterance's frames are never confused with its stopped earlier handing-on. The pipe is inside Verbatim's own two binaries until the extensions phase types it.
- **A refused post.** An item goes on a `RootPort` inbox's channel first and the wake after, so a refused wake leaves it for the receiver's next wake; only a dropped port gives it back (`Inbox::send`, `ReadSet::serve` in `crates/verbatim-process/src/link/`). A `Say` whose wake was refused is taken at the next wake and gets its one `Ended` then.

## 4. Order, priorities and handing on

The rules, each NVDA's unless marked:

- **Three queues by priority**, `Normal`, `Next` and `Now` (`nvda/source/speech/priorities.py` 10 to 32). The next utterance handed on is the front of the highest non-empty queue (`nvda/source/speech/manager.py` 438 to 446).
- **Handing on ahead of playback.** An utterance is handed on as soon as the host owes no `Speak`, so the next is synthesized while the one before plays, as today (Claude, 2026-12-08). The handed-on utterances are one list in handed-on order, bounded by the lane's room. NVDA hands on at the last one's end index (`manager.py` 698 to 715), so its gap between utterances includes the synthesizer's start; Verbatim's does not.
- **`Now` interrupts.** A `Now` arriving while the `Now` queue is empty and the playing utterance is of a lower priority requeues every handed-on utterance and hands on the `Now`; a `Now` behind another `Now` waits (`manager.py` 288 to 290). A `Next` never interrupts.
- **Requeue** is one function, used by the `Now` interrupt, by `DropStaleSpeech` naming a handed-on utterance, by a host's end and by the device's format change. It raises the lowest live generation past every handed-on generation, writes `Cancel` for each the host still owes, and puts each handed-on utterance back at the front of its queue, in handed-on order, from `FromMark::Start` or `FromMark::After(mark)`, the last mark reached (`manager.py` 404 to 411). Resumption is a queue entry, not a separate record (Claude, 2026-12-08).
- **A resumed utterance starts with the voice in force at its mark**: its sequence begins with the parameter commands (language, rate, pitch, volume, inflection) read from the sequence before the mark, computed at handing on, as NVDA's `_buildNextUtterance` (`manager.py` 452 to 456).
- **Stale speech.** `DropStaleSpeech` ends the named utterances waiting in a queue and, if it names a handed-on one, requeues the handed-on list, ending the named ones and keeping the rest, so a valid say-all chunk handed on behind a stale one is never stopped or spoken twice. Names no longer held have ended already and are ignored. Whether Core sends it follows NVDA's `cancelExpiredFocusSpeech` key, on by default, which the speech reducer never reads.
- **The latest key.** A `Say` whose `latest_key` is older than the latest key is dropped as it arrives, with `Ended`, unheard; any press that moves the latest key also stops everything held, so nothing held is older. Reason: the hook posts a press's cancel to this inbox before it reports the press to Core, so a `Say` said after a press always follows its cancel ([Keyboard input](../nvda/input.md), "What a key press does to speech"). A settings change older than the latest key is applied and its words dropped, as NVDA runs both scripts of two fast presses and stops only the first one's words (`nvda/source/globalCommands.py` 538 to 544).
- **Stopping** ends every utterance it names with `Ended` at once: those waiting are removed; the handed-on ones are stopped by raising the lowest live generation and writing `Cancel`. `StopAllSpeech` and a press stop everything held (`nvda/source/speech/speech.py` 217 to 233, `manager.py` 768 to 773). No stopping touches a sound outside an utterance.
- **Pause.** Shift alone pauses the playing utterance, its audio and playback events held (`SourceControl::pause`), and resumes it (`speech.py` 236 to 240). Stopping ends the pause. A `Say`, or a settings change with words, arriving while paused stops everything first (`speech.py` 1159 to 1160). With nothing handed on, Shift does nothing, which a listener cannot tell from NVDA's paused silence.

## 5. Marks and endings

- Each mark is posted to Core as playback reaches it, with the audio thread's time: `SpeechProgress::Mark { utterance, mark, reached }`. A voice can skip a mark; Core runs every job up to the mark posted, as NVDA's `_handleIndex` (`manager.py` 672 to 680).
- **Every utterance gets exactly one `Ended`**, posted as it stops being held: stopped, dropped by the latest key, completed or failed.
- **Played to its end**, an utterance posts its last mark if unreached, then `Ended` (`manager.py` 293 to 322).
- **A failed utterance** (the host's `Failed`, or a second host end while it was handed on) ends as a stopped one does, with `Ended` alone, so say-all goes no further, as NVDA's say-all moves on only from index callbacks. Core needs nothing new: `Ended` forgets the jobs at its unreached marks (`Utterances::ended`, `crates/verbatim-core-rewrite/src/machinery/speech.rs`), and say-all stays running until a key or `StopAllSpeech` (`crates/verbatim-core-rewrite/src/features/say_all.rs`).
- A stopped utterance posts no further mark.
- **`SpeechStarted`** is posted once per utterance, at its first audio, so the control protocol is unchanged.
- Events of an output generation below the lowest live generation are late, and dropped.

## 6. Feeding the audio thread

- An utterance is registered in the speech lane under its output generation, then written to the host as `Speak`. Each `Pcm` frame is converted and offered to the lane; each `Mark` and each sound inside the utterance is placed at the end of the audio written so far; at `Done` the generation is finished. Leading silence is trimmed before the first write (`crates/verbatim-speech/src/trim.rs`).
- **The lane never makes the reducer wait.** `SpeechLane::offer` (planned, in place of the blocking `write`) takes what fits and hands back the rest. A frame that does not fit is held in the host's link and no next read is issued, so the host's next write waits and its synthesizer pauses in its own push, the pipe buffer being 4096 bytes ([verbatim-synth-hosted](../../crates/verbatim-synth-hosted/src/lib.rs), "Backpressure crosses the process boundary").
- **Freed space comes as a playback event.** The audio thread pushes one `Writable` record when a pass first leaves at most half full a speech lane that an earlier pass saw full; the reducer offers the held frame again and issues the next read (Claude, 2026-12-08). A `Writable` with no frame held is dropped.
- **Late frames.** A frame of a generation the host owes as stopped (`Owed::Drain`) is dropped until its `Done`; a frame is never seen after its host's end, since both arrive in pipe order.
- The lowest live generation is the mixer's cancel generation made one number with the output generation: `SourceControl::stop_below(generation)` (planned) (Claude, 2026-12-08).

## 7. Hosts, settings, rendering and sounds

### Hosts

- `Synth` is `Starting(Attempt)`, `Running(Running)`, `Switching { running, to, asked }` or `Failed { tried }`. A start tries the configured synthesizer, then eSpeak NG, then OneCore, each bounded from its `Launch`, since a launch can stick in `CreateProcess`, until its saved settings are applied: as Core starts, all but the last share `SYNTHS_START_LIMIT` and the last has `LAST_SYNTH_START_LIMIT`, as today (`start_first_available`, `crates/verbatim-speech/src/manager/synth.rs`); later, `HANG_TIMEOUT`.
- **An attempt's link** is `Launching { number, deadline }` or `Awaiting { open, deadline }`; `Ready` makes `Running` with an `Up` link. `open` is the host's open pipe, discharged only by `ClosePipe`, Core's `Open` reused (`crates/verbatim-core-rewrite/src/machinery/links/open.rs`).
- **At each `Ready`** the reducer writes `SetSetting` before the first `Speak`: to a restarted host, the values its predecessor had applied; to a first host or a switch's, the values of the last `ApplySpeech`.
- **An ended host** waits in `ending` as `Ending::Closing { deadline }` until its `Exited`; at the deadline the reducer posts `EndChild`, and a second deadline drops it with a defect log, as Core's children's `Ending` does. A `Launched` for a number in `ending` is closed at once.
- **The hang judge counts only time the host owes something and the reducer is not holding its frame.** An `Up` link's read is `Pending { since }` or `Held(frame)`; `since` is the later of the read's issue and the first request written to a host that owed nothing. A host is hung when it owes something, its read is `Pending`, and `HANG_TIMEOUT` has passed since `since`; while a frame is held (paused, no device, playback behind) no clock runs, as today (`crates/verbatim-synth-hosted/src/lib.rs`).
- **A host's end** while `Up`, at its read's end or a failed write, requeues and starts the same synthesizer again. A requeued utterance is handed on once more from its last mark; one handed on a second time when a host ends fails (section 5), as today's hosted synthesizer resends once. A host that keeps ending is the extensions phase's backoff.
- **A switch**, an `ApplySpeech` whose synthesizer differs (the user's `Choice` or a profile's `Stack`), stops everything held, as NVDA's profile switch to another synthesizer cancels speech first (`nvda/source/synthDriverHandler.py` 592 to 599), then starts the new host while the old one runs. At the new host's `Ready` the old one is closed and the request answered. A `Choice` tries only the synthesizer asked for, the old one staying if it cannot start; a `Stack` goes on to eSpeak NG and OneCore. A second switch before `Ready` replaces the first, whose attempt goes to `ending`. The old host's end during `Switching` makes the attempt the start.

### Settings

- The speech reducer holds the running host's settings, each its descriptor from `Ready`, in display order, with what was applied: `Accepted(T)`, `Refused { wanted, kept }` or `Unsupported`, from the host's `SettingApplied` answers. Core holds the values wanted and saves them ([the settings design](settings-owner.md), "The apply step", which gives the requests, their answers and their order before `Ready`).
- **One path changes a value**: `ChangeSpeechSetting { setting, change, from }`, for the ring's keys and the dialog's controls, as NVDA's ring and its dialog's slider both set the synthesizer's attribute (`nvda/source/synthSettingsRing.py` 63 to 64; `nvda/source/gui/settingsDialogs.py` 1316 to 1330). `setting` is `Selected`, the ring's, or `Named(SettingId)`; `change` is `Step { by, large }` or `To(value)`, clamped to the descriptor's bounds; `from` is `Key { utterance, latest_key }` or `Dialog`. A key's change speaks the setting's name and value, or NVDA's "no settings" message (`globalCommands.py` 538 to 544), as Core's utterance at `Normal` priority with its one `Ended`.
- **The ring's position** is the reducer's: `Selection::{NoSettings, At(SettingIndex)}` over the running host's settings, made again at each `Ready`, as NVDA rebuilds its ring from the synthesizer's supported settings. `SelectSpeechSetting` moves it and speaks the new setting, NVDA's `script_nextSynthSetting` (`globalCommands.py` 592 to 601). Reason: the position indexes settings only the reducer holds.
- **`Describe`** answers the dialog with the running synthesizer's descriptors in display order, as NVDA's panel builds its controls (`settingsDialogs.py` 1423 to 1460); the dialog reads only what answers carry.

### Rendering in Core's shell

- **Core's shell renders a `Say`**, as built: `Renderer` (`crates/verbatim-speech/src/render.rs`), which the replay runs too. NVDA builds the spoken sequence, role and state labels included, before its speech manager sees it (`nvda/source/speech/speech.py` 2013 and 1233). So it runs on Core's thread as Core's shell executes `Effect::Say`, and what is handed to speech carries the rendered sequence, sounds inside the utterance included (Claude, 2026-12-08). Reason: Core owns the theme choice and the details it reports, so the speech reducer neither copies the choice nor reads files. The cost is one lookup per segment, with no call, file read, lock or wake.
- **A theme change** is `Work(LoadTheme)` on a worker of Core's shell. Core's shell installs the loaded theme (`Renderer::switch`) as it hands the `Worked` answer to Core's reducer, which commits the choice in the same step, so every later `Say` is rendered with it and none before. A theme that cannot be loaded leaves the last one, logged.

### Sounds outside an utterance

- They go from Core's shell straight to the mixer's sounds lane, each by the one right to play it that `Renderer::event` makes as it writes its line, never through the speech reducer, so no stopping of speech touches them: the start sound as Core starts, before the focus is spoken; the exit sound; Core's earcons; and the theme page's previews. Where the theme gives words for an earcon, Core says them as an ordinary `Say`.
- The exit sound is played with a reply, answered by the device-events thread when the sound is played or unplayable; Core's shell's exit waits for it within the guardian's clean-exit wait, and the reply's drop answers "not heard".

## 8. The device

- **Lost mid-utterance**, the mixer rewinds to what had played and reopens on the system's notice, as today. In the same format playback goes on; in another, the mixer reports the playing generation `Unplayable` and the reducer requeues, so the sentence is heard again from its last mark (Claude, 2026-12-08).
- **No device, or none the mixer can hold** (none present, the default held in exclusive mode, or a format `fits` refuses): the mixer holds every source, playing nothing, until a device it can open arrives, in place of today's real-time silence fallback, which made speech look heard (`crates/verbatim-audio/src/fallback.rs`). Marks wait, so say-all waits; a key still stops speech. The speech reducer is not told.
- **The device's state**, `Unavailable` with its reason (`Absent`, `Exclusive`, `Refused(format)`, `Failed(error)`) or `Playing`, is reported by the audio thread through its ring; the device-events thread logs each change and keeps it for the control plane's state.
- Under `VERBATIM_TEST_AUDIO=null` the silent device is the device, read at the reducer's start.

## 9. What the audio side tells the speech reducer

| Event | What reads it |
|---|---|
| `Played::Started` | the utterance's first audio across its handings-on: `SpeechStarted` once and the latency record's first-audio stage |
| `Played::Heard` | the latency record's heard stage only, kept in the speech reducer by Dickson's ruling (2026-12-07) |
| `Played::Mark` | the mark posted to Core and the utterance's `resume_at` |
| `Played::Finished` | the utterance completed, its last mark and `Ended` posted, the next handed on |
| `Played::Unplayable` | requeue after the device's format change |
| `Writable` | the held frame offered again and the next read issued |

The device's state, a sound's end, underruns, the format and a stopped generation's ending never reach the reducer: the device-events thread and the control plane read them from the audio side.

## 10. Speech in each sequence this design changes

NVDA's speech is the same unless stated.

1. **A press racing an utterance's end.** "OK button" plays its last frame as Down Arrow is pressed. Either `Finished` is taken first and "OK button" completes, or the press stops it and its `Finished` is dropped as late; either way it is heard to its end or within one mixer pass of it, Core gets one `Ended`, and the list item is spoken next.
2. **A press before its predecessor's `Say` arrives.** Down Arrow (press 5) moves to "Apples"; press 6's cancel arrives before the `Say` of "Apples", which is dropped with `Ended`; only "Bananas" is heard.
3. **Focus A, then B, then A before A's first announcement plays.** B's commit drops A's first announcement, A's second commit drops B's; A is heard once. NVDA finds A's first announcement valid again and speaks it; the difference is approved ([the focus parity entry](../parity/focus-events.md), "When speech is cut off").
4. **The focus moves while its announcement plays.** "Name edit" plays; the move to "Password edit" sends `DropStaleSpeech([name])`; the reducer requeues, ending "Name edit", and "Password edit" is heard (`manager.py` 565 to 580).
5. **A stale utterance ahead of a valid say-all chunk.** "Saved" plays with "Chapter two" handed on behind it; Core drops "Saved"; "Chapter two" is requeued from its start under a new generation and heard once, whole.
6. **`DropStaleSpeech` naming an utterance already ended** does nothing.
7. **A `Now` during say-all.** The French chunk "Le monde est grand. Il fait beau." has reached its mark at "Il", the next chunk handed on behind it. "Download complete" requeues both and is heard; "Il fait beau." resumes in French, then the next chunk (`manager.py` 404 to 411, 452 to 456).
8. **A profile switch during say-all.** Core applies the say-all profile's stack before the first chunk's `Say`, so the chunk is heard at its rate; a different synthesizer stops what is held and the chunk waits for the new host's `Ready`. The stack ends with the last chunk's end mark, so that chunk is heard whole first (`nvda/source/speech/sayAll.py` 394 to 407).
9. **The device lost mid-utterance.** "Downloads folder" continues on the speakers in the same format, is heard again whole in another, and with no device nothing is heard until one arrives, the log saying why.
10. **A host crash mid-utterance.** "Line 3 of the document" is requeued, the host restarted with the settings in force, and the line heard from its last mark; a second crash while it plays fails it, and say-all waits for a key.
11. **Shift, then a focus change.** Shift pauses "Documents folder"; the `Say` of "Pictures folder" arrives while paused, stops it, ends the pause and is heard.
12. **Two fast ring steps.** Press 9's cancel arrives before press 8's `ChangeSpeechSetting`: the rate goes to 55 unspoken, then to 60 with "rate 60" (`globalCommands.py` 538 to 544).
13. **A slider in the dialog.** Each `ChangeSpeechSetting { Named(rate), To(value), Dialog }` applies from the next utterance handed on; the dialog's Cancel changes it back (`settingsDialogs.py` 1316 to 1330, 1621 to 1629).
14. **Exit.** The exit sound plays while Core's shell waits for its reply; a key pressed during it does not stop it.

## 11. Types

The patterns (Claude, 2026-12-08): a lifecycle is one enum whose variants carry only what is valid in them; an obligation is a value consumed by its one discharge, whose drop is the answer or the defect; a thread's confinement is a `!Send` value. The speech reducer takes no lock.

```rust
struct SpeechReducer { queues: Queues, output: Output, latest_key: LatestKey, synth: Synth, ending: BTreeMap<HostNumber, Ending>, lanes: Lanes, _not_send: NotSend }
struct Queues { normal: VecDeque<Utterance>, next: VecDeque<Utterance>, now: VecDeque<Utterance> }
struct Utterance { end: UtteranceEnd, priority: Priority, sequence: SpeechSequence, resume_at: FromMark, resent: Resent }
enum FromMark { Start, After(SpeechMark) }
enum Resent { No, Once }
enum Output { Silent, Speaking(NonEmpty<Handed>), Paused(NonEmpty<Handed>) }
struct Handed { utterance: Utterance, generation: OutputGeneration }
enum LatestKey { NoPress, Pressed(KeySeq) }
enum Synth { Starting(Attempt), Running(Running), Switching { running: Running, to: Attempt, asked: Responder<Applied> }, Failed { tried: NonEmpty<(SynthId, StartError)> } }
struct Attempt { trying: SynthId, left: Vec<SynthId>, tried: Vec<(SynthId, StartError)>, link: Starting }
enum Starting { Launching { number: HostNumber, deadline: Due }, Awaiting { open: HostOpen, deadline: Due } }
struct Running { synth: SynthId, link: Up, settings: Vec<Setting>, selection: Selection }
struct Setting { descriptor: SettingDescriptor, applied: Applied<SettingValue> }
enum Selection { NoSettings, At(SettingIndex) }
struct Up { open: HostOpen, read: Read, owes: Vec<Owed> }
enum Read { Pending { read: InFlight<PipeRead, HostNumber>, since: Time }, Held(HostFrame) }
enum Owed { Speak(OutputGeneration), Drain(OutputGeneration), Setting(SettingId) }
enum Ending { Closing { deadline: Due }, Ended { deadline: Due } }
```

- `UtteranceEnd` is the obligation to post one `Ended`: `end(self)` posts it, `complete(self, last)` posts the last mark if unreached and then it, `mark(&self, mark)` posts a mark while it lives; its drop elsewhere posts `Ended` and logs a defect. It is not `Clone`, so an utterance cannot be held twice. `resume_at` is an utterance's one position; a mark not in its sequence is a logged defect.
- Whether the host has synthesized a handed-on generation is read from `owes` alone. A host answering out of pipe order is malformed and ended.
- `HostOpen` is Core's `Open` reused; its drop hands its number to a stray that ends the host and logs a defect.
- Not in this build: ducking (the configurability phase), a speech source for Remote (Remote's phase), and the last reported language, which no item here reports.

Rules no type holds alone, each kept inside one function:

- Stopping or a requeue raises the lowest live generation before it writes `Cancel` (`stop_handed`), as the mixer's ordering rule requires ([verbatim-audio](../../crates/verbatim-audio/src/mixer/mod.rs), "Ordering").
- A generation is registered in the lane before its `Speak` is written (`hand_on`, which mints it).
- A `Say` older than the latest key is judged once, in `arrive`.
- A host's settings are written before its first `Speak`: only `start_running` makes `Running`.

### Failures

Each is parsed once into a variant naming the miss.

| Failure | Parsed into | What it becomes |
|---|---|---|
| `LaunchFailed` | `StartError::Launch(io::Error)` | the next synthesizer is tried; none left is `Synth::Failed` |
| No `Launched` or `Ready` by the deadline | `StartError::Silent` | the host ended or closed when it launches, the next tried |
| A host's `Unavailable(reason)` | `StartError::Unavailable(reason)` | the same |
| A host's `Failed(generation, reason)` | `Synthesis(reason)` | the utterance fails (section 5), logged at warning |
| A malformed or out-of-turn frame | `HostEnd::Malformed` | the host ended, as at a crash |
| Owing with its read pending for `HANG_TIMEOUT` | `HostEnd::Hung` | the host ended with `EndChild` |
| The pipe ending, or a write failing | `HostEnd::PipeClosed(io::Error)` | requeue; the same synthesizer started again |
| A host's exit | its code, as `ChildEnd` | logged; its `Ending` dropped |
| The device reopened in another format | `Played::Unplayable` | requeue |
| No device the mixer can hold | `DeviceState::Unavailable(reason)` | sources held; logged at each change |
| A theme that cannot be loaded, or a sound that cannot be decoded | `ActiveTheme`'s errors, as today | the last theme stays, or the sound is spoken; logged |
| A post's wake refused | `Unposted::Wake` | the item waits for the next wake; logged as a fault |
| A post's port gone | `Unposted::Gone` | Core's process is ending; the speech reducer ends |

## 12. The replaced code, mapped

From the public items of `verbatim-speech`, `verbatim-audio`, `verbatim-audio-wasapi`, `verbatim-synth-hosted`, `verbatim-synth-host` and `verbatim-synth-capture`, and their uses in `legacy:old/verbatim-app`, `crates/verbatim-gui`, `crates/verbatim-input-windows`, `crates/verbatim-scenario-replay` and `xtask`. The audio, WASAPI and synthesizer crates, and speech's synthesizer contract, escapes and renderer, are kept.

| Old | Becomes |
|---|---|
| `SpeechManagerConfig`, `SpeechInbox`, `channel_inbox` | the reducer's start and its `RootPort` inbox; the theme to Core's shell |
| `SpeechManager::speak` with `Utterance { trace_id, priority, segments, source, validity, say_all }` | `Say`: the trace id in `path`; segments rendered by Core's shell, `say_all` read there for the theme's sounds; `validity` gone, Core judging stale speech; `source` with the positional sound item |
| `SpeechPriority::{Interrupt, Next, Queued}` | `Priority::{Normal, Next, Now}`; `Interrupt` is `StopAllSpeech` then a `Say` |
| `Handed`'s key | `Say.latest_key` |
| `after_queued`, the harness's barrier | Core's idle report waiting for every `Ended` |
| `SpeechManager::play` and `heard`, `EarconHeard::wait_until`, `Lane::play_to_end` | Core's shell on the sounds lane, the exit sound with its reply |
| The GUI's previews, its `Lane` and `Input::Reported` (`legacy:old/verbatim-app/src/themes.rs`) | messages to Core, which says or plays them; the reported details derived in Core from its theme choice |
| `SpeechControl::{cancel, cancel_through, is_open, toggle_pause, drop_utterances}` | `StopAllSpeech`, `Pressed`, `Unposted::Gone`, `TogglePause`, `DropStaleSpeech` |
| `QueueItem` and the hook's `Poster<QueueItem>` | the reducer's input type, sent by `KeyPorts`; `xtask/src/ownership.rs`'s hook rule names it |
| The `SpeechPostRefused` fault point and `a_refused_utterance_ends_failed_with_its_marks` | the fault point refuses the inbox's wake; the test becomes "a `Say` whose wake was refused is spoken at the next wake, with its one `Ended`" |
| `SpeechSettingsHost` and `SpeechSettingsStore` | `Describe`, `ApplySpeech`, `ChangeSpeechSetting`, answered to Core, which saves ([the settings design](settings-owner.md)) |
| The ring's commands (`crates/verbatim-speech/src/host.rs`) | `ChangeSpeechSetting` from a key and `SelectSpeechSetting` |
| `settle(deadline)` at exit | nothing: Core saves through its saver |
| `SynthRegistry`, `SynthFactory`, the capture synth under `VERBATIM_TEST_AUDIO=null` | the reducer's list, eSpeak NG and OneCore; the capture synth stays only for the synthesizer contract's tests, and the settings round-trip scenario names eSpeak NG |
| `VERBATIM_TEST_AUDIO`, `VERBATIM_RECORD_AUDIO`, the host's log and command line, the settings keys, `xtask warm-speech` | unchanged, read at the reducer's start or given by Core's shell's `Launch` |
| `SpeechEvents` callbacks to the latency ledger | the reducer's latency records ([ADR 0011](../../books/dev/src/reference/adr/0011-logging-and-latency.md)) |
| `mark_reached`, `marks_cancelled`, `marks_failed`, `utterance_ended` | `SpeechProgress::Mark`; `Ended` alone; the control plane's `SpeechEnded` |
| `sound_played`, `speech_paused` | Core's shell as it plays a sound; the reducer as it pauses |
| `Frame::Speech`, `SpeechStarted`, `SpeechEnded` | the same frames, once per utterance, a public contract unchanged |
| The `SpeakToken`; threads `verbatim-speech-queue` and `verbatim-synth` | Core alone mints utterances; the speech reducer's one thread |
| The descriptors' mirror read by the GUI under a lock | gone: answers carry them |
| `HostedSynth`: lazy start, the resend once, `HANG_TIMEOUT`, a new host's refused values | host links in the reducer; the resend as one requeue from the last mark; the hang from `Read::Pending`; refused values from the answers at `Ready` |
| The mark and pitch fallbacks (`manager.rs`) | the extensions phase's synthesizer contract suite: no built-in synthesizer needs them |
| `SourceControl`'s cancel counter, the lane keyed by `UtteranceId`, the blocking `write`, the silence `Fallback`, `PlaybackEvent::Ended` | `stop_below`; the lane keyed by output generation; `offer` and `Writable`; no fallback; section 9's events |

Each deleted behaviour other code relies on is covered by a test passing on the old code first: the latest key's rule, one ending per utterance, a skipped mark's job, the pause ended by stopping, a valid utterance behind a dropped one heard once, the resend to a new host, and a refused post spoken late.

## 13. Tests

From [the testing standard](../../books/dev/src/reference/testing.md), "Three kinds of test", each scripted.

- **Unit tests of the speech reducer**, stepped with a scripted host on a pipe pair, served only in the host protocol's order, and the real mixer on the scripted device of `crates/verbatim-audio/tests/mixer/rig.rs`, with exact postconditions after each step: each sequence of section 10; a `Now` behind a `Now`; a `Next` behind the playing one; stopping while a frame is held; late `Finished`, `Mark` and `Pcm` of a stopped generation dropped; `DropStaleSpeech` of a waiting, a handed-on, a resumed and an ended utterance; `latest_key` equal to the latest key kept; a host owing with its frame held past `HANG_TIMEOUT` not ended, and one with its read pending ended at its due; a launch that never answers; a switch replaced by a second; a restarted host given the values in force; `ChangeSpeechSetting` by key and dialog, by step and value, at the bounds, older than the latest key, and with no settings. Each check is first run against a case broken on purpose: a second `Ended`, a mark after `Ended`, a `Say` older than the latest key spoken, a resumed utterance missing its language command.
- **Unit tests of Core's shell**: `Say`s rendered with the old theme before the `Worked` step and the new after; the exit sound's reply answered at its end and its failure.
- **Replays** run the speech reducer behind Core with the scripted host, timed as the recording shows: Notepad's caret keys typed fast, File Explorer's focus steps, a say-all interrupted by a `Now` notification, and Shift during speech.
- **The API matrix**: WASAPI on a real device, a write after the device is removed, a reopen in another format, the default held in exclusive mode; eSpeak NG and OneCore in their hosts, with a cancel during synthesis and a crash.
- **End-to-end**: a key stopping speech in Notepad; say-all interrupted and resumed; Shift's pause and a focus change; the synthesizer switched in the dialog while speaking; the rate changed by the ring and the dialog, then the dialog cancelled; a host killed mid-utterance; the start and exit sounds.

Measured at the build: key press to first audio against today's; the gap between two utterances with eSpeak NG and OneCore on a say-all of long chunks; the reducer's wakes per second of speech; rendering's time per `Say`; the audio thread's calls into the audio client and its buffer waits.

## 14. Costs

- **Per utterance**: rendering on Core's thread, one post to the speech reducer, one registration and one write to the host. **Per host frame**: one completion on the reducer's port. **While the lane is full**: one `Writable` per half lane. **Per mark and ending**: one hop more than today, the device-events thread posting to the reducer, which posts to Core. No lock.
- **Idle**: none; the reducer's wait has a timeout only while a host is starting, can be hung or is ending.
- **Size**: NVDA's lines for this behaviour are about 1,681 (`speech/manager.py`, `speech/priorities.py`, `synthSettingsRing.py`, `synthDriverHandler.py`); the estimate is about 2,000, against 2,371 for today's `manager.rs` and `HostedSynth`.

## 15. Limits

- A panic on the speech reducer or the audio thread restarts Core, about a second of silence; the utterance in progress is lost.
- With no audio device, speech waits silently; the log and the control plane's state say why.
- An utterance that crashes its engine is heard from its last mark up to twice before it fails and say-all waits for a key.
- A `Say` whose wake was refused, which only a system out of memory causes, waits for the reducer's next wake.
- A theme change takes effect only once its files are loaded.

## Decided

Dickson's (2026-12-08): the name "speech reducer" and `ChangeSpeechSetting`'s one path; the on/off key for dropping stale focus speech, on by default; the audio side keeping what only it needs; a failed utterance ended as a stopped one is; the message set, with rendering and sounds outside an utterance in Core's shell; and the speech reducer reading its hosts' pipes on its own port.

Claude's (2026-12-08), for Dickson to reverse: handing on ahead of playback; resumption and the expired-utterance rule as one requeue; the voice at the mark computed at handing on; the resend after a host's end as one requeue, failing at the second; the host protocol and the lane keyed by output generation, one number with the mixer's cancel generation; the latest key judged at arrival only; the ring's selection in the speech reducer; the theme loaded by Core's shell's worker; the device's format change requeuing; no silence fallback; `Writable` in place of room waits; the hang judged only while a host owes and its read is pending; `SpeechStarted` once per utterance; the capture synth out of Verbatim's own list.
