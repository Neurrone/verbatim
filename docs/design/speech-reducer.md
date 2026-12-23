# The speech reducer

The design for the first part of [the speech reducer's phase](../roadmap/speech-reducer.md) ("Order of the work"): the audio device's containment, the reducer that replaces the speech pipeline's two threads and shared locks, the settings' apply step ([the settings design](settings-owner.md), "Speech") and the replay that runs the reducer. Nothing here is built. Claims about the code are of ae64d83bc.

Left to later parts, with no code here: `SetSpeechSetting`, the settings ring and dialog, the priorities `Next` and `Now`, the stream kept awake, ducking and device choice.

Terms:

- **Reducer**: the speech reducer, which owns everything said from Core's `Say` to the audio thread, and the running synthesizer's settings.
- **Host**: a `verbatim-synth-host.exe`, one synthesizer in its own process, named by the `HostNumber` the reducer gives it.
- **Part**: a stretch of one utterance written to the host as one `Speak`: at most 1,000 characters, from a place to a place.
- **Place**: the start of an utterance, a point inside its text, or just after one of its marks.
- **Output generation**: the number each part gets as it is handed on, never reused. The host's requests and frames and the audio thread's records and events are keyed by it.
- **Requeue**: a handed-on utterance taken back to the front of the queue, to be handed on again from its last place reached.
- **Hold**: the generation from which the audio thread plays nothing, while what is before it plays on.

## Rulings

Dickson's:

- Core sends `ApplySpeech { request, synthesizers }`, `Say`, `StopAllSpeech` and `DropStaleSpeech`. The synthesizers are in the order to try, each with its final settings. Core merges the profiles and decides the fallbacks by what it lists; the reducer knows no profile. A synthesizer the user picks is a list of one, and the running one stays if it fails.
- The reducer sends Core `SpeechApplied { request, running }`, `NoSpeech(tried)`, marks and endings. `running` is the running synthesizer with its settings and their values, or the request's failure. Core says from it that the chosen synthesizer could not start.
- The hook sends `KeyPressed(key number)` and `TogglePause`.
- A host's `SettingApplied` carries every value the host now runs.
- Core's shell launches, closes and ends the hosts for the reducer. The extensions phase replaces the hosting, so nothing general is added for it.
- The reducer keeps the latency records in progress and posts each finished `LatencyRecord` to the control plane, which keeps the last 100 and answers `Latency` itself.
- Only messages with a caller now are built.
- A text over 1,000 characters goes to the synthesizer in pieces of at most 1,000, cut at the last sentence end, else clause, else word, else at the 1,000th character on a grapheme boundary. A piece is asked for only as the audio before it nears its end. NVDA does not split; the difference is pending, with a comparison of the pause at a join against uncut speech.
- `SYNTHS_START_LIMIT` stays. When OneCore passes it, eSpeak NG speaks and Core says why; OneCore's host is left to finish starting and is then closed, and nothing changes over by itself.
- `drop_stale_focus_speech`, in the settings file's `[speech]` section and `true` by default, is read by Core, never by the reducer.
- The device is never replaced by silence (the phase's containment item).

## The device's containment

The mixer plays through `Fallback` (`crates/verbatim-audio/src/fallback.rs`), which plays real-time silence while no device opens, so speech looks heard and marks move say-all on unheard. It goes.

- **With no device, everything waits.** The audio thread keeps each source where it is and plays nothing; cancels and pauses still act. It waits on the device's own event, which a notice, a cancel, a new record or the retry's deadline sets (`DeviceNotices`). When a device opens, speech goes on from what had been heard.
- **A sound outside an utterance is refused with no device**, answered as not played: a start sound heard minutes late would be wrong. Before the first open it is refused so today (`NO_DEVICE_YET`).
- **No busy reopen.** Today a device that opens and then fails its first write is reopened at once, for ever (`AudioLoop::pass`, `recover`). A stream that fails before it has played a frame counts as a failed open, which waits for a notice or the one-second retry (`open_failure`, `crates/verbatim-audio-wasapi/src/lib.rs`).
- **The device's state** is one value, `Playing(DeviceFormat)` or `Waiting(Absent | Refused(DeviceFormat) | Failed(AudioError))`. The delivery thread logs each change; the recording's `device` line holds it.
- **A failed wait** on the device's event, which only an invalid handle causes, ends the audio thread today and leaves Verbatim silent. It becomes a panic, so Core is restarted ([containment](containment.md), 1.5) (Claude, 2026-12-23).
- **Stalls are measured.** The audio thread times each call into the audio client and gives the delivery thread, which logs it, any over 50 ms (Claude, 2026-12-23). No watch is designed before that shows one is needed ([ADR 0010](../../books/dev/src/reference/adr/0010-the-guardian.md)).
- **The silent device stays** for tests: `VERBATIM_TEST_AUDIO=null` plays on `SilentDevice` by choice, as now.

Heard: with the headphones out and no other device, "Downloads folder" waits and is heard when a device arrives, unless a key came first. In NVDA the player's `open` raises (`nvda/source/nvwave.py` 293 to 306) or `feed` logs and returns (343 to 358), so that utterance is lost and say-all stops. The difference is the phase's containment item; its parity entry is pending.

## Threads and the reducer's one wait

- **`verbatim-speech`**, the reducer's thread, replaces `verbatim-speech-queue` and `verbatim-synth`. It runs at `Highest`, as the delivery thread does.
- **`verbatim-audio`** plays, and **the delivery thread** posts what it reports.
- **The control plane's thread**, Core's thread, the GUI's and the launch threads are as today.

**One completion port carries everything the reducer takes**: `PortQueue<ToSpeech>` (`crates/verbatim-process/src/port_queue.rs`), today's speech queue, extended so that it also associates files and gives back their completions, `Received::Io(completion)`. Its files' keys start above its two own.

- The hook's post stays exactly today's: `Poster::send`, one `PostQueuedCompletionStatus` carrying a boxed item, with no lock and no wait, stamped by key and place (`HookStamp`).
- A `RootPort` inbox is not used. Its item goes on a channel and its wake on the port, and any wake drains the whole channel, so a `Say` could be taken ahead of a cut whose packet was posted first. In a `PortQueue` the packet is the item, so all posters share one order. The latest key's rule rests on that order.
- A host's pipe has one read in flight and hands on one read's frames a turn, so at most one read's frames per host wait ahead of a cut. `PortReader` gains that form: `take_one`, which starts no further read, and `read_on`. Its `take` makes up to 16 reads a turn.

**A refused post**, which only a system out of memory causes, comes back to its poster:

| Poster | What it does |
|---|---|
| The hook | keeps it and posts it ahead of its next key's, as today (`Posts::flush`) |
| Core's shell, a `Say` | posts itself `Item::Unsaid(utterance)`, whose job is the utterance's `Ended`, and tells the plane it failed |
| Core's shell, `ApplySpeech` | Core ends with `CoreEnd::NoSpeech` |
| Core's shell, another item | logs a defect; a `Launched` not posted ends its host |
| The delivery thread | keeps it and posts it ahead of its next, logging once |

## Messages

| From | Item (`ToSpeech`) | Holds |
|---|---|---|
| Core's shell | `Say` | the utterance, its rendered `SpeechSequence`, the latest key as it was said, its latency path, the last key Core took |
| Core's shell | `ApplySpeech` | the request; synthesizers to try, each its `SynthId` and settings |
| Core's shell | `StopAllSpeech`, `DropStaleSpeech(ids)` | |
| Core's shell | `Launched { host, ends }`, `LaunchFailed { host, why }`, `Exited { host, end }` | the pipe's ends are no content of the line |
| Core's shell | `Checkpoint` | the root part it belongs to |
| Hook | `KeyPressed(KeySeq)`, `TogglePause` | |
| Delivery thread | `Played` | the event, below |
| A host's pipe | `FromHost` | below |

| To | Item |
|---|---|
| Core's inbox, `Item::Spoke` | `Mark { utterance, mark, reached }`, `Ended { utterance }`, `SpeechApplied { request, running }`, `NoSpeech(tried)` |
| Core's inbox, `Item::Host` | `Launch { host, synthesizer }`, `ClosePipe(host)`, `EndChild(host, why)`, which Core's shell acts on and Core's reducer never sees |
| A host, `ToHost` | `Speak { generation, sequence }`, `Cancel(generation)`, `SetSetting { id, value }` |
| The audio thread | through the lane and its control, below |
| The control plane | speech started, ended and paused, a finished `LatencyRecord`, the running synthesizer's id |

- `FromHost` is today's (`crates/verbatim-speech/src/hosting.rs`) keyed by generation, with `SettingApplied { refused, values }`. `places_marks` and `changes_pitch` leave the description: both synthesizers do both, and only the capture synthesizer, which goes, needed the sequence split for it.
- `running` is `Ok(Running { synthesizer, settings, values })` or `Err(tried)`, each tried with why.
- Synthesizers cross as ids. The words "Windows OneCore voices could not be started. Using eSpeak NG." become a phrase of two ids whose names the renderer finds, so no message carries a name.
- **Sounds outside an utterance** never reach the reducer: Core's shell plays them on the mixer's sounds lane, as now, so no stopping of speech touches them.

## The queue and handing on

One queue, first in, first out. `Say` carries no priority: Core sends none today (`Renderer` writes only `SpeechPriority::Queued`), and the first caller of `Now`, a UI Automation notification, is a later item of the phase. It then adds queues in front of the requeue below.

- **Hand on when the host owes no `Speak`** and nothing is held. The next part is the rest of the last utterance handed on, if it has any, else the front of the queue. So the next text is synthesized while the last plays, as today.
- **`hand_on` is the one function that makes a part**, for a first handing-on, a requeue and a next piece alike. It takes the utterance and the place to go on from, cuts at 1,000 characters, puts the pitch in force at that place first, keeps the sequence's language, mints the generation, registers it in the lane, and then writes `Speak`. `SpeechSequence` has one language and no other voice command, so pitch is the only one to restore. NVDA restores its parameters the same way (`nvda/source/speech/manager.py` 448 to 456).
- **A cut** counts the characters of the text items, spaces after it going with the piece before. Sentences and words come from `verbatim-text`'s `Segmenter`; a clause ends at a comma, semicolon or colon followed by white space, or its full-width form. No cut falls inside a mark, a sound or a pitch change.
- **At most 32 parts are handed on**, half of what a source tracks (`TRACKED`), so utterances without audio cannot fill it.
- **The latest key.** A `Say` whose key is older than the newest `KeyPressed` ends at once, unspoken. `KeyPressed` also stops everything held. The hook posts it before it tells Core of the key, so no later `Say` overtakes it.
- **Stopping** ends each utterance held with one `Ended`, raises the lowest live generation past every part, writes `Cancel` for each part the host owes, and ends a pause.
- **Stale speech.** `DropStaleSpeech` ends the named utterances still held.
  - One waiting is removed.
  - Where the one playing is named, every part is stopped and the utterances not named are requeued.
  - Where a named one is behind another that plays on, the hold is put at the first part named: what is before it plays to its end, what is behind it is requeued, and nothing is handed on until what plays has ended. Then the lowest live generation is raised past the held parts and the hold is lifted.

  NVDA hands on one utterance at a time and judges the rest at their turn (481 to 510, 565 to 580), so it never interrupts the valid one playing.
- **Pause.** Shift pauses what is handed on, its audio and events, and resumes it. With nothing handed on it does nothing. A `Say` while paused stops everything first (`nvda/source/speech/speech.py` 1159 to 1160).
- **Marks and endings.** A mark reached is posted with the audio thread's time and moves the utterance's place. At the last part's end the last mark, if unreached, is posted and then `Ended`. A failed or stopped utterance gets `Ended` alone. An event of a generation no longer held is dropped.
- **An utterance's start** is told once, at its first part's, so the control protocol and the `speech` lines keep one start and one end for each.

## Feeding the audio thread

The lane never answers the reducer and never makes it wait. What the audio thread did comes back only as posted events, so the replay needs nothing else.

- **Records**: `Register`, `Frames`, `Mark`, `Sound`, `Room`, `Finish` and `Fail`, each with its generation, in place of an utterance. **Controls**, each one atomic and a wake: the lowest live generation, the hold, and the pause.
- **The pass reads its controls first, then its records**, and compares numbers: a record below the lowest live generation is dropped as it is taken, whenever it was pushed. Today's order rule (raise, then cancel the job's token) is no longer needed.
- **The events** (`Played`):

| Event | What the reducer does |
|---|---|
| `Started { generation, at, clocked }`, `Heard { generation, at }` | tells the start; completes latency stages |
| `Mark { generation, mark, at }` | posts it to Core; moves the place |
| `Room { generation, number }` | gives back the audio before it, whether played or dropped |
| `Finished { generation, at }` | the part ended; the utterance too, if it was the last |
| `Unplayable { generation, why }` | the utterance fails |
| `Device(Playing { format, epoch })`, `Device(Waiting)` | below |

- **One second is kept ahead.** After each 250 ms of audio pushed the reducer pushes a `Room`. It reads its host on only while less than one second of live audio has not come back, and while everything pushed, dropped or not, stays under what the ring holds in the device's format. So how far the host is read depends on the reducer's own counts.
- **Why one second.** The host writes a piece's audio on its one thread, so it can start the next only once the last chunk of this one is taken. Today that leaves about 80 ms unplayed: the mixer's 40 ms ahead and the device's 40 ms buffer. OneCore took 82 ms for 1,000 characters on an idle machine, so a join would run dry. The build measures it ("Tests") and the constant is what the measurement gives; one second is the start (Claude, 2026-12-23).
- **Only the lane holds it.** The mixer's store stays at 90 ms, since `source_capacity` also decides which formats fit (`fits`). The speech ring goes from 1,024 to 4,096 records of 480 samples, about 8 MB, which is 1.28 seconds in the largest format, eight channels at 192 kHz.
- **A cancel stays as fast**: dropped records leave the ring in the next pass, up to 4,096 pops, which the pass's measured worst case then covers (`the_audio_pass_fits_a_device_period_at_its_worst`).
- **Leading silence** is trimmed at each part's start by the chunk's count of quiet frames (`Trimmer`).
- **The device's format** reaches the reducer only as `Device(Playing)`. It converts to that format and hands nothing on before the first one. Another epoch means what was converted is lost: every handed-on utterance is requeued. The same epoch after a wait changes nothing, since the audio thread goes on by itself.
- **Nothing reaching the device.** While live audio is unreturned, the device plays and speech is not paused, no event for 5 seconds is logged once as a defect. It is the phase's check for speech asked for with no frames reaching the device, and does nothing else (Claude, 2026-12-23).

## The synthesizer's hosts

- **A start** tries the list in order: `Launch`, then `Ready`, then every setting's `SettingApplied`. All but the last share `SYNTHS_START_LIMIT`, counted from the first one's start, and the last has `LAST_SYNTH_START_LIMIT`, counted from its own, as today (`start_first_available`). A setting refused is logged and the host's own value stays. A host lost at a setting is given up for the next; the last one is started again without that setting and those after it.
- **One given up for time** goes to `ending` as `Finishing`: its `Ready` closes its pipe. After 60 seconds it is ended (Claude, 2026-12-23).
- **None left**: `NoSpeech(tried)` at Core's start, else `SpeechApplied` with the failure, the running one staying.
- **Another synthesizer while one runs** stops all speech, as NVDA's profile switch does (`nvda/source/synthDriverHandler.py` 592 to 599), and starts beside the old one, which is closed at the new one's last `SettingApplied`. A second request replaces the first, whose answer is its failure, `Replaced`. Core sends only its first request in this part, since no profile holds a speech value yet; the rest is built so that every `ApplySpeech` has an answer, and it keeps the old switch's cases (Claude, 2026-12-23).
- **The same synthesizer with other values** gets a `SetSetting` for each that differs, applied from the next `Speak`, as `loadSettings(onlyChanged=True)`. The answer goes after the last.
- **A host ends** when its read ends, a write fails, a frame is malformed or out of turn, or it is hung. It is started again with the values it ran, and what was handed on is requeued. An utterance handed on when a second host ends fails. Today it is resent only if no audio had come; the requeue covers both.
- **Hung** means it owes something, a read has been in flight for `HANG_TIMEOUT` (10 seconds) since the later of that read's issue and the first thing owed. While the reducer holds back its next read, no clock runs.
- **Closing**: `ClosePipe`, then `Exited` within a second, else `EndChild`.
- **In Core's shell** a host is a second kind of child in its table: launched on a launch thread like a reader's (`launch.rs`), its pipe's ends handed to the reducer, its exit waited for and its code read as a reader's is. It is no `Peer` of Core's reducer.

## Core's start

Today `Speech::start` runs on Core's thread, before the hook is installed and before the reducer is made, for up to 12 seconds, inside the guardian's 14.

- `Devices::start` makes the port, the lane and the threads and returns. The hook is installed at once.
- `ApplySpeech` is among the first effects of `Reducer::new`, before anything is said. What Core says meanwhile waits in the reducer's queue; a key drops it, as any speech.
- **Core's `Ready`** also waits for the first `SpeechApplied`, so that the end-to-end harness starts as late as today. `started`, which the guardian reads, does not.
- **The guardian's start limit** then covers only Core's own start. It stays 14 seconds; the compile-time check that it exceeds the synthesizers' limits, and its use of their constants, go. A slow synthesizer is no longer judged a hung Core.
- **`NoSpeech`** ends Core with `CoreEnd::NoSpeech`, which exists and nothing makes: today it is `CoreEnd::Defect`. The guardian counts either and restarts Core, up to the breaker's third in two minutes.
- **The fallback's words** are said before the first focus where the answer comes first, as today, else when it comes, behind what waits.

## Quit, idle and latency

- **Quit** keeps its order (`CoreShell::wind_down`): the reducer's `StopAllSpeech` with the exit's step, then the exit sound or, where the theme gives words, a `Say`; the GUI's and readers' ends; then the wait for what was played, all within `EXIT_LIMIT`, 2 seconds. That wait is a channel the shell reads until its bound: the delivery thread sends it each event sound's end and the reducer the end of each utterance that is not Core's, in place of `EarconHeard`'s lock. Hosts end with Core's job. Then the last passes, the plane and the log's writer finish, as today. A recording that is saved first (`recording::exit`) is saved before any of it, while speech still runs.
- **Idle.** The harness needs every utterance's `Speech` frame before the answer. Core's shell posts that frame itself as it applies `Effect::Say`, before it posts the `Say`, so `Effect::AnswerAfterSpeech` becomes an ordinary `Effect::Answer` and `after_queued` goes. The frame's content and time come from the step, and one is sent for every utterance, as today.
- **Latency.** The ledger's records live in the reducer with no lock ([ADR 0011](../../books/dev/src/reference/adr/0011-logging-and-latency.md)). The line's last key is today an atomic the hook writes, `LastKey`, which no line of the reducer holds. It becomes the last key Core took, from its `HookedKey`, carried in the `Say`; a key still on its way to Core is no longer counted (Claude, 2026-12-23).

## Sequences

The recorded lines are the reducer's own thread's unless named; every turn's time is its input's line's own, and a later step's in the same turn is a `clock` line. NVDA says the same unless stated.

| Sequence | Heard | NVDA | What holds each input |
|---|---|---|---|
| A press as "OK button" plays its last frame | "OK button" to its end or cut within a pass, then the next item | the same (`speech.py` 217 to 233, `manager.py` 768 to 773) | `take` of `KeyPressed` or `Finished`, whichever came first |
| Press 6's cut before the `Say` of press 5's "Apples" | only "Bananas" | the same | the `KeyPressed` take, then the `Say`'s, with its key |
| A focus moves on by itself while its announcement plays | "Name edit" stops, "Password edit" | the same (565 to 580) | `take` of `DropStaleSpeech`; the place from `Mark` takes |
| "Save As dialog" plays, "File name edit" is behind it and becomes stale | the title to its end, then the new focus | the same (481 to 510). Today Verbatim cuts the title too | the same; the held parts' end from `Finished` |
| "Saved", stale, plays with a valid "Chapter two" behind | "Saved" stops, "Chapter two" once, whole | the same. Today "Chapter two" is lost ([the focus parity entry](../parity/focus-events.md)) | the same |
| Focus A, B, then A again | A once | A's first announcement; approved | the same |
| A line of 100,000 characters, stopped after a minute | the text, with a join each 1,000 characters | sends it whole, OneCore synthesizing it all before the first sound (`synthDrivers/oneCore.py` 304 to 322, 459 to 504) | the `Say`'s line; `Room` takes; `synth` answers |
| Shift, then a focus change | the pause, then only the new focus | the same | `TogglePause` and `Say` takes |
| The device lost and back in the same format | goes on where it stopped | the same (`nvdaHelper/local/wasapi.cpp` 380 to 405) | `Device` takes |
| The same, in another format | the utterance again from its last mark or piece | goes on where it stopped; pending | `Device` take with its epoch |
| A host crash in "Line 3" | "Line 3" again from its last mark or piece; at a second crash it ends | an engine's crash ends NVDA | the read's end, `Launched`, `synth` answers |
| OneCore too slow at the start | what waited, in eSpeak NG, then the words that say so; a key drops them | waits; at a failure falls back in silence (`synthDriverHandler.py` 504 to 579) | `take` timer; `Launched`, `synth` answers |
| No synthesizer starts | the start sound, then a restart | its silent synthesizer | the same, and `NoSpeech`'s `send` |
| Quit while speaking | speech stops, the exit sound whole | the same | Core's `send`s and exit lines |

## The recording and the replay

The reducer's thread is a replayed thread on the same `Turns` as Core's (`crates/verbatim-windows-calls`), named in `threads.rs`. Each line it needs, and what is missing today:

| Input or output | Line | Missing today |
|---|---|---|
| Core's items, `Launched` and the rest | the `send` on `ToSpeech` in Core's turn; the reducer's `take` names it | the `take`; in the `Say`, its latency path, which `Handed` leaves out, and the last key |
| The hook's items | `Take::Key`, with content | the `take` |
| The delivery thread's | `Take::Pass`, with the pass's number and content; it exists and no live code makes it | the pass's number in the event |
| A host's frame | its `synth` answer, written as it is taken, named by the `take`; a chunk's audio as rate, channels, samples, quiet frames and hash | the host's number, the generation, the `take`; the loader lets a `take` name an answer |
| A read's end or a failed write | a `synth` answer `Ended` with its reason | all of it, today a log line |
| Its timer | `Take::Timer` | the `take` |
| Its clock | the input's line's own time; `clock` for each later step of the turn | the lines |
| To a host | a `synth` command | the generation |
| To Core | `send` on `SpeechToCore` | nothing |
| To the lane and its controls | `send` on a new route, `SpeechToAudio`: every record but `Frames`, which the answers determine | the route and lines |
| What it tells the plane | the `speech` lines, as now | nothing |
| Its state | `Part::Speech` at its `Checkpoint` item, named by Core's root part, which names none today | the part; a sound inside an utterance is written as which it is and not read back (`SpeechItem::Sound`), so the replay reads it as an id with no samples |

- **The replay runs the reducer's own code** over these takes, and its Core's: `SpeechToCore` stops being a route from outside, so Core takes the replayed reducer's marks and endings. Each thing it hands on is held against its thread's next line; a difference is a departure.
- **Samples are opaque.** The reducer decides on a chunk's format, count and quiet frames only. Its shell converts and pushes; the replay's lane keeps nothing.
- **The audio thread is not run.** Its events are its takes. One that names a generation the replayed reducer never registered is a miss, so the replay cannot follow a playback that its own decisions would not have caused.
- `crates/verbatim-scenario-replay/src/commands.rs`, which checks commands against utterances from the log alone, goes, since the replay now makes them.
- The line format's `VERSION` goes to 2. No older recording is read.

## Types

```rust
struct SpeechReducer { queue: VecDeque<Utterance>, output: Output, latest_key: KeySeq, synth: Synth, ending: BTreeMap<HostNumber, Ending>, device: Device, latency: Records, next: OutputGeneration, _not_send: NotSend }
struct Utterance { end: UtteranceEnd, sequence: SpeechSequence, from: Place, started: Started, resent: Resent }
enum Output { Silent, Speaking(HandedOn), Paused(HandedOn) }
struct HandedOn { utterances: NonEmpty<Handed>, ahead: Ahead }
enum Ahead { Open, Held(OutputGeneration) }
struct Handed { utterance: Utterance, parts: NonEmpty<Part> }
struct Part { generation: OutputGeneration, from: Place, to: Reach, unreturned: Unreturned }
enum Reach { Piece(Place), End }
enum Synth { Starting(Attempt), Running(Running), Switching { running: Running, to: Attempt }, Failed }
struct Attempt { request: RequestNumber, trying: Wanted, left: VecDeque<Wanted>, tried: Vec<Unstarted>, link: StartingLink }
enum StartingLink { Launching { host: HostNumber, due: Time }, Awaiting { up: Up, due: Time }, Setting { up: Up, due: Time } }
struct Running { synthesizer: SynthId, up: Up, settings: Vec<SettingDescriptor>, values: Values, answer: Option<RequestNumber> }
struct Up { host: HostNumber, read: Read, owes: VecDeque<Owed> }
enum Read { InFlight { since: Time }, HeldBack }
enum Owed { Speak(OutputGeneration), Drain(OutputGeneration), Setting(SettingId) }
enum Ending { Finishing { due: Time }, Closing { due: Time }, Ended }
enum Device { None, Waiting { epoch: Epoch }, Playing { format: DeviceFormat, epoch: Epoch } }
```

- `UtteranceEnd` is the duty to post one `Ended`. It is not `Clone`; its drop posts it and logs a defect. So an utterance is in the queue or handed on, never both.
- `HostNumber` names a pipe the reducer's shell holds; the reducer itself holds no handle, so its whole state is data and any turn's end can be saved.
- The reducer is a pure step, `step(ToSpeech or frame or time) -> Vec<Effect>`, in `verbatim-speech`, a logic crate. Its shell, with the port, pipes and lane, is in `verbatim-core-shell`.

## Tables

### Facts

| Fact | Owner | Writers | Readers |
|---|---|---|---|
| What waits and what is handed on, each utterance's place | the reducer | its step | its step |
| The newest key whose cut speech took | the reducer, `latest_key` | `KeyPressed` | the `Say`'s judgement |
| The newest key as something was said | Core | its keys | the `Say` |
| What the host runs: synthesizer, settings, values | the reducer, `Running` | the host's answers | a restarted host; Core and the plane through its messages |
| What speech was last asked to run | Core, `told_speech` | the `ApplySpeech` it sends | the comparison before the next |
| Which synthesizer runs, as answered `Status` | the control plane | the reducer's post | `Status` |
| Audio not yet back | the reducer, each part's `unreturned` | its pushes, `Room`, `Finished` | reading the host on |
| Lowest live generation, hold, pause | the reducer; the audio thread applies them | the reducer | the pass |
| What has played; the open device | the audio thread | its pass and recovery | the reducer, by events |
| A host's process and exit wait | Core's shell | the shell | the shell |
| Latency records in progress; the last 100 finished | the reducer; the control plane | each its own | `Latency` |

### Decisions

| Decision, outside Core's job | Who | Facts, and whether it sees them in order |
|---|---|---|
| Speak, drop or stop | the reducer | its queue and the hook's and Core's items: yes, one port |
| Which synthesizer runs | the reducer | Core's list, launches, hosts' frames, its clock: yes |
| Which utterance is stale | Core | the focus: yes; the reducer only carries it out |
| When to read a host on | the reducer | its pushes and `Room`: yes |
| What plays in a pass | the audio thread | controls and records, compared by number: yes |
| Reopen the device | the audio thread | its errors and Windows' notices: yes |

### Mechanisms

| Added | Justified by |
|---|---|
| Handing on while the last plays | already there; it saves the synthesizer's start between utterances |
| One second ahead, `Room` | 82 ms for OneCore's 1,000 characters against 80 ms left; measured again by the build |
| Pieces | the ruling; bounds the memory and the time an abandoned synthesis holds a host |
| The hold | none for time: it keeps a valid utterance whole |

Removed: the synth thread, the cancel token, the room event, `Fallback`, the settings mirror's locks, `Waiters`, the ledger's lock, `after_queued`.

### States

Each rule in each state of `Output` and `Synth`:

| Input | `Silent` | `Speaking` | `Paused` |
|---|---|---|---|
| `Say` | queue, hand on | queue; hand on if the host owes none | stop everything, queue, hand on |
| `KeyPressed`, `StopAllSpeech` | empty the queue | stop everything | the same, unpaused |
| `TogglePause` | nothing | pause | resume |
| `DropStaleSpeech` | remove from the queue | requeue or hold | the same, staying paused if anything is left |

While `Starting`, `Switching` or `Device::None`, items queue and nothing is handed on. `Failed` is left only by Core's end or a later `ApplySpeech`.

Invalid values the types still hold:

| Type | Invalid value | Why |
|---|---|---|
| `Place` | past its sequence's end | an index; only the sequence's own functions make one, unit-tested |
| `Ahead::Held` | a generation no part has | a number; made only from a part in the same step |
| `Handed.parts` | not adjoining | each is made from the last one's `to` by `hand_on` alone |
| `Up.owes` | an order the host would not answer in | the pipe's order; a frame out of turn ends the host |

### Order

| Rule | Kept by |
|---|---|
| A cut is taken before any `Say` said after it | the hook posts it before Core's item; one port, first in, first out |
| One `Ended` for each utterance | `UtteranceEnd`, consumed |
| A part is registered before its `Speak` | `hand_on` alone mints a generation |
| Settings before the first `Speak` | only the last `SettingApplied` makes `Running`, and `hand_on` takes it |
| The generation raised before anything is pushed after a stop | one thread does both; the pass compares numbers, so a late record is harmless |
| The `Speech` frame before the idle answer | both are Core's thread's posts to the plane |
| `ApplySpeech` before the first `Say` | the first effect of Core's first step |

### Threads

| Resource | Uses | Blocks on it | Drops it |
|---|---|---|---|
| The reducer's port | any thread posts | the reducer | the process's end |
| Hosts' pipes | the reducer | none: overlapped | the reducer |
| Hosts' processes, jobs and waits | Core's thread | none | Core's thread |
| The lane, the controls | the reducer | none | the reducer |
| The audio client | the audio thread | the audio thread | the audio thread |
| The outbound ring | the audio thread fills, the delivery thread empties | the delivery thread | the mixer |

### Lifetimes

| Resource | Owner | Until |
|---|---|---|
| An utterance and its sounds | the reducer; samples also in the lane's record | its `Ended`; the record's return by the outbound ring |
| A host | the reducer decides, Core's shell holds | `Exited` |
| A generation | the reducer | its `Finished`, or a raise past it |
| A latency record | the reducer | finished and posted, or the utterance's end; the oldest leaves past 256 |

### Failures

| Failure | Becomes |
|---|---|
| A launch fails, or none by its due | `LaunchFailed`, or the timer: the next synthesizer |
| `Unavailable`, or a host lost at a setting | the next synthesizer |
| `Failed(generation)` | that utterance's `Ended`; a warning |
| The pipe ends or fails; a malformed frame; a hang | the host's end: requeue, start again |
| A second end while handed on | the utterance's `Ended`; a warning |
| No device, or one refused | `Device(Waiting)`: speech waits |
| Another format | `Device(Playing)`, new epoch: requeue |
| The ring full, which its bound rules out | the utterance fails; a defect |
| A sound that cannot be converted | not played; a `fault` line, as today |
| A panic on either thread | Core's restart |

### Test tools

| Tool | Makes that the real one cannot | Cannot make |
|---|---|---|
| The reducer stepped in unit tests | an event or frame in an order no host or pass gives | anything of Windows; so each test's order is one that a recording or the real parts below show |
| `Rig`'s scripted device (`crates/verbatim-audio/tests/mixer/rig.rs`) | a failure at a chosen call | a driver's stall |
| The scripted host driver over real pipes (`crates/verbatim-synth-host/tests/protocol.rs`) | a hang, a crash or a refusal at a chosen point | an engine's timing |

## What the replaced code did

The uses were found by grep over `crates/` and `xtask/`.

| Old | Becomes, with its test |
|---|---|
| `SpeechManager`, its two threads, `QueueEvent`, `CoreCommand`, `SpeechInbox` | the reducer and `ToSpeech`; the replay writes the same type. `xtask/src/ownership.rs`'s hook rule names it |
| Lanes `Next` and `Interrupt` | no caller but the old GUI's theme preview; `SpeechPriority` leaves `Utterance` for the preview's own call. Open, below |
| `next_lane_jumps_ahead_of_queued_and_each_completes_once_played` | "each completes once played" kept; the lane's half waits for its item |
| `speech_an_earlier_key_caused_is_dropped_after_a_later_keys_cancel`, `a_pause_holds_speech_until_resumed_and_new_speech_cancels_it`, `failed_synthesis_ends_the_utterance_as_failed_and_speech_carries_on`, `utterances_with_marks_cut_off_are_reported_with_their_marks` | the same cases of the reducer; a cut's marks need no report, as Core drops their jobs at `Ended` (`Utterances::ended`) |
| `named_stale_utterances_are_dropped_where_the_queue_holds_them` | the same, and what follows them kept |
| `EarconHeard`, `play_to_end`; the sounds tests | the exit's channel; the sounds tests stay with the lane |
| `HostedSynth`, the whole crate `verbatim-synth-hosted` | host links in the reducer, pipes in Core's shell. Its cases (`hosting.rs`, `protocol.rs`): death while idle, dying as sent to, hang, cancel before audio, a refused value on a new host. Those of the decision become reducer cases, those of the real host run against the shell's link |
| `start_first_available` and its four tests in `manager/synth.rs`; `startup_falls_back_in_registration_order_when_the_configured_synth_cannot_start`, `a_synth_that_cannot_start_fails_the_switch_and_the_previous_one_stays`, `a_synth_lost_at_a_saved_setting_fails_the_switch_and_the_previous_one_stays`, `switching_synth_starts_it_with_its_saved_settings` | the same cases of the reducer |
| Fallback in the registry's order | Core's list: the chosen one, eSpeak NG, OneCore |
| `a_failed_synthesis_is_logged_on_its_utterances_trace` | the reducer steps in the utterance's trace |
| `Mirror`, `SettingsHost`, change, commit, revert, `settle`, `PreviewLane`, `SwitchDone`, `SettingsAnswer` | no caller in the product. `SpeechSettingsHost` and its answers move to `verbatim-gui`, whose settings pages, not opened now, compile against them |
| `ReadOnly`, `SpeechStart`'s section | Core's values ([the settings design](settings-owner.md)); a number out of range is left out there (`a_saved_number_out_of_range_is_left_out`) |
| The split at marks and pitch, `SynthDriver` in Core's process, `verbatim-synth-capture` | gone with the capture synthesizer, which only silent test audio registers; `SynthDriver` stays, for the hosts. The guardian's tests that copy Verbatim without a host (`copied`, `crates/verbatim-guardian/tests/guardian/error_mode.rs`) speak through it: they copy the host and eSpeak NG's data too, and `a_start_with_another_synthesizer_is_said_once_and_replays_as_a_whole` expects "Using eSpeak NG." and the words once, in no fixed place |
| `SpeechEvents`, `ToCoreEvents`; `a_mark_and_the_end_of_cores_utterance_are_told_to_core_in_order`, `an_utterances_progress_is_written_as_speech_lines` | the reducer's effects, the same cases; the plane is still told an end before Core |
| `SynthTiming` | read from the host's frame |
| `Ledger` and its tests (`latency_tests.rs`); `LatencyReader`, `SynthName`, `speech_ready` | the reducer's records with the same tests; the plane keeps what it is posted |
| `Fallback`, `SpeechLane::write`, `Published`, `SourceControl::generation`, the room event; `crates/verbatim-audio/tests/mixer/room.rs` | the device's state, the lane above. `room.rs`'s cases go with the wait they test |
| `a_device_that_comes_back_in_another_format_fails_the_unheard_utterance` | the requeue |
| `VERBATIM_RECORD_AUDIO`'s absence, the run recording's sound file, `VERBATIM_TEST_AUDIO`, `xtask warm-speech`, the hosts' logs and command line | unchanged |

**Size.** NVDA's lines for this behaviour: `speech/manager.py` 773, `synthDriverHandler.py` 504 to 600, `nvwave.py` 575. The code replaced is about 3,600 lines with its unit tests: `manager.rs` and `manager/` 2,080, `host.rs`, `inbox.rs` and `registry.rs` 571, `verbatim-synth-hosted` 975. The estimate for the reducer and its shell is about 1,700 without tests.

## Tests

- **The reducer's cases**, stepped: every row of "Sequences" but the last two device calls; the states table's cells; NVDA's cases in `nvda/tests/unit/test_speechManager/` that need no priority or profile, each citing its own; a late `Finished`, `Mark` and frame; a cut in text without spaces, in the middle of a grapheme and beside a mark; a piece's pitch; hanging judged only while a read is in flight; a request replaced. Each check is seen failing once on a case broken on purpose.
- **The mixer**, on the rig: a hold with audio already in the device; `Room` given back for played and dropped audio; a dropped ring emptied in one pass; no device, then one; a device failing its first write not reopened before its notice or deadline.
- **Windows' API**, by the matrix: a real host launched, killed, frozen and closed by the shell's link; the port's order across posters and files.
- **Measured**, at most 20 runs each, idle and with every processor busy, with eSpeak NG and OneCore: the audio left when a join's first frame arrives, and underruns; the silence at a join against the same text uncut where the cut falls at a sentence, a clause, a word and inside one; key press to first audio before and after; the audio client's stalls.
- **Scenarios**: none exists for Shift, a long line or a host's crash. The last build adds `pause_in_notepad` and `long_line_in_notepad`, the second with NVDA's speech beside it.

## Build steps

The first four change nothing a committed recording holds and land alone. The last four change it, so they are built in order on the branch, each passing its own tests, and reach `main` in one push once the recordings are made again (Claude, 2026-12-23).

1. **The audio device's containment.** `verbatim-audio` (`fallback.rs` deleted, `lib.rs`, `notices.rs`, `mixer/` `builder.rs`, `recover.rs`, `run.rs`, `speech_lane.rs`, `lane.rs`, `delivery.rs`, `records.rs`, `passes.rs`, `tests/mixer/`), `verbatim-audio-wasapi`. Until the reducer, the blocking `write` waits for the first device instead of failing, and a cancel still releases it. Deletes the silence: `a_device_that_fails_to_open_is_replaced_by_silence_until_a_notice_and_then_opened` becomes "is waited for"; its reopen half passes on the old code first. Run: `notepad_caret`.
2. **The control plane keeps the finished latency records and the synthesizer's name.** `verbatim-control` (`plane.rs`, `plane/posting.rs`, `plane/serving.rs`), `verbatim-core-shell` (`latency.rs`, `speech.rs`). Deletes `LatencyReader` and `SynthName`; `the_last_hundred_finished_are_given_newest_first` and `started_speechs_records_are_the_planes_answer` pass on the old code and move to the plane. Run: `notepad_caret`.
3. **The reducer's decisions.** `verbatim-speech` (`reducer/`: the step, the queue, parts, hosts, latency), `verbatim-text` (clauses). Final code with its unit tests, which nothing calls yet. The old pipeline's tests named in the table above, the switch and start cases among them, are run and pass on the old code before each is written again. No scenario.
4. **The GUI owns its settings host.** `verbatim-gui`, `verbatim-speech` (`host.rs`, `manager/`), `verbatim-core-shell` (`speech.rs`). Moves the trait and its answers; deletes the settings lane, change, commit, revert, `settle` and the switch, with the pipeline tests of them, none of which the product calls. Change, commit and revert return with `SetSpeechSetting`. No scenario.
5. **Core's side of speech's settings.** [The settings design](settings-owner.md), "Speech", lists it. Core's shell logs `ApplySpeech`, as it logs `Effect::Profiles` today, and `FellBack` stays the live answer until the next step deletes it. Run: Core's unit tests.
6. **Speech runs on the reducer.** `verbatim-audio` (the lane), `verbatim-process` (`port_queue.rs`, `port_reader.rs`), `verbatim-speech` (`manager*` and `inbox.rs` deleted, `hosting.rs`), `verbatim-core-shell` (`speech/`, `latency.rs`, `launch.rs`, `shell/` `children.rs`, `devices.rs`, `outside.rs`) and `verbatim-core-shell-logic`; `verbatim-synth-hosted` and `verbatim-synth-capture` deleted; small edits in `verbatim-synth-host`, `verbatim-input-windows`, `verbatim-guardian`, `verbatim-core-rewrite`, `xtask` and `.config/nextest.toml`. It is over the usual size, an estimated 45 files with 20 deleted, because the lane, the port and the hosts each have one owner and half of them moved would need interim code. Run: `dialog_in_notepad`, `switching_windows`, `sounds_in_notepads_dialog`, `verbatim_menu_exit`, `quit_with_the_verbatim_menu_open`; the measurements.
7. **The replay runs the reducer.** `verbatim-scenario-replay`, `verbatim-recording-line`, `verbatim-recording`, `verbatim-core-shell` (`shell/checkpoint.rs`). Deletes `commands.rs`; each fault its tests catch is first shown to be caught by the replay. Run: two scenarios recorded and replayed with their checks, one from a checkpoint.
8. **The scenarios recorded again**, once, with the two new ones.

Documents changed with them: ADR 0007 ("The speech reducer" gives the ring to the reducer, against the rulings above), ADR 0010 and 0011's limits, `containment.md` 1.4 and 1.5, `trace.md` (Core's root part names speech's), `recording.md`, `replay-by-types.md`, `design/rewrite/facts.md` and `porting/state.md` (both name this design's sections by old numbers), `test-coverage.md`, the crates' `//!` docs, and the parity entries on pieces, the absent device, another format, stale speech (fixed) and the fallback's words.

## Limits

- A panic on either speech thread restarts Core; what was being said is lost.
- A join inside a sentence, where no better cut exists within 1,000 characters, is heard as a sentence's end.
- After a stale utterance behind a valid one is dropped, the next starts only once the valid one has ended, as in NVDA always.
- In the largest device format, speech after a cut can wait a pass for the ring to empty.

## Open for Dickson

- The fallback's words said behind what waits, no longer before the first focus.
- The two lanes without a caller left out until the notifications' item.
